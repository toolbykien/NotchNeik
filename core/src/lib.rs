//! Logic thuần của notch, không gọi hàm hệ thống.
//!
//! Tổ chức theo từng miền:
//! - [`ui`]: hình học, giao diện, ngoại hình, hoạt ảnh và bố cục.
//! - [`media`]: phát nhạc, dòng thời gian và lời bài hát.
//! - [`productivity`]: tác vụ, lịch, Pomodoro, uống nước, kệ và bảng nhớ tạm.
//! - [`system`]: cài đặt, lưu trữ, i18n, cảnh báo và điều khiển đơn phiên bản.
//! - [`devices`]: pin của các thiết bị không dây.
//! - [`capture`]: chụp màn hình, chú thích, trạng thái trình chỉnh sửa và phím tắt toàn cục.

pub mod capture;
pub mod devices;
pub mod media;
pub mod productivity;
pub mod system;
pub mod ui;

// Tái xuất ở gốc crate để giữ tương thích và đường dẫn ngắn trong toàn workspace.
pub use media::{
    audio_dsp, lrc, lrclib, lyrics_cache, lyrics_lookup, musichub, netease, nowplaying, recognize, shazam, sponsorblock, spotify, timeline,
    unison, urlenc, ytcipher, ytmusic,
};
pub use productivity::{appointments, cliphist, datetime, ical, lunar, notes, pomodoro, recur, shelf, stopclock, todo, water};
pub use system::{
    activity, alerts, app_notify, i18n, instance, memo, night_light, panels, settings, shell_app, store, sysnews, telemetry, updater,
    weather,
};
pub use ui::{
    equalizer, frametime, geom, glass, glass_prefs, hdr, hover, look, lyrics_layout, mascot, music_layout, planner_layout, qrcode,
    settings_layout, settings_theme, shelf_layout, spring, svgpath, textedit,
};
