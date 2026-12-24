//! Siêu dữ liệu như các trình phát báo cho bộ điều khiển đa phương tiện của
//! Windows: notch cung cấp nút điều khiển nào và phiên nào thuộc trình duyệt.

/// Điều khiển phát lại: những gì trình phát báo cho bộ điều khiển đa phương tiện
/// của Windows và những gì notch hiển thị cho nó.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub prev: bool,
    pub next: bool,
    pub play_pause: bool,
    pub seek: bool,
}

/// Những nút điều khiển notch cung cấp cho trình phát báo cáo `reported`.
/// Tua trong bài hát đòi hỏi phải biết thời lượng.
pub fn notch_controls(reported: Controls, has_duration: bool) -> Controls {
    Controls {
        seek: reported.seek && has_duration,
        ..reported
    }
}

/// Nội dung đang phát: bài hát hoặc video. Quyết định bố cục của thẻ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaKind {
    #[default]
    Music,
    Video,
}

/// Ngưỡng tỷ lệ (rộng / cao) để xem ảnh thu nhỏ là của video (chấp nhận cả 4:3 và 16:9).
pub const VIDEO_ART_RATIO: f32 = 1.25;

/// Ảnh kích thước `w`×`h` có nằm ngang như ảnh video hay không.
pub fn is_wide_art(w: u32, h: u32) -> bool {
    h > 0 && w as f32 / h as f32 >= VIDEO_ART_RATIO
}

/// Phân biệt đang phát nhạc hay video (D156). `reported_video`: app báo là
/// video; các trình duyệt Chromium luôn báo là "nhạc", nên xét thêm ảnh thu
/// nhỏ (`art`: chiều rộng và chiều cao theo pixel).
pub fn media_kind(reported_video: bool, art: Option<(u32, u32)>) -> MediaKind {
    if reported_video || art.is_some_and(|(w, h)| is_wide_art(w, h)) {
        MediaKind::Video
    } else {
        MediaKind::Music
    }
}

/// Dòng thứ hai của video: kênh và app, hoặc bất kỳ phần nào có sẵn.
pub fn video_line(artist: &str, app: &str) -> String {
    match (artist.trim(), app.trim()) {
        ("", app) => app.to_string(),
        (artist, "") => artist.to_string(),
        (artist, app) => format!("{artist} · {app}"),
    }
}

/// Kiểm tra `app_id` có phải trình duyệt web không (các tab báo tiêu đề video
/// với tên kênh làm nghệ sĩ). Các web app cài từ trình duyệt (`…_crx_…`, ví dụ
/// YouTube Music) báo siêu dữ liệu chuẩn nên không tính.
pub fn is_browser(app_id: &str) -> bool {
    let id = app_id.trim().to_ascii_lowercase();
    if id.contains("_crx_") {
        return false;
    }
    is_firefox_hash(&id) || BROWSERS.iter().any(|b| id.contains(b))
}

/// Tốc độ tiến triển của nội dung đang phát. Trình duyệt đang tải vẫn báo
/// "đang phát" nhưng tốc độ 0: thanh tiến trình đứng yên (D162). Với các ứng
/// dụng khác thì không tin giá trị 0 vì có thể là trường chưa được điền.
pub fn playback_rate(reported: Option<f64>, app_id: &str) -> f64 {
    match reported {
        Some(r) if r.is_finite() && r > 0.0 => r,
        Some(0.0) if is_browser(app_id) || app_id.to_ascii_lowercase().contains("_crx_") => 0.0,
        _ => 1.0,
    }
}

const BROWSERS: [&str; 7] = ["chrome", "msedge", "microsoftedge", "brave", "opera", "firefox", "vivaldi"];

/// Firefox đăng ký một mã băm thập lục phân 16 chữ số từ đường dẫn cài đặt.
fn is_firefox_hash(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Một cửa sổ trên màn hình: tiêu đề, tên chương trình (không gồm thư mục hay
/// `.exe`) và định danh ứng dụng gắn trên nó nếu có.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowInfo {
    pub title: String,
    pub exe_stem: String,
    pub app_id: String,
}

/// Chỉ số của cửa sổ đang phát `media_title` trong ứng dụng `app_id` (D159).
/// `windows` được xếp từ trên xuống dưới: ưu tiên cửa sổ có tiêu đề video và,
/// nếu không cửa sổ nào có (đang ở tab nền), lấy cửa sổ đầu tiên của ứng dụng.
pub fn pick_window(windows: &[WindowInfo], app_id: &str, media_title: &str) -> Option<usize> {
    let id = app_id.trim().to_lowercase();
    if id.is_empty() {
        return None;
    }
    let file = id.rsplit(['\\', '/']).next().unwrap_or(&id);
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    let of_app = |w: &WindowInfo| {
        let exe = w.exe_stem.to_lowercase();
        let own = w.app_id.to_lowercase();
        // Web app đã cài chạy bên trong trình duyệt, nhưng không phải bản thân trình duyệt.
        if own == id || own.contains("_crx_") {
            return own == id;
        }
        exe == stem
            || (exe == "firefox" && is_firefox_hash(&id))
            || (is_browser(app_id) && BROWSERS.contains(&exe.as_str()) && id.contains(&exe))
    };
    let title = media_title.trim();
    let with_title = windows
        .iter()
        .position(|w| !title.is_empty() && of_app(w) && w.title.contains(title));
    with_title.or_else(|| windows.iter().position(of_app))
}

/// Trang web đang phát trong một tab, suy ra từ tiêu đề cửa sổ trình duyệt
/// ("Paper Boats - YouTube - Google Chrome"); bộ điều khiển đa phương tiện chỉ
/// nêu tên trình duyệt. Chỉ xét cửa sổ cũng hiển thị `media_title` để tránh
/// cửa sổ khác đang mở YouTube gắn nhầm nhãn cho âm thanh từ nguồn khác.
pub fn site_from_window_title(window_title: &str, media_title: &str) -> Option<&'static str> {
    let media_title = media_title.trim();
    if media_title.is_empty() || !window_title.contains(media_title) {
        return None;
    }
    if window_title.contains(" - YouTube Music") {
        Some("YouTube Music")
    } else if window_title.contains(" - YouTube") {
        Some("YouTube")
    } else {
        None
    }
}

/// Số giây notch tiếp tục hiển thị bài trước khi trình phát ngừng báo bài:
/// khi chuyển bài, nhiều trình phát để trống tiêu đề (hoặc phiên biến mất)
/// một lúc trước khi gửi bài mới.
pub const NOTHING_GRACE_S: f64 = 1.5;

/// Thời gian chờ trước khi báo "Không có gì đang phát" (D117).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NothingGrace {
    since: Option<f64>,
}

impl NothingGrace {
    /// Trình phát không báo bài hát nào tại `now`; `showing` cho biết notch có
    /// đang hiển thị bài nào không. Trả về `true` khi cần ngừng hiển thị: ngay lập
    /// tức nếu trước đó chưa có bài nào, hoặc sau [`NOTHING_GRACE_S`] liên tiếp
    /// không có bài.
    pub fn nothing(&mut self, now: f64, showing: bool) -> bool {
        if !showing {
            self.since = None;
            return true;
        }
        let since = *self.since.get_or_insert(now);
        if now - since >= NOTHING_GRACE_S {
            self.since = None;
            return true;
        }
        false
    }

    /// Đã có bài hát trở lại: đặt lại thời gian chờ.
    pub fn something(&mut self) {
        self.since = None;
    }

    /// Thời điểm hết hạn của khoảng chờ hiện tại, nếu đang chờ.
    pub fn deadline(&self) -> Option<f64> {
        self.since.map(|s| s + NOTHING_GRACE_S)
    }
}

/// Thời gian chờ trước khi hiển thị tên ứng dụng cho nội dung đang phát không có
/// tiêu đề (D160). Khi chuyển bài, nhiều trình phát để trống tiêu đề một lúc:
/// khoảng đó không được tính (D117).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UntitledGrace {
    since: Option<f64>,
}

impl UntitledGrace {
    /// Phiên phát không có tiêu đề tại `now`. Trả về `true` khi cần hiển thị kèm
    /// tên app: sau [`NOTHING_GRACE_S`] phát không tiêu đề hoặc nếu đã đang hiển
    /// thị (`shown`), kể cả khi đang tạm dừng.
    pub fn untitled(&mut self, now: f64, playing: bool, shown: bool) -> bool {
        if shown {
            return true;
        }
        if !playing {
            self.since = None;
            return false;
        }
        now - *self.since.get_or_insert(now) >= NOTHING_GRACE_S
    }

    /// Đã có tiêu đề hoặc chuyển sang phiên khác: đặt lại thời gian chờ.
    pub fn titled(&mut self) {
        self.since = None;
    }

    /// Thời điểm hết hạn của khoảng chờ hiện tại, nếu đang chờ.
    pub fn deadline(&self) -> Option<f64> {
        self.since.map(|s| s + NOTHING_GRACE_S)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_line_names_the_channel_and_the_app() {
        assert_eq!(video_line("Rutas Lentas", "Edge"), "Rutas Lentas · Edge");
        assert_eq!(video_line("  ", "Edge"), "Edge");
        assert_eq!(video_line("Rutas Lentas", ""), "Rutas Lentas");
    }

    #[test]
    fn finds_the_window_that_plays() {
        let w = |title: &str, exe: &str, id: &str| WindowInfo {
            title: title.into(),
            exe_stem: exe.into(),
            app_id: id.into(),
        };
        const PLAYER: &str = "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic";
        let ws = [
            w("Correo - Edge", "msedge", ""),
            w("Mi vídeo - YouTube - Edge", "msedge", ""),
            w("Mi vídeo - notas", "notepad", ""),
            w("Reproductor", "ApplicationFrameHost", PLAYER),
            w("Otra cosa", "firefox", ""),
        ];
        assert_eq!(
            pick_window(&ws, "MSEdge", "Mi vídeo"),
            Some(1),
            "cửa sổ chứa tiêu đề, không phải cái đầu tiên"
        );
        assert_eq!(
            pick_window(&ws, "MSEdge", "Otro"),
            Some(0),
            "không khớp tiêu đề thì lấy cái đầu tiên của app"
        );
        assert_eq!(pick_window(&ws, "MSEdge", ""), Some(0));
        assert_eq!(pick_window(&ws, "msedge.exe", "Mi vídeo"), Some(1));
        assert_eq!(pick_window(&ws, r"C:\Program Files\Edge\msedge.exe", "Mi vídeo"), Some(1));
        assert_eq!(pick_window(&ws, PLAYER, "x"), Some(3));
        assert_eq!(pick_window(&ws, "308046B0AF4A39CB", "x"), Some(4), "Firefox báo bằng mã hash");
        assert_eq!(
            pick_window(&ws, "Spotify.exe", "Mi vídeo"),
            None,
            "không bao giờ lấy cửa sổ app khác"
        );
        assert_eq!(pick_window(&ws, "", "Mi vídeo"), None);
        // Opera báo một định danh dài có chứa tên của nó bên trong.
        let opera = [w("Mi vídeo - Opera", "opera", "")];
        assert_eq!(pick_window(&opera, "OperaSoftware.OperaWebBrowser.1700", "Mi vídeo"), Some(0));
    }

    #[test]
    fn only_a_browser_can_say_it_is_stalled() {
        assert_eq!(playback_rate(Some(0.0), "MSEdge"), 0.0);
        assert_eq!(playback_rate(Some(0.0), "MSEdge._crx_abc"), 0.0);
        assert_eq!(playback_rate(Some(0.0), "Spotify.exe"), 1.0);
        assert_eq!(playback_rate(Some(1.5), "Spotify.exe"), 1.5);
        assert_eq!(playback_rate(None, "MSEdge"), 1.0);
        assert_eq!(playback_rate(Some(f64::NAN), "MSEdge"), 1.0);
        assert_eq!(playback_rate(Some(-1.0), "MSEdge"), 1.0);
    }

    #[test]
    fn what_plays_untitled_is_shown_after_the_grace() {
        let mut g = UntitledGrace::default();
        assert!(!g.untitled(10.0, true, false), "khoảng trống giữa hai bài hát");
        assert_eq!(g.deadline(), Some(10.0 + NOTHING_GRACE_S));
        assert!(!g.untitled(11.0, true, false));
        assert!(g.untitled(11.5, true, false), "vẫn đang phát không tiêu đề");
        // Đã hiển thị rồi thì giữ nguyên khi tạm dừng: nếu không sẽ không thể phát tiếp.
        assert!(g.untitled(20.0, false, true));
    }

    #[test]
    fn a_pause_or_a_title_restarts_the_untitled_grace() {
        let mut g = UntitledGrace::default();
        g.untitled(10.0, true, false);
        assert!(!g.untitled(11.0, false, false), "đang dừng thì không tính");
        assert_eq!(g.deadline(), None);
        assert!(!g.untitled(12.0, true, false), "bắt đầu đếm lại");
        g.titled();
        assert_eq!(g.deadline(), None);
        assert!(!g.untitled(14.0, true, false));
    }

    #[test]
    fn a_web_app_is_not_the_browser() {
        let ws = [
            WindowInfo {
                title: "Mi vídeo".into(),
                exe_stem: "msedge".into(),
                app_id: "msedge._crx_abc".into(),
            },
            WindowInfo {
                title: "Correo - Edge".into(),
                exe_stem: "msedge".into(),
                app_id: String::new(),
            },
        ];
        assert_eq!(pick_window(&ws, "MSEdge", "Mi vídeo"), Some(1));
        assert_eq!(pick_window(&ws, "MSEdge._crx_abc", "Mi vídeo"), Some(0));
    }

    #[test]
    fn a_video_is_told_by_the_app_or_by_a_wide_thumbnail() {
        assert_eq!(media_kind(true, None), MediaKind::Video, "không có ảnh thu nhỏ thì theo app");
        assert_eq!(media_kind(true, Some((300, 300))), MediaKind::Video);
        assert_eq!(media_kind(false, Some((1280, 720))), MediaKind::Video);
        assert_eq!(media_kind(false, Some((150, 83))), MediaKind::Video, "ảnh YouTube trên Edge");
        assert_eq!(media_kind(false, Some((110, 62))), MediaKind::Video, "cả khi đã thu nhỏ");
        assert_eq!(media_kind(false, Some((640, 480))), MediaKind::Video, "4:3 YouTube");
        assert_eq!(media_kind(false, Some((480, 360))), MediaKind::Video, "4:3 thumbnail");
        assert_eq!(media_kind(false, Some((300, 300))), MediaKind::Music);
        assert_eq!(media_kind(false, Some((720, 1280))), MediaKind::Music, "ảnh dọc");
        assert_eq!(media_kind(false, Some((100, 0))), MediaKind::Music);
        assert_eq!(media_kind(false, None), MediaKind::Music);
    }

    #[test]
    fn seeking_needs_a_known_length() {
        let all = Controls {
            prev: true,
            next: true,
            play_pause: true,
            seek: true,
        };
        assert_eq!(notch_controls(all, true), all);
        assert_eq!(notch_controls(all, false), Controls { seek: false, ..all });
        let reported = Controls {
            prev: false,
            next: true,
            play_pause: true,
            seek: false,
        };
        assert_eq!(notch_controls(reported, true), reported);
    }

    #[test]
    fn recognises_browsers() {
        for id in [
            "Chrome",
            "MSEdge",
            "308046B0AF4A39CB",
            "Brave",
            "Opera",
            "C:\\Apps\\Vivaldi\\vivaldi.exe",
        ] {
            assert!(is_browser(id), "{id}");
        }
        for id in [
            "Spotify.exe",
            "Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod",
            "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
        ] {
            assert!(!is_browser(id), "{id}");
        }
    }

    #[test]
    fn names_the_site_from_the_window_title() {
        let t = "The Lanterns - Paper Boats (Official Video)";
        assert_eq!(
            site_from_window_title(&format!("(2) {t} - YouTube - Google Chrome"), t),
            Some("YouTube")
        );
        assert_eq!(
            site_from_window_title(&format!("{t} - YouTube and 3 more pages - Personal - Microsoft\u{200b} Edge"), t),
            Some("YouTube")
        );
        assert_eq!(
            site_from_window_title("Paper Boats - YouTube Music - Google Chrome", "Paper Boats"),
            Some("YouTube Music")
        );
        // Tab hoặc trang khác nằm trước, hoặc không có tiêu đề để đối chiếu.
        assert_eq!(site_from_window_title("Other Video - YouTube - Google Chrome", t), None);
        assert_eq!(site_from_window_title(&format!("{t} - Vimeo - Google Chrome"), t), None);
        assert_eq!(site_from_window_title("Something - YouTube - Google Chrome", " "), None);
    }

    #[test]
    fn a_short_gap_between_tracks_is_not_nothing() {
        let mut g = NothingGrace::default();
        // Đang chuyển bài: trình phát tạm thời không báo gì.
        assert!(!g.nothing(10.0, true));
        assert_eq!(g.deadline(), Some(10.0 + NOTHING_GRACE_S));
        assert!(!g.nothing(10.5, true), "đồng hồ không chạy lại từ đầu");
        // Có bài mới: xóa trạng thái chờ.
        g.something();
        assert_eq!(g.deadline(), None);
        assert!(!g.nothing(20.0, true));
    }

    #[test]
    fn nothing_for_long_enough_is_nothing() {
        let mut g = NothingGrace::default();
        assert!(!g.nothing(10.0, true));
        assert!(g.nothing(10.0 + NOTHING_GRACE_S, true));
        assert_eq!(g.deadline(), None);
    }

    #[test]
    fn nothing_is_immediate_when_nothing_was_shown() {
        let mut g = NothingGrace::default();
        assert!(g.nothing(10.0, false));
        assert_eq!(g.deadline(), None);
    }
}
