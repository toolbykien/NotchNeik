//! Kiểm tra, tải xuống và cài đặt bản cập nhật mới từ GitHub Releases.

use crate::events::{AppEvent, EventSink};
use crate::services::http;
use notchneik_core::updater::{is_newer, parse_release_json, ReleaseInfo, UpdateStatus, LATEST_RELEASE_API};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const USER_AGENT: &str = concat!(
    "NotchNeik/",
    env!("CARGO_PKG_VERSION"),
    " (Windows; +https://github.com/toolbykien/NotchNeik)"
);
const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);

fn last_check_path() -> PathBuf {
    crate::paths::cache_dir().join("update_check.txt")
}

/// Đọc thời điểm Unix giây của lần kiểm tra cập nhật thành công gần nhất.
pub fn read_last_check() -> Option<i64> {
    fs::read_to_string(last_check_path()).ok()?.trim().parse::<i64>().ok()
}

fn write_last_check(unix_s: i64) {
    let path = last_check_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, unix_s.to_string());
}

fn current_arch() -> &'static str {
    #[cfg(target_arch = "aarch64")]
    {
        "arm64"
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        "x64"
    }
}

/// Kiểm tra phiên bản mới nhất trên GitHub Releases trên luồng nền.
/// Nếu `silent` là `true` (tự động kiểm tra ngầm), chỉ thông báo UI khi có bản mới.
pub fn check_for_updates(sink: EventSink, silent: bool) {
    let _ = std::thread::Builder::new().name("notchneik-update-check".into()).spawn(move || {
        crate::services::background_thread();
        let _com = http::MtaGuard::new();
        let status = match fetch_latest() {
            Ok(Some(info)) if is_newer(env!("CARGO_PKG_VERSION"), &info.version) => {
                write_last_check(crate::clock::unix_now());
                Some(UpdateStatus::Available(info))
            }
            Ok(_) => {
                write_last_check(crate::clock::unix_now());
                (!silent).then_some(UpdateStatus::UpToDate)
            }
            Err(err) => {
                if silent {
                    crate::pdebug!("update: silent check failed ({err})");
                    None
                } else {
                    Some(UpdateStatus::Error(err))
                }
            }
        };
        if let Some(status) = status {
            sink.send(AppEvent::Update(status));
        }
    });
}

fn fetch_latest() -> Result<Option<ReleaseInfo>, String> {
    let client = http::Client::new(USER_AGENT).map_err(|e| e.to_string())?;
    let resp = client.get(LATEST_RELEASE_API, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    if resp.status == 404 {
        return Ok(None);
    }
    if resp.status != 200 {
        return Err(format!("HTTP {}", resp.status));
    }
    parse_release_json(&resp.body, current_arch()).map(Some)
}

/// Tải bản phát hành mới, giải nén và chạy script PowerShell thay thế exe sau khi thoát.
pub fn download_and_install(sink: EventSink, info: ReleaseInfo) {
    let Some(asset_url) = info.asset_url.clone() else {
        crate::shell::open_url(&info.html_url);
        sink.send(AppEvent::Update(UpdateStatus::Available(info)));
        return;
    };
    let version = info.version.clone();
    let expected_size = info.asset_size;
    let _ = std::thread::Builder::new().name("notchneik-update-install".into()).spawn(move || {
        let _com = http::MtaGuard::new();
        match install_from_url(&asset_url, &version, expected_size, &sink) {
            Ok(()) => sink.send(AppEvent::Update(UpdateStatus::ReadyToInstall { version })),
            Err(err) => {
                crate::pwarn!("update: install failed ({err})");
                sink.send(AppEvent::Update(UpdateStatus::Error(err)));
            }
        }
    });
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

fn find_exe(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            return Some(p);
        }
    }
    None
}

fn install_from_url(url: &str, version: &str, expected_size: Option<u64>, sink: &EventSink) -> Result<(), String> {
    let client = http::Client::new(USER_AGENT).map_err(|e| e.to_string())?;
    let progress_sink = sink.clone();
    let progress_ver = version.to_string();
    let throttle = Arc::new(Mutex::new((Instant::now() - PROGRESS_INTERVAL, 0u64)));
    let (status, bytes) = client
        .get_bytes_with_progress(url, Duration::from_secs(180), MAX_ASSET_BYTES, move |downloaded, total| {
            let resolved_total = total.or(expected_size);
            let done = resolved_total.is_some_and(|t| t > 0 && downloaded >= t);
            let should_send = {
                let mut g = throttle.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                if done || (downloaded > g.1 && now.duration_since(g.0) >= PROGRESS_INTERVAL) {
                    g.0 = now;
                    g.1 = downloaded;
                    true
                } else {
                    false
                }
            };
            if should_send {
                progress_sink.send(AppEvent::Update(UpdateStatus::Downloading {
                    version: progress_ver.clone(),
                    downloaded,
                    total: resolved_total,
                }));
            }
        })
        .map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    if bytes.is_empty() {
        return Err("empty archive".to_string());
    }
    let final_size = bytes.len() as u64;
    sink.send(AppEvent::Update(UpdateStatus::Downloading {
        version: version.to_string(),
        downloaded: final_size,
        total: Some(final_size),
    }));

    let update_dir = crate::paths::cache_dir().join("update");
    let stage_dir = update_dir.join("stage");
    let _ = fs::remove_dir_all(&stage_dir);
    fs::create_dir_all(&stage_dir).map_err(|e| format!("create dir: {e}"))?;

    let zip_path = update_dir.join(format!("NotchNeik-{version}.zip"));
    fs::write(&zip_path, &bytes).map_err(|e| format!("write zip: {e}"))?;

    let expand_cmd = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        ps_quote(&zip_path.to_string_lossy()),
        ps_quote(&stage_dir.to_string_lossy())
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &expand_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("extract: {e}"))?;
    if !out.status.success() {
        return Err("extract failed".to_string());
    }

    let new_exe = find_exe(&stage_dir).ok_or_else(|| "no executable in archive".to_string())?;
    let current_exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let script_path = update_dir.join("apply_update.ps1");
    let pid = std::process::id();

    let script = format!(
        "$targetPid = {pid}\n\
         $src = '{src}'\n\
         $dst = '{dst}'\n\
         $updateDir = '{dir}'\n\
         $deadline = (Get-Date).AddSeconds(15)\n\
         while ((Get-Date) -lt $deadline) {{\n\
             if (-not (Get-Process -Id $targetPid -ErrorAction SilentlyContinue)) {{ break }}\n\
             Start-Sleep -Milliseconds 200\n\
         }}\n\
         $copied = $false\n\
         for ($i = 0; $i -lt 15; $i++) {{\n\
             try {{\n\
                 Copy-Item -LiteralPath $src -Destination $dst -Force -ErrorAction Stop\n\
                 $copied = $true\n\
                 break\n\
             }} catch {{\n\
                 Start-Sleep -Milliseconds 250\n\
             }}\n\
         }}\n\
         if ($copied) {{\n\
             Start-Process -FilePath $dst\n\
         }}\n\
         Remove-Item -LiteralPath $updateDir -Recurse -Force -ErrorAction SilentlyContinue\n",
        src = ps_quote(&new_exe.to_string_lossy()),
        dst = ps_quote(&current_exe.to_string_lossy()),
        dir = ps_quote(&update_dir.to_string_lossy()),
    );
    fs::write(&script_path, script).map_err(|e| format!("write script: {e}"))?;

    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("spawn updater: {e}"))?;

    Ok(())
}
