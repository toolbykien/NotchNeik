//! OCR cục bộ 100% offline bằng PaddleOCR v5 Mobile ONNX (`tract-onnx`).
//!
//! Tải mô hình theo yêu cầu qua HTTPS (WinRT `services::http`), xác thực
//! SHA-256 bắt buộc trước khi atomic rename vào `<data_dir>/models/ocr/ppocrv5/`.
//! Tự giải phóng cache mô hình sau 60 giây không sử dụng.

use crate::events::{AppEvent, EventSink};
use crate::services::http;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const USER_AGENT: &str = concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " (Windows; ocr-models)");
const MAX_MODEL_BYTES: u64 = 64 * 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);
const MAX_REC_MODELS: usize = 6;
const OCR_IDLE_UNLOAD_SECS: u64 = 180;

/// Một dòng chữ OCR: tọa độ chuẩn hóa `[0.0..=1.0]` gốc trên-trái `(x, y, w, h)`.
#[derive(Clone, Debug, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub bbox_norm: (f32, f32, f32, f32),
    pub confidence: f32,
}

/// Kết quả nhận diện văn bản từ ảnh.
#[derive(Clone, Debug, PartialEq)]
pub struct OcrResult {
    pub lines: Vec<OcrLine>,
    pub full_text: String,
    pub engine_name: &'static str,
    pub elapsed_ms: u32,
    pub low_confidence_hint: bool,
}

/// Gói ngôn ngữ PP-OCRv5 Mobile (mỗi gói gồm 1 rec ONNX + 1 dict, dùng chung detector).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OcrLangPack {
    #[default]
    ViLatin,
    CjkJa,
    Korean,
    Cyrillic,
    Thai,
}

impl OcrLangPack {
    pub const ALL: [OcrLangPack; 5] = [
        OcrLangPack::ViLatin,
        OcrLangPack::CjkJa,
        OcrLangPack::Korean,
        OcrLangPack::Cyrillic,
        OcrLangPack::Thai,
    ];

    pub fn code(self) -> &'static str {
        match self {
            OcrLangPack::ViLatin => "vi",
            OcrLangPack::CjkJa => "cjk",
            OcrLangPack::Korean => "ko",
            OcrLangPack::Cyrillic => "cyr",
            OcrLangPack::Thai => "th",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "vi" => Some(OcrLangPack::ViLatin),
            "cjk" => Some(OcrLangPack::CjkJa),
            "ko" => Some(OcrLangPack::Korean),
            "cyr" => Some(OcrLangPack::Cyrillic),
            "th" => Some(OcrLangPack::Thai),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            OcrLangPack::ViLatin => notchneik_core::t!("Vietnamita / Inglés / Latín", "Vietnamese / English / Latin", "Việt / Anh / Latin"),
            OcrLangPack::CjkJa => notchneik_core::t!("Chino / Japonés", "Chinese / Japanese", "Trung / Nhật"),
            OcrLangPack::Korean => notchneik_core::t!("Coreano", "Korean", "Tiếng Hàn"),
            OcrLangPack::Cyrillic => notchneik_core::t!("Ruso / Cirílico", "Russian / Cyrillic", "Nga / Cyrillic"),
            OcrLangPack::Thai => notchneik_core::t!("Tailandés", "Thai", "Tiếng Thái"),
        }
    }

    pub fn approx_size_bytes(self) -> u64 {
        rec_model_file(self).size_bytes
            + dict_model_file(self).size_bytes
            + if self == OcrLangPack::ViLatin {
                det_model_file().size_bytes
            } else {
                0
            }
    }

    pub fn engine_name(self) -> &'static str {
        match self {
            OcrLangPack::ViLatin => "PP-OCRv5 Vi",
            OcrLangPack::CjkJa => "PP-OCRv5 CJK",
            OcrLangPack::Korean => "PP-OCRv5 Ko",
            OcrLangPack::Cyrillic => "PP-OCRv5 Cyr",
            OcrLangPack::Thai => "PP-OCRv5 Th",
        }
    }
}

/// Lựa chọn ngôn ngữ khi chạy OCR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OcrLangChoice {
    #[default]
    Auto,
    Pack(OcrLangPack),
}

impl OcrLangChoice {
    pub fn from_setting(s: &str) -> Self {
        match OcrLangPack::from_code(s) {
            Some(p) => OcrLangChoice::Pack(p),
            None => OcrLangChoice::Auto,
        }
    }
}

/// Tiến trình tải gói mô hình OCR gửi về UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OcrDownloadProgress {
    pub pack: OcrLangPack,
    pub file_index: u8,
    pub file_total: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub done: bool,
    pub error: Option<String>,
}

struct ModelFile {
    name: &'static str,
    size_bytes: u64,
    sha256: &'static str,
    urls: &'static [&'static str],
}

pub const DET_FILE: &str = "ppocrv5_det.onnx";
pub const REC_FILE: &str = "ppocrv5_vi_rec.onnx";
pub const DICT_FILE: &str = "vi_dict.txt";
pub const CJK_REC_FILE: &str = "ppocrv5_cjk_rec.onnx";
pub const CJK_DICT_FILE: &str = "cjk_inference.yml";
pub const KO_REC_FILE: &str = "ppocrv5_ko_rec.onnx";
pub const KO_DICT_FILE: &str = "ko_inference.yml";
pub const CYR_REC_FILE: &str = "ppocrv5_cyr_rec.onnx";
pub const CYR_DICT_FILE: &str = "cyr_inference.yml";
pub const TH_REC_FILE: &str = "ppocrv5_th_rec.onnx";
pub const TH_DICT_FILE: &str = "th_inference.yml";

const DET_HF_OFFICIAL: &str = "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det_onnx/resolve/main/inference.onnx";
const DET_HF_MIRROR: &str = "https://huggingface.co/dekthedev/PP-OCRv5-mobile-rec-vi-synth-RK3588/resolve/main/ppocrv5_det.onnx";
const REC_HF_MIRROR: &str = "https://huggingface.co/dekthedev/PP-OCRv5-mobile-rec-vi-synth-RK3588/resolve/main/ppocrv5_vi_rec.onnx";
const DICT_HF_MIRROR: &str = "https://huggingface.co/dekthedev/PP-OCRv5-mobile-rec-vi-synth-RK3588/resolve/main/vi_dict.txt";

const CJK_REC_HF: &str = "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec_onnx/resolve/main/inference.onnx";
const CJK_DICT_HF: &str = "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec_onnx/resolve/main/inference.yml";
const KO_REC_HF: &str = "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.onnx";
const KO_DICT_HF: &str = "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.yml";
const CYR_REC_HF: &str = "https://huggingface.co/PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.onnx";
const CYR_DICT_HF: &str = "https://huggingface.co/PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.yml";
const TH_REC_HF: &str = "https://huggingface.co/PaddlePaddle/th_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.onnx";
const TH_DICT_HF: &str = "https://huggingface.co/PaddlePaddle/th_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.yml";

const MODEL_FILES: [ModelFile; 3] = [
    ModelFile {
        name: DET_FILE,
        size_bytes: 4_826_518,
        sha256: "a431985659dc921974177a95adcfbb90fd9e51989a5e04d70d0b75f597b6e61d",
        urls: &[DET_HF_OFFICIAL, DET_HF_MIRROR],
    },
    ModelFile {
        name: REC_FILE,
        size_bytes: 8_068_048,
        sha256: "7b024adc9b764447ed81704bf845c84ceb493bdf69b2f0053af2d29c184b84a3",
        urls: &[REC_HF_MIRROR],
    },
    ModelFile {
        name: DICT_FILE,
        size_bytes: 2_976,
        sha256: "0081e7f08724242c40ca7be750260c158c2431a120db5f7e1bdff8a5afaba76d",
        urls: &[DICT_HF_MIRROR],
    },
];

const CJK_REC: ModelFile = ModelFile {
    name: CJK_REC_FILE,
    size_bytes: 16_534_782,
    sha256: "da72dc72ca4dc220df0dfde68c1dedc31c58d3e76a25871122e5056227d50092",
    urls: &[CJK_REC_HF],
};
const CJK_DICT: ModelFile = ModelFile {
    name: CJK_DICT_FILE,
    size_bytes: 148_345,
    sha256: "5dfeb2777f6d0db8177d8128a8acfcf6e6276dc4ac73ea3bf0dc06d6a5e85d8e",
    urls: &[CJK_DICT_HF],
};
const KO_REC: ModelFile = ModelFile {
    name: KO_REC_FILE,
    size_bytes: 13_418_787,
    sha256: "92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08",
    urls: &[KO_REC_HF],
};
const KO_DICT: ModelFile = ModelFile {
    name: KO_DICT_FILE,
    size_bytes: 96_039,
    sha256: "f757fa1c40e99edcf27e9cce879b93eb2a51fa46f5ef39095689b8c37dd75998",
    urls: &[KO_DICT_HF],
};
const CYR_REC: ModelFile = ModelFile {
    name: CYR_REC_FILE,
    size_bytes: 8_048_799,
    sha256: "5371ee1ddaa7983cc62d0818d99e982b6804638c85e4f960d59a574094e172e5",
    urls: &[CYR_REC_HF],
};
const CYR_DICT: ModelFile = ModelFile {
    name: CYR_DICT_FILE,
    size_bytes: 6_991,
    sha256: "5c76cc91fa98410178a09f498db10050d0ec1634a660053d3005ab7be581f501",
    urls: &[CYR_DICT_HF],
};
const TH_REC: ModelFile = ModelFile {
    name: TH_REC_FILE,
    size_bytes: 7_891_015,
    sha256: "27618be66018f8598ac0a526a593f9f1cebf794e7eded93428e8fb016e537f5f",
    urls: &[TH_REC_HF],
};
const TH_DICT: ModelFile = ModelFile {
    name: TH_DICT_FILE,
    size_bytes: 4_667,
    sha256: "f6ba7fefc38ca1ff398ddafa75d67d16e0b3757c4e6c833adffee98a981766c9",
    urls: &[TH_DICT_HF],
};

fn det_model_file() -> &'static ModelFile {
    &MODEL_FILES[0]
}

fn rec_model_file(pack: OcrLangPack) -> &'static ModelFile {
    match pack {
        OcrLangPack::ViLatin => &MODEL_FILES[1],
        OcrLangPack::CjkJa => &CJK_REC,
        OcrLangPack::Korean => &KO_REC,
        OcrLangPack::Cyrillic => &CYR_REC,
        OcrLangPack::Thai => &TH_REC,
    }
}

fn dict_model_file(pack: OcrLangPack) -> &'static ModelFile {
    match pack {
        OcrLangPack::ViLatin => &MODEL_FILES[2],
        OcrLangPack::CjkJa => &CJK_DICT,
        OcrLangPack::Korean => &KO_DICT,
        OcrLangPack::Cyrillic => &CYR_DICT,
        OcrLangPack::Thai => &TH_DICT,
    }
}

/// Thư mục chứa mô hình OCR: `<data_dir>/models/ocr/ppocrv5`.
pub fn model_dir() -> PathBuf {
    crate::paths::data_dir().join("models").join("ocr").join("ppocrv5")
}

fn is_valid_sha256_hex(s: &str) -> bool {
    let s = s.trim();
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn verify_sha256_bytes(bytes: &[u8], expected_hex: &str) -> bool {
    is_valid_sha256_hex(expected_hex) && sha256_hex(bytes).eq_ignore_ascii_case(expected_hex.trim())
}

fn file_has_expected_sha256(path: &Path, expected_hex: &str) -> bool {
    fs::read(path).is_ok_and(|b| verify_sha256_bytes(&b, expected_hex))
}

static INSTALL_CACHE: OnceLock<Mutex<Option<Vec<OcrLangPack>>>> = OnceLock::new();
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

fn install_cache() -> &'static Mutex<Option<Vec<OcrLangPack>>> {
    INSTALL_CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_install_cache() {
    *install_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Danh sách các gói ngôn ngữ OCR đã cài đặt đầy đủ (detector + rec + dict).
pub fn installed_packs() -> Vec<OcrLangPack> {
    if let Some(cached) = install_cache().lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return cached;
    }
    let dir = model_dir();
    let has_det = dir.join(det_model_file().name).is_file();
    let packs: Vec<OcrLangPack> = if has_det {
        OcrLangPack::ALL
            .into_iter()
            .filter(|&p| dir.join(rec_model_file(p).name).is_file() && dir.join(dict_model_file(p).name).is_file())
            .collect()
    } else {
        Vec::new()
    };
    *install_cache().lock().unwrap_or_else(|e| e.into_inner()) = Some(packs.clone());
    packs
}

pub fn is_pack_installed(pack: OcrLangPack) -> bool {
    installed_packs().contains(&pack)
}

pub fn has_any_pack() -> bool {
    !installed_packs().is_empty()
}

#[allow(dead_code)]
pub fn is_downloading() -> bool {
    DOWNLOADING.load(Ordering::Relaxed)
}

/// Xóa một gói ngôn ngữ OCR đã cài đặt (chỉ xóa detector khi không còn gói nào khác).
pub fn delete_pack(pack: OcrLangPack) -> Result<(), String> {
    let dir = model_dir();
    let _ = fs::remove_file(dir.join(rec_model_file(pack).name));
    let _ = fs::remove_file(dir.join(dict_model_file(pack).name));
    invalidate_install_cache();
    if installed_packs().is_empty() {
        let _ = fs::remove_file(dir.join(det_model_file().name));
    }
    clear_runtime_cache();
    Ok(())
}

/// Tải một gói ngôn ngữ OCR trên luồng nền và gửi tiến trình qua `EventSink`.
pub fn download_pack_async(pack: OcrLangPack, sink: EventSink) {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("notchneik-ocr-dl".into()).spawn(move || {
        crate::services::background_thread();
        let _com = http::MtaGuard::new();
        let res = download_pack_blocking(pack, &sink);
        invalidate_install_cache();
        clear_runtime_cache();
        DOWNLOADING.store(false, Ordering::SeqCst);
        let files = [det_model_file(), rec_model_file(pack), dict_model_file(pack)];
        let grand_total: u64 = files.iter().map(|f| f.size_bytes).sum();
        match res {
            Ok(()) => sink.send(AppEvent::OcrDownload(OcrDownloadProgress {
                pack,
                file_index: 3,
                file_total: 3,
                downloaded_bytes: grand_total,
                total_bytes: grand_total,
                done: true,
                error: None,
            })),
            Err(err) => {
                crate::pwarn!("ocr: download failed ({err})");
                sink.send(AppEvent::OcrDownload(OcrDownloadProgress {
                    pack,
                    file_index: 0,
                    file_total: 3,
                    downloaded_bytes: 0,
                    total_bytes: grand_total,
                    done: false,
                    error: Some(err),
                }));
            }
        }
    });
}

fn download_pack_blocking(pack: OcrLangPack, sink: &EventSink) -> Result<(), String> {
    let dir = model_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create model dir failed: {e}"))?;
    let client = http::Client::new(USER_AGENT).map_err(|e| e.to_string())?;

    let files = [det_model_file(), rec_model_file(pack), dict_model_file(pack)];
    let grand_total: u64 = files.iter().map(|f| f.size_bytes).sum();
    let mut completed_before = 0u64;

    for (idx, file) in files.iter().enumerate() {
        let file_index = (idx + 1) as u8;
        let dest = dir.join(file.name);
        if dest.is_file() && file_has_expected_sha256(&dest, file.sha256) {
            completed_before = completed_before.saturating_add(file.size_bytes);
            sink.send(AppEvent::OcrDownload(OcrDownloadProgress {
                pack,
                file_index,
                file_total: 3,
                downloaded_bytes: completed_before.min(grand_total),
                total_bytes: grand_total,
                done: false,
                error: None,
            }));
            continue;
        }

        let mut last_err = None;
        let mut downloaded_ok = false;
        for url in file.urls {
            if !url.starts_with("https://") {
                last_err = Some("invalid non-https model URL".to_string());
                continue;
            }
            let base = completed_before;
            let file_size = file.size_bytes;
            let psink = sink.clone();
            let throttle = Arc::new(Mutex::new((Instant::now() - PROGRESS_INTERVAL, 0u64)));
            let res = client.get_bytes_with_progress(url, Duration::from_secs(300), MAX_MODEL_BYTES, move |dl, _| {
                let should_send = {
                    let mut g = throttle.lock().unwrap_or_else(|e| e.into_inner());
                    let now = Instant::now();
                    if dl >= file_size || (dl > g.1 && now.duration_since(g.0) >= PROGRESS_INTERVAL) {
                        g.0 = now;
                        g.1 = dl;
                        true
                    } else {
                        false
                    }
                };
                if should_send {
                    psink.send(AppEvent::OcrDownload(OcrDownloadProgress {
                        pack,
                        file_index,
                        file_total: 3,
                        downloaded_bytes: base.saturating_add(dl.min(file_size)).min(grand_total),
                        total_bytes: grand_total,
                        done: false,
                        error: None,
                    }));
                }
            });
            match res {
                Ok((200, bytes)) => {
                    if !verify_sha256_bytes(&bytes, file.sha256) {
                        last_err = Some(format!("SHA-256 mismatch for {}", file.name));
                        continue;
                    }
                    let tmp = dir.join(format!("{}.tmp", file.name));
                    fs::write(&tmp, &bytes).map_err(|e| format!("write tmp failed: {e}"))?;
                    if fs::rename(&tmp, &dest).is_err() {
                        let _ = fs::remove_file(&dest);
                        fs::rename(&tmp, &dest).map_err(|e| {
                            let _ = fs::remove_file(&tmp);
                            format!("rename model failed: {e}")
                        })?;
                    }
                    downloaded_ok = true;
                    break;
                }
                Ok((status, _)) => last_err = Some(format!("HTTP {status} for {}", file.name)),
                Err(e) => last_err = Some(e.to_string()),
            }
        }
        if !downloaded_ok {
            return Err(last_err.unwrap_or_else(|| format!("failed to download {}", file.name)));
        }
        completed_before = completed_before.saturating_add(file.size_bytes);
    }
    Ok(())
}

/// Chạy nhận diện OCR trên luồng nền và trả kết quả qua `AppEvent::OcrDone`.
pub fn run_ocr_async(request_id: u64, rgba: image::RgbaImage, choice: OcrLangChoice, sink: EventSink) {
    let _ = std::thread::Builder::new().name("notchneik-ocr-run".into()).spawn(move || {
        let started = Instant::now();
        let result = recognize_onnx_with_lang(&rgba, started, choice);
        sink.send(AppEvent::OcrDone { request_id, result });
    });
}

static PREWARMING: AtomicBool = AtomicBool::new(false);

/// Khởi tạo trước mô hình detector/recognizer phổ biến trên luồng nền khi mở chụp màn hình.
pub fn prewarm_async(setting_lang: &str) {
    if !has_any_pack() {
        return;
    }
    let installed = installed_packs();
    let preferred = match OcrLangChoice::from_setting(setting_lang) {
        OcrLangChoice::Pack(p) if installed.contains(&p) => p,
        _ => match installed.first().copied() {
            Some(p) => p,
            None => return,
        },
    };
    {
        let g = runtime_cache().lock().unwrap_or_else(|e| e.into_inner());
        let has_det = g.det_640.is_some();
        let has_rec = g.rec_models.iter().any(|(k, _)| *k == (preferred, 320));
        if has_det && has_rec {
            return;
        }
    }
    if PREWARMING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("notchneik-ocr-warm".into()).spawn(move || {
        let _ = det_model(640);
        let _ = rec_model(preferred, 320);
        let _ = ocr_chars(preferred);
        PREWARMING.store(false, Ordering::SeqCst);
    });
}

// ---------------------------------------------------------------------------
// ONNX Runtime Cache & Inference
// ---------------------------------------------------------------------------

type RunnableModel = Arc<tract_onnx::prelude::TypedRunnableModel>;

#[derive(Default)]
struct OcrRuntimeCache {
    det_640: Option<RunnableModel>,
    det_960: Option<RunnableModel>,
    rec_models: VecDeque<((OcrLangPack, usize), RunnableModel)>,
    chars_by_pack: HashMap<OcrLangPack, Vec<String>>,
}

static OCR_USE_GEN: AtomicU64 = AtomicU64::new(0);

fn runtime_cache() -> &'static Mutex<OcrRuntimeCache> {
    static CACHE: OnceLock<Mutex<OcrRuntimeCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(OcrRuntimeCache::default()))
}

pub fn clear_runtime_cache() {
    *runtime_cache().lock().unwrap_or_else(|e| e.into_inner()) = OcrRuntimeCache::default();
}

fn touch_runtime_cache_use() {
    let gen = OCR_USE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = std::thread::Builder::new().name("notchneik-ocr-idle".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs(OCR_IDLE_UNLOAD_SECS));
        if OCR_USE_GEN.load(Ordering::SeqCst) == gen {
            clear_runtime_cache();
        }
    });
}

fn load_static_onnx(path: &Path, input_shape: &[usize]) -> Result<RunnableModel, String> {
    use tract_onnx::prelude::*;
    let model = tract_onnx::onnx()
        .with_ignore_output_shapes(true)
        .with_ignore_value_info(true)
        .model_for_path(path)
        .map_err(|e| format!("load ONNX {}: {e:#}", path.display()))?
        .with_input_fact(0, f32::fact(input_shape).into())
        .map_err(|e| format!("shape ONNX {}: {e:#}", path.display()))?
        .into_optimized()
        .map_err(|e| format!("optimize ONNX {}: {e:#}", path.display()))?
        .into_runnable()
        .map_err(|e| format!("compile ONNX {}: {e:#}", path.display()))?;
    Ok(model)
}

fn det_model(size: usize) -> Result<RunnableModel, String> {
    touch_runtime_cache_use();
    {
        let g = runtime_cache().lock().unwrap_or_else(|e| e.into_inner());
        let slot = if size <= 640 { &g.det_640 } else { &g.det_960 };
        if let Some(m) = slot.as_ref() {
            return Ok(Arc::clone(m));
        }
    }
    let model = load_static_onnx(&model_dir().join(DET_FILE), &[1, 3, size, size])?;
    let mut g = runtime_cache().lock().unwrap_or_else(|e| e.into_inner());
    let slot = if size <= 640 { &mut g.det_640 } else { &mut g.det_960 };
    if let Some(existing) = slot.as_ref() {
        return Ok(Arc::clone(existing));
    }
    *slot = Some(Arc::clone(&model));
    Ok(model)
}

fn rec_model(pack: OcrLangPack, bucket_w: usize) -> Result<RunnableModel, String> {
    touch_runtime_cache_use();
    let key = (pack, bucket_w);
    {
        let mut g = runtime_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = g.rec_models.iter().position(|(k, _)| *k == key) {
            if let Some((k, m)) = g.rec_models.remove(pos) {
                let ret = Arc::clone(&m);
                g.rec_models.push_front((k, m));
                return Ok(ret);
            }
        }
    }
    let model = load_static_onnx(&model_dir().join(rec_model_file(pack).name), &[1, 3, 48, bucket_w])?;
    let mut g = runtime_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = g.rec_models.iter().position(|(k, _)| *k == key) {
        if let Some((k, m)) = g.rec_models.remove(pos) {
            let ret = Arc::clone(&m);
            g.rec_models.push_front((k, m));
            return Ok(ret);
        }
    }
    g.rec_models.push_front((key, Arc::clone(&model)));
    while g.rec_models.len() > MAX_REC_MODELS {
        g.rec_models.pop_back();
    }
    Ok(model)
}

fn ocr_chars(pack: OcrLangPack) -> Result<Vec<String>, String> {
    {
        let g = runtime_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(chars) = g.chars_by_pack.get(&pack) {
            return Ok(chars.clone());
        }
    }
    let path = model_dir().join(dict_model_file(pack).name);
    let content = fs::read_to_string(&path).map_err(|e| format!("read dict failed: {e}"))?;
    let chars = if pack == OcrLangPack::ViLatin {
        parse_vi_dict(&content)
    } else {
        parse_paddle_yml_dict(&content)
    };
    let mut g = runtime_cache().lock().unwrap_or_else(|e| e.into_inner());
    g.chars_by_pack.entry(pack).or_insert_with(|| chars.clone());
    Ok(chars)
}

fn det_preprocess(rgba: &image::RgbaImage, size: usize) -> (Vec<f32>, usize, usize, f32) {
    let (w, h) = (rgba.width().max(1) as f32, rgba.height().max(1) as f32);
    let scale = size as f32 / w.max(h);
    let nw = ((w * scale).round() as usize).clamp(1, size);
    let nh = ((h * scale).round() as usize).clamp(1, size);
    let resized = image::imageops::resize(rgba, nw as u32, nh as u32, image::imageops::FilterType::Triangle);
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const STD: [f32; 3] = [0.229, 0.224, 0.225];
    let plane = size * size;
    let mut data = vec![0.0f32; 3 * plane];
    for y in 0..nh {
        for x in 0..nw {
            let [r, gch, b, _] = resized.get_pixel(x as u32, y as u32).0;
            let vals = [
                (b as f32 / 255.0 - MEAN[0]) / STD[0],
                (gch as f32 / 255.0 - MEAN[1]) / STD[1],
                (r as f32 / 255.0 - MEAN[2]) / STD[2],
            ];
            for (c, v) in vals.iter().enumerate() {
                data[c * plane + y * size + x] = *v;
            }
        }
    }
    (data, nw, nh, scale)
}

fn det_run(rgba: &image::RgbaImage, size: usize, box_thresh: f32) -> Result<Vec<(f32, f32, f32, f32)>, String> {
    use tract_onnx::prelude::*;
    let model = det_model(size)?;
    let (data, valid_w, valid_h, scale) = det_preprocess(rgba, size);
    let input = Tensor::from_shape(&[1, 3, size, size], &data).map_err(|e| format!("detector tensor failed: {e}"))?;
    let outputs = model
        .run(tvec![input.into_tvalue()])
        .map_err(|e| format!("detector run failed: {e}"))?;
    let out = outputs.first().ok_or_else(|| "empty detector output".to_string())?;
    let view = out.try_as_plain_ram().map_err(|e| format!("detector output view failed: {e}"))?;
    let shape = view.shape().to_vec();
    let probs = view.as_slice::<f32>().map_err(|e| format!("detector slice failed: {e}"))?;
    let (stride_w, map_h) = if shape.len() >= 4 { (shape[3], shape[2]) } else { (size, size) };
    Ok(db_extract_boxes(
        probs,
        stride_w,
        valid_w.min(stride_w),
        valid_h.min(map_h),
        scale,
        0.30,
        box_thresh,
    ))
}

fn sort_pixel_boxes(boxes: &mut Vec<(f32, f32, f32, f32)>) {
    boxes.sort_by(|a, b| {
        a.1.partial_cmp(&b.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
    });
    let sorted = std::mem::take(boxes);
    let mut rows: Vec<Vec<(f32, f32, f32, f32)>> = Vec::new();
    for b in sorted {
        let same = rows.iter_mut().find(|r| {
            let Some(f) = r.first() else { return false };
            let overlap = (f.3.min(b.3) - f.1.max(b.1)).max(0.0);
            let min_h = (f.3 - f.1).min(b.3 - b.1);
            (min_h > 0.0 && overlap > 0.5 * min_h) || (f.1 - b.1).abs() < 12.0
        });
        match same {
            Some(row) => row.push(b),
            None => rows.push(vec![b]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    }
    rows.sort_by(|a, b| {
        let ya = a.first().map(|x| x.1).unwrap_or(0.0);
        let yb = b.first().map(|x| x.1).unwrap_or(0.0);
        ya.partial_cmp(&yb).unwrap_or(std::cmp::Ordering::Equal)
    });
    for row in rows {
        boxes.extend(row);
    }
}

fn bucket_for_box(rgba: &image::RgbaImage, bbox: (f32, f32, f32, f32)) -> Option<usize> {
    let (img_w, img_h) = (rgba.width() as i32, rgba.height() as i32);
    let x0 = (bbox.0.round() as i32).clamp(0, img_w.saturating_sub(1));
    let y0 = (bbox.1.round() as i32).clamp(0, img_h.saturating_sub(1));
    let x1 = (bbox.2.round() as i32).clamp(x0 + 1, img_w);
    let y1 = (bbox.3.round() as i32).clamp(y0 + 1, img_h);
    let (bw, bh) = ((x1 - x0) as u32, (y1 - y0) as u32);
    if bw == 0 || bh == 0 {
        return None;
    }
    let (cw, ch) = if bh as f32 / bw.max(1) as f32 >= 1.5 { (bh, bw) } else { (bw, bh) };
    let rw_raw = ((48.0 * cw as f32 / ch.max(1) as f32).ceil() as usize).clamp(1, 1280);
    Some([320usize, 640, 1280].into_iter().find(|&b| rw_raw <= b).unwrap_or(1280))
}

fn recognize_box_with_model(
    rgba: &image::RgbaImage,
    bbox: (f32, f32, f32, f32),
    chars: &[String],
    model: &RunnableModel,
    bucket_w: usize,
) -> Option<(String, f32)> {
    use tract_onnx::prelude::*;
    let (img_w, img_h) = (rgba.width() as i32, rgba.height() as i32);
    let x0 = (bbox.0.round() as i32).clamp(0, img_w.saturating_sub(1));
    let y0 = (bbox.1.round() as i32).clamp(0, img_h.saturating_sub(1));
    let x1 = (bbox.2.round() as i32).clamp(x0 + 1, img_w);
    let y1 = (bbox.3.round() as i32).clamp(y0 + 1, img_h);
    let (bw, bh) = ((x1 - x0) as u32, (y1 - y0) as u32);
    if bw == 0 || bh == 0 {
        return None;
    }
    let crop = image::imageops::crop_imm(rgba, x0 as u32, y0 as u32, bw, bh).to_image();
    let crop = if bh as f32 / bw.max(1) as f32 >= 1.5 {
        image::imageops::rotate270(&crop)
    } else {
        crop
    };
    let (cw, ch) = (crop.width().max(1), crop.height().max(1));
    let rw_raw = ((48.0 * cw as f32 / ch as f32).ceil() as u32).clamp(1, bucket_w as u32);
    let resized = image::imageops::resize(&crop, rw_raw, 48, image::imageops::FilterType::Triangle);
    let plane = 48 * bucket_w;
    let mut data = vec![0.0f32; 3 * plane];
    for y in 0..48usize {
        for x in 0..rw_raw as usize {
            let px = resized.get_pixel(x as u32, y as u32).0;
            let vals = [
                (px[2] as f32 / 255.0 - 0.5) / 0.5,
                (px[1] as f32 / 255.0 - 0.5) / 0.5,
                (px[0] as f32 / 255.0 - 0.5) / 0.5,
            ];
            for (c, v) in vals.iter().enumerate() {
                data[c * plane + y * bucket_w + x] = *v;
            }
        }
    }
    let input = Tensor::from_shape(&[1, 3, 48, bucket_w], &data).ok()?;
    let outputs = model.run(tvec![input.into_tvalue()]).ok()?;
    let out = outputs.first()?;
    let view = out.try_as_plain_ram().ok()?;
    let shape = view.shape().to_vec();
    let probs = view.as_slice::<f32>().ok()?;
    let (steps, classes) = if shape.len() >= 3 { (shape[1], shape[2]) } else { return None };
    Some(ctc_greedy_decode(probs, steps, classes, chars))
}

fn recognize_boxes_with_pack(rgba: &image::RgbaImage, boxes: &[(f32, f32, f32, f32)], pack: OcrLangPack) -> Result<Vec<OcrLine>, String> {
    if boxes.is_empty() {
        return Ok(Vec::new());
    }
    let chars = ocr_chars(pack)?;
    let (img_w, img_h) = (rgba.width().max(1) as f32, rgba.height().max(1) as f32);

    // Pre-load distinct width-bucket models once before parallel inference.
    let mut models: HashMap<usize, RunnableModel> = HashMap::new();
    for &bbox in boxes {
        if let Some(bucket_w) = bucket_for_box(rgba, bbox) {
            if let std::collections::hash_map::Entry::Vacant(e) = models.entry(bucket_w) {
                if let Ok(m) = rec_model(pack, bucket_w) {
                    e.insert(m);
                }
            }
        }
    }

    let process_one = |bbox: (f32, f32, f32, f32)| -> Option<OcrLine> {
        let bucket_w = bucket_for_box(rgba, bbox)?;
        let model = models.get(&bucket_w)?;
        let (text, confidence) = recognize_box_with_model(rgba, bbox, &chars, model, bucket_w)?;
        if text.trim().is_empty() || confidence < 0.45 {
            return None;
        }
        let (x0, y0, x1, y1) = bbox;
        Some(OcrLine {
            text: text.trim().to_string(),
            bbox_norm: (
                (x0 / img_w).clamp(0.0, 1.0),
                (y0 / img_h).clamp(0.0, 1.0),
                ((x1 - x0) / img_w).clamp(0.0, 1.0),
                ((y1 - y0) / img_h).clamp(0.0, 1.0),
            ),
            confidence,
        })
    };

    if boxes.len() <= 2 {
        return Ok(boxes.iter().copied().filter_map(process_one).collect());
    }

    let workers = boxes
        .len()
        .min(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(4));
    let chunk_size = boxes.len().div_ceil(workers);
    let results: Vec<Vec<Option<OcrLine>>> = std::thread::scope(|scope| {
        let handles: Vec<_> = boxes
            .chunks(chunk_size)
            .map(|chunk| scope.spawn(move || chunk.iter().copied().map(process_one).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    Ok(results.into_iter().flatten().flatten().collect())
}

fn ocr_lines_score(lines: &[OcrLine]) -> (f32, f32) {
    let score: f32 = lines.iter().map(|l| l.confidence).sum();
    let avg = if lines.is_empty() { 0.0 } else { score / lines.len() as f32 };
    (score, avg)
}

fn recognize_onnx_with_lang(rgba: &image::RgbaImage, started: Instant, choice: OcrLangChoice) -> Result<OcrResult, String> {
    let installed = installed_packs();
    if installed.is_empty() {
        return Err("OCR model not downloaded".to_string());
    }
    let max_dim = rgba.width().max(rgba.height());
    let det_size = if max_dim <= 720 { 640 } else { 960 };
    let mut boxes = det_run(rgba, det_size, 0.50)?;
    if boxes.is_empty() && det_size < 960 && max_dim > 320 {
        boxes = det_run(rgba, 960, 0.45)?;
    }
    sort_pixel_boxes(&mut boxes);
    let box_count = boxes.len();

    let (pack, mut lines) = match choice {
        OcrLangChoice::Pack(p) => {
            if !installed.contains(&p) {
                return Err(format!("OCR language pack '{}' not downloaded", p.code()));
            }
            (p, recognize_boxes_with_pack(rgba, &boxes, p)?)
        }
        OcrLangChoice::Auto => {
            let first = installed[0];
            let mut best_pack = first;
            let mut best_lines = recognize_boxes_with_pack(rgba, &boxes, first)?;
            let (mut best_score, avg_conf) = ocr_lines_score(&best_lines);
            if installed.len() > 1 && (best_lines.len() * 4 < box_count * 3 || avg_conf < 0.78) {
                for &other in installed.iter().skip(1) {
                    let other_lines = recognize_boxes_with_pack(rgba, &boxes, other)?;
                    let (score, _) = ocr_lines_score(&other_lines);
                    if score > best_score {
                        best_score = score;
                        best_pack = other;
                        best_lines = other_lines;
                    }
                }
            }
            (best_pack, best_lines)
        }
    };

    let (_, avg_conf) = ocr_lines_score(&lines);
    let low_confidence_hint = !boxes.is_empty()
        && (lines.is_empty() || avg_conf < 0.72 || lines.len() * 2 < box_count)
        && installed.len() < OcrLangPack::ALL.len();
    let full_text = sort_and_join_ocr_lines(&mut lines);
    Ok(OcrResult {
        lines,
        full_text,
        engine_name: pack.engine_name(),
        elapsed_ms: u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
        low_confidence_hint,
    })
}

// ---------------------------------------------------------------------------
// Hàm thuần: dictionary, CTC decode, DB post-processing, sắp xếp dòng
// ---------------------------------------------------------------------------

pub fn parse_vi_dict(content: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(content.lines().count() + 2);
    out.push("<blank>".to_string());
    out.extend(content.lines().map(ToString::to_string));
    out.push(" ".to_string());
    out
}

pub fn parse_paddle_yml_dict(content: &str) -> Vec<String> {
    let mut entries = Vec::new();
    let mut lines = content.lines();
    let mut in_dict = false;
    for line in lines.by_ref() {
        if line.trim().contains("character_dict:") {
            in_dict = true;
            break;
        }
    }
    if in_dict {
        for line in lines {
            if !line.starts_with("  - ") {
                break;
            }
            let v = &line[4..];
            if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
                entries.push(v[1..v.len() - 1].replace("''", "'"));
            } else {
                entries.push(v.to_string());
            }
        }
    }
    let mut out = Vec::with_capacity(entries.len() + 2);
    out.push("<blank>".to_string());
    out.extend(entries);
    out.push(" ".to_string());
    out
}

pub fn ctc_greedy_decode(probs: &[f32], steps: usize, classes: usize, chars: &[String]) -> (String, f32) {
    if steps == 0 || classes == 0 {
        return (String::new(), 0.0);
    }
    let max_steps = (probs.len() / classes).min(steps);
    let mut text = String::new();
    let mut conf_sum = 0.0f32;
    let mut conf_count = 0u32;
    let mut prev: Option<usize> = None;
    for t in 0..max_steps {
        let row = &probs[t * classes..(t + 1) * classes];
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (i, &v) in row.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_idx = i;
            }
        }
        if best_idx != 0 && Some(best_idx) != prev {
            if let Some(ch) = chars.get(best_idx) {
                text.push_str(ch);
                conf_sum += best_val.clamp(0.0, 1.0);
                conf_count += 1;
            }
        }
        prev = Some(best_idx);
    }
    let confidence = if conf_count > 0 { conf_sum / conf_count as f32 } else { 0.0 };
    (text, confidence)
}

pub fn db_extract_boxes(
    prob: &[f32],
    stride_w: usize,
    valid_w: usize,
    valid_h: usize,
    scale: f32,
    thresh: f32,
    box_thresh: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let stride_w = stride_w.max(valid_w).max(1);
    let valid_w = valid_w.min(stride_w);
    if valid_w == 0 || valid_h == 0 || prob.is_empty() {
        return Vec::new();
    }
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let idx = |x: usize, y: usize| y * stride_w + x;
    let mut visited = vec![false; valid_h * stride_w];
    let mut boxes = Vec::new();
    let mut stack = Vec::new();

    for y in 0..valid_h {
        for x in 0..valid_w {
            let start = idx(x, y);
            if visited[start] || prob.get(start).copied().unwrap_or(0.0) <= thresh {
                continue;
            }
            stack.clear();
            stack.push((x, y));
            visited[start] = true;
            let (mut min_x, mut min_y) = (x, y);
            let (mut max_x, mut max_y) = (x, y);
            while let Some((cx, cy)) = stack.pop() {
                min_x = min_x.min(cx);
                min_y = min_y.min(cy);
                max_x = max_x.max(cx);
                max_y = max_y.max(cy);
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = cx as i32 + dx;
                        let ny = cy as i32 + dy;
                        if nx < 0 || ny < 0 {
                            continue;
                        }
                        let (nx, ny) = (nx as usize, ny as usize);
                        if nx >= valid_w || ny >= valid_h {
                            continue;
                        }
                        let ni = idx(nx, ny);
                        if !visited[ni] && prob.get(ni).copied().unwrap_or(0.0) > thresh {
                            visited[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            let w = (max_x - min_x + 1) as f32;
            let h = (max_y - min_y + 1) as f32;
            if w < 3.0 || h < 3.0 {
                continue;
            }
            let (mut sum, mut count) = (0f32, 0u32);
            for yy in min_y..=max_y {
                for xx in min_x..=max_x {
                    if let Some(&p) = prob.get(idx(xx, yy)) {
                        sum += p;
                        count += 1;
                    }
                }
            }
            let mean = if count > 0 { sum / count as f32 } else { 0.0 };
            if mean < box_thresh {
                continue;
            }
            let d = ((w * h * 1.5) / (2.0 * (w + h))).clamp(1.0, 24.0);
            let x0 = (min_x as f32 - d).clamp(0.0, valid_w as f32) / scale;
            let y0 = (min_y as f32 - d).clamp(0.0, valid_h as f32) / scale;
            let x1 = (max_x as f32 + 1.0 + d).clamp(0.0, valid_w as f32) / scale;
            let y1 = (max_y as f32 + 1.0 + d).clamp(0.0, valid_h as f32) / scale;
            if x1 > x0 && y1 > y0 {
                boxes.push((x0, y0, x1, y1));
            }
        }
    }
    boxes.sort_by(|a, b| {
        a.1.partial_cmp(&b.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
    });
    boxes
}

fn same_row(a: &OcrLine, b: &OcrLine) -> bool {
    let (_, ay, _, ah) = a.bbox_norm;
    let (_, by, _, bh) = b.bbox_norm;
    let overlap = ((ay + ah).min(by + bh) - ay.max(by)).max(0.0);
    let min_h = ah.min(bh);
    if min_h > 0.0 && overlap > 0.5 * min_h {
        return true;
    }
    let ca = ay + ah / 2.0;
    let cb = by + bh / 2.0;
    (ca - cb).abs() < 0.5 * ((ah + bh) / 2.0).max(0.001)
}

pub fn sort_and_join_ocr_lines(lines: &mut Vec<OcrLine>) -> String {
    lines.sort_by(|a, b| {
        a.bbox_norm
            .1
            .partial_cmp(&b.bbox_norm.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.bbox_norm.0.partial_cmp(&b.bbox_norm.0).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut rows: Vec<Vec<OcrLine>> = Vec::new();
    for line in std::mem::take(lines) {
        if let Some(row) = rows.iter_mut().find(|r| r.first().is_some_and(|f| same_row(f, &line))) {
            row.push(line);
        } else {
            rows.push(vec![line]);
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.bbox_norm.0.partial_cmp(&b.bbox_norm.0).unwrap_or(std::cmp::Ordering::Equal));
    }
    rows.sort_by(|a, b| {
        let ya = a.first().map(|l| l.bbox_norm.1).unwrap_or(0.0);
        let yb = b.first().map(|l| l.bbox_norm.1).unwrap_or(0.0);
        ya.partial_cmp(&yb).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut full = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            full.push('\n');
        }
        full.push_str(
            &row.iter()
                .map(|l| l.text.trim())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        );
        lines.extend(row.iter().cloned());
    }
    full
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_vi_dict_adds_blank_and_trailing_space() {
        assert_eq!(parse_vi_dict("a\nă\nâ\n"), vec!["<blank>", "a", "ă", "â", " "]);
        assert_eq!(parse_vi_dict(""), vec!["<blank>", " "]);
    }

    #[test]
    fn parse_paddle_yml_dict_unquotes_entries_and_stops_at_block_end() {
        let yml = "PostProcess:\n  character_dict:\n  - a\n  - '!'\n  - ''''\n  - '\"'\n  - b\n  use_space_char: true\n  - skip\n";
        assert_eq!(parse_paddle_yml_dict(yml), vec!["<blank>", "a", "!", "'", "\"", "b", " "]);
        assert_eq!(parse_paddle_yml_dict("Global:\n  use_space_char: true\n"), vec!["<blank>", " "]);
    }

    #[test]
    fn all_lang_packs_manifest_is_valid() {
        let mut all = vec![det_model_file()];
        for p in OcrLangPack::ALL {
            all.push(rec_model_file(p));
            all.push(dict_model_file(p));
        }
        for f in all {
            assert!(f.size_bytes > 0);
            assert!(is_valid_sha256_hex(f.sha256));
            assert!(!f.urls.is_empty());
            for url in f.urls {
                assert!(url.starts_with("https://"));
            }
        }
    }

    #[test]
    fn sha256_verification_matches() {
        assert!(verify_sha256_bytes(
            b"hello",
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        ));
        assert!(!verify_sha256_bytes(
            b"world",
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        ));
    }

    #[test]
    fn ctc_decode_collapses_repeats_and_blanks() {
        let chars: Vec<String> = ["<blank>", "a", "b", " "].iter().map(|s| s.to_string()).collect();
        // steps: blank, a, a, blank, b, b
        let probs = [
            0.9, 0.05, 0.05, 0.0, // blank
            0.05, 0.9, 0.05, 0.0, // a
            0.05, 0.8, 0.15, 0.0, // a (dup)
            0.9, 0.05, 0.05, 0.0, // blank
            0.05, 0.05, 0.9, 0.0, // b
            0.05, 0.05, 0.8, 0.1, // b (dup)
        ];
        let (txt, conf) = ctc_greedy_decode(&probs, 6, 4, &chars);
        assert_eq!(txt, "ab");
        assert!((conf - 0.9).abs() < 1e-4);
    }

    #[test]
    fn db_extract_boxes_finds_blob() {
        let mut prob = vec![0.0f32; 20 * 20];
        for y in 5..10 {
            for x in 4..12 {
                prob[y * 20 + x] = 0.9;
            }
        }
        let boxes = db_extract_boxes(&prob, 20, 20, 20, 1.0, 0.3, 0.5);
        assert_eq!(boxes.len(), 1);
    }

    #[test]
    fn sort_and_join_groups_rows() {
        let mut lines = vec![
            OcrLine {
                text: "World".into(),
                bbox_norm: (0.4, 0.1, 0.2, 0.05),
                confidence: 0.9,
            },
            OcrLine {
                text: "Line2".into(),
                bbox_norm: (0.1, 0.4, 0.2, 0.05),
                confidence: 0.9,
            },
            OcrLine {
                text: "Hello".into(),
                bbox_norm: (0.1, 0.1, 0.2, 0.05),
                confidence: 0.9,
            },
        ];
        assert_eq!(sort_and_join_ocr_lines(&mut lines), "Hello World\nLine2");
    }

    #[test]
    fn loads_installed_ppocr_models_if_present() {
        let dir = model_dir();
        let det = dir.join(DET_FILE);
        let rec = dir.join(REC_FILE);
        if !det.is_file() || !rec.is_file() {
            return;
        }
        load_static_onnx(&det, &[1, 3, 960, 960]).expect("det model should optimize and compile");
        load_static_onnx(&rec, &[1, 3, 48, 320]).expect("rec model should optimize and compile");
    }
}
