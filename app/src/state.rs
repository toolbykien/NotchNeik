//! Trạng thái dùng chung giữa ứng dụng, các trang và các hoạt động (mục 5.4 của thiết kế).

use crate::commands::Command;
use crate::events::LyricsResult;
use crate::gfx::Image;
use crate::pages::PageKind;
use notchneik_core::datetime::LocalDateTime;
use notchneik_core::geom::Color;
use notchneik_core::lrc::Lyrics;
use notchneik_core::nowplaying::{media_kind, MediaKind};
use notchneik_core::pomodoro::Pomodoro;
use notchneik_core::settings::Settings;
use notchneik_core::store::Store;
use notchneik_core::timeline::Timeline;

/// Trạng thái notch đang hiển thị ngay lúc này.
#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)] // Rest và Hud sẽ có trong các kế hoạch tiếp theo
pub enum Mode {
    /// Nghỉ: hiển thị linh vật "Bolitas" thay cho trạng thái đóng (D101).
    Rest,
    /// Đóng: đồng hồ, pin, bộ cân bằng âm thanh.
    Closed,
    /// Mở tại một trang.
    Open(PageKind),
    /// Lời bài hát: chế độ phụ của Âm nhạc ở 520 dp (kế hoạch sau).
    Lyrics,
    /// Thông báo ngắn: hiện tại là lời nhắc uống nước.
    Peek(PeekKind),
    /// HUD bàn phím (kế hoạch sau).
    Hud(HudKind),
    /// Trình lập kế hoạch: notch phóng to tới `AppState::planner_size` và
    /// cửa sổ mở rộng khi đang mở (D62).
    Planner,
    /// Trang xem thời tiết chi tiết: mở rộng từ thẻ Thời tiết trên Dashboard.
    Weather,
    /// Bảng điều khiển nhanh (Âm thanh hoặc Mạng & Tác vụ).
    Panel(notchneik_core::panels::PanelKind),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PeekKind {
    /// Đến giờ uống nước (D52): kèm nút Drink, kéo dài `PEEK_S`.
    Water,
    /// Đếm ngược tự do vừa kết thúc: kèm nút +1 phút và OK.
    TimerOver,
    /// "Time's up" của một tác vụ (đặc tả 6.4, D75): Snooze và Done.
    Task(u64),
    /// Bộ sạc vừa cắm (`charging`) hoặc rút ra, kèm phần trăm pin nếu biết.
    Charger { charging: bool, percent: Option<u8> },
    /// Tai nghe Bluetooth vừa kết nối.
    Headphones { name: String, battery: Option<u8> },
    /// Một thiết bị không dây khác (chuột, bàn phím, tay cầm…) vừa kết nối.
    DeviceConnected {
        name: String,
        kind: notchneik_core::devices::DeviceKind,
        battery: Option<u8>,
    },
    /// Mạng Internet bị mất hoặc có lại (`name`: tên Wi-Fi; None nếu dùng cáp).
    Network { online: bool, name: Option<String> },
    /// Một thiết bị xuống dưới ngưỡng pin (đặc tả thiết bị, mục 6.4).
    LowBattery {
        name: String,
        kind: notchneik_core::devices::DeviceKind,
        percent: u8,
    },
    /// Thông báo toast từ ứng dụng Windows khác.
    AppNotice { app: String, title: String, body: String },
    /// Vừa nhận được tệp gửi từ điện thoại qua LAN Drop.
    LanDropReceived { name: String },
}

/// Một HUD nhỏ gọn kích thước 220×36 (đặc tả thông báo và HUD, mục 5.2; D92).
#[derive(Clone, Debug, PartialEq)]
pub enum HudKind {
    Volume {
        level: u8,
        muted: bool,
    },
    Brightness(u8),
    CapsLock(bool),
    /// Tên ngắn ("SPA") và tên bố cục bàn phím ("Spanish").
    Language {
        short: String,
        layout: String,
    },
}

/// Trạng thái năng lượng của PC (pin và bộ sạc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub percent: Option<u8>,
    /// Pin đang được sạc (hình tia sét trong vòng tròn).
    pub charging: bool,
    pub has_battery: bool,
    /// Bộ sạc đang cắm (`ACLineStatus`), bất kể có đang sạc hay không: khi pin đầy
    /// hoặc bị giới hạn mức sạc, `charging` sẽ tắt (D89).
    pub ac_online: bool,
}

/// Phiên đa phương tiện mà notch hiển thị (mục 5.7 của thiết kế).
#[derive(Clone, Debug)]
pub struct MediaSession {
    /// AUMID hoặc tên tệp exe báo cáo lên trình điều khiển đa phương tiện.
    pub app_id: String,
    /// Tên dễ đọc của trình phát ("Spotify", "YouTube").
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: Option<Image>,
    /// Màu nhấn trích xuất từ ảnh bìa.
    pub art_color: Option<Color>,
    pub timeline: Timeline,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_play_pause: bool,
    pub can_seek: bool,
    /// Ứng dụng tự báo là video (các trình duyệt Chromium không làm điều này).
    pub reported_video: bool,
    /// Đang phát không có tiêu đề: `title` lấy theo tên ứng dụng (D160).
    pub untitled: bool,
    /// Tiếp nối ngay sau một video từ cùng ứng dụng và chưa có ảnh thu nhỏ:
    /// tạm thời hiển thị như video để không đổi bố cục hai lần.
    pub video_pending: bool,
    /// Định danh bài hát: ảnh bìa và lời bài hát đến muộn cho khóa khác
    /// sẽ bị loại bỏ.
    pub track_key: String,
}

impl MediaSession {
    /// Danh tính của một bài hát: tiêu đề và nghệ sĩ. Album không tính
    /// (O28, D122): YouTube Music công bố album trễ một chút, nếu tính vào
    /// khóa thì bài hát bị coi là "đổi" (giải mã ảnh bìa hai lần, tải lại
    /// lời bài hát).
    pub fn make_track_key(title: &str, artist: &str, _album: &str) -> String {
        format!("{}\u{1}{}", title.trim(), artist.trim())
    }

    pub fn is_playing(&self) -> bool {
        self.timeline.playing
    }

    /// Kiểm tra xem có hiển thị như video không (D156). Ảnh thu nhỏ đến sau
    /// tiêu đề, và dựa vào nó có thể chuyển từ bài hát sang video.
    pub fn is_video(&self) -> bool {
        let art = self.art.as_ref().map(|a| (a.width, a.height));
        self.video_pending || media_kind(self.reported_video, art) == MediaKind::Video
    }
}

/// Trạng thái tìm kiếm lời của bài hát hiện tại.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum LyricsStatus {
    #[default]
    Idle,
    Loading,
    Found,
    Instrumental,
    NotFound,
    Error(String),
}

/// Lời của bài hát hiện tại (mục 5.8 của thiết kế).
#[derive(Clone, Debug, Default)]
pub struct LyricsState {
    pub track_key: String,
    pub status: LyricsStatus,
    pub lyrics: Option<Lyrics>,
    /// Nguồn đang hiển thị ("Unison", "LRCLIB", "YT Music", "NetEase"...).
    pub source: String,
    /// Tất cả các nguồn lời tìm được cho bài hát này để chuyển đổi trực tiếp.
    pub alternatives: Vec<(String, Lyrics)>,
    /// Độ bù trễ (giây) lưu riêng cho bài hát này (cộng thêm vào bù trễ chung).
    pub track_offset_s: f64,
}

impl LyricsState {
    /// Chọn nguồn lời bài hát theo tên `source` (không phân biệt hoa/thường).
    pub fn select_source(&mut self, want: &str) -> bool {
        if let Some((src, lyr)) = self.alternatives.iter().find(|(s, _)| s.eq_ignore_ascii_case(want.trim())).cloned() {
            self.source = src;
            self.lyrics = Some(lyr);
            self.status = LyricsStatus::Found;
            true
        } else {
            false
        }
    }

    /// Xoay vòng sang nguồn lời bài hát kế tiếp nếu có từ 2 nguồn trở lên.
    pub fn cycle_source(&mut self) -> Option<(String, Lyrics)> {
        if self.alternatives.len() < 2 {
            return None;
        }
        let cur_idx = self
            .alternatives
            .iter()
            .position(|(s, _)| s.eq_ignore_ascii_case(&self.source))
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.alternatives.len();
        let (src, lyr) = self.alternatives[next_idx].clone();
        self.source = src.clone();
        self.lyrics = Some(lyr.clone());
        self.status = LyricsStatus::Found;
        Some((src, lyr))
    }
}

/// Âm lượng chính của Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VolumeState {
    /// 0..=1.
    pub level: f32,
    pub muted: bool,
    /// Đã nhận được báo cáo đầu tiên.
    pub known: bool,
}

/// Áp dụng báo cáo phiên đa phương tiện. Trả về `true` nếu bài hát thay đổi
/// (hoặc phiên xuất hiện hay biến mất): khi đó lời bài hát được đặt lại;
/// ảnh bìa chỉ được giữ lại nếu vẫn là cùng một bài hát.
pub fn apply_media(st: &mut AppState, session: Option<MediaSession>) -> bool {
    let changed = match (&st.media, &session) {
        (None, None) => false,
        (Some(a), Some(b)) => a.track_key != b.track_key,
        _ => true,
    };
    match (st.media.take(), session) {
        (Some(old), Some(mut new)) if !changed => {
            if new.art.is_none() {
                new.art = old.art;
                new.art_color = old.art_color;
                new.video_pending = old.video_pending;
            }
            st.media = Some(new);
        }
        (Some(old), Some(mut new)) => {
            // Chỉ khi trước đó có ảnh thu nhỏ đang hiển thị (hoặc đang giữ chỗ sẵn cho nó).
            let held = old.is_video() && (old.art.is_some() || old.video_pending);
            new.video_pending = new.art.is_none() && old.app_id == new.app_id && held;
            st.media = Some(new);
        }
        (_, new) => st.media = new,
    }
    if changed {
        st.lyrics = LyricsState::default();
        if st.media.is_none() {
            st.recognize = RecognizeState::Idle;
        }
    }
    changed
}

/// Ảnh bìa cho `track_key`: chỉ áp dụng nếu vẫn là bài hát hiện tại.
pub fn apply_art(st: &mut AppState, track_key: &str, art: Option<Image>) {
    if let Some(m) = st.media.as_mut().filter(|m| m.track_key == track_key) {
        m.art_color = art.as_ref().map(|a| a.accent_color().for_island_accent());
        m.art = art;
        m.video_pending = false;
    }
}

/// Kết quả tìm kiếm lời bài hát cho `track_key`: chỉ áp dụng nếu vẫn
/// là bài hát hiện tại.
pub fn apply_lyrics(st: &mut AppState, track_key: &str, result: LyricsResult) {
    if st.media.as_ref().is_none_or(|m| m.track_key != track_key) {
        return;
    }
    let prev_track_offset = if st.lyrics.track_key == track_key {
        st.lyrics.track_offset_s
    } else {
        0.0
    };
    let (status, lyrics, source, alternatives) = match result {
        LyricsResult::Found {
            lyrics,
            source,
            mut alternatives,
        } => {
            if alternatives.is_empty() {
                alternatives.push((source.clone(), lyrics.clone()));
            }
            (LyricsStatus::Found, Some(lyrics), source, alternatives)
        }
        LyricsResult::Instrumental => (LyricsStatus::Instrumental, None, String::new(), Vec::new()),
        LyricsResult::NotFound => (LyricsStatus::NotFound, None, String::new(), Vec::new()),
        LyricsResult::Error(e) => (LyricsStatus::Error(e), None, String::new(), Vec::new()),
    };
    st.lyrics = LyricsState {
        track_key: track_key.to_string(),
        status,
        lyrics,
        source,
        alternatives,
        track_offset_s: prev_track_offset,
    };
}

/// Trạng thái hiển thị máy chủ LAN Drop trong Shelf.
#[derive(Clone, Debug)]
pub struct LanDropUi {
    pub url: String,
    pub qr: notchneik_core::qrcode::QrCode,
    pub received: usize,
    pub last_received_name: String,
    pub last_received_at: f64,
    pub copied_until: f64,
}

/// Trạng thái quay GIF màn hình đang hoạt động.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecordingState {
    pub active: bool,
    pub paused: bool,
    pub elapsed_s: u32,
}

/// Trạng thái nhận diện bài hát qua AudD.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum RecognizeState {
    #[default]
    Idle,
    Listening {
        started_at: f64,
    },
    Found(notchneik_core::recognize::RecognizedTrack),
    NotFound,
    Error(String),
}

/// Dữ liệu ảnh bộ nhớ tạm lưu trong bộ nhớ (PNG gốc để khôi phục/lưu đĩa và thumbnail vẽ UI).
#[derive(Clone, Debug)]
pub struct ClipImageData {
    pub png: Vec<u8>,
    pub thumb: Image,
}

/// Trạng thái chuyển tiếp mượt cho nhãn chữ trên notch đóng (lời bài hát / tên bài hát / ngày giờ).
#[derive(Clone, Debug, Default)]
pub struct ClosedTitleState {
    pub shown: String,
    pub prev: Option<String>,
    pub fade_at: f64,
    pub last_title: String,
    pub last_playing_at: f64,
    pub showing_song: bool,
    pub showing_lyric: bool,
    pub lyric_clock: notchneik_core::timeline::LyricClock,
    pub lyric_track_key: String,
    pub lyric_time_s: f64,
    pub lyric_line_idx: Option<usize>,
    pub lyric_words_key: u64,
    pub lyric_word_boxes: Vec<Vec<notchneik_core::geom::Rect>>,
    pub lyric_word_line_w: f32,
}

/// Trạng thái tạm thời của các trang (vị trí cuộn, ô nhập liệu…).
#[derive(Debug, Default)]
pub struct PageUiState {
    pub header: crate::pages::header::HeaderUi,
    pub clocks: crate::pages::pomodoro::ClocksUi,
    pub music: crate::pages::music::MusicUi,
    pub lyrics: crate::pages::lyrics::LyricsUi,
    pub todo: crate::pages::todo::TodoUi,
    pub planner: crate::pages::planner::PlannerUi,
    pub shelf: crate::pages::shelf::ShelfUi,
    pub clipboard: crate::pages::clipboard::ClipUi,
    pub dashboard: crate::pages::dashboard::DashboardUi,
    pub panels: crate::pages::panels::PanelsUi,
    pub devices: crate::pages::devices::DevicesUi,
}

pub struct AppState {
    pub settings: Settings,
    pub store: Store,
    pub power: PowerState,
    pub page: PageKind,
    pub ui: PageUiState,
    pub cmds: Vec<Command>,
    /// Tăng mỗi khi có thay đổi của `store` được lưu: các khung nhìn tính toán
    /// của tác vụ chỉ được tạo lại khi đó (O25).
    pub store_rev: u64,
    /// Độ rộng đo được của văn bản notch khi đóng kèm ngày (D126): phần vẽ ghi
    /// lại và hình học của khung hình kế tiếp dùng nó.
    pub closed_text_w: f32,
    /// Số giây đơn điệu của khung hình hiện tại.
    pub now: f64,
    /// Giờ địa phương của khung hình hiện tại.
    pub local: LocalDateTime,
    /// Đồng hồ hệ thống của khung hình hiện tại (giây Unix), dùng cho Pomodoro.
    pub wall: f64,
    /// Pomodoro (không lưu giữa các lần khởi động, D43).
    pub pomodoro: Pomodoro,
    /// Bộ đếm ngược tự do (1–180 phút) và bấm giờ đồng hành cùng Pomodoro.
    pub clocks: notchneik_core::stopclock::Clocks,
    /// Giá trị đọc từ khóa Run (None cho tới khi đọc xong).
    pub autostart: Option<bool>,
    /// Phiên đa phương tiện đang hoạt động, nếu có.
    pub media: Option<MediaSession>,
    pub lyrics: LyricsState,
    pub volume: VolumeState,
    /// Kích thước trình lập kế hoạch theo dp: 760×460, hoặc nhỏ hơn nếu không vừa
    /// vùng làm việc của màn hình (do `layout_surface` tính).
    pub planner_size: (f32, f32),
    /// Thông tin đã biết của từng đường dẫn trên Shelf (kích thước, thư mục,
    /// có bị thiếu không), theo đường dẫn đã lưu; trống cho tới khi worker
    /// trả lời.
    pub shelf_info: std::collections::HashMap<String, notchneik_core::shelf::PathInfo>,
    /// Đang kéo tệp qua notch: kết quả sẽ xảy ra nếu thả vào
    /// (trang Shelf hiển thị vùng thả, D83).
    pub drop_zone: Option<notchneik_core::shelf::DropVerdict>,
    /// Linh vật, khi notch đang ở trạng thái nghỉ (D101).
    pub mascot: Option<notchneik_core::mascot::Mascot>,
    /// Pin của các thiết bị, gộp từ các nguồn của chúng.
    pub devices: notchneik_core::devices::DeviceBook,
    /// Những thiết bị đã thông báo pin yếu.
    pub low_battery: notchneik_core::devices::alert::LowBatteryWatch,
    /// Thời điểm yêu cầu lượt đọc pin gần nhất (giây đơn điệu).
    pub devices_round_s: Option<f64>,
    /// Ảnh thu nhỏ của Shelf theo đường dẫn: đường dẫn có mặt ngay từ khi yêu cầu,
    /// mang giá trị None trong lúc chờ hoặc nếu không có ảnh thu nhỏ (D84).
    pub shelf_thumbs: std::collections::HashMap<String, Option<Image>>,
    /// Lịch sử clipboard (D142): nằm trong bộ nhớ; chỉ lưu vào `clipboard.json`
    /// khi bật `keep_clipboard`.
    pub clips: notchneik_core::cliphist::ClipHistory,
    /// Dữ liệu ảnh PNG + thumbnail của các mục ảnh trong `clips`.
    pub clip_images: std::collections::HashMap<u64, ClipImageData>,
    /// Tạm ẩn ảnh bìa ở `draw_closed` / `music::draw` khi đang chạy hiệu ứng bay chuyển tiếp.
    pub hide_music_art: bool,
    /// Giữ notch luôn mở kể cả khi chuột rời đi, cho tới khi bấm ghim lại.
    pub pinned: bool,
    /// Trạng thái kiểm tra / tải bản cập nhật từ GitHub.
    pub update: notchneik_core::updater::UpdateStatus,
    /// Danh sách ghi chú phát hành tải từ GitHub Releases.
    pub release_notes: notchneik_core::updater::ReleaseNotesState,
    /// Phiên LAN Drop đang chạy (mã QR và địa chỉ cục bộ).
    pub landrop: Option<LanDropUi>,
    /// Trạng thái giữ tên bài và crossfade mượt trên notch đóng.
    pub closed_title: ClosedTitleState,
    /// Tiến trình tải gói mô hình OCR đang chạy (dùng chung cho Cài đặt và CaptureWindow).
    pub ocr_download: Option<crate::services::ocr::OcrDownloadProgress>,
    /// Trạng thái tiến trình phụ chụp màn hình quyền Admin.
    pub capture_helper_state: crate::services::capture_helper::CaptureHelperState,
    /// Dữ liệu Thời tiết mới nhất (Open-Meteo).
    pub weather: Option<notchneik_core::weather::WeatherInfo>,
    /// Dữ liệu lưu đệm của các Bảng điều khiển nhanh (Âm thanh / Mạng & Tác vụ).
    pub panels: notchneik_core::panels::PanelsData,
    /// Số liệu giám sát hệ thống mới nhất (CPU/RAM/GPU/Mạng).
    pub telemetry: notchneik_core::telemetry::TelemetrySnapshot,
    /// Trạng thái quay GIF màn hình (hiện viên thuốc ghi hình trên Notch đóng).
    pub recording: RecordingState,
    /// Trạng thái nhận diện bài hát hiện tại.
    pub recognize: RecognizeState,
}

impl AppState {
    /// Quên toàn bộ thiết bị (khi tắt hiển thị pin thiết bị): tránh vòng pin ma
    /// khi bật lại.
    pub fn forget_devices(&mut self) {
        self.devices.clear();
        self.low_battery = Default::default();
        self.devices_round_s = None;
    }

    pub fn new(settings: Settings, store: Store) -> Self {
        let page = crate::pages::default_open_page(&settings)
            .or_else(|| PageKind::from_key(&store.last_page))
            .unwrap_or(PageKind::Music);
        // Trang đã lưu có thể đã bị tắt (D104).
        let page = crate::pages::next_enabled_page(page, &settings.pages);
        let pomodoro = Pomodoro::new(settings.pomodoro.clone());
        Self {
            settings,
            store,
            power: PowerState::default(),
            page,
            ui: PageUiState::default(),
            cmds: Vec::new(),
            store_rev: 0,
            closed_text_w: 0.0,
            now: 0.0,
            local: LocalDateTime::default(),
            wall: 0.0,
            pomodoro,
            clocks: notchneik_core::stopclock::Clocks::default(),
            autostart: None,
            media: None,
            lyrics: LyricsState::default(),
            volume: VolumeState::default(),
            planner_size: (crate::pages::PLANNER_W, crate::pages::PLANNER_H),
            shelf_info: std::collections::HashMap::new(),
            drop_zone: None,
            mascot: None,
            devices: Default::default(),
            low_battery: Default::default(),
            devices_round_s: None,
            shelf_thumbs: std::collections::HashMap::new(),
            clips: Default::default(),
            clip_images: std::collections::HashMap::new(),
            hide_music_art: false,
            pinned: false,
            update: Default::default(),
            release_notes: Default::default(),
            landrop: None,
            closed_title: ClosedTitleState::default(),
            ocr_download: None,
            capture_helper_state: crate::services::capture_helper::CaptureHelperState::Off,
            weather: None,
            panels: Default::default(),
            telemetry: Default::default(),
            recording: RecordingState::default(),
            recognize: RecognizeState::default(),
        }
    }

    pub fn cmd(&mut self, c: Command) {
        self.cmds.push(c);
    }

    /// Lưu dữ liệu sớm (có debounce).
    #[allow(dead_code)] // được sử dụng bởi To-do, Nước và Shelf
    pub fn save(&mut self) {
        self.cmds.push(Command::SaveStore);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::LyricsResult;
    use crate::gfx::ImageData;
    use notchneik_core::lrc::Lyrics;

    #[test]
    fn startup_page_skips_a_turned_off_page() {
        let mut settings = Settings::default();
        settings.pages.water = false;
        let store = Store {
            last_page: "water".into(),
            ..Store::default()
        };
        assert_eq!(AppState::new(settings, store).page, PageKind::Shelf);
    }

    #[test]
    fn startup_page_prefers_default_page_when_configured() {
        let mut settings = Settings::default();
        settings.default_page = notchneik_core::settings::DefaultPage::Todo;
        let store = Store {
            last_page: "water".into(),
            ..Store::default()
        };
        assert_eq!(AppState::new(settings, store).page, PageKind::Todo);
    }

    fn session(title: &str, artist: &str) -> MediaSession {
        MediaSession {
            app_id: "Spotify.exe".into(),
            app_name: "Spotify".into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            art: None,
            art_color: None,
            timeline: Timeline::default(),
            can_prev: true,
            can_next: true,
            can_play_pause: true,
            can_seek: true,
            reported_video: false,
            untitled: false,
            video_pending: false,
            track_key: MediaSession::make_track_key(title, artist, ""),
        }
    }

    /// Một ảnh đen kích thước `w`×`h`.
    fn art(w: u32, h: u32) -> Option<Image> {
        Some(ImageData::new(w, h, vec![0; (w * h * 4) as usize]))
    }

    #[test]
    fn a_wide_thumbnail_turns_the_session_into_a_video() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        apply_media(&mut st, Some(a.clone()));
        assert!(!st.media.as_ref().unwrap().is_video());
        apply_art(&mut st, &a.track_key, art(110, 62));
        assert!(st.media.as_ref().unwrap().is_video());
        // Báo cáo mới của cùng một bài hát không chuyển nó ngược về nhạc.
        apply_media(&mut st, Some(a));
        assert!(st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn the_next_video_does_not_flash_as_a_song() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        apply_art(&mut st, &session("A", "X").track_key, art(110, 62));
        // Bài tiếp theo của cùng ứng dụng vẫn coi như video cho đến khi xác định được...
        let b = session("B", "X");
        apply_media(&mut st, Some(b.clone()));
        assert!(st.media.as_ref().unwrap().is_video());
        apply_media(&mut st, Some(b.clone()));
        assert!(st.media.as_ref().unwrap().is_video(), "một báo cáo khác của cùng bài hát");
        // ...và nếu ảnh bìa hình vuông thì đó là bài hát.
        apply_art(&mut st, &b.track_key, art(62, 62));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_video_without_thumbnail_leaves_nothing_to_hold() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut a = session("A", "X");
        a.reported_video = true;
        apply_media(&mut st, Some(a));
        // Bài trước không hiện ảnh thu nhỏ: không cần giữ chỗ.
        apply_media(&mut st, Some(session("B", "X")));
        assert!(!st.media.as_ref().unwrap().video_pending);
    }

    #[test]
    fn a_track_without_art_after_a_video_is_a_song() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        apply_art(&mut st, &session("A", "X").track_key, art(110, 62));
        let b = session("B", "X");
        apply_media(&mut st, Some(b.clone()));
        apply_art(&mut st, &b.track_key, None);
        assert!(!st.media.as_ref().unwrap().is_video());
        // Và bài từ ứng dụng khác không bao giờ kế thừa.
        apply_art(&mut st, &b.track_key, art(110, 62));
        let mut c = session("C", "X");
        c.app_id = "otra.exe".into();
        apply_media(&mut st, Some(c));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_song_with_the_last_videos_thumbnail_is_corrected() {
        // Một số trình phát công bố ảnh thu nhỏ của bài trước đó trước tiên.
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        apply_media(&mut st, Some(a.clone()));
        apply_art(&mut st, &a.track_key, art(110, 62));
        apply_art(&mut st, &a.track_key, art(62, 62));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_reported_video_needs_no_thumbnail() {
        let mut v = session("A", "X");
        v.reported_video = true;
        assert!(v.is_video());
        v.art = art(62, 62);
        assert!(v.is_video());
    }

    #[test]
    fn a_new_track_resets_lyrics_and_keeps_art_only_for_the_same_track() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        assert!(apply_media(&mut st, Some(a.clone())));
        apply_art(&mut st, &a.track_key, Some(ImageData::new(1, 1, vec![0, 0, 0, 255])));
        assert!(st.media.as_ref().unwrap().art.is_some());
        // Cùng bài hát, báo cáo mới không có ảnh bìa: giữ nguyên ảnh bìa cũ.
        assert!(!apply_media(&mut st, Some(session("A", "X"))));
        assert!(st.media.as_ref().unwrap().art.is_some());
        // Bài hát khác: xóa ảnh bìa và lời bài hát.
        st.lyrics.status = LyricsStatus::Found;
        assert!(apply_media(&mut st, Some(session("B", "X"))));
        assert!(st.media.as_ref().unwrap().art.is_none());
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
    }

    #[test]
    fn an_album_that_arrives_late_is_the_same_song() {
        assert_eq!(
            MediaSession::make_track_key("A", "X", "Álbum"),
            MediaSession::make_track_key("A", "X", "")
        );
        assert_ne!(
            MediaSession::make_track_key("A", "X", ""),
            MediaSession::make_track_key("A", "Y", "")
        );
    }

    #[test]
    fn late_art_and_lyrics_for_an_old_track_are_dropped() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("B", "X")));
        let old = MediaSession::make_track_key("A", "X", "");
        apply_art(&mut st, &old, Some(ImageData::new(1, 1, vec![0; 4])));
        assert!(st.media.as_ref().unwrap().art.is_none());
        apply_lyrics(
            &mut st,
            &old,
            LyricsResult::Found {
                lyrics: Lyrics::plain("la\nla\nla\nla"),
                source: "LRCLIB".into(),
                alternatives: Vec::new(),
            },
        );
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
        // Đối với bài hát hiện tại thì được chấp nhận.
        let cur = st.media.as_ref().unwrap().track_key.clone();
        apply_lyrics(&mut st, &cur, LyricsResult::Instrumental);
        assert_eq!(st.lyrics.status, LyricsStatus::Instrumental);
    }

    #[test]
    fn nothing_playing_clears_everything() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        st.lyrics.status = LyricsStatus::Loading;
        assert!(apply_media(&mut st, None));
        assert!(st.media.is_none() && st.lyrics.lyrics.is_none());
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;
    use notchneik_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};

    #[test]
    fn forget_devices_clears_all() {
        let mut st = AppState::new(Settings::default(), Store::default());
        st.devices.upsert(
            DeviceReading {
                id: DeviceId("ctr:x".into()),
                source: Source::Vendor,
                name: "X".into(),
                kind: DeviceKind::Mouse,
                battery: Some(Battery {
                    percent: 5,
                    charging: None,
                }),
                parts: Default::default(),
                asleep: false,
                link: Default::default(),
            },
            1.0,
        );
        st.devices_round_s = Some(1.0);
        st.forget_devices();
        assert!(st.devices.all().is_empty());
        assert_eq!(st.devices_round_s, None);
    }
}
