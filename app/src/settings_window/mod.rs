//! Cửa sổ cài đặt (đặc tả cài đặt, 5; D106): một cửa sổ Windows thông thường
//! mang phong cách iOS, vẽ bằng chính `Ui` của notch nhưng bằng phần mềm,
//! vào một DIB được sao chép trong `WM_PAINT`. Chỉ có một cửa sổ; đóng đi không để lại
//! gì (`Gfx` và cửa sổ được giải phóng theo). Tự theo chế độ sáng hoặc tối
//! của Windows. Không tự lưu gì: mỗi thay đổi đi ra từ `paint` dưới dạng
//! một bộ cài đặt mới để ứng dụng áp dụng (`App::apply_settings`).

mod controls;
mod sections;

use crate::gfx::{Gfx, TextStyle, Weight};
use crate::icons::Icon;
use crate::ui::{wid_n, CursorKind, Hit, Input, MouseButton, Ui};
use crate::window::{displays, Display, MonitorInfo, SETTINGS_CLASS};
use controls::{Ctl, CtlKey};
use notchneik_core::geom::{Color, Point, Rect};
use notchneik_core::settings::Settings;
use notchneik_core::settings_layout::clamp_scroll;
use notchneik_core::settings_theme::{colors, SettingsColors};
use notchneik_core::t;
use windows::core::{w, Result};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRoundRectRgn, DeleteObject, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, SetWindowRgn, HRGN,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Kích thước ban đầu và tối thiểu của cửa sổ (dp).
const SIZE: (f32, f32) = (900.0, 620.0);
const MIN: (f32, f32) = (700.0, 520.0);
/// Bán kính bo góc cửa sổ không viền đồng bộ với Music Hub (dp).
const CORNER_RADIUS_DP: f32 = 20.0;
/// Chiều rộng bảng điều hướng bên trái theo nhóm (dp).
const RAIL_W: f32 = 220.0;
/// Chiều cao thanh trên cùng cố định của bảng bên phải (dp).
pub(super) const TOP_BAR_H: f32 = 56.0;
/// Chiều rộng tối đa căn giữa của nội dung bên phải (dp).
const CONTENT_MAX_W: f32 = 660.0;
/// Khoảng cuộn xuống của bảng sau mỗi bước con lăn (dp).
const WHEEL_STEP: f32 = 42.0;
/// Bộ đếm thời gian cho các hoạt ảnh (công tắc, chuyển mục).
const TIMER_ANIM: usize = 1;
/// `DWMWA_USE_IMMERSIVE_DARK_MODE`: thanh tiêu đề tối.
const DWMWA_DARK: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
/// Không được windows-rs 0.58 xuất ra.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Các mục ở cột bên trái (đặc tả cài đặt, 5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Appearance,
    Widgets,
    Notices,
    /// Pin của các thiết bị (đặc tả thiết bị, 6.3).
    Devices,
    Mascot,
    Music,
    Pomodoro,
    Water,
    Todo,
    Capture,
    About,
}

impl Section {
    pub const ALL: [Section; 12] = [
        Section::General,
        Section::Appearance,
        Section::Widgets,
        Section::Notices,
        Section::Devices,
        Section::Mascot,
        Section::Music,
        Section::Pomodoro,
        Section::Water,
        Section::Todo,
        Section::Capture,
        Section::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::General => t!("General", "Chung"),
            Section::Appearance => t!("Appearance", "Giao diện"),
            Section::Widgets => t!("Widgets & Lunar", "Tiện ích & Lịch Âm"),
            Section::Notices => t!("Notifications and HUD", "Thông báo và HUD"),
            Section::Devices => t!("Devices", "Thiết bị"),
            Section::Mascot => t!("Mascot", "Linh vật"),
            Section::Music => t!("Music & video", "Nhạc & video"),
            Section::Pomodoro => "Pomodoro",
            Section::Water => t!("Water", "Uống nước"),
            Section::Todo => t!("Tasks", "Công việc"),
            Section::Capture => t!("Screen Capture & Record", "Quay/Chụp màn hình"),
            Section::About => t!("About", "Giới thiệu"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Section::General => Icon::Gear,
            Section::Appearance => Icon::Palette,
            Section::Widgets => Icon::Cloud,
            Section::Notices => Icon::Bell,
            Section::Devices => Icon::Battery,
            Section::Mascot => Icon::Face,
            Section::Music => Icon::Music,
            Section::Pomodoro => Icon::Timer,
            Section::Water => Icon::Drop,
            Section::Todo => Icon::ListChecks,
            Section::Capture => Icon::Camera,
            Section::About => Icon::Info,
        }
    }
}

pub fn windows_dark(simulate: bool) -> bool {
    if simulate {
        match std::env::var("NOTCHNEIK_THEME").as_deref() {
            Ok("dark") => return true,
            Ok("light") => return false,
            _ => {}
        }
    }
    let mut value = 1u32;
    let mut size = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    ok.is_ok() && value == 0
}

/// Hành động một lần do cửa sổ Cài đặt yêu cầu ứng dụng thực thi.
#[derive(Clone, Debug)]
pub enum SettingsAction {
    CheckUpdate,
    FetchReleaseNotes,
    InstallUpdate(notchneik_core::updater::ReleaseInfo),
    StartCaptureNow,
    SetHotkeyRecording(bool),
    SetCaptureAdminHelper(bool),
    DownloadOcrPack(crate::services::ocr::OcrLangPack),
    DeleteOcrPack(crate::services::ocr::OcrLangPack),
    PickRecordFolder,
    PickLanDropFolder,
    RefreshWeather,
    RefreshDevices,
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    gfx: Gfx,
    input: Input,
    hits: Vec<Hit>,
    section: Section,
    dark: bool,
    simulate: bool,
    tracking: bool,
    ctl: Ctl,
    /// Các cài đặt tạm thời từ lần vẽ cuối (D133).
    preview: Option<Settings>,
    /// Khoảng đã cuộn của bảng bên phải (dp).
    scroll: f32,
    /// Chiều cao nội dung của mục ở khung hình cuối: con lăn được
    /// giới hạn theo giá trị này trước khi vẽ (D117).
    content_h: f32,
    /// Các màn hình đang kết nối (được đọc lại khi có `WM_DISPLAYCHANGE`).
    displays: Vec<Display>,
    /// Các thiết bị có pin mà ứng dụng đang thấy (`set_devices`).
    devices: Vec<notchneik_core::devices::Device>,
    /// Tiêu điểm bàn phím vừa di chuyển: bảng sẽ cuộn tới vị trí đó.
    focus_moved: bool,
    /// Đang dùng bàn phím: khi tiêu điểm ở danh sách mục, mục được
    /// chọn sẽ có viền sáng. Một cú nhấp chuột sẽ bỏ viền này.
    keyboard: bool,
    /// Trạng thái cập nhật từ GitHub hiện tại.
    update: notchneik_core::updater::UpdateStatus,
    /// Danh sách ghi chú phát hành tải từ GitHub Releases và trạng thái hiển thị/cuộn của thẻ.
    release_notes: notchneik_core::updater::ReleaseNotesState,
    release_view: sections::ReleaseNotesView,
    /// Hành động vừa được nhấn trong lần vẽ gần nhất.
    action: Option<SettingsAction>,
    /// Tiến trình tải mô hình OCR hiện tại.
    ocr_download: Option<crate::services::ocr::OcrDownloadProgress>,
    /// Trạng thái tiến trình phụ chụp màn hình quyền Admin.
    capture_helper_state: crate::services::capture_helper::CaptureHelperState,
    /// Khe phím tắt đang ghi (`None` = không ghi, `Some(0)` = ẩn Notch, `Some(1)` = kèm Notch).
    recording_hotkey: Option<u8>,
    /// Tổ hợp phím vừa được ghi từ bàn phím hoặc hook PrtSc.
    recorded_hotkey: Option<(u8, String)>,
    /// Chuỗi tìm kiếm nhanh (`Ctrl + F`).
    search: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WinCmd {
    None,
    Minimize,
    ToggleMax,
    Close,
}

impl SettingsWindow {
    /// Tạo cửa sổ không viền bo góc 20 dp căn giữa trên màn hình của notch.
    pub fn open(monitor: &MonitorInfo, simulate: bool) -> Result<Self> {
        let s = (monitor.dpi as f32 / 96.0).max(1.0);
        let r = monitor.work;
        let avail_w = (r.right - r.left - 32).max((MIN.0 * s) as i32);
        let avail_h = (r.bottom - r.top - 32).max((MIN.1 * s) as i32);
        let w = ((SIZE.0 * s) as i32).min(avail_w);
        let h = ((SIZE.1 * s) as i32).min(avail_h);
        let x = r.left + ((r.right - r.left) - w) / 2;
        let y = r.top + ((r.bottom - r.top) - h) / 2;
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                SETTINGS_CLASS,
                w!("NotchNeik"),
                WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                None,
                None,
                GetModuleHandleW(None)?,
                None,
            )?
        };
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let gfx = Gfx::software(dpi as f32, hwnd)?;
        let win = Self {
            hwnd,
            gfx,
            input: Input::default(),
            hits: Vec::new(),
            section: Section::General,
            dark: windows_dark(simulate),
            simulate,
            tracking: false,
            ctl: Ctl::default(),
            preview: None,
            scroll: 0.0,
            content_h: 0.0,
            displays: displays(),
            devices: Vec::new(),
            focus_moved: false,
            keyboard: false,
            update: Default::default(),
            release_notes: Default::default(),
            release_view: Default::default(),
            action: None,
            ocr_download: None,
            capture_helper_state: crate::services::capture_helper::CaptureHelperState::Off,
            recording_hotkey: None,
            recorded_hotkey: None,
            search: String::new(),
        };
        win.apply_title_bar();
        win.apply_corner_region();
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(win)
    }

    /// Xử lý thông điệp Win32 tĩnh cho khung cửa sổ không viền (hoạt động cả bên trong `CreateWindowExW`).
    pub fn pre_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_NCCALCSIZE if wp.0 != 0 => {
                unsafe {
                    if IsZoomed(hwnd).as_bool() {
                        // SAFETY: với WM_NCCALCSIZE và wp != 0, lp trỏ tới NCCALCSIZE_PARAMS hợp lệ.
                        let params = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        let mut mi = MONITORINFO {
                            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                            params.rgrc[0] = mi.rcWork;
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_NCACTIVATE => Some(LRESULT(1)),
            WM_GETMINMAXINFO => {
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
                let s = dpi / 96.0;
                // SAFETY: với WM_GETMINMAXINFO, lParam trỏ tới MINMAXINFO hợp lệ.
                if let Some(mmi) = unsafe { (lp.0 as *mut MINMAXINFO).as_mut() } {
                    mmi.ptMinTrackSize = POINT {
                        x: (MIN.0 * s) as i32,
                        y: (MIN.1 * s) as i32,
                    };
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// Cắt bo góc `20 dp` theo đúng kích thước cửa sổ thực tế; bỏ bo khi phóng to.
    fn apply_corner_region(&self) {
        unsafe {
            if IsZoomed(self.hwnd).as_bool() {
                let _ = SetWindowRgn(self.hwnd, HRGN::default(), true);
                return;
            }
            let mut rc = RECT::default();
            if GetWindowRect(self.hwnd, &mut rc).is_err() {
                return;
            }
            let w = (rc.right - rc.left).max(1);
            let h = (rc.bottom - rc.top).max(1);
            let dpi = GetDpiForWindow(self.hwnd).max(96) as f32;
            let diam = ((CORNER_RADIUS_DP * 2.0) * (dpi / 96.0)).round() as i32;
            let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, diam, diam);
            if !rgn.is_invalid() && SetWindowRgn(self.hwnd, rgn, true) == 0 {
                let _ = DeleteObject(rgn);
            }
        }
    }

    pub fn bring_to_front(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    fn apply_title_bar(&self) {
        let on = BOOL::from(self.dark);
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_DARK,
                &on as *const BOOL as *const _,
                std::mem::size_of::<BOOL>() as u32,
            );
        }
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn scale(&self) -> f32 {
        self.gfx.scale()
    }

    fn dip(&self, lp: LPARAM) -> Point {
        let x = (lp.0 & 0xffff) as u16 as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        let s = self.scale();
        Point::new(x / s, y / s)
    }

    fn hit_at(&self, p: Point) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    /// Những gì chính cửa sổ xử lý; `Some(true)` ở `.1` = người dùng
    /// yêu cầu đóng nó. Việc vẽ do ứng dụng gọi (`paint`) vì ứng dụng giữ
    /// các cài đặt.
    pub fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> (Option<LRESULT>, bool) {
        match msg {
            WM_MOUSEMOVE => {
                if !self.tracking {
                    self.tracking = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                let before = self.input.mouse.and_then(|p| self.hit_at(p)).map(|h| h.id);
                let p = self.dip(lp);
                self.input.mouse = Some(p);
                // O9: chỉ vẽ lại khi điều khiển dưới con trỏ thay đổi hoặc đang kéo.
                if move_needs_paint(before, self.hit_at(p).map(|h| h.id), self.input.down) {
                    self.invalidate();
                }
                (Some(LRESULT(0)), false)
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                if !self.input.down {
                    self.input.mouse = None;
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_ERASEBKGND => (Some(LRESULT(1)), false),
            WM_NCHITTEST => {
                if unsafe { IsZoomed(self.hwnd).as_bool() } || self.input.down {
                    return (Some(LRESULT(HTCLIENT as isize)), false);
                }
                let sx = (lp.0 & 0xffff) as u16 as i16 as i32;
                let sy = ((lp.0 >> 16) & 0xffff) as u16 as i16 as i32;
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(self.hwnd, &mut rc) }.is_err() {
                    return (Some(LRESULT(HTCLIENT as isize)), false);
                }
                let s = self.scale();
                let edge = (7.0 * s).round() as i32;
                let corner = (15.0 * s).round() as i32;
                let lx = sx - rc.left;
                let rx = rc.right - sx;
                let ty = sy - rc.top;
                let by = rc.bottom - sy;
                let ht = if ty < corner && lx < corner {
                    HTTOPLEFT
                } else if ty < corner && rx < corner {
                    HTTOPRIGHT
                } else if by < corner && lx < corner {
                    HTBOTTOMLEFT
                } else if by < corner && rx < corner {
                    HTBOTTOMRIGHT
                } else if ty < edge {
                    HTTOP
                } else if by < edge {
                    HTBOTTOM
                } else if lx < edge {
                    HTLEFT
                } else if rx < edge {
                    HTRIGHT
                } else {
                    HTCLIENT
                };
                (Some(LRESULT(ht as isize)), false)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                // Khi dùng chuột, viền tiêu điểm bàn phím là thừa.
                self.ctl.focus = None;
                self.keyboard = false;
                let p = self.dip(lp);
                // Vùng trống trên thanh tiêu đề dùng để kéo cửa sổ hoặc nhấp đúp phóng to.
                if self.hit_at(p).is_none() && p.y < TOP_BAR_H {
                    self.input.focused = None;
                    self.input.edit = None;
                    if msg == WM_LBUTTONDBLCLK {
                        unsafe {
                            if IsZoomed(self.hwnd).as_bool() {
                                let _ = ShowWindow(self.hwnd, SW_RESTORE);
                            } else {
                                let _ = ShowWindow(self.hwnd, SW_MAXIMIZE);
                            }
                        }
                    } else {
                        unsafe {
                            let _ = ReleaseCapture();
                            SendMessageW(self.hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                        }
                    }
                    return (Some(LRESULT(0)), false);
                }
                // Nhấp ra ngoài ô đang có tiêu điểm sẽ bỏ chọn nó.
                if self.input.focused.is_some() && self.hit_at(p).map(|h| h.id) != self.input.focused {
                    self.input.focused = None;
                    self.input.edit = None;
                }
                self.input.mouse = Some(p);
                self.input.down = true;
                self.input.just_pressed = true;
                self.input.press_pos = Some(p);
                self.input.pressed_id = self.hit_at(p).map(|h| h.id);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_LBUTTONUP => {
                let p = self.dip(lp);
                self.input.mouse = Some(p);
                if let Some(id) = self.input.pressed_id.take() {
                    if self.hit_at(p).map(|h| h.id) == Some(id) {
                        self.input.clicked = Some((id, MouseButton::Left));
                    }
                    self.input.released = Some((id, p));
                }
                self.input.down = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / 120.0;
                self.input.wheel += delta;
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_SETCURSOR => {
                if (lp.0 & 0xffff) as u32 == HTCLIENT {
                    let kind = self.input.mouse.and_then(|p| self.hit_at(p)).map(|h| h.cursor);
                    let id = match kind {
                        Some(CursorKind::Hand) => IDC_HAND,
                        Some(CursorKind::Text) => IDC_IBEAM,
                        _ => IDC_ARROW,
                    };
                    unsafe {
                        if let Ok(c) = LoadCursorW(None, id) {
                            SetCursor(c);
                        }
                    }
                    return (Some(LRESULT(1)), false);
                }
                (None, false)
            }
            WM_KEYDOWN => self.key(wp.0 as u16),
            // Một ô nhập văn bản đang có tiêu điểm (tên các pha Pomodoro, D126).
            WM_CHAR if self.input.edit.is_some() => {
                if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control()) {
                    self.input.keys.push(crate::ui::KeyInput::Char(c));
                    self.invalidate();
                }
                (Some(LRESULT(0)), false)
            }
            WM_CLOSE => (Some(LRESULT(0)), true),
            WM_TIMER if wp.0 == TIMER_ANIM => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_ANIM);
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_SIZE => {
                if wp.0 != SIZE_MINIMIZED as usize {
                    self.apply_corner_region();
                }
                self.invalidate();
                (None, false)
            }
            WM_GETMINMAXINFO => {
                // SAFETY: với WM_GETMINMAXINFO, lParam trỏ tới một MINMAXINFO hợp lệ.
                if let Some(mmi) = unsafe { (lp.0 as *mut MINMAXINFO).as_mut() } {
                    let s = self.scale();
                    mmi.ptMinTrackSize = POINT {
                        x: (MIN.0 * s) as i32,
                        y: (MIN.1 * s) as i32,
                    };
                }
                (Some(LRESULT(0)), false)
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xffff) as f32;
                self.gfx.set_dpi(dpi);
                unsafe {
                    if let Some(r) = (lp.0 as *const RECT).as_ref() {
                        let _ = SetWindowPos(
                            self.hwnd,
                            None,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                self.apply_corner_region();
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            // Cửa sổ khác đã chiếm chuột khi nút đang nhấn: không có đoạn này, một
            // thanh trượt hoặc bộ đếm sẽ bị "nhấn giữ" mãi mãi.
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                if msg == WM_CANCELMODE || HWND(lp.0 as _) != self.hwnd {
                    cancel_press(&mut self.input);
                    self.invalidate();
                }
                (None, false)
            }
            WM_DISPLAYCHANGE => {
                self.displays = displays();
                self.invalidate();
                (None, false)
            }
            WM_SETTINGCHANGE => {
                let dark = windows_dark(self.simulate);
                if dark != self.dark {
                    self.dark = dark;
                    self.apply_title_bar();
                    self.invalidate();
                }
                (None, false)
            }
            _ => (None, false),
        }
    }

    /// Một phím (D107): Tab và Shift+Tab di chuyển tiêu điểm; Space hoặc Enter
    /// kích hoạt; trái và phải điều khiển phần tử; lên và xuống, khi không có
    /// phần tử nào giữ tiêu điểm, sẽ đổi mục. Escape đóng danh sách đang mở
    /// và nếu không có thì đóng cửa sổ.
    fn key(&mut self, vk: u16) -> (Option<LRESULT>, bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let done = (Some(LRESULT(0)), false);
        let k = VIRTUAL_KEY(vk);
        let ctrl_down = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        if ctrl_down && k == VIRTUAL_KEY(0x46) {
            let sid = crate::ui::wid("set.search");
            self.input.focused = Some(sid);
            self.scroll = 0.0;
            self.invalidate();
            return done;
        }
        // Khi có ô nhập văn bản đang giữ tiêu điểm, phím thuộc về nó; Escape, Enter
        // và Tab sẽ nhả tiêu điểm (D126), riêng ô nhập URL lịch iCal dùng Enter để thêm ngay.
        if self.input.edit.is_some() {
            if k == VK_RETURN && self.input.focused == Some(sections::calendar_new_field()) {
                self.input.keys.push(crate::ui::KeyInput::Enter);
                self.invalidate();
                return done;
            }
            if matches!(k, VK_ESCAPE | VK_RETURN | VK_TAB) {
                if k == VK_ESCAPE && self.input.focused == Some(crate::ui::wid("set.search")) && !self.search.is_empty() {
                    self.search.clear();
                    self.scroll = 0.0;
                }
                self.input.focused = None;
                self.input.edit = None;
                self.invalidate();
                if k != VK_TAB {
                    return done;
                }
            } else {
                let ctrl = ctrl_down;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let key = if ctrl && k == VIRTUAL_KEY(0x56) {
                    crate::services::clipboard::read_text(self.hwnd).map(crate::ui::KeyInput::Paste)
                } else {
                    crate::ui::map_key(k, ctrl, shift)
                };
                if let Some(key) = key {
                    self.input.keys.push(key);
                }
                self.invalidate();
                return done;
            }
        }
        if k == VK_ESCAPE {
            if !self.search.is_empty() {
                self.search.clear();
                self.scroll = 0.0;
                self.invalidate();
                return done;
            }
            if self.recording_hotkey.take().is_some() {
                self.action = Some(SettingsAction::SetHotkeyRecording(false));
                self.invalidate();
                return done;
            }
            if self.ctl.menu_open() {
                self.ctl.close_menu();
                self.invalidate();
                return done;
            }
            return (Some(LRESULT(0)), true);
        }
        if let Some(slot) = self.recording_hotkey {
            if let Some(combo) = crate::services::hotkey::vk_to_combo(u32::from(vk)) {
                self.recording_hotkey = None;
                self.recorded_hotkey = Some((slot, combo));
                self.action = Some(SettingsAction::SetHotkeyRecording(false));
                self.invalidate();
            }
            return done;
        }
        match k {
            VK_TAB => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                self.ctl.move_focus(shift);
                self.focus_moved = true;
            }
            VK_SPACE | VK_RETURN => self.ctl.key = Some(CtlKey::Activate),
            VK_LEFT => self.ctl.key = Some(CtlKey::Prev),
            VK_RIGHT => self.ctl.key = Some(CtlKey::Next),
            VK_UP | VK_DOWN if self.ctl.focus.is_none() => {
                let i = Section::ALL.iter().position(|s| *s == self.section).unwrap_or(0);
                let n = Section::ALL.len();
                let j = if k == VK_UP { (i + n - 1) % n } else { (i + 1) % n };
                self.section = Section::ALL[j];
                self.scroll = 0.0;
                self.content_h = 0.0;
                self.ctl.close_menu();
            }
            _ => return (None, false),
        }
        self.keyboard = true;
        self.invalidate();
        done
    }

    /// Các cài đặt tạm thời từ lần vẽ cuối: một thanh trượt của
    /// hiệu ứng kính đang được kéo (D133). None khi thả ra.
    pub fn take_preview(&mut self) -> Option<Settings> {
        self.preview.take()
    }

    pub fn set_update_status(&mut self, status: notchneik_core::updater::UpdateStatus) {
        self.update = status;
    }

    pub fn set_release_notes(&mut self, notes: notchneik_core::updater::ReleaseNotesState) {
        if let notchneik_core::updater::ReleaseNotesState::Loaded(ref list) = notes {
            if self.release_view.selected >= list.len() {
                self.release_view.selected = 0;
                self.release_view.scroll = 0.0;
            }
        }
        self.release_notes = notes;
    }

    pub fn set_ocr_download(&mut self, progress: Option<crate::services::ocr::OcrDownloadProgress>) {
        self.ocr_download = progress;
    }

    pub fn set_capture_helper_state(&mut self, state: crate::services::capture_helper::CaptureHelperState) {
        self.capture_helper_state = state;
    }

    pub fn record_hotkey(&mut self, combo: String) {
        if let Some(slot) = self.recording_hotkey.take() {
            self.recorded_hotkey = Some((slot, combo));
            self.action = Some(SettingsAction::SetHotkeyRecording(false));
            self.invalidate();
        }
    }

    pub fn take_action(&mut self) -> Option<SettingsAction> {
        self.action.take()
    }

    /// Vẽ cửa sổ (trong `WM_PAINT`) với các cài đặt hiện tại; trả về
    /// các cài đặt mới nếu người dùng có thay đổi gì.
    /// Danh sách thiết bị cho mục Thiết bị; gọi trước `paint`.
    pub fn set_devices(&mut self, devices: Vec<notchneik_core::devices::Device>) {
        self.devices = devices;
    }

    pub fn paint(&mut self, settings: &Settings, now: f64) -> Option<Settings> {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let (pw, ph) = (rc.right - rc.left, rc.bottom - rc.top);
        if pw <= 0 || ph <= 0 {
            return None;
        }
        let mut out = None;
        let mut anim = false;
        let mut again = false;
        let mut win_cmd = WinCmd::None;
        let maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
        if self.gfx.set_surface(pw, ph).is_ok() {
            let s = self.scale();
            let size = (pw as f32 / s, ph as f32 / s);
            let full = RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            };
            let c = colors(self.dark);
            self.hits.clear();
            let mut clear_search_focus = false;
            if let Ok(mut canvas) = self.gfx.begin(full) {
                let mut ui = Ui::new(&mut canvas, &mut self.input, &mut self.hits, now);
                self.ctl.begin(c, now, size);
                let mut section = self.section;
                let (nav_rects, cmd) = draw_window(
                    &mut ui,
                    c,
                    size,
                    &mut section,
                    self.update.has_update(),
                    &mut self.search,
                    maximized,
                );
                win_cmd = cmd;
                if self.keyboard && self.ctl.focus.is_none() {
                    let i = Section::ALL.iter().position(|s| *s == section).unwrap_or(0);
                    if let Some(r) = nav_rects.get(i) {
                        ui.c.stroke_rrect(r.inset(-2.0, -2.0), 11.5, c.selected, 2.0);
                    }
                }
                if section != self.section {
                    self.section = section;
                    self.search.clear();
                    self.scroll = 0.0;
                    self.content_h = 0.0;
                    self.ctl.close_menu();
                }
                let view_h = (size.1 - TOP_BAR_H).max(0.0);
                let panel_w = (size.0 - RAIL_W).max(0.0);
                let panel = Rect::new(RAIL_W, TOP_BAR_H, panel_w, view_h);
                let content_w = panel_w.min(CONTENT_MAX_W);
                let content_area = Rect::new(RAIL_W + (panel_w - content_w) / 2.0, TOP_BAR_H, content_w, view_h);
                // Nếu đang trỏ vào nội dung thẻ Thông tin phiên bản có tràn dòng thì ưu tiên cuộn trong thẻ đó.
                if section == Section::About && self.search.trim().is_empty() {
                    if let Some(rn_r) = self.release_view.body_rect {
                        let max_rn = (self.release_view.content_h - rn_r.h).max(0.0);
                        if max_rn > 1.0 && ui.hovered(rn_r) {
                            let w = ui.wheel_in(rn_r);
                            if w != 0.0 {
                                let next = (self.release_view.scroll - w * WHEEL_STEP).clamp(0.0, max_rn);
                                if (next - self.release_view.scroll).abs() > 0.1 {
                                    self.release_view.scroll = next;
                                } else {
                                    self.scroll = clamp_scroll(self.scroll - w * WHEEL_STEP, self.content_h, view_h);
                                }
                            }
                        }
                    }
                } else {
                    self.release_view.body_rect = None;
                }
                // Giới hạn trước khi vẽ để tránh giật nhảy khi cuộn.
                let wheel = ui.wheel_in(panel);
                if wheel != 0.0 {
                    self.scroll = clamp_scroll(self.scroll - wheel * WHEEL_STEP, self.content_h, view_h);
                }
                ui.c.clip(panel);
                let (mut new, content_h) = if !self.search.trim().is_empty() {
                    let (picked, ch) = draw_search_results(&mut ui, c, content_area, self.scroll, &self.search);
                    if let Some(sec) = picked {
                        self.section = sec;
                        self.search.clear();
                        self.scroll = 0.0;
                        self.content_h = 0.0;
                        clear_search_focus = true;
                        ui.request_repaint();
                    }
                    (None, ch)
                } else {
                    sections::draw(
                        &mut ui,
                        &mut self.ctl,
                        content_area,
                        self.scroll,
                        section,
                        settings,
                        &self.displays,
                        &self.devices,
                        &self.update,
                        &self.release_notes,
                        &mut self.release_view,
                        &self.ocr_download,
                        self.capture_helper_state,
                        &mut self.recording_hotkey,
                    )
                };
                if let Some((slot, combo)) = self.recorded_hotkey.take() {
                    let mut updated = new.unwrap_or_else(|| settings.clone());
                    if slot == 0 {
                        updated.capture.hotkey_capture = combo;
                    } else {
                        updated.capture.hotkey_with_notch = combo;
                    }
                    new = Some(updated);
                }
                ui.c.unclip();
                if content_h > view_h + 1.0 && view_h > 8.0 {
                    let track_h = view_h - 8.0;
                    let thumb_h = ((view_h / content_h) * track_h).clamp(24.0_f32.min(track_h), track_h);
                    let max_scroll = (content_h - view_h).max(1.0);
                    let frac = (self.scroll / max_scroll).clamp(0.0, 1.0);
                    let thumb_y = TOP_BAR_H + 4.0 + frac * (track_h - thumb_h);
                    ui.c.fill_rrect(Rect::new(size.0 - 7.0, thumb_y, 4.0, thumb_h), 2.0, c.text2.with_alpha(0.28));
                }
                if section == Section::About
                    && !self.simulate
                    && self.action.is_none()
                    && self.ctl.action.is_none()
                    && matches!(self.release_notes, notchneik_core::updater::ReleaseNotesState::Idle)
                {
                    self.action = Some(SettingsAction::FetchReleaseNotes);
                }
                self.ctl.finish(&mut ui);
                // Thanh trượt hiệu ứng kính đang kéo: ứng dụng hiển thị ngay (D133).
                self.preview = self.ctl.preview.take();
                if let Some(a) = self.ctl.action.take() {
                    self.action = Some(a);
                }
                // Nếu tiêu điểm bàn phím rơi ra ngoài vùng nhìn thấy, bảng sẽ cuộn lên hoặc xuống tới đó.
                let before = self.scroll;
                if std::mem::take(&mut self.focus_moved) {
                    if let Some(f) = self.ctl.focus_rect {
                        if f.y < TOP_BAR_H + 10.0 {
                            self.scroll += f.y - (TOP_BAR_H + 18.0);
                        } else if f.bottom() > size.1 - 10.0 {
                            self.scroll += f.bottom() - size.1 + 18.0;
                        }
                    }
                }
                self.content_h = content_h;
                let clamped = clamp_scroll(self.scroll, content_h, view_h);
                again = clamped != before || ui.repaint_requested();
                self.scroll = clamped;
                out = new;
                anim = ui.anim_requested();
                // Viền kính mảnh bọc quanh cửa sổ bo góc sâu giống `.shell::after` của Music Hub.
                let rim_col = if self.dark {
                    Color::white(0.12)
                } else {
                    Color::rgba(0.06, 0.09, 0.16, 0.13)
                };
                let rim_r = if maximized { 0.0 } else { CORNER_RADIUS_DP - 0.5 };
                ui.c.stroke_rrect(
                    Rect::new(0.5, 0.5, (size.0 - 1.0).max(0.0), (size.1 - 1.0).max(0.0)),
                    rim_r,
                    rim_col,
                    1.0,
                );
                let _ = self.gfx.end();
            }
            if clear_search_focus {
                self.input.focused = None;
                self.input.edit = None;
            }
        }
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            self.gfx.blit_to(hdc, ps.rcPaint);
            let _ = EndPaint(self.hwnd, &ps);
        }
        match win_cmd {
            WinCmd::None => {}
            WinCmd::Minimize => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            WinCmd::ToggleMax => unsafe {
                if IsZoomed(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_MAXIMIZE);
                }
            },
            WinCmd::Close => unsafe {
                let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            },
        }
        // Những gì ô nhập văn bản đã sao chép hoặc cắt sẽ đưa vào clipboard.
        if let Some(t) = self.input.copy_out.take() {
            crate::services::clipboard::set_text(self.hwnd, &t);
        }
        self.input.end_frame();
        if again {
            self.invalidate();
        }
        if anim {
            unsafe {
                SetTimer(self.hwnd, TIMER_ANIM, 16, None);
            }
        }
        out
    }
}

/// Cửa sổ khác chiếm chuột khi nút đang nhấn (Alt+Tab, Win, UAC):
/// `WM_LBUTTONUP` sẽ không tới, nên thả chuột tại đây.
/// Một chuyển động chuột chỉ vẽ lại khi điều khiển dưới con trỏ
/// thay đổi (phần nổi bật) hoặc có nút đang nhấn (kéo thanh trượt, kéo
/// thanh). Vẽ lại toàn bộ cửa sổ bằng phần mềm tốn vài mili-giây, còn
/// chuột gửi hàng trăm sự kiện di chuyển mỗi giây (O9).
fn move_needs_paint(before: Option<crate::ui::WidgetId>, after: Option<crate::ui::WidgetId>, down: bool) -> bool {
    down || before != after
}

fn cancel_press(input: &mut Input) {
    input.down = false;
    input.pressed_id = None;
    input.press_pos = None;
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        sections::forget_calendar_input();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Vẽ biểu trưng hình học của NotchNeik (squircle obsidian + notch trên + chữ lồng N aurora).
pub(super) fn draw_brand_emblem(ui: &mut Ui, r: Rect) {
    let s = r.w / 28.0;
    let rad = 7.0 * s;
    ui.c.fill_rrect_gradient(r, rad, Color::hex(0x131D33), Color::hex(0x070A12), false);
    // Viền notch tinh tế ở cạnh trên
    let notch = Rect::new(r.x + 6.5 * s, r.y + 1.0 * s, 15.0 * s, 5.2 * s);
    ui.c.fill_rrect(notch, 2.4 * s, Color::hex(0x020408));
    ui.c.fill_circle_glow(
        Point::new(notch.x + 4.0 * s, notch.center().y),
        3.4 * s,
        Color::hex(0x22D3EE).with_alpha(0.65),
    );
    ui.c.fill_circle(Point::new(notch.x + 4.0 * s, notch.center().y), 1.35 * s, Color::hex(0x22D3EE));
    // Các thanh aurora sắc nét bên trong notch
    ui.c.fill_rrect(
        Rect::new(notch.right() - 5.2 * s, notch.center().y - 1.6 * s, 1.3 * s, 3.2 * s),
        0.65 * s,
        Color::hex(0x818CF8),
    );
    ui.c.fill_rrect(
        Rect::new(notch.right() - 3.2 * s, notch.center().y - 1.0 * s, 1.3 * s, 2.0 * s),
        0.65 * s,
        Color::hex(0xC084FC),
    );
    // Biểu tượng chữ N dạng ruy băng kiến trúc
    let p_w = 3.8 * s;
    let p_h = 12.6 * s;
    let p_y = r.y + 10.2 * s;
    ui.c.fill_rrect_gradient(
        Rect::new(r.x + 6.6 * s, p_y, p_w, p_h),
        p_w / 2.0,
        Color::hex(0x22D3EE),
        Color::hex(0x4F46E5),
        false,
    );
    ui.c.fill_rrect_gradient(
        Rect::new(r.x + 17.6 * s, p_y, p_w, p_h),
        p_w / 2.0,
        Color::hex(0x818CF8),
        Color::hex(0xC084FC),
        false,
    );
    ui.c.line(
        Point::new(r.x + 8.5 * s, p_y + p_w / 2.0),
        Point::new(r.x + 19.5 * s, p_y + p_h - p_w / 2.0),
        Color::hex(0x6366F1),
        p_w,
    );
    ui.c.stroke_rrect_gradient(
        r,
        rad,
        Color::hex(0x67E8F9).with_alpha(0.55),
        Color::hex(0xC084FC).with_alpha(0.45),
        1.0,
    );
}

/// Vẽ nền Midnight Obsidian/Porcelain, thanh bên `.sidebar-drawer` phân nhóm,
/// thanh tiêu đề `.app-topbar` kèm ô tìm kiếm viên thuốc và cụm nút cửa sổ `.win-controls`.
fn draw_window(
    ui: &mut Ui,
    c: &SettingsColors,
    size: (f32, f32),
    section: &mut Section,
    has_update: bool,
    search: &mut String,
    maximized: bool,
) -> (Vec<Rect>, WinCmd) {
    let dark = c.window.luminance() < 0.5;
    let mut win_cmd = WinCmd::None;

    // 1. Nền cửa sổ phẳng + ánh sáng khí quyển Aurora dịu vùng đỉnh bảng phải.
    ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), c.window);
    let panel_w = (size.0 - RAIL_W).max(0.0);
    let stage_r = Rect::new(RAIL_W, 0.0, panel_w, size.1);
    ui.c.clip(stage_r);
    ui.c.fill_circle_glow(
        Point::new(RAIL_W + panel_w * 0.24, -18.0),
        (panel_w * 0.52).max(220.0),
        Color::hex(0x38BDF8).with_alpha(if dark { 0.042 } else { 0.06 }),
    );
    ui.c.fill_circle_glow(
        Point::new(RAIL_W + panel_w * 0.80, -24.0),
        (panel_w * 0.48).max(200.0),
        Color::hex(0x818CF8).with_alpha(if dark { 0.030 } else { 0.04 }),
    );
    ui.c.unclip();

    // 2. Bảng điều hướng bên trái (0..RAIL_W) đồng bộ `.sidebar-drawer` của Music Hub.
    ui.c.fill_rect(Rect::new(0.0, 0.0, RAIL_W, size.1), c.sidebar);
    ui.c.line(Point::new(RAIL_W - 0.5, 0.0), Point::new(RAIL_W - 0.5, size.1), c.separator, 1.0);

    // Hàng thương hiệu `.sb-brand-row` (0..58 dp).
    let brand_h = 58.0;
    let logo_r = Rect::new(14.0, 13.0, 32.0, 32.0);
    ui.c.fill_circle_glow(logo_r.center(), 24.0, c.selected.with_alpha(if dark { 0.16 } else { 0.10 }));
    draw_brand_emblem(ui, logo_r);
    ui.c.text(
        "NotchNeik",
        Rect::new(54.0, 13.0, 102.0, 18.0),
        &TextStyle::new(14.5).weight(Weight::Bold).color(c.text),
    );
    ui.c.text(
        t!("System settings", "Cài đặt hệ thống"),
        Rect::new(54.0, 31.0, 108.0, 14.0),
        &TextStyle::new(10.2).color(c.text2),
    );
    let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
    let ver_r = Rect::new(RAIL_W - 56.0, 19.0, 44.0, 20.0);
    ui.c.fill_rrect(ver_r, 10.0, c.selected.with_alpha(if dark { 0.14 } else { 0.10 }));
    ui.c.stroke_rrect(ver_r.inset(0.5, 0.5), 9.5, c.selected.with_alpha(0.32), 1.0);
    ui.c.text(
        &ver,
        ver_r,
        &TextStyle::new(9.8).weight(Weight::Semibold).color(c.selected).center(),
    );
    ui.c.line(
        Point::new(14.0, brand_h - 0.5),
        Point::new(RAIL_W - 14.0, brand_h - 0.5),
        c.separator,
        1.0,
    );

    // Các mục được phân nhóm giữ nguyên chính xác thứ tự của `Section::ALL`.
    let groups: [(Option<&str>, std::ops::Range<usize>); 4] = [
        (Some(t!("System", "Hệ thống")), 0..2),
        (Some("Notch"), 2..6),
        (Some(t!("Utilities", "Tiện ích")), 6..11),
        (None, 11..12),
    ];
    let avail_nav_h = (size.1 - (brand_h + 18.0)).max(360.0);
    let item_h = ((avail_nav_h - 94.0) / 12.0).clamp(26.0, 31.0);
    let group_gap = if avail_nav_h >= 490.0 { 9.0 } else { 5.0 };
    let item_x = 10.0;
    let item_w = RAIL_W - 20.0;
    let item_gap = 2.0;
    let mut y = brand_h + 10.0;
    let mut rects = Vec::with_capacity(Section::ALL.len());
    let group_st = TextStyle::new(9.8).weight(Weight::Bold).color(c.text2.with_alpha(0.78));
    for (gi, (label, range)) in groups.iter().enumerate() {
        if let Some(title) = label {
            if gi > 0 {
                y += group_gap;
            }
            ui.c.text(&title.to_uppercase(), Rect::new(item_x + 10.0, y, item_w - 12.0, 15.0), &group_st);
            y += 17.0;
        } else {
            ui.c.line(
                Point::new(item_x + 8.0, y + 5.0),
                Point::new(item_x + item_w - 8.0, y + 5.0),
                c.separator,
                1.0,
            );
            y += 11.0;
        }
        for i in range.clone() {
            let s = Section::ALL[i];
            let r = Rect::new(item_x, y, item_w, item_h);
            rects.push(r);
            let resp = ui.interact(wid_n("set.sec", i as u64), r, CursorKind::Hand);
            let selected = s == *section;
            if selected {
                crate::ui::draw_dark_liquid_glass(ui.c, r, 10.0, 1.0);
                ui.c.fill_circle_glow(Point::new(r.x + 3.5, r.center().y), 8.0, Color::hex(0x38BDF8).with_alpha(0.34));
                ui.c.fill_rrect(Rect::new(r.x + 2.5, r.center().y - 7.0, 3.0, 14.0), 1.5, Color::hex(0x38BDF8));
            } else if resp.hovered {
                ui.c.fill_rrect(r, 10.0, c.hover);
            }
            let icon_col = if selected { Color::hex(0x38BDF8) } else { c.text2 };
            ui.c.icon(s.icon(), Rect::new(r.x + 11.0, r.center().y - 7.0, 14.0, 14.0), icon_col);
            let weight = if selected { Weight::Semibold } else { Weight::Medium };
            let txt_col = if selected { Color::hex(0xF8FAFC) } else { c.text2 };
            ui.c.text(
                s.title(),
                Rect::new(r.x + 32.0, r.y, (r.w - 38.0).max(20.0), r.h),
                &TextStyle::new(12.2).weight(weight).color(txt_col),
            );
            if has_update && s == Section::About {
                let dot_c = Point::new(r.right() - 12.0, r.center().y);
                ui.c.fill_circle_glow(dot_c, 6.0, notchneik_core::geom::palette::GREEN.with_alpha(0.26));
                ui.c.fill_circle(dot_c, 3.2, notchneik_core::geom::palette::GREEN);
            }
            if resp.clicked {
                *section = s;
            }
            y += item_h + item_gap;
        }
        y -= item_gap;
    }

    // 3. Thanh tiêu đề cố định `.app-topbar` (0..TOP_BAR_H) gồm badge tiêu đề, ô tìm kiếm viên thuốc và nút cửa sổ.
    let content_w = panel_w.min(CONTENT_MAX_W);
    let title_x = RAIL_W + (panel_w - content_w) / 2.0 + 16.0;
    ui.c.line(
        Point::new(RAIL_W, TOP_BAR_H - 0.5),
        Point::new(size.0, TOP_BAR_H - 0.5),
        c.separator,
        1.0,
    );

    let tbadge = Rect::new(title_x, (TOP_BAR_H - 28.0) / 2.0, 28.0, 28.0);
    ui.c.fill_rrect(tbadge, 9.0, c.selected.with_alpha(if dark { 0.14 } else { 0.10 }));
    ui.c.stroke_rrect(tbadge.inset(0.5, 0.5), 8.5, c.selected.with_alpha(0.28), 1.0);
    ui.c.icon(section.icon(), Rect::from_center(tbadge.center(), 14.5, 14.5), c.selected);

    // Cụm nút cửa sổ `.win-controls` bên phải cùng.
    let wctl_w = 98.0;
    let wctl_h = 32.0;
    let wctl = Rect::new(size.0 - wctl_w - 14.0, (TOP_BAR_H - wctl_h) / 2.0, wctl_w, wctl_h);
    ui.c.fill_rrect(wctl, 10.0, c.card);
    ui.c.stroke_rrect(wctl.inset(0.5, 0.5), 9.5, c.border, 1.0);
    let wb_w = 30.0;
    let wb_h = 26.0;
    let wb_y = wctl.y + 3.0;
    let min_r = Rect::new(wctl.x + 3.0, wb_y, wb_w, wb_h);
    let max_r = Rect::new(min_r.right() + 1.0, wb_y, wb_w, wb_h);
    let cls_r = Rect::new(max_r.right() + 1.0, wb_y, wb_w, wb_h);

    let min_resp = ui.interact(wid_n("set.win", 0), min_r, CursorKind::Hand);
    if min_resp.hovered {
        ui.c.fill_rrect(min_r, 7.5, c.hover);
    }
    ui.c.line(
        Point::new(min_r.center().x - 4.5, min_r.center().y + 0.5),
        Point::new(min_r.center().x + 4.5, min_r.center().y + 0.5),
        if min_resp.hovered { c.text } else { c.text2 },
        1.3,
    );
    if min_resp.clicked {
        win_cmd = WinCmd::Minimize;
    }

    let max_resp = ui.interact(wid_n("set.win", 1), max_r, CursorKind::Hand);
    if max_resp.hovered {
        ui.c.fill_rrect(max_r, 7.5, c.hover);
    }
    let max_col = if max_resp.hovered { c.text } else { c.text2 };
    if maximized {
        ui.c.stroke_rrect(
            Rect::from_center(Point::new(max_r.center().x + 1.2, max_r.center().y - 1.2), 7.5, 7.5),
            1.4,
            max_col,
            1.1,
        );
        ui.c.fill_rrect(
            Rect::from_center(Point::new(max_r.center().x - 1.2, max_r.center().y + 1.2), 7.5, 7.5),
            1.4,
            c.card,
        );
        ui.c.stroke_rrect(
            Rect::from_center(Point::new(max_r.center().x - 1.2, max_r.center().y + 1.2), 7.5, 7.5),
            1.4,
            max_col,
            1.1,
        );
    } else {
        ui.c.stroke_rrect(Rect::from_center(max_r.center(), 9.0, 9.0), 1.6, max_col, 1.2);
    }
    if max_resp.clicked {
        win_cmd = WinCmd::ToggleMax;
    }

    let cls_resp = ui.interact(wid_n("set.win", 2), cls_r, CursorKind::Hand);
    if cls_resp.hovered {
        ui.c.fill_rrect(cls_r, 7.5, Color::hex(0xEF4444));
    }
    let cls_col = if cls_resp.hovered { Color::hex(0xFFFFFF) } else { c.text2 };
    let cc = cls_r.center();
    ui.c.line(Point::new(cc.x - 3.8, cc.y - 3.8), Point::new(cc.x + 3.8, cc.y + 3.8), cls_col, 1.3);
    ui.c.line(Point::new(cc.x + 3.8, cc.y - 3.8), Point::new(cc.x - 3.8, cc.y + 3.8), cls_col, 1.3);
    if cls_resp.clicked {
        win_cmd = WinCmd::Close;
    }

    // Vạch ngăn `.tb-win-sep`.
    let sep_x = wctl.x - 9.0;
    ui.c.line(
        Point::new(sep_x, TOP_BAR_H / 2.0 - 10.0),
        Point::new(sep_x, TOP_BAR_H / 2.0 + 10.0),
        c.separator,
        1.0,
    );

    // Ô tìm kiếm dạng viên thuốc `.search-input` (không bị vẽ lồng 2 viền).
    let search_w = (panel_w * 0.34).clamp(160.0, 224.0);
    let search_r = Rect::new(sep_x - 10.0 - search_w, (TOP_BAR_H - 32.0) / 2.0, search_w, 32.0);
    let search_id = crate::ui::wid("set.search");
    let search_focused = ui.input.focused == Some(search_id);
    if search_focused {
        ui.c.stroke_rrect(search_r.inset(-2.0, -2.0), 18.0, c.selected.with_alpha(0.20), 2.5);
    }
    ui.c.fill_rrect(search_r, 16.0, c.card);
    ui.c.stroke_rrect(
        search_r.inset(0.5, 0.5),
        15.5,
        if search_focused { c.selected.with_alpha(0.68) } else { c.border },
        1.0,
    );
    ui.c.icon(
        Icon::Search,
        Rect::new(search_r.x + 12.0, search_r.center().y - 6.5, 13.0, 13.0),
        if search_focused { c.selected } else { c.text2 },
    );
    let clear_w = if search.is_empty() { 0.0 } else { 24.0 };
    let input_r = Rect::new(search_r.x + 26.0, search_r.y + 1.0, (search_r.w - 34.0 - clear_w).max(40.0), 30.0);
    let transparent = Color::rgba(0.0, 0.0, 0.0, 0.0);
    let look = crate::ui::FieldLook {
        bg: transparent,
        hover: transparent,
        focus: transparent,
        border: transparent,
        text: c.text,
        faint: c.text2,
        selection: c.selected.with_alpha(0.28),
        caret: c.selected,
    };
    ui.text_field_with(
        search_id,
        input_r,
        search,
        t!("Search (Ctrl+F)…", "Tìm cài đặt (Ctrl+F)…"),
        64,
        &look,
    );
    if !search.is_empty() {
        let cr = Rect::new(search_r.right() - 25.0, search_r.center().y - 9.0, 18.0, 18.0);
        if ui
            .icon_button(crate::ui::wid("set.search.clear"), cr, Icon::Close, c.text2, 10.0)
            .clicked
        {
            search.clear();
            ui.request_repaint();
        }
    }

    ui.c.text(
        section.title(),
        Rect::new(
            tbadge.right() + 10.0,
            0.0,
            (search_r.x - tbadge.right() - 20.0).max(40.0),
            TOP_BAR_H,
        ),
        &TextStyle::new(16.5).weight(Weight::Bold).color(c.text),
    );
    (rects, win_cmd)
}

struct SearchEntry {
    section: Section,
    desc: notchneik_core::i18n::Text,
    keywords: &'static str,
}

const SEARCH_INDEX: &[SearchEntry] = &[
    SearchEntry {
        section: Section::General,
        desc: notchneik_core::i18n::Text::new(
            "Startup, language, interaction, notch pages, clipboard & LAN Drop folder",
            "Khởi động, ngôn ngữ, tương tác, trang trên Notch, bộ nhớ tạm & thư mục LAN Drop",
        ),
        keywords: "autostart startup language english vietnamese hover click minimal pages tabs order default remember clipboard history dashboard landrop downloads folder save path",
    },
    SearchEntry {
        section: Section::Appearance,
        desc: notchneik_core::i18n::Text::new(
            "Shape, style, glass, monitor, scale, position, clock & hide rules",
            "Hình dáng, kiểu dáng, kính mờ, màn hình, tỷ lệ, vị trí, đồng hồ & ẩn notch",
        ),
        keywords: "appearance display monitor screen scale size zoom dpi anchor position offset drag style theme shape pill floating classic smoke frost liquid light glass blur opacity minimal clock date time hide capture fullscreen",
    },
    SearchEntry {
        section: Section::Widgets,
        desc: notchneik_core::i18n::Text::new(
            "Vietnamese Lunar Calendar, Weather & System Telemetry",
            "Lịch Âm Việt Nam, Thời tiết & Giám sát CPU / RAM / GPU / Mạng",
        ),
        keywords: "lunar calendar weather city ip open-meteo telemetry cpu ram gpu network",
    },
    SearchEntry {
        section: Section::Notices,
        desc: notchneik_core::i18n::Text::new(
            "Charger, headphones, internet, Windows app notifications & HUD",
            "Thông báo sạc, tai nghe, mạng, ứng dụng Windows & HUD",
        ),
        keywords: "notifications notice toast banner apps hud volume brightness caps lock keyboard language charger wifi bluetooth",
    },
    SearchEntry {
        section: Section::Devices,
        desc: notchneik_core::i18n::Text::new(
            "Wireless headset, mouse, gamepad battery monitoring",
            "Theo dõi pin tai nghe, chuột, tay cầm không dây",
        ),
        keywords: "devices battery bluetooth hid xbox low alert threshold",
    },
    SearchEntry {
        section: Section::Mascot,
        desc: notchneik_core::i18n::Text::new("Mascot kind, idle delay & always show", "Linh vật, thời gian chờ & luôn hiển thị"),
        keywords: "mascot bolitas neko pixel kitsune mochi pet idle always",
    },
    SearchEntry {
        section: Section::Music,
        desc: notchneik_core::i18n::Text::new(
            "Lyrics, SponsorBlock MV sync, NetEase fallback, translation, offset & song recognition",
            "Lời bài hát, SponsorBlock MV, dự phòng NetEase, dịch song ngữ, bù trễ & nhận diện bài hát",
        ),
        keywords: "music video lyrics lrclib sponsorblock netease yrc translation sync offset equalizer thumb border recognize identify audd shazam",
    },
    SearchEntry {
        section: Section::Pomodoro,
        desc: notchneik_core::i18n::Text::new(
            "Pomodoro preset, durations, phase names, auto start & sound",
            "Cấu hình Pomodoro, thời lượng, tên pha, tự chạy & âm báo",
        ),
        keywords: "pomodoro focus break timer preset sound auto",
    },
    SearchEntry {
        section: Section::Water,
        desc: notchneik_core::i18n::Text::new(
            "Daily water goal, sip size & reminder hours",
            "Mục tiêu uống nước, lượng mỗi lần & nhắc nhở",
        ),
        keywords: "water drink goal ml reminder",
    },
    SearchEntry {
        section: Section::Todo,
        desc: notchneik_core::i18n::Text::new(
            "Task alerts, snooze & iCal (.ics) calendar sync",
            "Thông báo công việc, báo lại & đồng bộ lịch iCal (.ics)",
        ),
        keywords: "todo tasks planner snooze alert reminder ical ics google calendar outlook sync",
    },
    SearchEntry {
        section: Section::Capture,
        desc: notchneik_core::i18n::Text::new(
            "Screenshot hotkeys, admin helper, OCR & screen recording (FPS, cursor, border, audio, mic, folder)",
            "Phím tắt chụp màn hình, OCR & quay video (30/60 fps, con trỏ, khung đỏ, âm thanh, micro, thư mục lưu)",
        ),
        keywords: "capture screenshot record video mp4 aac audio system loopback mic microphone fps 30 60 cursor border notch hide show folder save path hotkey prtsc ocr language onnx shelf",
    },
    SearchEntry {
        section: Section::About,
        desc: notchneik_core::i18n::Text::new(
            "Updates, data folder, logs & license",
            "Cập nhật phiên bản, thư mục dữ liệu, nhật ký & giấy phép",
        ),
        keywords: "about version update github log data license",
    },
];

fn draw_search_results(ui: &mut Ui, c: &SettingsColors, area: Rect, scroll: f32, query: &str) -> (Option<Section>, f32) {
    let q = query.trim().to_lowercase();
    let matches: Vec<&SearchEntry> = SEARCH_INDEX
        .iter()
        .filter(|e| {
            let t_sec = e.section.title().to_lowercase();
            e.desc.en.to_lowercase().contains(&q) || e.desc.vi.to_lowercase().contains(&q) || e.keywords.contains(&q) || t_sec.contains(&q)
        })
        .collect();
    let mut y = area.y + 14.0 - scroll;
    let x = area.x + 16.0;
    let w = (area.w - 32.0).max(80.0);
    let mut picked = None;
    if matches.is_empty() {
        let msg = t!("No matching settings found", "Không tìm thấy cài đặt phù hợp");
        ui.c.text(msg, Rect::new(x, y + 12.0, w, 24.0), &TextStyle::new(12.5).color(c.text2).center());
        return (None, 80.0);
    }
    for (i, entry) in matches.into_iter().enumerate() {
        let r = Rect::new(x, y, w, 52.0);
        controls::card_box(ui, r, c);
        let resp = ui.interact(wid_n("set.search.hit", i as u64), r, CursorKind::Hand);
        if resp.hovered {
            ui.c.fill_rrect(r, 14.0, c.hover);
        }
        ui.c.icon(
            entry.section.icon(),
            Rect::new(r.x + 14.0, r.center().y - 8.0, 16.0, 16.0),
            c.selected,
        );
        ui.c.text(
            entry.section.title(),
            Rect::new(r.x + 40.0, r.y + 8.0, w - 56.0, 18.0),
            &TextStyle::new(12.5).weight(Weight::Semibold).color(c.text),
        );
        ui.c.text(
            entry.desc.get(),
            Rect::new(r.x + 40.0, r.y + 27.0, w - 56.0, 16.0),
            &TextStyle::new(11.0).color(c.text2),
        );
        if resp.clicked {
            picked = Some(entry.section);
        }
        y += 60.0;
    }
    (picked, y - (area.y - scroll) + 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_repaints_only_when_what_is_under_the_pointer_changes() {
        // O9: trước đây mỗi WM_MOUSEMOVE đều vẽ lại toàn bộ cửa sổ.
        let (a, b) = (crate::ui::wid("a"), crate::ui::wid("b"));
        assert!(!move_needs_paint(Some(a), Some(a), false), "trong cùng một điều khiển");
        assert!(!move_needs_paint(None, None, false), "trên nền");
        assert!(move_needs_paint(Some(a), Some(b), false));
        assert!(move_needs_paint(None, Some(a), false));
        assert!(move_needs_paint(Some(a), None, false));
        assert!(move_needs_paint(Some(a), Some(a), true), "đang kéo (thanh trượt)");
    }

    #[test]
    fn losing_the_capture_lets_go() {
        let mut input = Input {
            down: true,
            pressed_id: Some(7),
            ..Input::default()
        };
        cancel_press(&mut input);
        assert!(!input.down);
        assert_eq!(input.pressed_id, None);
    }

    #[test]
    fn devices_section_after_notices() {
        let i = Section::ALL.iter().position(|s| *s == Section::Notices).unwrap();
        assert_eq!(Section::ALL[i + 1], Section::Devices);
        assert_eq!(Section::Devices.title(), "Devices");
    }

    #[test]
    fn sections_in_english_have_their_own_titles() {
        let _en = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::En);
        let t: Vec<&str> = Section::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            t,
            [
                "General",
                "Appearance",
                "Widgets & Lunar",
                "Notifications and HUD",
                "Devices",
                "Mascot",
                "Music & video",
                "Pomodoro",
                "Water",
                "Tasks",
                "Screen Capture & Record",
                "About"
            ]
        );
    }

    #[test]
    fn sections_have_a_title_and_an_icon() {
        assert_eq!(Section::Appearance.title(), "Appearance");
        assert_eq!(Section::Todo.title(), "Tasks");
        assert_eq!(Section::About.title(), "About");
        assert!(
            Section::ALL.iter().all(|s| s.title() != "Apps"),
            "không có ngăn kéo ứng dụng (D146)"
        );
        for (i, a) in Section::ALL.iter().enumerate() {
            assert!(!a.title().is_empty());
            for b in &Section::ALL[i + 1..] {
                assert_ne!(a.title(), b.title());
                assert_ne!(a.icon(), b.icon(), "{a:?} và {b:?}");
            }
        }
    }
}
