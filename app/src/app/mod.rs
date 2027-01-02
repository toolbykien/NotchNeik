//! Ứng dụng chính: sở hữu cửa sổ notch, trạng thái, renderer và các dịch vụ;
//! định tuyến thông điệp cửa sổ, sự kiện từ dịch vụ và lệnh từ các trang.

use crate::activities;
use crate::clock;
use crate::commands::{ClipCmd, ClockCmd, Command, MediaCmd, PomodoroCmd, ShelfCmd, TodoCmd};
use crate::events::{
    AppEvent, EventSink, SendHwnd, WM_APP_APPBAR, WM_APP_EVENT, WM_APP_FRAME, WM_APP_GPU_READY, WM_APP_REMOTE, WM_APP_TRAY,
};
use crate::gfx::{px_rect, px_union, scale_about, union_rect, Canvas, Gfx, HitMask, Renderer};
use crate::island::{shoulder_for, Geom, Island, HIT_MARGIN, MAX_SHOULDER};
use crate::pages::{self, PageKind};
use crate::saver::Saver;
use crate::services;
use crate::services::shelf_worker;
use crate::state::{self, AppState, HudKind, LyricsStatus, Mode, PeekKind};
use crate::tray::{self, Tray};
use crate::ui::{map_key, CursorKind, Hit, Input, KeyInput, MouseButton, Ui};
use crate::window::{self, FrameClock, FrameTick, MonitorInfo};
use crate::{autostart, dragdrop, paths, shell, sim};
use notchneik_core::activity::{arrive, HudTag, Incoming, Showing, Verdict};
use notchneik_core::alerts::{next_alert, Alert, TaskAlerts};
use notchneik_core::datetime::Date;
use notchneik_core::datetime::LocalDateTime;
use notchneik_core::equalizer;
use notchneik_core::frametime::ambient_divisor;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::glass_prefs::GlassPrefs;
use notchneik_core::hover::{HoverEvent, HoverFsm};
use notchneik_core::mascot::{can_rest, rest_wait, Mascot, RestBlockers, SLEEP_AFTER_S};
use notchneik_core::settings::{needs, RightClick, Settings};
use notchneik_core::shelf::PathInfo;
use notchneik_core::store::{load_json, save_json_atomic, LoadOutcome, Store};
use notchneik_core::sysnews::{quiet, ChargerWatch, NetNews, NetWatch, BRIGHTNESS_QUIET_S, RESUME_QUIET_S};
use notchneik_core::timeline::Timeline;
use notchneik_core::water::{self, ReminderQueue, WaterEntry};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::{self, Receiver};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Không được xuất bởi mô-đun WindowsAndMessaging của windows-rs 0.58.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CAPTURECHANGED_: u32 = 0x0215;

/// Bộ đếm của máy trạng thái hover (mở / đóng).
const TIMER_HOVER: usize = 1;
/// Thay đổi hiển thị kế tiếp (kế hoạch sau: HUD, đếm ngược).
const TIMER_WAKE: usize = 3;
/// Lưu dữ liệu có debounce.
const TIMER_SAVE: usize = 4;
/// Sang phút mới (đồng hồ).
const TIMER_MINUTE: usize = 6;
/// Thử gắn lại biểu tượng khay hệ thống.
pub const TIMER_TRAY: usize = 8;
/// Nhả thiết bị GPU sau một khoảng thời gian đóng và đứng yên.
const TIMER_GPU_IDLE: usize = 9;
/// `WM_WTSSESSION_CHANGE` và các thông báo khóa phiên (wtsapi32).
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
/// Thời gian nghỉ (đóng, không hoạt ảnh) trước khi nhả thiết bị GPU.
const GPU_IDLE_MS: u32 = 30_000;
/// Pomodoro: thời điểm kết thúc pha hoặc giây kế tiếp khi trang đang mở.
/// Chỉ tồn tại khi đồng hồ đang chạy.
const TIMER_POMODORO: usize = 10;
/// Đóng notch đã tự động mở khi kết thúc một pha (D47).
const TIMER_AUTO_CLOSE: usize = 11;
/// Thời gian notch mở khi kết thúc một pha.
const AUTO_OPEN_MS: u32 = 3_000;
/// Thời hạn của thông báo đang hiển thị (D52).
const TIMER_PEEK: usize = 12;
/// Kiểm tra lại các tệp đã kéo khỏi Shelf (1, 5, 20 và 60 s sau khi kéo,
/// `RECHECK_S`; D85).
const TIMER_SHELF_RECHECK: usize = 13;
/// HUD đang hiển thị hết hạn (D92).
const TIMER_HUD: usize = 14;
/// Vào chế độ nghỉ khi đến lúc (`schedule_rest`, D101).
const TIMER_REST: usize = 16;
/// Thay đổi tiếp theo của linh vật (`Mascot::next_change`, D101).
const TIMER_MASCOT: usize = 17;
/// Giới hạn khung hình cho linh vật: vẽ bằng phần mềm (O47).
const MASCOT_FPS: f64 = 30.0;
/// Kiểm tra lại toàn màn hình (`fullscreen_recheck_ms`, D93).
const TIMER_FULLSCREEN_RECHECK: usize = 18;
/// Lưu `settings.json` có debounce (O10).
const TIMER_SAVE_SETTINGS: usize = 19;
/// Khởi chạy các dịch vụ ngay sau khung hình đầu tiên (O41).
const TIMER_SERVICES: usize = 20;
/// Hết thời gian chờ đổi sắc độ sáng/tối của kính (D133): vẽ một khung hình.
const TIMER_GLASS_FLIP: usize = 21;
/// Kết thúc xem trước linh vật khi chọn trong Cài đặt.
const TIMER_MASCOT_PREVIEW: usize = 22;
const MASCOT_PREVIEW_MS: u32 = 4_000;
/// Phân biệt click đơn và click đúp vào khoảng trống khi notch đang mở.
const TIMER_EMPTY_CLICK: usize = 23;
const EMPTY_CLICK_MS: u32 = 240;
/// Tự động kiểm tra bản cập nhật mới sau khi khởi động (và lặp lại mỗi ngày 1 lần).
const TIMER_UPDATE_CHECK: usize = 24;
const UPDATE_CHECK_DELAY_MS: u32 = 10_000;
const UPDATE_CHECK_POLL_MS: u32 = 3_600_000;
const AUTO_CHECK_RETRY_S: i64 = 3600;
/// Chờ ngắn để DWM xóa khung hình Notch trước khi chụp toàn màn hình.
const TIMER_CAPTURE_DELAY: usize = 25;
const CAPTURE_DELAY_MS: u32 = 120;
/// Lập lịch đánh thức đúng mốc dòng lời bài hát tiếp theo trên Notch đóng (0% CPU giữa các câu).
const TIMER_LYRICS: usize = 26;
/// Kiểm tra định kỳ trường hợp mất `WM_MOUSELEAVE` sau `ReleaseCapture` / đổi mặt nạ hit.
const TIMER_LEAVE_CHECK: usize = 27;
const LEAVE_CHECK_MS: u32 = 200;
/// Tự động đóng notch sau 3 giây khi mở bằng cú nhấp chuột vào biểu tượng khay hệ thống.
const TIMER_TRAY_OPEN: usize = 28;
const TRAY_OPEN_MS: u32 = 3_000;
const SERVICES_DELAY_MS: u32 = 300;
/// Ngưỡng kích thước `data.json` để log gợi ý tách riêng lịch sử (O42).
const BIG_STORE: usize = 256 * 1024;
/// Khi thoát hoặc đăng xuất, thời gian chờ tối đa để lưu xong dữ liệu.
const SAVE_FLUSH: std::time::Duration = std::time::Duration::from_secs(3);
/// Xác nhận mất Internet (`NetWatch::due`, D95).
const TIMER_NET: usize = 15;
/// Thời lượng hiển thị một HUD; HUD cùng loại sẽ đặt lại thời gian (D92).
const HUD_S: f64 = 1.5;
/// Thời lượng một thông báo (uống nước hoặc "Time's up") nếu không chạm vào.
const PEEK_S: f64 = 20.0;
/// Thời lượng một thông báo hệ thống (spec thông báo và HUD, 5.1; D91).
const SYSTEM_PEEK_S: f64 = 2.5;
/// Thời gian tối thiểu còn lại sau khi di con trỏ ra khỏi thông báo.
const PEEK_LEAVE_S: f64 = 3.0;

/// Lò xo mở rộng vượt ngưỡng 3 %; bề mặt cửa sổ chừa sẵn 5 %.
const OVERSHOOT: f32 = 1.05;
/// Tần suất cập nhật mặt nạ nhấp chuột khi notch di chuyển (vì vô hình nên
/// có thể chậm sau viền một hai khung hình).
const MASK_INTERVAL: f64 = 1.0 / 30.0;
/// Thời gian nội dung cũ biến mất (giây).
const OUTGOING_FADE: f64 = 0.14;
/// Con trỏ quay lại notch rất nhanh sau khi rời đi (trong lúc vẫn đang thu
/// nhỏ) thì mở lại ngay lập tức.
const REOPEN_S: f64 = 0.3;
/// Độ phình của notch đóng (rộng, cao, bo góc) khi con trỏ nằm phía trên.
const HOVER_LIFT: (f32, f32, f32) = (12.0, 4.0, 2.0);
/// Nội dung đi vào bắt đầu ở tỉ lệ này và cao hơn ngần này dp, rồi hạ dần
/// từ mép trên khi xuất hiện.
const CONTENT_SCALE_FROM: f32 = 0.94;
const CONTENT_DROP: f32 = 6.0;
/// Tỉ lệ tối thiểu mà nội dung thoát ra co lại khi viền thu hẹp.
const GHOST_MIN_SCALE: f32 = 0.6;

/// Phần còn lại của nội dung thoát ra sau `age` giây mờ dần
/// (dùng smoothstep: giữ nhẹ rồi mới biến mất).
fn outgoing_left(age: f64) -> f32 {
    let t = ((age / OUTGOING_FADE) as f32).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Các thông điệp gửi tới trong lúc app đang được mượn (một vòng lặp thông
    /// điệp lồng nhau chạy trong handler). Sẽ gửi lại ngay khi trả app.
    static MISSED: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
    /// Đã lỡ một WM_APP_FRAME: kích hoạt lại đồng hồ khung hình.
    static FRAME_MISSED: Cell<bool> = const { Cell::new(false) };
}

/// Tác vụ modal phải chạy khi App không bị mượn (có bơm thông điệp).
pub enum Deferred {
    Menu(POINT),
    /// Kéo các thẻ này ra khỏi Shelf bằng `DoDragDrop` (D85).
    DragOut(Vec<u64>),
    /// Kéo một đoạn văn bản thuần (`CF_UNICODETEXT`) ra ngoài bằng `DoDragDrop`.
    DragOutText(String),
    /// Kéo ảnh đa định dạng (`CF_HDROP`, `PNG`, `CF_DIB`) từ bộ nhớ tạm ra ngoài.
    DragOutImage {
        path: String,
        png: Vec<u8>,
    },
}

/// Hoạt ảnh trượt/biến hình mượt của ảnh bìa giữa notch đóng và trang Nhạc.
#[derive(Clone, Debug)]
struct ArtMorph {
    from_rect: Rect,
    from_radius: f32,
    started_at: f64,
    opening: bool,
    from_music: bool,
}

const ART_MORPH_S: f64 = 0.34;

pub fn main_entry() -> i32 {
    match run() {
        Ok(code) => code,
        Err(e) => {
            perror!("fatal: {e}");
            3
        }
    }
}

fn run() -> Result<i32> {
    window::register_classes(
        island_wndproc,
        helper_wndproc,
        settings_wndproc,
        capture_wndproc,
        musichub_wndproc,
        yt_login_wndproc,
        sp_login_wndproc,
    )?;
    let hwnd = window::create_island_window()?;
    let helper = window::create_helper_window()?;
    // Khóa và mở khóa phiên được gửi tới cửa sổ phụ (dùng cho kính, D116).
    unsafe {
        let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
            helper,
            windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
        );
    }
    pinfo!("windows created");

    let (raw_settings, s_out): (Settings, _) = load_json(&paths::settings_path());
    if let Some(m) = s_out.message() {
        pwarn!("settings: {m}");
    }
    let settings = raw_settings.clone().sanitized();
    // Ngôn ngữ phải áp dụng trước khi vẽ gì hay tạo menu (D147).
    crate::language::apply(settings.language_chosen, settings.language);
    // Tệp của phiên bản mới hơn chỉ đọc chứ không ghi đè: ghi đè sẽ làm mất
    // các trường mà phiên bản này chưa biết.
    let settings_writable = s_out.writable() && !raw_settings.from_a_newer_version();
    if raw_settings.from_a_newer_version() {
        pwarn!(
            "settings.json is from a newer version (v{}); using it read-only",
            raw_settings.settings_version
        );
    }
    // Ghi tệp mới tạo hoặc các giá trị đã chuẩn hóa để quá trình di trú chỉ
    // chạy một lần rồi lưu lại.
    if s_out == LoadOutcome::Missing || (settings != raw_settings && settings_writable) {
        if let Err(e) = save_json_atomic(&paths::settings_path(), &settings) {
            pwarn!("saving settings failed: {e}");
        }
    }
    let (raw_store, d_out): (Store, _) = load_json(&paths::store_path());
    if let Some(m) = d_out.message() {
        pwarn!("data: {m}");
    }
    // Giống phần cài đặt: tệp mới hơn chỉ dùng để đọc, không ghi đè.
    let store_writable = d_out.writable() && !raw_store.from_a_newer_version();
    if raw_store.from_a_newer_version() {
        pwarn!("data.json is from a newer version (v{}); using it read-only", raw_store.version);
    }
    let store = raw_store.migrated();

    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, SendHwnd::new(hwnd));
    let first_run = s_out == LoadOutcome::Missing;
    let app = App::new(
        hwnd,
        helper,
        sink,
        rx,
        settings,
        store,
        settings_writable,
        store_writable,
        first_run,
    )?;
    APP.with(|c| *c.borrow_mut() = Some(app));
    with_app(|app| app.start());
    // Sau khi đã đặt app vào chỗ: drop target truy vấn nó qua `with_app`.
    if let Err(e) = dragdrop::register(hwnd) {
        pwarn!("drop target failed ({e}); the Shelf only takes items from the page");
    }
    pinfo!("started; entering message loop");

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let code = APP.with(|c| c.borrow_mut().take().map(|mut a| a.shutdown()).unwrap_or(0));
    Ok(code)
}

/// Thực thi `f` với app nếu hiện chưa bị mượn (chống gọi đệ quy lồng nhau).
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let (r, hwnd) = APP.with(|c| match c.try_borrow_mut() {
        Ok(mut g) => match g.as_mut() {
            Some(app) => {
                let r = f(app);
                if FRAME_MISSED.with(|m| m.replace(false)) {
                    app.clock.frame_handled();
                    app.request_frame();
                }
                (Some(r), Some(app.hwnd))
            }
            None => (None, None),
        },
        Err(_) => (None, None),
    });
    if let Some(hwnd) = hwnd {
        let missed = MISSED.with(|m| std::mem::take(&mut *m.borrow_mut()));
        for (msg, wp, lp) in missed {
            unsafe {
                let _ = PostMessageW(hwnd, msg, wp, lp);
            }
        }
    }
    r
}

/// Đọc `clipboard.json` cùng các ảnh PNG đã lưu (D142). Nếu tệp hỏng hoặc ảnh
/// bị mất trên đĩa thì mục đó sẽ được bỏ qua gọn gàng.
fn load_clips_with_images() -> (
    notchneik_core::cliphist::ClipHistory,
    std::collections::HashMap<u64, state::ClipImageData>,
) {
    let (mut h, out): (notchneik_core::cliphist::ClipHistory, _) = load_json(&paths::clipboard_path());
    if let Some(m) = out.message() {
        pwarn!("clipboard: {m}");
    }
    h.sanitize();
    let img_dir = paths::clip_images_dir();
    let mut images = std::collections::HashMap::new();
    h.items.retain(|c| {
        if !c.is_image() {
            return true;
        }
        let path = img_dir.join(format!("{}.png", c.id));
        let Ok(png) = std::fs::read(&path) else {
            return false;
        };
        let Some(rgba) = services::clipboard::decode_clip_png(&png) else {
            return false;
        };
        let thumb = services::clipboard::make_clip_thumbnail(&rgba);
        images.insert(c.id, state::ClipImageData { png, thumb });
        true
    });
    (h, images)
}

/// Ghi nhớ một thông điệp không thể xử lý lúc đó vì app đang được mượn.
fn note_missed(msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    match msg {
        WM_APP_FRAME => {
            FRAME_MISSED.with(|f| f.set(true));
            true
        }
        WM_APP_EVENT | WM_MOUSELEAVE | WM_TIMER | WM_LBUTTONUP | WM_APP_TRAY | WM_APP_APPBAR | WM_APP_GPU_READY => {
            MISSED.with(|m| {
                let mut v = m.borrow_mut();
                if v.len() < 64 && !(msg != WM_TIMER && v.iter().any(|x| x.0 == msg && x.1 == wp)) {
                    v.push((msg, wp, lp));
                }
            });
            true
        }
        _ => false,
    }
}

unsafe extern "system" fn island_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| app.handle_island(msg, wp, lp, &mut deferred));
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if note_missed(msg, wp, lp) => LRESULT(0),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn helper_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| app.handle_helper(msg, wp, lp, &mut deferred));
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if matches!(msg, WM_APP_TRAY | WM_APP_APPBAR) => {
            let _ = note_missed(msg, wp, lp);
            LRESULT(0)
        }
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Cửa sổ cài đặt: thông điệp của nó đi vào `App::handle_settings` (D106).
unsafe extern "system" fn settings_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::settings_window::SettingsWindow::pre_wndproc(hwnd, msg, wp, lp) {
        return r;
    }
    match with_app(|app| app.handle_settings(msg, wp, lp)) {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Cửa sổ overlay trình chỉnh sửa ảnh chụp màn hình.
unsafe extern "system" fn capture_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match with_app(|app| app.handle_capture(msg, wp, lp)) {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Cửa sổ độc lập Music Hub (WebView2).
unsafe extern "system" fn musichub_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::musichub_window::MusicHubWindow::pre_wndproc(hwnd, msg, wp, lp) {
        return r;
    }
    match with_app(|app| app.handle_musichub(hwnd, msg, wp, lp)) {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Cửa sổ đăng nhập YouTube Music (WebView2).
unsafe extern "system" fn yt_login_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match with_app(|app| app.handle_yt_login(hwnd, msg, wp, lp)) {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Cửa sổ đăng nhập Spotify (WebView2).
unsafe extern "system" fn sp_login_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match with_app(|app| app.handle_sp_login(hwnd, msg, wp, lp)) {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn run_deferred(d: Deferred) {
    match d {
        Deferred::DragOut(ids) => {
            let Some(paths) = with_app(|app| app.begin_drag_out(&ids)).flatten() else {
                return;
            };
            let outcome = dragdrop::drag_out(&paths).unwrap_or_else(|e| {
                pwarn!("shelf: drag out failed: {e}");
                dragdrop::DragOutcome::default()
            });
            with_app(|app| app.end_drag_out(&ids, &outcome));
        }
        Deferred::DragOutText(text) => {
            let Some(was_pinned) = with_app(|app| app.begin_drag_out_input()).flatten() else {
                return;
            };
            match dragdrop::drag_out_text(&text) {
                Ok(true) => pinfo!("clipboard: dragged out text"),
                Ok(false) => pinfo!("clipboard: text drag out cancelled"),
                Err(e) => pwarn!("clipboard: text drag out failed: {e}"),
            }
            with_app(|app| app.end_drag_out_input(was_pinned));
        }
        Deferred::DragOutImage { path, png } => {
            let Some((hwnd, was_pinned)) = with_app(|app| app.begin_drag_out_input().map(|p| (app.hwnd, p))).flatten() else {
                return;
            };
            match dragdrop::drag_out_image(hwnd, &path, &png) {
                Ok(true) => pinfo!("clipboard: dragged out image"),
                Ok(false) => pinfo!("clipboard: image drag out cancelled"),
                Err(e) => pwarn!("clipboard: image drag out failed: {e}"),
            }
            with_app(|app| app.end_drag_out_input(was_pinned));
        }
        Deferred::Menu(pt) => {
            let Some((helper, items)) = with_app(|app| {
                (
                    app.helper,
                    tray::menu_items(&app.st.settings, app.st.autostart, app.st.recording.active),
                )
            }) else {
                return;
            };
            let cmd = tray::show_menu(helper, pt, &items);
            with_app(|app| {
                if let Some(cmd) = cmd {
                    app.on_menu(cmd);
                }
                app.request_frame();
            });
        }
    }
}

/// Cửa sổ notch: vị trí và kích thước theo pixel màn hình.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Surface {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

pub struct App {
    hwnd: HWND,
    helper: HWND,
    gfx: Gfx,
    pub st: AppState,
    island: Island,
    mode: Mode,
    input: Input,
    hits: Vec<Hit>,
    /// Con trỏ đang nằm trên phần bắt chuột của cửa sổ.
    hovering: bool,
    /// `TIMER_LEAVE_CHECK` đang bật (chỉ khi `expanded && hovering`).
    leave_check_armed: bool,
    /// Lần gần nhất kiểm tra vị trí con trỏ trong vòng lặp khung hình (chống bỏ đói `WM_TIMER`).
    last_leave_check: f64,
    hover: HoverFsm,
    expanded: bool,
    /// Bảng kế hoạch đang mở (`Mode::Planner`).
    planner_open: bool,
    /// Trang xem thời tiết chi tiết đang mở (`Mode::Weather`).
    weather_open: bool,
    /// Bảng điều khiển nhanh đang mở (`Mode::Panel`) và luồng đọc hệ thống đi kèm.
    panel_open: Option<notchneik_core::panels::PanelKind>,
    panel_service: Option<services::panels::PanelService>,
    /// Cửa sổ giữ kích thước bảng kế hoạch: từ lúc mở cho đến khi đường viền
    /// đứng yên sau khi đóng (D62).
    big_surface: bool,
    text_focus: bool,
    /// Con trỏ văn bản của ô đang chọn ở khung hình cuối (dp), dùng cho IME.
    ime_caret: Option<Rect>,
    prev_foreground: HWND,
    monitor: MonitorInfo,
    clock: FrameClock,
    /// Khung hình trước đó có chuyển động thật (viền, hoạt ảnh, lệnh).
    last_motion: bool,
    /// `TIMER_GPU_IDLE` đã được đặt.
    gpu_idle_armed: bool,
    /// Mức âm lượng gần nhất đã ghi vào log.
    volume_logged: f32,
    /// Thông báo đang hiển thị khi notch đóng và thời điểm hết hạn (`clock::mono`).
    peek: Option<PeekKind>,
    peek_until: f64,
    /// Các lời nhắc uống nước đang chờ notch đóng (D52).
    water_queue: ReminderQueue,
    /// Các thông báo "Time's up" đang chờ tới lượt (D75).
    task_alerts: TaskAlerts,
    /// Lời nhắc uống nước gần nhất (để không lặp lại, D46).
    last_water_reminder: Option<LocalDateTime>,
    sink: EventSink,
    /// Các luồng dịch vụ (media, âm lượng, lời bài hát); được giải phóng trong `shutdown`.
    services: Option<services::Services>,
    rx: Receiver<AppEvent>,
    /// Thời điểm hoạt ảnh của khung hình trước (vblank mà nó đã hiển thị).
    last_frame_t: f64,
    surface: Surface,
    /// Tâm của bề mặt theo dp (nơi notch treo xuống).
    cx: f32,
    /// Vùng pixel trên canvas đã vẽ ở khung hình trước (khung hình sau sẽ xóa).
    prev_canvas_px: Option<RECT>,
    /// Renderer GPU: mặt nạ nhấp chuột cuối cùng đã gửi cho cửa sổ và thời điểm gửi.
    mask: Option<(HitMask, f64)>,
    shown: bool,
    exit_code: i32,
    /// Cài đặt ở lần ghi ra tệp gần nhất (để phát hiện thay đổi).
    saved_settings: Settings,
    /// False nếu tệp tồn tại nhưng không đọc được: không bao giờ ghi đè lên nó.
    settings_writable: bool,
    store_writable: bool,
    /// Mã băm của lần ghi `data.json` gần nhất: lưu lại cùng byte thì không
    /// chạm vào ổ đĩa (O16).
    saved_store_hash: Option<u64>,
    /// Ghi `data.json` và `settings.json` trên một luồng ngắn (O15).
    saver: Saver,
    /// Cửa sổ phụ có đang lắng nghe `WM_CLIPBOARDUPDATE` hay không (D142).
    clip_listening: bool,
    /// Đã ghi log cảnh báo `data.json` lớn hay chưa (O42).
    big_store_logged: bool,
    /// Thời điểm `TIMER_POMODORO` đã đặt sẽ kích hoạt (đồng hồ tường), để tránh
    /// đặt lại ở mỗi khung hình (O32).
    pomodoro_due: Option<f64>,
    /// Thời điểm Unix gần nhất đã thử tự động kiểm tra cập nhật (tránh gọi lại liên tục khi mất mạng).
    last_auto_update_attempt: Option<i64>,
    /// Cú nhấn hiện tại bắt đầu như nhấp đúp (lần nhấp của nó sẽ bị bỏ qua).
    dbl_press: bool,
    /// Cú nhấn ngoài ô nhập đã xóa con trỏ: chỉ trả bàn phím về cửa sổ khác khi
    /// kết thúc cú nhấp, không phải lúc nhấn xuống (D79).
    blur_on_release: bool,
    /// Thông báo đang được giữ lại vì con trỏ đứng yên vẫn nằm bên trên (D78).
    peek_held: bool,
    /// Vị trí con trỏ khi thông báo trước kết thúc: một `WM_MOUSEMOVE` tại đúng
    /// điểm đó không phải là di chuyển thực sự (D78).
    peek_end_at: Option<Point>,
    /// Trang Shelf có đang hiển thị ở khung hình trước hay không (khi bắt đầu
    /// hiển thị sẽ kiểm tra các đường dẫn của nó, D84).
    shelf_visible: bool,
    /// Tác vụ modal do lệnh khung hình yêu cầu; xuất ra cùng `WM_APP_FRAME`.
    pending_deferred: Vec<Deferred>,
    /// Các thẻ đã kéo ra đang được theo dõi: nếu tệp không còn ở đường dẫn cũ
    /// (đích đã di chuyển nó), xóa khỏi Shelf (D85). Chỉ giữ trong bộ nhớ.
    moved_watch: Vec<u64>,
    /// Thời điểm kết thúc lần kéo ra ngoài gần nhất (`clock::mono`).
    drag_out_at: f64,
    /// Surrogate cao đang chờ từ WM_CHAR.
    high_surrogate: Option<u16>,
    /// Nội dung của chế độ trước, đang mờ dần trong lúc viền đổi hình:
    /// (chế độ, thời điểm bắt đầu, hình học của nó, độ mờ xuất phát).
    outgoing: Option<(Mode, f64, Geom, f32)>,
    /// Thời điểm con trỏ rời khỏi làm đóng notch gần nhất.
    left_at: f64,
    tray: Option<Tray>,
    tray_retries: u32,
    taskbar_created_msg: u32,
    /// Lần khởi chạy đầu tiên với tệp cài đặt này: khóa Run được đặt theo đúng cấu hình.
    first_run: bool,
    /// Một cửa sổ toàn màn hình đang che phủ màn hình của notch (D93).
    fullscreen: bool,
    /// Phiên đang bị khóa (màn hình khóa): dừng hiệu ứng kính (D116).
    locked: bool,
    /// HUD đang hiện khi notch đóng (D92).
    hud: Option<HudKind>,
    /// Cửa sổ cài đặt, khi đang mở (D106).
    settings_win: Option<crate::settings_window::SettingsWindow>,
    /// Dịch vụ phát nhạc nội bộ & thư viện Music Hub (khởi tạo lười lần đầu khi người dùng mở Music Hub).
    musichub: Option<services::musichub::MusicHubService>,
    /// Cửa sổ giao diện WebView2 của Music Hub (ẩn để giữ ấm, giải phóng khi thoát app).
    musichub_win: Option<crate::musichub_window::MusicHubWindow>,
    /// Cửa sổ WebView2 đăng nhập tài khoản YouTube Music.
    yt_login_win: Option<crate::musichub_window::yt_auth::YtLoginWindow>,
    /// Cửa sổ WebView2 đăng nhập tài khoản Spotify.
    sp_login_win: Option<crate::musichub_window::sp_auth::SpLoginWindow>,
    /// Giao diện tối/sáng gần nhất của Music Hub.
    musichub_dark: bool,
    /// `true` khi thanh Notch đang hiển thị phiên phát nội bộ của Music Hub thay vì GSMTC bên ngoài.
    hub_owns_media: bool,
    /// Music Hub đang tải luồng phát cho bài mới (giữ quyền ưu tiên trên Notch).
    hub_loading: bool,
    /// Video ID YouTube hiện tại của Music Hub (phục vụ SponsorBlock & chuẩn hóa lời bài hát).
    hub_video_id: Option<String>,
    /// Bản lưu phiên GSMTC bên ngoài gần nhất để khôi phục khi Music Hub dừng.
    ext_media: Option<state::MediaSession>,
    /// Bản lưu phiên phát nội bộ gần nhất của Music Hub.
    hub_media: Option<state::MediaSession>,
    /// Cửa sổ overlay trình chỉnh sửa ảnh chụp màn hình.
    capture_win: Option<crate::capture_window::CaptureWindow>,
    /// Có cần hiện lại Notch sau khi chụp/đóng trình chỉnh sửa hay không.
    capture_restore_notch: bool,
    /// Tùy chỉnh kính đang được kéo trong Cài đặt, chưa lưu: notch sẽ vẽ theo
    /// các giá trị này (D133).
    glass_preview: Option<GlassPrefs>,
    /// Lớp kính gần nhất đã vẽ có nền sáng: dùng mực tối, kể cả lúc đang đóng băng (D133).
    glass_dark_ink: bool,
    /// Theo dõi toàn màn hình và cửa sổ nền trước (D93, D94); None nếu
    /// `hide_fullscreen` đang tắt hoặc khởi chạy thất bại.
    fullscreen_watch: Option<services::fullscreen::FullscreenWatcher>,
    /// Một pha Pomodoro đã kết thúc lúc toàn màn hình: phát chuông và mở khi thoát (D93).
    pomodoro_pending: bool,
    /// Đếm ngược tự do kết thúc lúc toàn màn hình: báo khi thoát toàn màn hình.
    timer_pending: bool,
    /// Số lần đã kiểm tra lại toàn màn hình kể từ khi notch bị ẩn (D93).
    fullscreen_rechecks: u32,
    /// Theo dõi bộ sạc, chỉ báo khi thay đổi (D89).
    charger: ChargerWatch,
    /// Theo dõi Internet, với thời gian chờ xác nhận 3 s (D89, D95).
    net: NetWatch,
    /// Mạng Wi-Fi đã biết gần nhất, dùng cho thông báo "Back online" (D95).
    last_wifi: Option<String>,
    /// Độ sáng đã biết gần nhất (lần đầu lưu lại không hiện HUD, D97).
    brightness: Option<u8>,
    /// Trạng thái Caps Lock và bố cục bàn phím đã biết (D98).
    caps: Option<bool>,
    lang: Option<(String, String)>,
    /// Thời điểm thay đổi bộ sạc gần nhất (khoảng lặng cho độ sáng, D89).
    charger_changed_at: Option<f64>,
    /// Thời điểm máy tính thức dậy từ sleep gần nhất (D89).
    resumed_at: Option<f64>,
    /// Thời điểm ứng dụng khởi động (tránh bật pop-up cho thiết bị sẵn có lúc mở app).
    started_at: f64,
    /// `NOTCHNEIK_SIMULATE=1` khi khởi động: chấp nhận các sự kiện thử nghiệm (D90).
    simulate: bool,
    /// Lớp kính của kiểu Mờ và Lỏng: sao chép màn hình và loại trừ khỏi ảnh chụp (D113).
    glass: crate::glass::Glass,
    /// Số giây không thao tác để vào nghỉ và số giây nghỉ để ngủ (90 và 60;
    /// khi bật `simulate` dùng `NOTCHNEIK_REST_S` và `NOTCHNEIK_SLEEP_S`; D101).
    rest_after: f64,
    /// `NOTCHNEIK_REST_S` ghi đè cài đặt linh vật (chỉ dùng để thử nghiệm).
    rest_env: bool,
    sleep_after: f64,
    /// Đã ghi log `rest: asleep` trong lần nghỉ này hay chưa.
    asleep_logged: bool,
    /// Xem trước tạm thời trên notch khi chọn một linh vật trong Cài đặt.
    mascot_preview: bool,
    /// Máy chủ HTTP tạm thời cho LAN Drop trong Shelf.
    landrop: Option<services::landrop::LanDropServer>,
    /// Máy chủ IPC giao tiếp với tiến trình phụ chụp màn hình quyền Admin.
    capture_helper: Option<services::capture_helper::CaptureHelperHost>,
    /// Lần nhấn chuột trái hiện tại bắt đầu ở khoảng trống khi notch đang mở.
    empty_press: bool,
    /// Đang chờ hết thời gian nhận diện click đúp trước khi đóng notch (`clock::mono`).
    empty_click_due: Option<f64>,
    /// Đang chờ tự động đóng notch sau khi mở từ khay hệ thống (`clock::mono`).
    tray_open_due: Option<f64>,
    /// Trạng thái hoạt ảnh ảnh bìa bay giữa notch đóng và trang Nhạc.
    art_morph: Option<ArtMorph>,
    /// Kéo thả tự do cửa sổ Notch khi giữ phím Alt (`(start_cursor_px, orig_offset_x, orig_offset_y)`).
    drag_island: Option<(POINT, i32, i32)>,
    /// Phiên quay video MP4 màn hình đang chạy.
    recorder: Option<services::recorder::RecorderHandle>,
    /// Khung viền đỏ báo vùng đang quay (ẩn khỏi video bằng `WDA_EXCLUDEFROMCAPTURE`).
    record_border: Option<services::recorder::RecordBorderOverlay>,
    /// Vùng màn hình đang quay để bật/tắt khung đỏ trực tiếp khi đổi cài đặt.
    recording_region: Option<services::recorder::RecordRegion>,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        hwnd: HWND,
        helper: HWND,
        sink: EventSink,
        rx: Receiver<AppEvent>,
        settings: Settings,
        store: Store,
        settings_writable: bool,
        store_writable: bool,
        first_run: bool,
    ) -> Result<Self> {
        let monitor = window::pick_monitor(&settings.monitor);
        // Kích thước notch trong cài đặt nhân với hệ số tỉ lệ của màn hình.
        let gfx = Gfx::new(monitor.dpi as f32 * settings.scale, hwnd)?;
        let rest_after = settings.mascot_after_s as f64;
        let mut st = AppState::new(settings, store);
        if st.settings.keep_clipboard {
            let (clips, images) = load_clips_with_images();
            st.clips = clips;
            st.clip_images = images;
        }
        st.now = clock::mono();
        st.local = clock::local_now();
        let mode = Mode::Closed;
        let clock = FrameClock::start(SendHwnd::new(hwnd), monitor.handle);
        let saved_settings = st.settings.clone();
        let mut island = Island::new(geom_for_mode(&mode, &st, false));
        island.snap_floating(
            st.settings.shape == notchneik_core::settings::NotchShape::Floating,
            top_gap_for(&mode, &st),
        );
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        Ok(Self {
            hwnd,
            helper,
            gfx,
            st,
            island,
            mode,
            input: Input::default(),
            hits: Vec::new(),
            hovering: false,
            leave_check_armed: false,
            last_leave_check: 0.0,
            hover: HoverFsm::new(),
            expanded: false,
            planner_open: false,
            weather_open: false,
            panel_open: None,
            panel_service: None,
            big_surface: false,
            text_focus: false,
            ime_caret: None,
            prev_foreground: HWND::default(),
            monitor,
            clock,
            last_motion: false,
            gpu_idle_armed: false,
            volume_logged: -1.0,
            peek: None,
            peek_until: 0.0,
            water_queue: ReminderQueue::default(),
            task_alerts: TaskAlerts::default(),
            last_water_reminder: None,
            sink,
            services: None,
            rx,
            last_frame_t: 0.0,
            surface: Surface::default(),
            cx: 0.0,
            prev_canvas_px: None,
            mask: None,
            shown: false,
            exit_code: 0,
            saved_settings,
            settings_writable,
            store_writable,
            saved_store_hash: None,
            saver: Saver::default(),
            clip_listening: false,
            big_store_logged: false,
            pomodoro_due: None,
            last_auto_update_attempt: None,
            dbl_press: false,
            blur_on_release: false,
            peek_held: false,
            peek_end_at: None,
            shelf_visible: false,
            pending_deferred: Vec::new(),
            moved_watch: Vec::new(),
            drag_out_at: 0.0,
            high_surrogate: None,
            outgoing: None,
            left_at: f64::NEG_INFINITY,
            tray: None,
            tray_retries: 0,
            taskbar_created_msg,
            first_run,
            fullscreen: false,
            locked: false,
            hud: None,
            settings_win: None,
            musichub: None,
            musichub_win: None,
            yt_login_win: None,
            sp_login_win: None,
            musichub_dark: true,
            hub_owns_media: false,
            hub_loading: false,
            hub_video_id: None,
            ext_media: None,
            hub_media: None,
            capture_win: None,
            capture_restore_notch: false,
            glass_preview: None,
            glass_dark_ink: false,
            fullscreen_watch: None,
            pomodoro_pending: false,
            timer_pending: false,
            fullscreen_rechecks: 0,
            charger: ChargerWatch::default(),
            net: NetWatch::default(),
            last_wifi: None,
            brightness: None,
            caps: None,
            lang: None,
            charger_changed_at: None,
            resumed_at: None,
            started_at: clock::mono(),
            simulate: std::env::var("NOTCHNEIK_SIMULATE").is_ok_and(|v| v == "1"),
            glass: crate::glass::Glass::new(glass_capture_test(
                std::env::var("NOTCHNEIK_SIMULATE").ok().as_deref(),
                std::env::var("NOTCHNEIK_GLASS_CAPTURE").ok().as_deref(),
            )),
            rest_after,
            rest_env: false,
            sleep_after: SLEEP_AFTER_S,
            asleep_logged: false,
            mascot_preview: false,
            landrop: None,
            capture_helper: None,
            empty_press: false,
            empty_click_due: None,
            tray_open_due: None,
            art_morph: None,
            drag_island: None,
            recorder: None,
            record_border: None,
            recording_region: None,
        })
    }

    pub(super) fn start(&mut self) {
        self.layout_surface();
        self.st.power = services::power::query();
        // Giá trị đầu tiên lưu lại không thông báo (D89).
        self.charger.update(self.st.power.has_battery, self.st.power.ac_online);
        services::power::register(self.helper);
        if self.simulate {
            pinfo!("sim: test events accepted (NOTCHNEIK_SIMULATE)");
            let secs = |var: &str| std::env::var(var).ok().and_then(|v| v.parse::<f64>().ok()).filter(|s| *s > 0.0);
            self.rest_env = secs("NOTCHNEIK_REST_S").is_some();
            self.rest_after = secs("NOTCHNEIK_REST_S").unwrap_or(self.st.settings.mascot_after_s as f64);
            self.sleep_after = secs("NOTCHNEIK_SLEEP_S").unwrap_or(SLEEP_AFTER_S);
        }
        if self.st.settings.hide_in_capture {
            window::hide_in_capture(self.hwnd, true);
        }
        if self.st.settings.hide_fullscreen {
            match services::fullscreen::FullscreenWatcher::start(self.helper, self.sink.clone()) {
                Ok(w) => self.fullscreen_watch = Some(w),
                Err(e) => pwarn!("fullscreen: service not started ({e})"),
            }
        }
        // Chỉ khởi chạy các dịch vụ sau khi khung hình đầu tiên đã xong (O41):
        // việc tạo chúng (COM, WinRT, các luồng) không tranh chấp với nó.
        unsafe {
            SetTimer(self.hwnd, TIMER_SERVICES, SERVICES_DELAY_MS, None);
            SetTimer(self.hwnd, TIMER_UPDATE_CHECK, UPDATE_CHECK_DELAY_MS, None);
        }
        services::hotkey::install(
            self.sink.clone(),
            self.st.settings.capture.hotkey_capture.clone(),
            self.st.settings.capture.hotkey_with_notch.clone(),
        );
        if self.st.settings.capture.admin_helper {
            self.start_capture_helper_host();
            if notchneik_core::settings::should_prompt_admin_helper(self.simulate, &self.st.settings.capture) {
                self.st.capture_helper_state = services::capture_helper::CaptureHelperState::Busy;
                services::capture_helper::setup_first_run_async(self.sink.clone());
            }
        }
        self.hover.set_open_delay(self.st.settings.hover.open_delay_s());
        self.try_add_tray();
        // `notchneik.exe --settings` khi chưa có tiến trình khác: khởi chạy và mở Cài đặt
        // (nếu đã có tiến trình khác, lệnh sẽ gửi sang đó; D141).
        self.sync_clip_listener();
        if std::env::args().skip(1).any(|a| a == "--settings") {
            self.open_settings();
        }
        // Lần đầu tiên, khóa Run được đặt theo đúng cấu hình (mặc định bật);
        // các lần sau chỉ đọc lại, phòng trường hợp bị đổi từ bên ngoài.
        autostart::report(self.sink.clone(), self.first_run.then_some(self.st.settings.autostart));
        services::calendars::init(self.sink.clone(), self.simulate);
        self.schedule_minute_timer();
        // "Bắt đầu cùng NotchNeik" (D126): NotchNeik khởi chạy cùng Windows, nên
        // lúc đó coi như người dùng vừa ngồi vào máy.
        if launch_starts_pomodoro(&self.st.settings) {
            self.st.pomodoro.start(clock::wall());
            pinfo!("pomodoro: started at launch");
        }
        // Kiểm tra công việc trước: nếu đến hạn cùng lúc, nhắc uống nước phải chờ (D75).
        self.check_tasks();
        self.check_water();
        self.schedule_rest();
        self.request_frame();
    }

    /// Thêm biểu tượng khay hệ thống; Explorer có thể bận lúc đăng nhập nên thử
    /// lại vài lần.
    pub(super) fn try_add_tray(&mut self) {
        if self.tray.is_some() {
            return;
        }
        match Tray::add(self.helper) {
            Ok(t) => {
                self.tray = Some(t);
                self.tray_retries = 0;
            }
            Err(e) => {
                self.tray_retries += 1;
                if self.tray_retries <= 15 {
                    pwarn!("tray icon failed ({e}); retry {} in 2 s", self.tray_retries);
                    unsafe {
                        SetTimer(self.hwnd, TIMER_TRAY, 2000, None);
                    }
                } else {
                    pwarn!("tray icon failed ({e}); giving up");
                }
            }
        }
    }

    pub(super) fn on_menu(&mut self, cmd: tray::MenuCmd) {
        match cmd {
            tray::MenuCmd::Autostart(on) => {
                self.st.settings.autostart = on;
                self.st.cmd(Command::SetAutostart(on));
                self.st.cmd(Command::SaveSettings);
            }
            tray::MenuCmd::Mascot(on) => {
                pinfo!("tray: mascot {}", if on { "on" } else { "off" });
                self.st.settings.mascot = on;
                self.st.cmd(Command::SaveSettings);
                self.check_rest();
                self.request_frame();
            }
            tray::MenuCmd::Minimal(on) => self.set_minimal(on, "tray"),
            tray::MenuCmd::Capture => self.begin_capture(true),
            tray::MenuCmd::RecordVideo => self.start_record_fullscreen(),
            tray::MenuCmd::StopRecord => {
                if let Some(r) = &self.recorder {
                    r.stop();
                }
            }
            tray::MenuCmd::Settings => self.open_settings(),
            tray::MenuCmd::Exit => self.st.cmd(Command::Quit),
        }
        self.refresh_settings_window();
    }

    /// Bật hoặc tắt chế độ tối giản (từ khay hệ thống hoặc nhấp chuột phải,
    /// `from`). Khi bật lúc notch đang mở, đóng lại để thấy vạch tối giản.
    pub(super) fn set_minimal(&mut self, on: bool, from: &str) {
        pinfo!("{from}: minimal {}", if on { "on" } else { "off" });
        self.st.settings.minimal = on;
        self.st.cmd(Command::SaveSettings);
        if on && self.expanded {
            self.collapse();
        }
        self.check_rest();
        self.request_frame();
        self.refresh_settings_window();
    }

    /// Nhấp chuột phải lên notch theo `settings.right_click`.
    pub(super) fn on_right_click(&mut self) {
        match self.st.settings.right_click {
            RightClick::Minimal => self.set_minimal(!self.st.settings.minimal, "click"),
            RightClick::NextTab => {
                let next = self.st.page.next_on(&self.st.settings.pages);
                pinfo!("click: next tab ({})", next.key());
                self.set_page(next);
                if !self.expanded {
                    self.expand();
                } else {
                    self.request_frame();
                }
            }
        }
    }

    pub(super) fn start_capture_helper_host(&mut self) {
        if self.capture_helper.is_some() {
            return;
        }
        match services::capture_helper::CaptureHelperHost::start(
            self.sink.clone(),
            self.st.settings.capture.hotkey_capture.clone(),
            self.st.settings.capture.hotkey_with_notch.clone(),
        ) {
            Ok(host) => {
                self.capture_helper = Some(host);
                self.st.capture_helper_state = services::capture_helper::CaptureHelperState::Waiting;
                pinfo!("capture_helper: host started, waiting for helper");
            }
            Err(e) => {
                pwarn!("capture_helper: failed to start host ({e})");
                self.st.capture_helper_state = services::capture_helper::CaptureHelperState::Off;
            }
        }
    }

    pub(super) fn shutdown(&mut self) -> i32 {
        self.record_border = None;
        self.recording_region = None;
        window::hide_in_recording(self.hwnd, false);
        dragdrop::revoke(self.hwnd);
        self.glass.stop(self.hwnd, &mut self.gfx);
        if let Some(host) = self.capture_helper.take() {
            host.stop();
        }
        // Trước khi hủy cửa sổ phụ: gỡ đăng ký AppBar và các hook.
        if let Some(w) = self.fullscreen_watch.take() {
            w.stop();
        }
        // Lưu những thứ không được phép mất trước (O27); dừng dịch vụ có thể chờ sau.
        self.save_now();
        self.save_settings_now();
        self.save_clips();
        self.saver.flush(SAVE_FLUSH);
        if self.clip_listening {
            services::clipboard::listen(self.helper, false);
        }
        if let Some(s) = self.landrop.take() {
            s.stop();
        }
        self.st.landrop = None;
        self.yt_login_win = None;
        self.sp_login_win = None;
        self.musichub_win = None;
        self.musichub = None;
        self.panel_service = None;
        self.services = None;
        if let Some(t) = self.tray.take() {
            t.remove();
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DestroyWindow(self.helper);
        }
        self.exit_code
    }

    /// Thoát vòng lặp thông điệp. Không bao giờ gọi DestroyWindow khi app đang
    /// được mượn: WM_DESTROY sẽ gọi đệ quy vào lại và làm kẹt.
    pub(super) fn quit(&mut self, code: i32) {
        self.exit_code = code;
        self.clock.set_active(false);
        unsafe { PostQuitMessage(code) };
    }

    pub fn request_frame(&mut self) {
        self.clock.set_active(true);
    }

    /// Đổi renderer sang `dpi` và định cỡ lại cửa sổ theo tỉ lệ đó.
    pub(super) fn set_dpi(&mut self, dpi: u32) {
        // Kích thước notch trong cài đặt nhân với hệ số tỉ lệ của màn hình.
        self.gfx.set_dpi(dpi as f32 * self.st.settings.scale);
        services::media::set_art_scale(self.gfx.scale());
        self.layout_surface();
    }

    /// Định cỡ và đặt vị trí cửa sổ cho kích thước notch lớn nhất có thể hiển
    /// thị: chế độ Lời bài hát, hoặc bảng kế hoạch khi đang mở hay đang thu nhỏ
    /// (`big_surface`, D62), cộng thêm độ nảy lò xo. Notch được vẽ căn giữa bên
    /// trong và luôn nằm cố định tại một vị trí trên màn hình. Được gọi đầu mỗi
    /// khung hình: nếu kích thước không đổi thì không làm gì.
    pub(super) fn layout_surface(&mut self) {
        let s = self.gfx.scale();
        let mon_w = self.monitor.rect.right - self.monitor.rect.left;
        let avail_h = (self.monitor.work.bottom - self.monitor.top()) as f32 / s;
        self.st.planner_size = planner_size(mon_w as f32 / s, avail_h);
        let max_page_h = pages::PAGE_H + pages::RECOGNIZE_EXTRA_H;
        let (bw, bh) = if self.big_surface {
            let (pw, ph) = self.st.planner_size;
            (pages::LYRICS_W.max(pw), max_page_h.max(ph))
        } else {
            (pages::LYRICS_W, max_page_h)
        };
        let (w, h) = surface_size(&self.island, bw, bh, s, mon_w);
        let floating = self.st.settings.shape == notchneik_core::settings::NotchShape::Floating;
        let ox_px = (self.st.settings.offset_x as f32 * s).round() as i32;
        let oy_px = (self.st.settings.offset_y as f32 * s).round() as i32;
        let (sx, sy) = notchneik_core::settings::compute_surface_origin(
            (
                self.monitor.rect.left,
                self.monitor.top(),
                self.monitor.rect.right,
                self.monitor.work.bottom,
            ),
            (w, h),
            self.st.settings.anchor,
            (ox_px, oy_px),
            floating,
        );
        let surface = Surface { x: sx, y: sy, w, h };
        if surface != self.surface {
            self.surface = surface;
            self.cx = w as f32 / 2.0 / s;
            self.prev_canvas_px = None;
            self.mask = None;
            if let Err(e) = self.gfx.set_surface(w, h) {
                pwarn!("window surface {w}x{h} failed: {e}");
            }
        }
    }

    /// Chỉ ghi cài đặt nếu có thay đổi và tệp có quyền ghi đè.
    /// Lưu `settings.json` sau nửa giây, gom một lần cho cả loạt thay đổi
    /// (bấm đếm liên tiếp, công tắc kích hoạt hoạt ảnh): không bao giờ ghi bên
    /// trong khung hình (O10, A18). Khi thoát hoặc đăng xuất thì lưu ngay lập
    /// tức bằng `save_settings_now`.
    /// Tự động kiểm tra bản cập nhật mới mỗi ngày 1 lần ở chế độ im lặng.
    pub(super) fn maybe_auto_check_update(&mut self) {
        use notchneik_core::updater::{auto_check_due, UpdateStatus};
        if self.simulate {
            return;
        }
        if matches!(
            self.st.update,
            UpdateStatus::Checking | UpdateStatus::Available(_) | UpdateStatus::Downloading { .. } | UpdateStatus::ReadyToInstall { .. }
        ) {
            return;
        }
        let now = clock::unix_now();
        if self
            .last_auto_update_attempt
            .is_some_and(|last| now >= last && now - last < AUTO_CHECK_RETRY_S)
        {
            return;
        }
        if !auto_check_due(services::updater::read_last_check(), now) {
            return;
        }
        self.last_auto_update_attempt = Some(now);
        services::updater::check_for_updates(self.sink.clone(), true);
    }

    /// Tự động kiểm tra bản cập nhật ở chế độ im lặng mỗi khi mở cửa sổ Cài đặt.
    pub(super) fn check_update_on_settings_open(&mut self) {
        use notchneik_core::updater::UpdateStatus;
        if self.simulate {
            return;
        }
        if matches!(
            self.st.update,
            UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::ReadyToInstall { .. }
        ) {
            return;
        }
        self.last_auto_update_attempt = Some(clock::unix_now());
        services::updater::check_for_updates(self.sink.clone(), true);
    }

    pub(super) fn save_settings(&mut self) {
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE_SETTINGS, 500, None);
        }
    }

    pub(super) fn save_settings_now(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_SAVE_SETTINGS);
        }
        let path = paths::settings_path();
        if self.st.settings == self.saved_settings && !self.saver.failed(&path) {
            return;
        }
        if !self.settings_writable {
            pwarn!("settings.json couldn't be read at start; not overwriting it");
            return;
        }
        // Có thụt lề vì người dùng có thể sửa tay. Do `saver` ghi ra đĩa (O15).
        match serde_json::to_vec_pretty(&self.st.settings) {
            Ok(bytes) => {
                self.saver.save(path, bytes);
                self.saved_settings = self.st.settings.clone();
            }
            Err(e) => pwarn!("saving settings failed: {e}"),
        }
    }

    /// Một phần của `store` vừa thay đổi: dựng lại khung nhìn công việc (O25) và
    /// hẹn lưu sau nửa giây.
    pub(super) fn store_changed(&mut self) {
        self.st.store_rev += 1;
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE, 500, None);
        }
    }

    pub(super) fn save_now(&mut self) {
        if !self.store_writable {
            pwarn!("data.json is read-only this session (unreadable or from a newer version); not overwriting it");
            return;
        }
        // Nén gọn (O17) và chỉ ghi nếu có thay đổi so với lần lưu trước (O16).
        let bytes = match serde_json::to_vec(&self.st.store) {
            Ok(b) => b,
            Err(e) => {
                pwarn!("saving data failed: {e}");
                return;
            }
        };
        let hash = fnv64(&bytes);
        let path = paths::store_path();
        if self.saved_store_hash == Some(hash) && !self.saver.failed(&path) {
            return;
        }
        if bytes.len() > BIG_STORE && !self.big_store_logged {
            // Khi vượt quá mức này, nên tách lịch sử công việc sang tệp riêng (O42, A11).
            self.big_store_logged = true;
            pinfo!(
                "data.json is {} KB; the task history could move to its own file",
                bytes.len() / 1024
            );
        }
        // Ghi ra đĩa trên luồng của `saver` (O15).
        self.saver.save(path, bytes);
        self.saved_store_hash = Some(hash);
    }

    pub(super) fn release_mouse(&mut self) {
        self.input.down = false;
        self.input.pressed_id = None;
        unsafe {
            let _ = ReleaseCapture();
        }
    }
}

mod commands;
mod frame;
mod helpers;
mod interaction;
mod messages;
#[cfg(test)]
mod tests;

use helpers::*;
