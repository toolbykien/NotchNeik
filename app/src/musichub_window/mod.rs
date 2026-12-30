//! Cửa sổ Music Hub độc lập: cửa sổ Win32 không viền bo góc DWM lưu trữ WebView2.
//!
//! Khi người dùng đóng cửa sổ (`WM_CLOSE`), toàn bộ tiến trình con và bộ nhớ của
//! WebView2 được giải phóng hoàn toàn; trình phát âm thanh trong `MusicHubService`
//! vẫn tiếp tục phát ngầm và đồng bộ trực tiếp lên thanh Notch.

pub mod sp_auth;
pub mod yt_auth;

use crate::paths;
use crate::window::MonitorInfo;
use serde_json::Value;
use std::ptr;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    NavigationCompletedEventHandler, TrySuspendCompletedHandler, WebMessageReceivedEventHandler,
};
use windows::core::{w, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, MonitorFromWindow, SetWindowRgn,
    HRGN, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::EventRegistrationToken;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const MUSICHUB_CLASS: PCWSTR = w!("NotchNeik.MusicHub");
pub const HUB_HTML: &str = include_str!("hub.html");
pub const BG_DARK_JPG: &[u8] = include_bytes!("assets/bg_dark.jpg");
pub const BG_LIGHT_JPG: &[u8] = include_bytes!("assets/bg_light.jpg");
pub const BG_TET_DARK_JPG: &[u8] = include_bytes!("assets/bg_tet_dark.jpg");
pub const BG_TET_LIGHT_JPG: &[u8] = include_bytes!("assets/bg_tet_light.jpg");

const INITIAL_SIZE: (f32, f32) = (1180.0, 845.0);
const MIN_SIZE: (f32, f32) = (640.0, 480.0);
/// Bán kính bo góc lớn cho cửa sổ Music Hub (dp).
const CORNER_RADIUS_DP: f32 = 20.0;
const DWMWA_DARK: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubWinStatus {
    Active,
    Hidden,
    Restored,
    Destroyed,
}

pub struct MusicHubWindow {
    pub hwnd: HWND,
    dark: bool,
    hidden: bool,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    pending_url: String,
    nav_ready: bool,
    queued_messages: Vec<String>,
}

impl MusicHubWindow {
    pub fn open(monitor: &MonitorInfo, app_url: &str, dark: bool) -> Result<Self> {
        let scale = (monitor.dpi as f32 / 96.0).max(1.0);
        let avail_w = (monitor.work.right - monitor.work.left - 32).max(640);
        let avail_h = (monitor.work.bottom - monitor.work.top - 32).max(480);
        let w = ((INITIAL_SIZE.0 * scale) as i32).min(avail_w);
        let h = ((INITIAL_SIZE.1 * scale) as i32).min(avail_h);
        let x = monitor.work.left + ((monitor.work.right - monitor.work.left) - w) / 2;
        let y = monitor.work.top + ((monitor.work.bottom - monitor.work.top) - h) / 2;

        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                MUSICHUB_CLASS,
                w!("NotchNeik Music Hub"),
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

        let win = Self {
            hwnd,
            dark,
            hidden: false,
            controller: None,
            webview: None,
            pending_url: app_url.to_string(),
            nav_ready: false,
            queued_messages: Vec::new(),
        };
        win.apply_dwm_attributes();
        win.apply_corner_region();

        unsafe {
            // Kích hoạt tính lại `WM_NCCALCSIZE` ngay từ đầu để bỏ khung tiêu đề cổ điển.
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }

        begin_async_webview_init(hwnd);
        Ok(win)
    }

    fn resume_webview(&mut self) {
        self.hidden = false;
        if let Some(wv) = &self.webview {
            unsafe {
                if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
                    let _ = wv3.Resume();
                }
            }
        }
    }

    fn suspend_webview(&mut self) {
        self.hidden = true;
        if let Some(ctrl) = &self.controller {
            unsafe {
                let _ = ctrl.SetIsVisible(false);
            }
        }
        // Cho WebView2 ngủ đông ngay sau khi ẩn/thu nhỏ để Windows thu hồi RAM/CPU của tiến trình Renderer.
        if let Some(wv) = &self.webview {
            unsafe {
                if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
                    let _ = wv3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|hr, ok| {
                        if hr.is_ok() && ok {
                            crate::pinfo!("musichub: webview2 suspended to save RAM");
                        }
                        Ok(())
                    })));
                }
            }
        }
    }

    fn reveal_controller(&self) {
        if let Some(ctrl) = &self.controller {
            unsafe {
                let _ = ctrl.SetIsVisible(true);
                let mut rc = RECT::default();
                if GetClientRect(self.hwnd, &mut rc).is_ok() && rc.right > rc.left && rc.bottom > rc.top {
                    // Đổi nhẹ 1px rồi trả về kích thước thật để ép Chromium WebView2 dựng lại
                    // bề mặt DirectComposition sau khi ẩn/thu nhỏ, tránh lỗi màn hình đen góc nhỏ.
                    let mut nudge = rc;
                    nudge.right = (rc.right - 1).max(rc.left + 1);
                    let _ = ctrl.SetBounds(nudge);
                    let _ = ctrl.SetBounds(rc);
                }
                let _ = ctrl.NotifyParentWindowPositionChanged();
                let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }

    pub fn bring_to_front(&mut self) {
        self.resume_webview();
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            } else if !IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.apply_corner_region();
        self.reveal_controller();
    }

    pub fn hide(&mut self) {
        self.suspend_webview();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn set_dark(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            self.apply_dwm_attributes();
        }
    }

    fn apply_dwm_attributes(&self) {
        let dark_on = BOOL::from(self.dark);
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_DARK,
                &dark_on as *const BOOL as *const _,
                std::mem::size_of::<BOOL>() as u32,
            );
        }
        if let Some(ctrl) = &self.controller {
            unsafe {
                if let Ok(ctrl2) = ctrl.cast::<ICoreWebView2Controller2>() {
                    let bg = if self.dark {
                        COREWEBVIEW2_COLOR { A: 255, R: 5, G: 7, B: 12 }
                    } else {
                        COREWEBVIEW2_COLOR {
                            A: 255,
                            R: 248,
                            G: 250,
                            B: 254,
                        }
                    };
                    let _ = ctrl2.SetDefaultBackgroundColor(bg);
                }
            }
        }
    }

    /// Gắn `ICoreWebView2Controller` sau khi khởi tạo bất đồng bộ hoàn tất.
    pub fn attach_webview(&mut self, controller: ICoreWebView2Controller, webview: ICoreWebView2) {
        unsafe {
            if let Ok(ctrl2) = controller.cast::<ICoreWebView2Controller2>() {
                let bg = if self.dark {
                    COREWEBVIEW2_COLOR { A: 255, R: 4, G: 6, B: 12 }
                } else {
                    COREWEBVIEW2_COLOR {
                        A: 255,
                        R: 255,
                        G: 255,
                        B: 255,
                    }
                };
                let _ = ctrl2.SetDefaultBackgroundColor(bg);
            }
            if let Ok(settings) = webview.Settings() {
                let _ = settings.SetAreDefaultContextMenusEnabled(false);
                let _ = settings.SetAreDevToolsEnabled(false);
                let _ = settings.SetIsStatusBarEnabled(false);
                let _ = settings.SetIsZoomControlEnabled(false);
                if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                    let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
                }
                if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
                    let _ = s5.SetIsPinchZoomEnabled(false);
                }
                if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
                    let _ = s6.SetIsSwipeNavigationEnabled(false);
                }
            }

            let hwnd = self.hwnd;
            let mut token = EventRegistrationToken::default();
            let _ = webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_wv, args| {
                    if let Some(args) = args {
                        let mut raw = PWSTR(ptr::null_mut());
                        if args.WebMessageAsJson(&mut raw).is_ok() && !raw.is_null() {
                            let json_str = take_pwstr(raw);
                            handle_incoming_web_message(hwnd, &json_str);
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );

            let nav_hwnd = self.hwnd;
            let mut nav_token = EventRegistrationToken::default();
            let _ = webview.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_wv, _args| {
                    crate::app::with_app(|app| {
                        app.mark_musichub_nav_ready(nav_hwnd);
                    });
                    Ok(())
                })),
                &mut nav_token,
            );

            self.resize_bounds_with(&controller);
            let _ = controller.SetIsVisible(true);

            let url_pw = CoTaskMemPWSTR::from(self.pending_url.as_str());
            let _ = webview.Navigate(*url_pw.as_ref().as_pcwstr());
        }

        self.controller = Some(controller);
        self.webview = Some(webview);
    }

    /// Cắt bo góc lớn (20dp) theo đúng kích thước cửa sổ thực tế để không bị lệch khung,
    /// và tự động bỏ bo góc khi phóng to toàn màn hình.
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

    fn post_win_state(&mut self) {
        let maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
        let msg = format!(r#"{{"event":"win_state","maximized":{maximized}}}"#);
        self.post_json(&msg);
    }

    pub fn on_navigation_completed(&mut self) {
        self.nav_ready = true;
        self.post_win_state();
        let pending = std::mem::take(&mut self.queued_messages);
        for msg in pending {
            self.post_json(&msg);
        }
    }

    pub fn post_json(&mut self, json_str: &str) {
        // Không gửi thông điệp khi cửa sổ đang ẩn/ngủ đông để tránh đánh thức WebView2.
        if self.hidden {
            return;
        }
        if self.nav_ready {
            if let Some(wv) = &self.webview {
                unsafe {
                    let h = HSTRING::from(json_str);
                    let _ = wv.PostWebMessageAsJson(PCWSTR(h.as_ptr()));
                }
            }
        } else {
            if self.queued_messages.len() >= 24 {
                self.queued_messages.remove(0);
            }
            self.queued_messages.push(json_str.to_string());
        }
    }

    fn resize_bounds(&self) {
        if let Some(ctrl) = &self.controller {
            self.resize_bounds_with(ctrl);
        }
    }

    fn resize_bounds_with(&self, ctrl: &ICoreWebView2Controller) {
        let mut rc = RECT::default();
        unsafe {
            if GetClientRect(self.hwnd, &mut rc).is_ok() && rc.right > rc.left && rc.bottom > rc.top {
                let _ = ctrl.SetBounds(rc);
            }
        }
    }

    /// Xử lý thông điệp Win32 tĩnh không cần mượn `App` (hoạt động ngay cả bên trong `CreateWindowExW`).
    pub fn pre_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_NCCALCSIZE if wp.0 != 0 => {
                unsafe {
                    if IsZoomed(hwnd).as_bool() {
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
            WM_NCACTIVATE => {
                // Tránh Win32 vẽ đè thanh tiêu đề cổ điển khi cửa sổ nhận/mất tiêu điểm.
                Some(LRESULT(1))
            }
            WM_GETMINMAXINFO => {
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
                let s = dpi / 96.0;
                let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize.x = (MIN_SIZE.0 * s) as i32;
                info.ptMinTrackSize.y = (MIN_SIZE.1 * s) as i32;
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// Xử lý thông điệp Win32 của cửa sổ Music Hub.
    pub fn handle_wndproc(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> (Option<LRESULT>, HubWinStatus) {
        if let Some(r) = Self::pre_wndproc(self.hwnd, msg, wp, lp) {
            return (Some(r), HubWinStatus::Active);
        }
        match msg {
            WM_SIZE => {
                if wp.0 == SIZE_MINIMIZED as usize {
                    if !self.hidden {
                        self.suspend_webview();
                        return (Some(LRESULT(0)), HubWinStatus::Hidden);
                    }
                    return (Some(LRESULT(0)), HubWinStatus::Active);
                }
                let was_hidden = self.hidden;
                if was_hidden {
                    self.resume_webview();
                    self.apply_corner_region();
                    self.reveal_controller();
                    self.post_win_state();
                    return (Some(LRESULT(0)), HubWinStatus::Restored);
                }
                self.resize_bounds();
                self.apply_corner_region();
                self.post_win_state();
                (Some(LRESULT(0)), HubWinStatus::Active)
            }
            WM_MOVE => {
                if let Some(ctrl) = &self.controller {
                    unsafe {
                        let _ = ctrl.NotifyParentWindowPositionChanged();
                    }
                }
                (None, HubWinStatus::Active)
            }
            WM_ERASEBKGND => (Some(LRESULT(1)), HubWinStatus::Active),
            WM_PAINT => {
                unsafe {
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = BeginPaint(self.hwnd, &mut ps);
                    let color = if self.dark {
                        COLORREF(0x000C_0705) // BGR cho #05070C
                    } else {
                        COLORREF(0x00FE_FAF8) // BGR cho #F8FAFE
                    };
                    let brush = CreateSolidBrush(color);
                    FillRect(hdc, &ps.rcPaint, brush);
                    let _ = DeleteObject(brush);
                    let _ = EndPaint(self.hwnd, &ps);
                }
                (Some(LRESULT(0)), HubWinStatus::Active)
            }
            WM_CLOSE => {
                // Ẩn cửa sổ thay vì hủy WebView2 để lần mở sau hiển thị tức thì (< 16ms).
                self.hide();
                (Some(LRESULT(0)), HubWinStatus::Hidden)
            }
            WM_NCDESTROY => (Some(LRESULT(0)), HubWinStatus::Destroyed),
            _ => (None, HubWinStatus::Active),
        }
    }
}

impl Drop for MusicHubWindow {
    fn drop(&mut self) {
        if let Some(ctrl) = self.controller.take() {
            unsafe {
                let _ = ctrl.Close();
            }
        }
        unsafe {
            if IsWindow(self.hwnd).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn begin_async_webview_init(hwnd: HWND) {
    let user_data_dir = paths::webview2_dir();
    let _ = std::fs::create_dir_all(&user_data_dir);
    let udf_wide: Vec<u16> = user_data_dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();

    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
        if let Err(e) = res {
            crate::pwarn!("musichub: WebView2 environment error ({e})");
            return Ok(());
        }
        let Some(env) = env else {
            return Ok(());
        };
        if !unsafe { IsWindow(hwnd).as_bool() } {
            return Ok(());
        }

        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |c_res, ctrl| {
            if let Err(e) = c_res {
                crate::pwarn!("musichub: WebView2 controller error ({e})");
                return Ok(());
            }
            let Some(ctrl) = ctrl else {
                return Ok(());
            };
            if !unsafe { IsWindow(hwnd).as_bool() } {
                unsafe {
                    let _ = ctrl.Close();
                }
                return Ok(());
            }
            let Ok(wv) = (unsafe { ctrl.CoreWebView2() }) else {
                return Ok(());
            };
            crate::app::with_app(|app| {
                app.attach_musichub_webview(hwnd, ctrl, wv);
            });
            Ok(())
        }));

        unsafe {
            if let Err(e) = env.CreateCoreWebView2Controller(hwnd, &ctrl_handler) {
                crate::pwarn!("musichub: CreateCoreWebView2Controller failed ({e})");
            }
        }
        Ok(())
    }));

    unsafe {
        if let Err(e) = CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), PCWSTR(udf_wide.as_ptr()), None, &env_handler) {
            crate::pwarn!("musichub: CreateCoreWebView2EnvironmentWithOptions failed ({e})");
        }
    }
}

fn handle_incoming_web_message(hwnd: HWND, json_str: &str) {
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        return;
    };
    let Some(kind) = val.get("type").and_then(Value::as_str) else {
        return;
    };

    // Các lệnh điều khiển khung cửa sổ thực thi trực tiếp trên luồng giao diện Win32.
    match kind {
        "win_drag" => unsafe {
            let _ = ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
            return;
        },
        "win_minimize" => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            return;
        },
        "win_maximize" => unsafe {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            return;
        },
        "win_close" => unsafe {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            return;
        },
        "yt_login" => {
            crate::app::with_app(|app| {
                app.open_yt_login();
            });
            return;
        }
        "yt_logout" => {
            crate::app::with_app(|app| {
                app.logout_yt();
            });
            return;
        }
        "sp_login" => {
            crate::app::with_app(|app| {
                app.open_sp_login();
            });
            return;
        }
        "sp_logout" => {
            crate::app::with_app(|app| {
                app.logout_sp();
            });
            return;
        }
        "win_resize" => {
            let edge = val.get("edge").and_then(Value::as_str).unwrap_or("");
            // Dùng `WM_SYSCOMMAND` + `SC_SIZE + WMSZ_*` để hoạt động tin cậy từ bên trong WebView2.
            let wmsz: usize = match edge {
                "w" => 1,  // WMSZ_LEFT
                "e" => 2,  // WMSZ_RIGHT
                "n" => 3,  // WMSZ_TOP
                "nw" => 4, // WMSZ_TOPLEFT
                "ne" => 5, // WMSZ_TOPRIGHT
                "s" => 6,  // WMSZ_BOTTOM
                "sw" => 7, // WMSZ_BOTTOMLEFT
                "se" => 8, // WMSZ_BOTTOMRIGHT
                _ => return,
            };
            unsafe {
                if !IsZoomed(hwnd).as_bool() {
                    let _ = ReleaseCapture();
                    SendMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_SIZE as usize + wmsz), LPARAM(0));
                }
            }
            return;
        }
        _ => {}
    }

    // Các lệnh âm nhạc chuyển thẳng cho `MusicHubService`.
    crate::app::with_app(|app| {
        app.forward_musichub_ui_cmd(json_str);
    });
}
