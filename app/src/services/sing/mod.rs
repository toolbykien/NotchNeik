//! Hệ thống tách lời Karaoke thời gian thực **Sing** (được lọc và thiết kế thành module độc lập
//! theo kiến trúc tách lời của Aeri):
//! - **Tải theo yêu cầu (`install.rs`):** Chỉ tải đúng thư viện `onnxruntime.dll` (DirectML `1.24.4`,
//!   ~6.0 MB) + `DirectML.dll` (`1.15.4`, ~9.3 MB) từ gói NuGet bằng HTTP Range ZIP và mô hình UVR
//!   MDX-Net (`Kim_Vocal_2.onnx` tách toàn bộ lời hoặc `UVR_MDXNET_KARA_2.onnx` chỉ tách giọng chính
//!   giữ bè), kiểm tra SHA-256 bắt buộc.
//! - **Tiến trình con cô lập (`worker.rs` + `client.rs`):** Nạp động ONNX Runtime + DirectML GPU
//!   trong tiến trình con `--sing-worker` gắn Windows Job Object. Tự động rơi về CPU nếu GPU lỗi,
//!   tự thu hồi 100% VRAM/RAM ngay khi tắt Sing hoặc sau 60 giây nghỉ.
//! - **Khử giọng chuẩn từng mẫu (`source.rs`):** Mở bộ giải mã thứ hai trên cùng tệp/luồng stream,
//!   chồng lấp 25% raised-cosine, kiểm chứng sai số mẫu `< 1%` trước khi trừ giọng mượt 20 ms
//!   (`x - gain * vocal`) và giữ lặng ngắn sau khi tua để giọng ca sĩ không bao giờ lọt qua.

pub mod client;
pub mod install;
pub mod proto;
pub mod source;
pub mod worker;

use crate::paths;
use client::{ExecutionBackend, WorkerClient};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use install::{cancel_download, is_downloading, is_installed, progress_pct, remaining_download_bytes};
pub use source::{FileSingOpener, SingProcessor, SingStreamOpener};
pub use worker::{is_sing_worker_cli, run_sing_worker_cli};

pub const MODEL_SAMPLE_RATE: u32 = 44_100;
pub const HOP_SIZE: usize = 1024;

pub struct SingModel {
    pub id: &'static str,
    pub mode_key: &'static str,
    pub file_name: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub n_fft: usize,
    pub dim_f: usize,
    pub dim_t: usize,
    pub compensate: f32,
    /// `true`: mô hình xuất giọng hát; `false`: mô hình xuất nhạc nền + bè (giọng chính = phổ gốc − phổ đầu ra).
    pub primary_vocals: bool,
}

impl SingModel {
    pub const fn segment_len(&self) -> usize {
        HOP_SIZE * (self.dim_t - 1)
    }
}

pub static MODELS: [SingModel; 2] = [
    SingModel {
        id: "kara_2",
        mode_key: "lead",
        file_name: "UVR_MDXNET_KARA_2.onnx",
        url: "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR_MDXNET_KARA_2.onnx",
        size_bytes: 52_786_726,
        sha256: "bf32e15105a09c0f7dddd2b67346146334d6f3ecb399ed7638eba2ab07cbf5f4",
        n_fft: 5120,
        dim_f: 2048,
        dim_t: 256,
        compensate: 1.065,
        primary_vocals: false,
    },
    SingModel {
        id: "kim_vocal_2",
        mode_key: "all",
        file_name: "Kim_Vocal_2.onnx",
        url: "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/Kim_Vocal_2.onnx",
        size_bytes: 66_759_214,
        sha256: "ce74ef3b6a6024ce44211a07be9cf8bc6d87728cc852a68ab34eb8e58cde9c8b",
        n_fft: 7680,
        dim_f: 3072,
        dim_t: 256,
        compensate: 1.009,
        primary_vocals: true,
    },
];

/// Mặc định dùng `Kim_Vocal_2` (`"all"`, chỉ số `1`) để tách sạch toàn bộ lời bài hát trên mọi bản thu.
pub const DEFAULT_MODEL_INDEX: u8 = 1;

pub static CTL: source::SingControl = source::SingControl::new();
static WORKER_FAILURE: Mutex<Option<String>> = Mutex::new(None);
static ACTIVE_BACKEND_CODE: AtomicU8 = AtomicU8::new(u8::MAX);
static CACHED_DISK_BYTES: AtomicU64 = AtomicU64::new(0);

pub fn sing_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| paths::data_dir().join("sing")).clone()
}

pub fn find_model(id_or_mode: &str) -> Option<&'static SingModel> {
    MODELS
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(id_or_mode) || m.mode_key.eq_ignore_ascii_case(id_or_mode))
}

pub fn model_for_mode(mode: &str) -> &'static SingModel {
    if mode.trim().eq_ignore_ascii_case("lead") || mode.trim().eq_ignore_ascii_case("kara_2") {
        &MODELS[0]
    } else {
        &MODELS[1]
    }
}

pub fn current_model() -> &'static SingModel {
    &MODELS[(CTL.model_index() as usize).min(MODELS.len() - 1)]
}

pub fn set_mode(mode: &str) {
    let target_idx: u8 = if mode.trim().eq_ignore_ascii_case("lead") || mode.trim().eq_ignore_ascii_case("kara_2") {
        0
    } else {
        1
    };
    if CTL.set_model_index(target_idx) {
        crate::pinfo!("sing: switched model to {}", MODELS[target_idx as usize].id);
        install::invalidate_cache();
        let _ = install::is_installed();
        stop_worker_now(false);
        refresh_cached_disk_size();
    }
}

pub fn set_level(vocal_level: f32) {
    CTL.set_vocal_level(vocal_level);
}

pub fn set_on(enabled: bool) {
    if enabled {
        if let Ok(mut g) = WORKER_FAILURE.lock() {
            *g = None;
        }
        let _ = engine();
        CTL.set_on(true);
    } else {
        CTL.set_on(false);
        // Giữ worker ấm trong 30 giây để bật lại Sing là 0 ms khởi động DirectML; watchdog sẽ tự thu hồi RAM/VRAM sau 30s.
        if let Some(eng) = ENGINE.get() {
            if let Ok(mut off_at) = eng.turned_off_at.lock() {
                *off_at = Some(Instant::now());
            }
        }
    }
}

pub fn is_on() -> bool {
    CTL.is_on()
}

pub fn worker_error() -> Option<String> {
    WORKER_FAILURE.lock().ok().and_then(|g| g.clone())
}

pub fn active_backend_label() -> &'static str {
    match ACTIVE_BACKEND_CODE.load(Ordering::Relaxed) {
        0 => ExecutionBackend::Cpu.ui_label(),
        1 => ExecutionBackend::DirectMl.ui_label(),
        _ => "",
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SingUiStatus {
    pub enabled: bool,
    pub vocal_level: f32,
    pub mode: String,
    pub model_installed: bool,
    pub download_need_bytes: u64,
    pub downloading: bool,
    pub download_done_bytes: u64,
    pub download_total_bytes: u64,
    pub download_pct: u8,
    pub damaged: bool,
    pub install_error: Option<String>,
    pub ai_active: bool,
    pub preparing: bool,
    pub out_of_step: bool,
    pub backend: String,
    pub disk_bytes: u64,
    pub worker_error: Option<String>,
}

pub fn ui_status() -> SingUiStatus {
    let installed = install::is_installed();
    let cur_m = current_model();
    let (done_b, total_b) = install::progress_bytes();
    let err = worker_error();
    SingUiStatus {
        enabled: CTL.is_on(),
        vocal_level: CTL.vocal_level(),
        mode: cur_m.mode_key.to_string(),
        model_installed: installed,
        download_need_bytes: if installed { 0 } else { install::remaining_download_bytes(cur_m) },
        downloading: install::is_downloading(),
        download_done_bytes: done_b,
        download_total_bytes: total_b,
        download_pct: install::progress_pct(),
        damaged: install::is_damaged(),
        install_error: install::last_error(),
        ai_active: CTL.is_engaged(),
        preparing: CTL.is_preparing() && err.is_none(),
        out_of_step: CTL.is_misaligned(),
        backend: active_backend_label().to_string(),
        disk_bytes: CACHED_DISK_BYTES.load(Ordering::Relaxed),
        worker_error: err,
    }
}

pub fn spawn_model_install<F>(mode: Option<&str>, on_done: F) -> bool
where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    if let Some(m) = mode {
        set_mode(m);
    }
    install::spawn_install(move |res| {
        refresh_cached_disk_size();
        on_done(res);
    })
}

pub fn refresh_cached_disk_size() -> u64 {
    fn sum_dir(dir: &Path) -> u64 {
        fs::read_dir(dir).map_or(0, |entries| {
            entries
                .flatten()
                .map(|e| match e.file_type() {
                    Ok(ft) if ft.is_dir() => sum_dir(&e.path()),
                    Ok(_) => e.metadata().map_or(0, |m| m.len()),
                    Err(_) => 0,
                })
                .sum()
        })
    }
    let total = sum_dir(&sing_dir());
    CACHED_DISK_BYTES.store(total, Ordering::Relaxed);
    total
}

pub fn uninstall_all() -> std::io::Result<()> {
    set_on(false);
    let res = install::with_removal_lock(|| {
        for _ in 0..20 {
            stop_worker_now(true);
            let stopped = ENGINE.get().is_none_or(|e| e.client.try_lock().is_ok_and(|c| !c.is_running()));
            if stopped {
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        match fs::remove_dir_all(sing_dir()) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    });
    refresh_cached_disk_size();
    res
}

pub fn shutdown_worker() {
    CTL.set_on(false);
    stop_worker_now(true);
}

// ------------------------------------------------------------ Động cơ quản lý Worker & Watchdog

struct SingEngine {
    client: Mutex<WorkerClient>,
    child_slot: Mutex<Option<Arc<Mutex<Child>>>>,
    busy_since_ms: AtomicU64,
    last_used: Mutex<Instant>,
    turned_off_at: Mutex<Option<Instant>>,
    epoch: Instant,
    job_tx: crossbeam_channel::Sender<source::FeedJob>,
    loaded_model: AtomicU8,
    requested_model: AtomicU8,
    killed_intentionally: AtomicBool,
}

const WORKER_HUNG_TIMEOUT: Duration = Duration::from_secs(45);
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const WORKER_OFF_GRACE: Duration = Duration::from_secs(30);

fn cpu_fallback_marker() -> PathBuf {
    sing_dir().join("cpu-fallback")
}

static ENGINE: OnceLock<Arc<SingEngine>> = OnceLock::new();

fn engine() -> &'static Arc<SingEngine> {
    ENGINE.get_or_init(|| {
        refresh_cached_disk_size();
        // Xóa marker cpu-fallback cũ (nếu còn sót từ bản trước) để luôn thử DirectML GPU khi khởi động mới.
        let _ = fs::remove_file(cpu_fallback_marker());
        let (job_tx, job_rx) = crossbeam_channel::unbounded::<source::FeedJob>();

        let eng = Arc::new_cyclic(|weak: &std::sync::Weak<SingEngine>| {
            let weak_spawner = weak.clone();
            let spawner: client::WorkerSpawner = Box::new(move |ep| {
                let Some(e) = weak_spawner.upgrade() else {
                    return Err("sing: engine shutting down".into());
                };
                let m_idx = e.requested_model.load(Ordering::Relaxed);
                let conn = client::spawn_worker_process(ep, &MODELS[m_idx as usize], &e.child_slot)?;
                e.loaded_model.store(m_idx, Ordering::Relaxed);
                ACTIVE_BACKEND_CODE.store(ep.code() as u8, Ordering::Relaxed);
                Ok(conn)
            });
            let on_fallback = Box::new(|| {
                // Chỉ fallback sang CPU trong phiên hiện tại, không ghi vĩnh viễn ra đĩa
                // để tránh một lần nghẽn/timeout tạm thời khóa GPU mãi mãi.
                crate::pwarn!("sing: DirectML worker failed/timed out, falling back to ONNX CPU for this session");
            });

            SingEngine {
                client: Mutex::new(WorkerClient::new(spawner, ExecutionBackend::preferred(), false, on_fallback)),
                child_slot: Mutex::new(None),
                busy_since_ms: AtomicU64::new(0),
                last_used: Mutex::new(Instant::now()),
                turned_off_at: Mutex::new(None),
                epoch: Instant::now(),
                job_tx,
                loaded_model: AtomicU8::new(u8::MAX),
                requested_model: AtomicU8::new(CTL.model_index()),
                killed_intentionally: AtomicBool::new(false),
            }
        });

        let _ = std::thread::Builder::new().name("notchneik-sing-jobs".into()).spawn(move || {
            for job in job_rx {
                let _ = std::thread::Builder::new()
                    .name("notchneik-sing-feed".into())
                    .spawn(move || source::run_feeder_thread(job));
            }
        });

        let eng_watch = Arc::clone(&eng);
        let _ = std::thread::Builder::new()
            .name("notchneik-sing-watch".into())
            .spawn(move || run_watchdog(&eng_watch));

        eng
    })
}

fn run_watchdog(eng: &SingEngine) {
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let busy_ms = eng.busy_since_ms.load(Ordering::Relaxed);
        if busy_ms > 0 && eng.epoch.elapsed().saturating_sub(Duration::from_millis(busy_ms)) > WORKER_HUNG_TIMEOUT {
            crate::pwarn!("sing: worker exceeded 45s segment timeout, killing hung process");
            if let Ok(slot) = eng.child_slot.lock() {
                if let Some(ref ch) = *slot {
                    let _ = ch.lock().unwrap_or_else(|p| p.into_inner()).kill();
                }
            }
            eng.busy_since_ms
                .store((eng.epoch.elapsed().as_millis() as u64).max(1), Ordering::Relaxed);
            continue;
        }

        let is_idle = eng.last_used.lock().map(|t| t.elapsed() > WORKER_IDLE_TIMEOUT).unwrap_or(false);
        let off_expired = !is_on()
            && eng
                .turned_off_at
                .lock()
                .ok()
                .and_then(|g| *g)
                .is_none_or(|t| t.elapsed() >= WORKER_OFF_GRACE);
        if off_expired || is_idle {
            if let Ok(mut client) = eng.client.try_lock() {
                if client.is_running() {
                    crate::pinfo!("sing: stopping worker ({})", if is_on() { "idle" } else { "off grace elapsed" });
                    client.stop();
                    ACTIVE_BACKEND_CODE.store(u8::MAX, Ordering::Relaxed);
                    if let Ok(mut slot) = eng.child_slot.lock() {
                        *slot = None;
                    }
                }
            }
        }
    }
}

fn stop_worker_now(kill_busy: bool) {
    let Some(eng) = ENGINE.get() else {
        return;
    };
    match eng.client.try_lock() {
        Ok(mut client) => {
            if client.is_running() {
                crate::pinfo!("sing: stopping worker");
            }
            client.stop();
            ACTIVE_BACKEND_CODE.store(u8::MAX, Ordering::Relaxed);
            if let Ok(mut slot) = eng.child_slot.lock() {
                *slot = None;
            }
        }
        Err(_) if kill_busy => {
            if let Ok(slot) = eng.child_slot.lock() {
                if let Some(ref ch) = *slot {
                    crate::pinfo!("sing: killing busy worker immediately (Sing turned off)");
                    eng.killed_intentionally.store(true, Ordering::SeqCst);
                    let _ = ch.lock().unwrap_or_else(|p| p.into_inner()).kill();
                }
            }
        }
        Err(_) => {}
    }
}

pub(crate) fn dispatch_feed_job(job: source::FeedJob) {
    let _ = engine().job_tx.send(job);
}

pub(crate) fn is_worker_running() -> bool {
    ACTIVE_BACKEND_CODE.load(Ordering::Relaxed) != u8::MAX
}

pub(crate) fn warm_worker(still_wanted: &dyn Fn() -> bool) -> Result<(), String> {
    let eng = engine();
    let mut client = loop {
        match eng.client.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) if !still_wanted() => return Err("sing: cancelled".into()),
            Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if !still_wanted() {
        return Err("sing: cancelled".into());
    }
    if eng.killed_intentionally.swap(false, Ordering::SeqCst) {
        client.stop();
    }
    let model_idx = CTL.model_index();
    if client.is_running() && eng.loaded_model.load(Ordering::Relaxed) == model_idx {
        return Ok(());
    }
    client.stop();
    if let Err(verify_err) = install::verify_session_files(&MODELS[model_idx as usize]) {
        if install::is_ready_fast() && !install::is_downloading() {
            if let Ok(mut g) = WORKER_FAILURE.lock() {
                *g = Some(verify_err.clone());
            }
        }
        return Err(verify_err);
    }
    eng.requested_model.store(model_idx, Ordering::Relaxed);
    eng.busy_since_ms
        .store((eng.epoch.elapsed().as_millis() as u64).max(1), Ordering::Relaxed);
    let res = client.ensure_started(still_wanted);
    eng.busy_since_ms.store(0, Ordering::Relaxed);
    if let Ok(mut last) = eng.last_used.lock() {
        *last = Instant::now();
    }
    if let Err(ref err) = res {
        if still_wanted() {
            if let Ok(mut g) = WORKER_FAILURE.lock() {
                *g = Some(err.clone());
            }
        }
    }
    res
}

pub(crate) fn separate_with_worker(
    sample_rate: u32,
    left: &[f32],
    right: &[f32],
    still_wanted: &dyn Fn() -> bool,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let eng = engine();
    let mut client = loop {
        match eng.client.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) if !still_wanted() => return Err("sing: cancelled".into()),
            Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if !still_wanted() {
        return Err("sing: cancelled".into());
    }
    if eng.killed_intentionally.swap(false, Ordering::SeqCst) {
        client.stop();
    }
    let model_idx = CTL.model_index();
    if client.is_running() && eng.loaded_model.load(Ordering::Relaxed) != model_idx {
        client.stop();
    }
    if !client.is_running() {
        if let Err(verify_err) = install::verify_session_files(&MODELS[model_idx as usize]) {
            if install::is_ready_fast() && !install::is_downloading() {
                if let Ok(mut g) = WORKER_FAILURE.lock() {
                    *g = Some(verify_err.clone());
                }
            }
            return Err(verify_err);
        }
    }

    eng.requested_model.store(model_idx, Ordering::Relaxed);
    eng.busy_since_ms
        .store((eng.epoch.elapsed().as_millis() as u64).max(1), Ordering::Relaxed);
    let t0 = Instant::now();
    let res = client.separate(sample_rate, left, right, still_wanted);
    ACTIVE_BACKEND_CODE.store(client.active_backend().code() as u8, Ordering::Relaxed);
    crate::pinfo!(
        "sing: separated {:.1}s segment in {:.2}s on {}",
        left.len() as f32 / sample_rate.max(1) as f32,
        t0.elapsed().as_secs_f32(),
        client.active_backend().ui_label()
    );
    eng.busy_since_ms.store(0, Ordering::Relaxed);
    if let Ok(mut last) = eng.last_used.lock() {
        *last = Instant::now();
    }

    match &res {
        Err(_) if !still_wanted() => {
            client.stop();
        }
        Err(err) => {
            client.stop();
            if let Ok(mut g) = WORKER_FAILURE.lock() {
                *g = Some(err.clone());
            }
        }
        Ok(_) => {
            if let Ok(mut g) = WORKER_FAILURE.lock() {
                *g = None;
            }
        }
    }
    res
}
