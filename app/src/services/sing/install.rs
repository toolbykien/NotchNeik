//! Trình cài đặt theo yêu cầu (On-Demand) cho Sing:
//! - Tải động thư viện `onnxruntime.dll` (bản DirectML `1.24.4`, chỉ ~6.0 MB thay vì cả gói) và
//!   `DirectML.dll` (`1.15.4`, chỉ ~9.3 MB thay vì 200 MB) bằng cách đọc mục lục cuối ZIP (`.nupkg`)
//!   qua HTTP `Range` rồi giải nén đúng tệp DLL duy nhất cần dùng.
//! - Tải mô hình tách lời MDX-Net được chọn (`Kim_Vocal_2.onnx` hoặc `UVR_MDXNET_KARA_2.onnx`),
//!   tự động kế thừa tệp mô hình hợp lệ từ thư mục cũ `<data>/models/sing/` nếu người dùng đã tải trước đó.
//! - Bắt buộc kiểm tra kích thước & mã băm SHA-256 cho mọi tệp trước khi kích hoạt và trong mỗi phiên chạy.

use super::SingModel;
use crate::paths;
use crate::services::http::{self, Client};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const USER_AGENT: &str = concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " (Windows; sing-installer)");

#[derive(Clone, Copy)]
pub struct PinnedAsset {
    pub file_name: &'static str,
    pub url: &'static str,
    /// Đường dẫn bên trong tệp nén `.nupkg` (ZIP); `None` nếu tải tệp trực tiếp.
    pub zip_entry: Option<&'static str>,
    pub plain_size: u64,
    pub transfer_size: u64,
    pub sha256: &'static str,
}

pub struct RuntimeBundle {
    pub folder: &'static str,
    pub files: &'static [PinnedAsset],
}

const NUGET_ORT_DML: &str =
    "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/1.24.4/microsoft.ml.onnxruntime.directml.1.24.4.nupkg";
const NUGET_DIRECTML: &str = "https://api.nuget.org/v3-flatcontainer/microsoft.ai.directml/1.15.4/microsoft.ai.directml.1.15.4.nupkg";

#[cfg(all(windows, target_arch = "x86_64"))]
pub const RUNTIME_BUNDLE: Option<RuntimeBundle> = Some(RuntimeBundle {
    folder: "onnxruntime-1.24.4-dml",
    files: &[
        PinnedAsset {
            file_name: "onnxruntime.dll",
            url: NUGET_ORT_DML,
            zip_entry: Some("runtimes/win-x64/native/onnxruntime.dll"),
            plain_size: 17_328_152,
            transfer_size: 6_039_111,
            sha256: "e7eedec6a6f26dc39dc948276a75ef6d2bee3fff944d874ceed0bbd3b97bff40",
        },
        PinnedAsset {
            file_name: "DirectML.dll",
            url: NUGET_DIRECTML,
            zip_entry: Some("bin/x64-win/DirectML.dll"),
            plain_size: 18_527_776,
            transfer_size: 9_332_741,
            sha256: "9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1",
        },
    ],
});

#[cfg(all(windows, target_arch = "aarch64"))]
pub const RUNTIME_BUNDLE: Option<RuntimeBundle> = Some(RuntimeBundle {
    folder: "onnxruntime-1.24.4-dml",
    files: &[
        PinnedAsset {
            file_name: "onnxruntime.dll",
            url: NUGET_ORT_DML,
            zip_entry: Some("runtimes/win-arm64/native/onnxruntime.dll"),
            plain_size: 17_546_784,
            transfer_size: 5_908_897,
            sha256: "939fa0be435d253eadd9e394ee94ad6b6ac1878c83b64118bb4bda669eb0e28c",
        },
        PinnedAsset {
            file_name: "DirectML.dll",
            url: NUGET_DIRECTML,
            zip_entry: Some("bin/arm64-win/DirectML.dll"),
            plain_size: 18_444_832,
            transfer_size: 9_202_115,
            sha256: "77b0db83ff903f2323f5caf538499d75af6038bbea23b7959f7d232d9a4ab9d4",
        },
    ],
});

#[cfg(not(all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))))]
pub const RUNTIME_BUNDLE: Option<RuntimeBundle> = None;

pub const ORT_DLL_NAME: &str = "onnxruntime.dll";

pub fn runtime_dir(base_dir: &Path) -> PathBuf {
    base_dir.join(RUNTIME_BUNDLE.as_ref().map_or("onnxruntime", |b| b.folder))
}

pub fn model_file_path(base_dir: &Path, model: &SingModel) -> PathBuf {
    base_dir.join("models").join(model.file_name)
}

fn legacy_model_path(model: &SingModel) -> PathBuf {
    paths::data_dir().join("models").join("sing").join(model.file_name)
}

fn install_plan_for(base_dir: &Path, model: &SingModel) -> Vec<(PathBuf, PinnedAsset)> {
    let Some(bundle) = RUNTIME_BUNDLE.as_ref() else {
        return Vec::new();
    };
    let model_asset = PinnedAsset {
        file_name: model.file_name,
        url: model.url,
        zip_entry: None,
        plain_size: model.size_bytes,
        transfer_size: model.size_bytes,
        sha256: model.sha256,
    };
    let mut list: Vec<(PathBuf, PinnedAsset)> = bundle.files.iter().map(|a| (runtime_dir(base_dir).join(a.file_name), *a)).collect();
    list.push((model_file_path(base_dir, model), model_asset));
    list
}

fn file_matches_size(path: &Path, asset: &PinnedAsset) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() == asset.plain_size)
}

/// Tự động chuyển tệp mô hình ONNX đã tải ở đường dẫn cũ (`<data>/models/sing/`) sang `<data>/sing/models/`
/// nếu khớp kích thước, tránh bắt người dùng tải lại 64 MB.
fn try_migrate_legacy_model(base_dir: &Path, model: &SingModel) {
    let dst = model_file_path(base_dir, model);
    if dst.is_file() {
        return;
    }
    let old = legacy_model_path(model);
    if old.metadata().is_ok_and(|m| m.is_file() && m.len() == model.size_bytes) {
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::rename(&old, &dst).or_else(|_| fs::copy(&old, &dst).map(|_| ()));
    }
}

/// `0`: chưa kiểm tra, `1`: thiếu tệp, `2`: đã đủ tệp cho mô hình hiện tại.
static INSTALL_STATE: AtomicU8 = AtomicU8::new(0);
static DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);
static CANCEL_FLAG: AtomicBool = AtomicBool::new(false);
static BYTES_DONE: AtomicU64 = AtomicU64::new(0);
static BYTES_TOTAL: AtomicU64 = AtomicU64::new(0);
static LAST_ERR: Mutex<Option<String>> = Mutex::new(None);
static VERIFIED_PATHS: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
static CORRUPT_DETECTED: AtomicBool = AtomicBool::new(false);
static REMOVING_LOCK: AtomicBool = AtomicBool::new(false);

pub fn is_installed() -> bool {
    match INSTALL_STATE.load(Ordering::Relaxed) {
        0 => {
            let base = super::sing_dir();
            let cur_m = super::current_model();
            try_migrate_legacy_model(&base, cur_m);
            let plan = install_plan_for(&base, cur_m);
            let ok = !plan.is_empty() && plan.iter().all(|(p, a)| file_matches_size(p, a));
            INSTALL_STATE.store(if ok { 2 } else { 1 }, Ordering::Relaxed);
            ok
        }
        v => v == 2,
    }
}

/// Đọc nhanh trạng thái cài đặt mà không chạm đĩa (dành cho luồng âm thanh thời gian thực).
pub fn is_ready_fast() -> bool {
    INSTALL_STATE.load(Ordering::Relaxed) == 2
}

pub fn invalidate_cache() {
    INSTALL_STATE.store(0, Ordering::Relaxed);
}

pub fn remaining_download_bytes(model: &SingModel) -> u64 {
    let base = super::sing_dir();
    try_migrate_legacy_model(&base, model);
    install_plan_for(&base, model)
        .into_iter()
        .filter(|(p, a)| !file_matches_size(p, a))
        .map(|(_, a)| a.transfer_size)
        .sum()
}

pub fn is_downloading() -> bool {
    DOWNLOAD_ACTIVE.load(Ordering::Relaxed)
}

pub fn progress_bytes() -> (u64, u64) {
    (BYTES_DONE.load(Ordering::Relaxed), BYTES_TOTAL.load(Ordering::Relaxed))
}

pub fn progress_pct() -> u8 {
    let (done, total) = progress_bytes();
    if !is_downloading() {
        return 0;
    }
    if total == 0 {
        return 1;
    }
    ((done as f64 / total as f64) * 100.0).round().clamp(1.0, 99.0) as u8
}

pub fn last_error() -> Option<String> {
    LAST_ERR.lock().ok().and_then(|g| g.clone())
}

pub fn is_damaged() -> bool {
    CORRUPT_DETECTED.load(Ordering::Relaxed)
}

pub fn cancel_download() {
    CANCEL_FLAG.store(true, Ordering::Relaxed);
}

fn compute_file_sha256(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut f, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn remember_verified(path: &Path) {
    if let Ok(mut g) = VERIFIED_PATHS.lock() {
        g.get_or_insert_with(HashSet::new).insert(path.to_path_buf());
    }
}

/// Kiểm tra SHA-256 của toàn bộ tệp (`onnxruntime.dll`, `DirectML.dll` và mô hình `.onnx`)
/// một lần trong mỗi phiên trước khi khởi chạy tiến trình con `--sing-worker`.
pub fn verify_session_files(model: &SingModel) -> Result<(), String> {
    verify_in_dir(&super::sing_dir(), model)
}

fn verify_in_dir(base_dir: &Path, model: &SingModel) -> Result<(), String> {
    if is_downloading() {
        return Err("sing: download in progress".into());
    }
    try_migrate_legacy_model(base_dir, model);
    let mut damaged_list = Vec::new();
    let mut io_err = None;

    for (path, asset) in install_plan_for(base_dir, model) {
        let already_ok = VERIFIED_PATHS
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|set| set.contains(&path)))
            .unwrap_or(false);
        if already_ok {
            continue;
        }
        match compute_file_sha256(&path) {
            Ok(hex) if hex.eq_ignore_ascii_case(asset.sha256) => {
                remember_verified(&path);
                continue;
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                io_err = Some(format!("sing: could not read {}: {e}", asset.file_name));
                continue;
            }
            other => {
                crate::pwarn!(
                    "sing: {} failed SHA-256 verification ({:?}), removing for re-download",
                    asset.file_name,
                    other
                );
            }
        }
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => io_err = Some(format!("sing: could not delete damaged {}: {e}", asset.file_name)),
        }
        damaged_list.push(asset.file_name);
    }

    if damaged_list.is_empty() {
        return match io_err {
            Some(e) => Err(e),
            None => Ok(()),
        };
    }
    CORRUPT_DETECTED.store(true, Ordering::Relaxed);
    invalidate_cache();
    let _ = is_installed();
    super::CTL.bump_era();
    match io_err {
        Some(e) => Err(e),
        None => Err(format!("sing: damaged assets removed: {}", damaged_list.join(", "))),
    }
}

/// Dừng tải (nếu đang chạy) và giữ khoá xoá trong khi dọn toàn bộ thư mục `<data>/sing/`.
pub fn with_removal_lock<T>(f: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    REMOVING_LOCK.store(true, Ordering::SeqCst);
    cancel_download();
    let mut out = Err(std::io::Error::other("sing: active download has not stopped yet"));
    for _ in 0..250 {
        if !DOWNLOAD_ACTIVE.load(Ordering::SeqCst) {
            out = f();
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    if let Ok(mut g) = VERIFIED_PATHS.lock() {
        *g = None;
    }
    CORRUPT_DETECTED.store(false, Ordering::Relaxed);
    invalidate_cache();
    REMOVING_LOCK.store(false, Ordering::SeqCst);
    out
}

/// Tải bất đồng bộ toàn bộ runtime (`onnxruntime.dll` + `DirectML.dll`) và mô hình MDX-Net được chọn.
pub fn spawn_install<F>(on_finished: F) -> bool
where
    F: FnOnce(Result<(), String>) + Send + 'static,
{
    if RUNTIME_BUNDLE.is_none() || DOWNLOAD_ACTIVE.swap(true, Ordering::SeqCst) {
        return false;
    }
    if REMOVING_LOCK.load(Ordering::SeqCst) {
        DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    }

    let target_model = super::current_model();
    CANCEL_FLAG.store(false, Ordering::Relaxed);
    if let Ok(mut g) = LAST_ERR.lock() {
        *g = None;
    }
    BYTES_DONE.store(0, Ordering::Relaxed);
    BYTES_TOTAL.store(remaining_download_bytes(target_model), Ordering::Relaxed);

    std::thread::Builder::new()
        .name("notchneik-sing-install".into())
        .spawn(move || {
            crate::services::background_thread();
            let _mta = http::MtaGuard::new();
            let base = super::sing_dir();
            let res = perform_install(&base, target_model);
            invalidate_cache();
            let _ = is_installed();
            match &res {
                Ok(()) => {
                    if CORRUPT_DETECTED.swap(false, Ordering::Relaxed) {
                        super::CTL.bump_era();
                    }
                    crate::pinfo!("sing: runtime and model {} installed", target_model.id);
                }
                Err(msg) if CANCEL_FLAG.load(Ordering::Relaxed) || msg == "cancelled" => {
                    crate::pinfo!("sing: download cancelled by user");
                }
                Err(msg) => {
                    crate::pwarn!("sing: install failed ({msg})");
                    if let Ok(mut g) = LAST_ERR.lock() {
                        *g = Some(msg.clone());
                    }
                }
            }
            DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);
            on_finished(res);
        })
        .is_ok()
}

fn perform_install(base_dir: &Path, model: &SingModel) -> Result<(), String> {
    try_migrate_legacy_model(base_dir, model);
    let client = Client::new(USER_AGENT).map_err(|e| e.to_string())?;
    for (dest, asset) in install_plan_for(base_dir, model) {
        if CANCEL_FLAG.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        if file_matches_size(&dest, &asset) {
            if let Ok(hex) = compute_file_sha256(&dest) {
                if hex.eq_ignore_ascii_case(asset.sha256) {
                    remember_verified(&dest);
                    continue;
                }
            }
            crate::pwarn!("sing: existing {} has bad hash, re-downloading", asset.file_name);
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
        }
        let part = dest.with_extension("part");
        let _ = fs::remove_file(&part);
        if let Err(e) = fetch_pinned_asset(&client, &asset, &part) {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
        let _ = fs::remove_file(&dest);
        fs::rename(&part, &dest).map_err(|e| {
            let _ = fs::remove_file(&part);
            format!("rename {}: {e}", asset.file_name)
        })?;
        remember_verified(&dest);
    }
    Ok(())
}

fn fetch_pinned_asset(client: &Client, asset: &PinnedAsset, part_path: &Path) -> Result<(), String> {
    let mut writer = BufWriter::new(File::create(part_path).map_err(|e| e.to_string())?);
    let mut hasher = Sha256::new();

    let written_len: u64 = match asset.zip_entry {
        None => download_range_chunks(client, asset.url, 0, asset.plain_size, true, |chunk| {
            hasher.update(chunk);
            writer.write_all(chunk).map_err(|e| e.to_string())
        })?,
        Some(entry_path) => {
            // 1. Lấy tổng dung lượng gói `.nupkg` qua yêu cầu 16 byte đầu tiên (`Content-Range`).
            let (_, _, Some(pkg_len)) = fetch_range_exact(client, asset.url, 0, 15, 1024)? else {
                return Err(format!("server did not report Content-Range for {}", asset.file_name));
            };
            let tail_len = pkg_len.min(65_536);
            let tail_start = pkg_len - tail_len;
            let (_, tail_bytes, _) = fetch_range_exact(client, asset.url, tail_start, pkg_len - 1, 65_536 + 4096)?;
            let (cd_offset, cd_len) = parse_zip_eocd(&tail_bytes)?;
            if cd_len > 4 * 1024 * 1024 {
                return Err(format!("zip central directory too large ({cd_len} bytes)"));
            }
            // 2. Chỉ tải đúng bảng mục lục ZIP (Central Directory) rồi tìm vị trí byte của tệp DLL cần lấy.
            let (_, cd_bytes, _) = fetch_range_exact(client, asset.url, cd_offset, cd_offset + cd_len - 1, cd_len + 4096)?;
            let entry = find_zip_cd_entry(&cd_bytes, entry_path)?;
            if entry.uncompressed_size != asset.plain_size || entry.compressed_size != asset.transfer_size {
                return Err(format!(
                    "unexpected size for {entry_path}: {} ({} compressed)",
                    entry.uncompressed_size, entry.compressed_size
                ));
            }
            let (_, local_hdr, _) = fetch_range_exact(client, asset.url, entry.local_header_offset, entry.local_header_offset + 29, 256)?;
            let payload_start = entry.local_header_offset + parse_zip_local_data_offset(&local_hdr)?;
            let mut compressed = Vec::with_capacity(entry.compressed_size as usize);
            download_range_chunks(client, asset.url, payload_start, entry.compressed_size, true, |chunk| {
                compressed.extend_from_slice(chunk);
                Ok(())
            })?;
            let plain = inflate_zip_entry(entry.method, &compressed, entry.uncompressed_size)?;
            hasher.update(&plain);
            writer.write_all(&plain).map_err(|e| e.to_string())?;
            plain.len() as u64
        }
    };

    writer.flush().map_err(|e| e.to_string())?;
    let file = writer.into_inner().map_err(|e| e.into_error().to_string())?;
    let _ = file.sync_all();

    let digest_hex = format!("{:x}", hasher.finalize());
    verify_hash_and_size(&digest_hex, written_len, asset)
}

fn verify_hash_and_size(actual_sha: &str, actual_size: u64, asset: &PinnedAsset) -> Result<(), String> {
    if actual_size != asset.plain_size {
        return Err(format!("{} size mismatch ({actual_size} != {})", asset.file_name, asset.plain_size));
    }
    if !actual_sha.eq_ignore_ascii_case(asset.sha256) {
        return Err(format!("{} SHA-256 verification failed", asset.file_name));
    }
    Ok(())
}

fn fetch_range_exact(client: &Client, url: &str, start: u64, end: u64, max_bytes: u64) -> Result<(u16, Vec<u8>, Option<u64>), String> {
    let expected = (end - start + 1) as usize;
    let mut last_err = String::new();
    for _ in 0..3 {
        if CANCEL_FLAG.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        match client.get_range_bytes(url, start, end, Duration::from_secs(20), max_bytes) {
            Ok((206, mut bytes, total)) if !bytes.is_empty() => {
                if bytes.len() > expected {
                    bytes.truncate(expected);
                }
                return Ok((206, bytes, total));
            }
            Ok((status, _, _)) => last_err = format!("HTTP {status} (expected 206 Partial Content)"),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(last_err)
}

fn download_range_chunks(
    client: &Client,
    url: &str,
    base_offset: u64,
    length: u64,
    track_progress: bool,
    mut on_chunk: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<u64, String> {
    const CHUNK_LEN: u64 = 1024 * 1024; // 1 MB mỗi chặng để báo tiến trình mượt và huỷ tức thì
    let mut received: u64 = 0;
    while received < length {
        if CANCEL_FLAG.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let start = base_offset + received;
        let want = (length - received).min(CHUNK_LEN);
        let end = start + want - 1;
        let (_, bytes, _) = fetch_range_exact(client, url, start, end, want + 65_536)?;
        if bytes.is_empty() {
            return Err("unexpected empty range chunk".into());
        }
        let slice = &bytes[..bytes.len().min(want as usize)];
        on_chunk(slice)?;
        received += slice.len() as u64;
        if track_progress {
            BYTES_DONE.fetch_add(slice.len() as u64, Ordering::Relaxed);
        }
    }
    Ok(received)
}

// ------------------------------------------------------------ Giải nén mục đơn lẻ từ ZIP qua HTTP Range

#[derive(Debug, PartialEq, Eq)]
struct ZipCdEntry {
    method: u16,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
}

fn read_le_u16(buf: &[u8], idx: usize) -> Result<u16, String> {
    let s = buf.get(idx..idx + 2).ok_or_else(|| "truncated zip header".to_string())?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_le_u32(buf: &[u8], idx: usize) -> Result<u32, String> {
    let s = buf.get(idx..idx + 4).ok_or_else(|| "truncated zip header".to_string())?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn parse_zip_eocd(tail: &[u8]) -> Result<(u64, u64), String> {
    let pos = tail
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .ok_or_else(|| "missing zip EOCD signature".to_string())?;
    let cd_size = read_le_u32(tail, pos + 12)?;
    let cd_offset = read_le_u32(tail, pos + 16)?;
    if cd_size == u32::MAX || cd_offset == u32::MAX || cd_size == 0 {
        return Err("unsupported zip64 archive".into());
    }
    Ok((cd_offset as u64, cd_size as u64))
}

fn find_zip_cd_entry(cd: &[u8], target_name: &str) -> Result<ZipCdEntry, String> {
    let mut p = 0usize;
    while cd.get(p..p + 4) == Some(b"PK\x01\x02") {
        let name_len = read_le_u16(cd, p + 28)? as usize;
        let extra_len = read_le_u16(cd, p + 30)? as usize;
        let comment_len = read_le_u16(cd, p + 32)? as usize;
        let name_slice = cd
            .get(p + 46..p + 46 + name_len)
            .ok_or_else(|| "truncated zip central directory entry".to_string())?;
        if name_slice == target_name.as_bytes() {
            let method = read_le_u16(cd, p + 10)?;
            let comp = read_le_u32(cd, p + 20)? as u64;
            let uncomp = read_le_u32(cd, p + 24)? as u64;
            let local_off = read_le_u32(cd, p + 42)? as u64;
            if comp == u32::MAX as u64 || uncomp == u32::MAX as u64 || local_off == u32::MAX as u64 {
                return Err("unsupported zip64 entry".into());
            }
            return Ok(ZipCdEntry {
                method,
                compressed_size: comp,
                uncompressed_size: uncomp,
                local_header_offset: local_off,
            });
        }
        p += 46 + name_len + extra_len + comment_len;
    }
    Err(format!("{target_name} not found in NuGet package"))
}

fn parse_zip_local_data_offset(local_hdr: &[u8]) -> Result<u64, String> {
    if local_hdr.get(..4) != Some(b"PK\x03\x04") {
        return Err("invalid zip local file header".into());
    }
    let name_len = read_le_u16(local_hdr, 26)? as u64;
    let extra_len = read_le_u16(local_hdr, 28)? as u64;
    Ok(30 + name_len + extra_len)
}

fn inflate_zip_entry(method: u16, compressed: &[u8], expected_len: u64) -> Result<Vec<u8>, String> {
    match method {
        0 => Ok(compressed.to_vec()),
        8 => {
            let mut out = Vec::with_capacity(expected_len as usize);
            flate2::read::DeflateDecoder::new(compressed)
                .take(expected_len + 1)
                .read_to_end(&mut out)
                .map_err(|e| format!("deflate error: {e}"))?;
            Ok(out)
        }
        other => Err(format!("unsupported zip compression method {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_test_zip(name: &str, payload: &[u8], deflate: bool) -> Vec<u8> {
        let (method, comp_data): (u16, Vec<u8>) = if deflate {
            let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(payload).unwrap();
            (8, enc.finish().unwrap())
        } else {
            (0, payload.to_vec())
        };
        let mut zip = Vec::new();
        // Local File Header
        zip.extend_from_slice(b"PK\x03\x04");
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&method.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&(comp_data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(name.as_bytes());
        zip.extend_from_slice(&comp_data);

        let cd_off = zip.len() as u32;
        // Central Directory Header
        zip.extend_from_slice(b"PK\x01\x02");
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&method.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&(comp_data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes()); // local header offset = 0
        zip.extend_from_slice(name.as_bytes());
        let cd_size = (zip.len() as u32) - cd_off;

        // EOCD
        zip.extend_from_slice(b"PK\x05\x06");
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_off.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip
    }

    #[test]
    fn zip_range_extractor_parses_eocd_cd_and_inflates_entry() {
        let orig: Vec<u8> = (0..65_000u32).map(|i| ((i * 13) % 251) as u8).collect();
        let archive = build_minimal_test_zip("runtimes/win-x64/native/onnxruntime.dll", &orig, true);
        let (cd_off, cd_len) = parse_zip_eocd(&archive).unwrap();
        let cd = &archive[cd_off as usize..(cd_off + cd_len) as usize];
        let entry = find_zip_cd_entry(cd, "runtimes/win-x64/native/onnxruntime.dll").unwrap();
        let start = (entry.local_header_offset + parse_zip_local_data_offset(&archive[..30]).unwrap()) as usize;
        let unpacked = inflate_zip_entry(
            entry.method,
            &archive[start..start + entry.compressed_size as usize],
            entry.uncompressed_size,
        )
        .unwrap();
        assert_eq!(unpacked, orig);
        assert!(find_zip_cd_entry(cd, "missing.dll").is_err());
    }

    #[test]
    fn corrupt_files_are_detected_and_deleted_by_verify() {
        let tmp = std::env::temp_dir().join(format!("notchneik-sing-verify-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let m = super::super::current_model();
        let plan = install_plan_for(&tmp, m);
        if plan.is_empty() {
            return;
        }
        for (p, _) in &plan {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"corrupt-bytes").unwrap();
        }
        assert!(verify_in_dir(&tmp, m).is_err());
        assert!(plan.iter().all(|(p, _)| !p.exists()));
        let _ = fs::remove_dir_all(&tmp);
    }
}
