//! Nơi NotchNeik lưu trữ các tệp của mình.
//!
//! - Thiết lập và dữ liệu: `%APPDATA%\NotchNeik\` (đồng bộ cùng hồ sơ người dùng)
//! - Bộ nhớ đệm và log:   `%LOCALAPPDATA%\NotchNeik\`
//!
//! `NOTCHNEIK_HOME` thay thế cho cả hai (dành cho kiểm thử cô lập).

use std::path::PathBuf;

const APP_DIR: &str = "NotchNeik";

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

/// Thư mục đệm đĩa LRU lưu bản dịch lời bài hát & phiên âm (tối đa 25 MB, 28 ngày).
pub fn lyrics_translations_dir() -> PathBuf {
    cache_dir().join("lyrics_translations")
}

/// Nơi lưu tạm các tệp nhận từ điện thoại qua tính năng LAN Drop.
pub fn landrop_dir() -> PathBuf {
    cache_dir().join("landrop")
}

/// Thư viện, lịch sử nghe và playlist cá nhân của Music Hub.
pub fn musichub_path() -> PathBuf {
    data_dir().join("musichub.json")
}

/// Hồ sơ dữ liệu riêng của WebView2 cho cửa sổ Music Hub.
pub fn webview2_dir() -> PathBuf {
    cache_dir().join("webview2")
}

/// Hồ sơ WebView2 riêng cho cửa sổ đăng nhập YouTube Music.
pub fn webview2_yt_auth_dir() -> PathBuf {
    cache_dir().join("webview2_yt_auth")
}

/// Tệp lưu phiên đăng nhập YouTube Music đã mã hóa bằng Windows DPAPI.
pub fn yt_auth_path() -> PathBuf {
    data_dir().join("ytmusic_auth.bin")
}

/// Hồ sơ WebView2 riêng cho cửa sổ đăng nhập Spotify.
pub fn webview2_sp_auth_dir() -> PathBuf {
    cache_dir().join("webview2_sp_auth")
}

/// Tệp lưu phiên đăng nhập Spotify đã mã hóa bằng Windows DPAPI.
pub fn sp_auth_path() -> PathBuf {
    data_dir().join("spotify_auth.bin")
}

/// Thư mục lưu danh sách URL lịch iCal (`.ics`) và bản sao sự kiện đã mã hóa DPAPI.
pub fn calendars_dir() -> PathBuf {
    data_dir().join("calendars")
}

/// Thư mục chứa công cụ nhị phân phụ trợ tự quản lý (vd `yt-dlp.exe` dự phòng).
pub fn bin_dir() -> PathBuf {
    cache_dir().join("bin")
}

/// Thư mục lưu đệm tạm thời các tệp âm thanh giải mã qua `yt-dlp`.
pub fn audio_cache_dir() -> PathBuf {
    cache_dir().join("audio_cache")
}

#[cfg(test)]
mod tests {
    use super::*;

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
