//! Thông điệp từ các luồng dịch vụ gửi về luồng UI.
//!
//! Các dịch vụ sở hữu một [`EventSink`]. `send` đẩy vào kênh mpsc và
//! gửi `WM_APP_EVENT` tới cửa sổ notch; luồng UI sẽ rút toàn bộ kênh.

use crate::gfx::Image;
use crate::state::{MediaSession, PowerState};
use notchneik_core::lrc::Lyrics;
use notchneik_core::timeline::Timeline;
use std::sync::mpsc::Sender;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_EVENT: u32 = WM_APP + 1;
pub const WM_APP_FRAME: u32 = WM_APP + 2;
pub const WM_APP_TRAY: u32 = WM_APP + 3;
pub const WM_APP_APPBAR: u32 = WM_APP + 4;
/// Thiết bị D3D11 được tạo trên luồng khác đã sẵn sàng (O30).
pub const WM_APP_GPU_READY: u32 = WM_APP + 5;
/// Phiên bản thứ hai gửi lệnh tới cửa sổ phụ (`wParam`:
/// `notchneik_core::instance::Remote`, `lParam`: phiên bản của nó). Trả về 1 nếu
/// phiên bản hiện tại sắp thoát.
pub const WM_APP_REMOTE: u32 = WM_APP + 6;

/// Một HWND có thể truyền qua lại giữa các luồng (chỉ dùng cho PostMessage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendHwnd(pub isize);
unsafe impl Send for SendHwnd {}
unsafe impl Sync for SendHwnd {}

impl SendHwnd {
    pub fn new(h: HWND) -> Self {
        Self(h.0 as isize)
    }
    pub fn hwnd(self) -> HWND {
        HWND(self.0 as *mut core::ffi::c_void)
    }
}

#[derive(Clone)]
pub struct EventSink {
    tx: Sender<AppEvent>,
    hwnd: SendHwnd,
}

impl EventSink {
    pub fn new(tx: Sender<AppEvent>, hwnd: SendHwnd) -> Self {
        Self { tx, hwnd }
    }

    pub fn send(&self, ev: AppEvent) {
        if self.tx.send(ev).is_ok() {
            unsafe {
                let _ = PostMessageW(self.hwnd.hwnd(), WM_APP_EVENT, WPARAM(0), LPARAM(0));
            }
        }
    }

    #[allow(dead_code)] // được sử dụng bởi các kế hoạch sau
    pub fn hwnd(&self) -> SendHwnd {
        self.hwnd
    }
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    Power(PowerState),
    /// Start with Windows đang bật (true) hay tắt, đọc từ khóa Run.
    Autostart(bool),
    /// Phiên đa phương tiện đã thay đổi (None: không có gì đang phát). Mỗi báo cáo
    /// mang đầy đủ siêu dữ liệu; ảnh bìa được gửi riêng.
    Media(Option<MediaSession>),
    /// Chỉ thay đổi vị trí phát hoặc trạng thái phát/tạm dừng.
    MediaTimeline {
        track_key: String,
        timeline: Timeline,
    },
    /// Ảnh bìa của `track_key` (None nếu không có hoặc không giải mã được).
    MediaArt {
        track_key: String,
        art: Option<Image>,
    },
    /// Kết quả tìm kiếm lời bài hát cho `track_key`.
    Lyrics {
        track_key: String,
        result: LyricsResult,
    },
    /// Trạng thái kiểm tra / tải bản cập nhật từ GitHub.
    Update(notchneik_core::updater::UpdateStatus),
    /// Danh sách ghi chú phát hành (changelog) tải từ GitHub Releases.
    ReleaseNotes(notchneik_core::updater::ReleaseNotesState),
    /// Yêu cầu bắt đầu chụp màn hình (`hide_notch = true` ẩn tạm Notch trước khi chụp).
    StartCapture {
        hide_notch: bool,
    },
    /// Phím đặc biệt (vd `PrtSc`) nhận được khi đang ghi phím tắt trong Cài đặt.
    RecordHotkey(String),
    /// Kết quả nhận diện OCR từ ảnh chụp.
    OcrDone {
        request_id: u64,
        result: Result<crate::services::ocr::OcrResult, String>,
    },
    /// Trạng thái kết nối của tiến trình phụ chụp màn hình quyền Admin.
    CaptureHelperState(crate::services::capture_helper::CaptureHelperState),
    /// Hoàn tất cài đặt / gỡ bỏ tác vụ Task Scheduler cho tiến trình phụ chụp màn hình.
    CaptureHelperSetupDone {
        enabled: bool,
        ok: bool,
    },
    /// Tiến trình tải gói mô hình OCR.
    OcrDownload(crate::services::ocr::OcrDownloadProgress),
    /// Âm lượng chính (0..=1) và trạng thái tắt tiếng. `user` là false ở báo cáo
    /// đầu tiên của một thiết bị (khi khởi động hoặc khi đổi thiết bị mặc định):
    /// lần đó không hiện HUD (D92).
    Volume {
        level: f32,
        muted: bool,
        user: bool,
    },
    /// Thông tin mà worker của Shelf biết về các đường dẫn này (D84).
    ShelfStat(Vec<(String, notchneik_core::shelf::PathInfo)>),
    /// Ảnh thu nhỏ của một đường dẫn trên Shelf (None nếu không có).
    ShelfThumb {
        path: String,
        image: Option<Image>,
    },
    /// Đã nhận tệp mới từ điện thoại qua LAN Drop; thêm vào Shelf.
    LanDropReceived(String),
    /// Máy chủ LAN Drop đã tự động ngắt sau 10 phút không có hoạt động truyền tệp.
    LanDropStopped,
    /// Một kết quả đọc mức pin của thiết bị, mới hoặc đã thay đổi (đặc tả
    /// thiết bị, mục 5.1).
    Device(notchneik_core::devices::DeviceReading),
    /// Nguồn đó không còn nhìn thấy thiết bị nữa.
    DeviceGone {
        id: notchneik_core::devices::DeviceId,
        source: notchneik_core::devices::Source,
    },
    /// Một thiết bị Bluetooth vừa kết nối hoặc ngắt kết nối;
    /// `audio` nếu là thiết bị âm thanh. Ứng dụng chỉ thông báo khi thiết bị âm thanh kết nối.
    Bluetooth {
        name: String,
        connected: bool,
        battery: Option<u8>,
        audio: bool,
    },
    /// Có Internet (`online`) và nếu qua Wi-Fi thì kèm tên mạng.
    Network {
        online: bool,
        wifi: Option<String>,
    },
    /// Độ sáng màn hình (0..=100).
    Brightness(u8),
    /// Trạng thái Caps Lock sau một lần nhấn phím.
    CapsLock(bool),
    /// Bố cục bàn phím: tên ngắn ("SPA") và tên đầy đủ ("Spanish").
    Language {
        short: String,
        layout: String,
    },
    /// Một cửa sổ toàn màn hình che màn hình của notch (hoặc vừa thoát).
    Fullscreen(bool),
    /// Một cửa sổ khác chuyển lên tiền cảnh trên màn hình không toàn màn hình.
    Foreground,
    /// Máy tính vừa thức dậy sau chế độ ngủ.
    Resumed,
    /// Kết quả thời tiết mới nhất từ Open-Meteo.
    Weather(notchneik_core::weather::WeatherInfo),
    /// Bản chụp dữ liệu mới nhất từ Bảng điều khiển nhanh đang mở.
    Panel {
        snapshot: notchneik_core::panels::PanelSnapshot,
        done: u32,
    },
    /// Danh sách lịch iCal (`.ics`) hoặc dữ liệu sự kiện vừa được đồng bộ xong.
    CalendarsUpdated,
    /// Số liệu tài nguyên hệ thống (CPU, RAM, GPU VRAM, Mạng).
    Telemetry(notchneik_core::telemetry::TelemetrySnapshot),
    /// Tiến độ quay video MP4 màn hình.
    RecordTick {
        elapsed_s: u32,
        paused: bool,
    },
    /// Hoàn tất quay video MP4 (hoặc lỗi).
    RecordSaved(Result<String, String>),
    /// Người dùng đã hủy bản quay hiện tại.
    RecordCancelled,
    /// Người dùng đã chọn thư mục lưu video quay màn hình.
    RecordFolderPicked(String),
    /// Người dùng đã chọn thư mục lưu tệp nhận từ LAN Drop.
    LanDropFolderPicked(String),
    /// Thông báo ứng dụng Windows bắt được từ toast banner.
    AppNotice(notchneik_core::app_notify::AppNotice),
    /// Kết quả nhận diện bài hát từ AudD.
    SongRecognized(Result<Option<notchneik_core::recognize::RecognizedTrack>, String>),
    /// Phiên phát nhạc nội bộ từ Music Hub thay đổi.
    HubMedia {
        session: Option<MediaSession>,
        video_id: Option<String>,
        loading: bool,
    },
    /// Cập nhật dòng thời gian từ trình phát nội bộ Music Hub.
    HubMediaTimeline {
        track_key: String,
        timeline: Timeline,
    },
    /// Ảnh bìa đã giải mã của trình phát nội bộ Music Hub.
    HubMediaArt {
        track_key: String,
        art: Option<Image>,
    },
    /// Giao diện Music Hub điều khiển trình phát ngoài (Chrome/Edge/Spotify…) khi đang đồng bộ.
    HubExternalMediaCmd(crate::commands::MediaCmd),
    /// Giao diện Music Hub điều chỉnh âm lượng hệ thống (đồng bộ 2 chiều với Notch).
    HubSetVolume(f32),
    /// Giao diện Music Hub bật/tắt tiếng hệ thống (đồng bộ 2 chiều với Notch).
    HubSetMute(bool),
    /// Giao diện Music Hub chọn nguồn lời bài hát cụ thể cho `track_key` (đồng bộ 2 chiều với Notch).
    HubSelectLyricsSource {
        track_key: String,
        source: String,
    },
    /// Giao diện Music Hub chỉnh độ bù trễ lời bài hát riêng của `track_key` (đồng bộ 2 chiều với Notch).
    HubTrackLyricsOffset {
        track_key: String,
        offset_s: f64,
    },
    /// Gói JSON đẩy sang giao diện WebView2 của cửa sổ Music Hub (nếu đang mở).
    HubWebPush(String),
    /// Thay đổi giao diện sáng/tối của thanh tiêu đề cửa sổ Music Hub.
    HubThemeChanged(bool),
    /// Bản sao màn hình của lớp kính có các pixel mới (hoặc đã dừng)
    /// (D113).
    Backdrop,
    /// Chỉ dùng cho kiểm thử (D90): một phần cài đặt được gộp vào cài đặt hiện
    /// tại và đi qua `App::apply_settings`, giống như thay đổi từ cửa sổ cài đặt.
    SimSettings(serde_json::Value),
}

/// Kết quả mà dịch vụ tìm lời bài hát tìm thấy.
#[derive(Clone, Debug)]
pub enum LyricsResult {
    Found {
        lyrics: Lyrics,
        source: String,
        alternatives: Vec<(String, Lyrics)>,
    },
    Instrumental,
    NotFound,
    Error(String),
}
