//! Nơi NotchNeik lưu trữ các tệp của mình.
//!
//! - Thiết lập và dữ liệu: `%APPDATA%\NotchNeik\` (đồng bộ cùng hồ sơ người dùng)
//! - Bộ nhớ đệm và log:   `%LOCALAPPDATA%\NotchNeik\`
//!
//! `NOTCHNEIK_HOME` thay thế cho cả hai (dành cho kiểm thử cô lập).
//! Các thư mục của Notchi và StaBar được chuyển sang thư mục của NotchNeik khi khởi động (`migrate_from_legacy`).

use std::path::PathBuf;

const APP_DIR: &str = "NotchNeik";
const LEGACY_DIRS: &[&str] = &["Notchi", "StaBar"];

fn home_override() -> Option<PathBuf> {
    std::env::var_os("NOTCHNEIK_HOME").map(PathBuf::from)
}

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn data_dir() -> PathBuf {
    home_override().unwrap_or_else(|| env_dir("APPDATA").join(APP_DIR))
}

pub fn cache_dir() -> PathBuf {
    home_override()
        .map(|h| h.join("cache"))
        .unwrap_or_else(|| env_dir("LOCALAPPDATA").join(APP_DIR))
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn store_path() -> PathBuf {
    data_dir().join("data.json")
}

/// Lịch sử bảng nhớ tạm, chỉ lưu khi bật "Lưu lịch sử" (D142).
pub fn clipboard_path() -> PathBuf {
    data_dir().join("clipboard.json")
}

/// Thư mục lưu ảnh PNG của lịch sử bảng nhớ tạm khi bật "Lưu lịch sử".
pub fn clip_images_dir() -> PathBuf {
    data_dir().join("clipboard_images")
}

/// Thư mục tạm chứa ảnh PNG khi kéo-thả mục ảnh từ lịch sử bảng nhớ tạm ra ngoài.
pub fn clip_drag_dir() -> PathBuf {
    cache_dir().join("clip_drag")
}

pub fn log_path() -> PathBuf {
    cache_dir().join("notchneik.log")
}

#[allow(dead_code)] // được dùng cho kế hoạch lời bài hát
pub fn lyrics_cache_dir() -> PathBuf {
    cache_dir().join("lyrics")
}

/// Nơi lưu tạm các tệp nhận từ điện thoại qua tính năng LAN Drop.
pub fn landrop_dir() -> PathBuf {
    cache_dir().join("landrop")
}

/// Di chuyển `old` sang `new` nếu thư mục cũ tồn tại và thư mục mới chưa có; cho biết đã di chuyển chưa.
fn migrate_dir(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<bool> {
    if new.exists() || !old.is_dir() {
        return Ok(false);
    }
    std::fs::rename(old, new)?;
    Ok(true)
}

/// Khi chuyển từ Notchi hoặc StaBar sang NotchNeik: các thư mục thiết lập, dữ
/// liệu, bộ nhớ đệm và log cũ được chuyển thành thư mục của NotchNeik đúng một
/// lần. Được gọi trước khi mở log; trả về những gì đã chuyển để ghi log sau.
pub fn migrate_from_legacy() -> Vec<String> {
    if home_override().is_some() {
        return Vec::new();
    }
    let mut moved = Vec::new();
    for var in ["APPDATA", "LOCALAPPDATA"] {
        let base = env_dir(var);
        for legacy in LEGACY_DIRS {
            match migrate_dir(&base.join(legacy), &base.join(APP_DIR)) {
                Ok(true) => {
                    moved.push(format!("%{var}%\\{legacy} moved to NotchNeik"));
                    break;
                }
                Ok(false) => {}
                Err(e) => moved.push(format!("%{var}%\\{legacy} could not move: {e}")),
            }
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_folder_moves_once() {
        let base = std::env::temp_dir().join(format!("notchneik-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (old, new) = (base.join("StaBar"), base.join("NotchNeik"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("data.json"), "{}").unwrap();
        assert!(migrate_dir(&old, &new).unwrap(), "phải được di chuyển");
        assert!(new.join("data.json").is_file() && !old.exists());
        // Nếu thư mục mới đã tồn tại thì không đụng gì cả.
        std::fs::create_dir_all(&old).unwrap();
        assert!(!migrate_dir(&old, &new).unwrap());
        assert!(old.exists());
        // Cũng di chuyển từ Notchi khi chưa có NotchNeik.
        let (old_notchi, new_notchi) = (base.join("Notchi"), base.join("NotchNeik2"));
        std::fs::create_dir_all(&old_notchi).unwrap();
        std::fs::write(old_notchi.join("settings.json"), "{}").unwrap();
        assert!(migrate_dir(&old_notchi, &new_notchi).unwrap());
        assert!(new_notchi.join("settings.json").is_file() && !old_notchi.exists());
        // Không có thư mục cũ thì không làm gì.
        assert!(!migrate_dir(&base.join("nada"), &base.join("otra")).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn folders_carry_the_product_name() {
        assert_eq!(APP_DIR, "NotchNeik");
    }

    #[test]
    fn default_dirs_end_with_app_folder() {
        // Khi không có NOTCHNEIK_HOME (các test không đặt biến này), đường dẫn nằm dưới thư mục app.
        if std::env::var_os("NOTCHNEIK_HOME").is_some() {
            return;
        }
        assert!(data_dir().ends_with(APP_DIR), "{:?}", data_dir());
        assert!(cache_dir().ends_with(APP_DIR), "{:?}", cache_dir());
        assert_eq!(settings_path().file_name().unwrap(), "settings.json");
        assert_eq!(store_path().file_name().unwrap(), "data.json");
        assert_eq!(log_path().file_name().unwrap(), "notchneik.log");
        assert_eq!(lyrics_cache_dir().file_name().unwrap(), "lyrics");
    }
}
