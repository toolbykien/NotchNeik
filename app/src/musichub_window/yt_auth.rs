//! Cửa sổ đăng nhập YouTube Music bằng WebView2 và lưu trữ phiên cookie an toàn bằng Windows DPAPI.

use crate::paths;
use crate::window::MonitorInfo;
use serde::{Deserialize, Serialize};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    GetCookiesCompletedHandler, NavigationCompletedEventHandler,
};
use windows::core::{w, Interface, Result, PCWSTR, PWSTR};
use windows::Win32::Foundation::{LocalFree, BOOL, HLOCAL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::EventRegistrationToken;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const YTM_LOGIN_CLASS: PCWSTR = w!("NotchNeik.YtLogin");

const YTM_LOGIN_URL: &str =
    "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const DWMWA_DARK: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);

/// Phiên xác thực YouTube Music trích xuất từ WebView2 sau khi người dùng đăng nhập.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct YtAuthSession {
    pub cookie: String,
    pub sapisid: String,
}

impl YtAuthSession {
    pub fn is_valid(&self) -> bool {
        !self.cookie.trim().is_empty() && !self.sapisid.trim().is_empty()
    }
}

/// Mã hóa và lưu phiên đăng nhập YouTube Music theo phạm vi tài khoản Windows hiện tại (DPAPI).
pub fn save_session(session: &YtAuthSession) -> std::io::Result<()> {
    let plain = serde_json::to_vec(session).map_err(std::io::Error::other)?;
    let encrypted = dpapi_protect(&plain)?;
    let path = paths::yt_auth_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, encrypted)
}

/// Đọc và giải mã phiên đăng nhập YouTube Music đã lưu (nếu có).
pub fn load_session() -> Option<YtAuthSession> {
    let raw = std::fs::read(paths::yt_auth_path()).ok()?;
    let plain = dpapi_unprotect(&raw).ok()?;
    let session: YtAuthSession = serde_json::from_slice(&plain).ok()?;
    session.is_valid().then_some(session)
}

/// Xóa phiên đăng nhập và xóa hồ sơ cookie WebView2 đăng nhập để lần sau có thể chọn tài khoản khác.
pub fn clear_session() {
    let _ = std::fs::remove_file(paths::yt_auth_path());
    let _ = std::fs::remove_dir_all(paths::webview2_yt_auth_dir());
}

fn dpapi_protect(plain: &[u8]) -> std::io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe {
        CryptProtectData(
            &input,
            w!("NotchNeik.YtMusicAuth"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok.is_err() || output.pbData.is_null() {
        return Err(std::io::Error::other("CryptProtectData failed"));
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        let _ = LocalFree(HLOCAL(output.pbData as _));
    }
    Ok(bytes)
}

fn dpapi_unprotect(cipher: &[u8]) -> std::io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) };
    if ok.is_err() || output.pbData.is_null() {
        return Err(std::io::Error::other("CryptUnprotectData failed"));
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        let _ = LocalFree(HLOCAL(output.pbData as _));
    }
    Ok(bytes)
}

/// Cửa sổ WebView2 độc lập dùng để người dùng đăng nhập tài khoản Google / YouTube Music.
pub struct YtLoginWindow {
    pub hwnd: HWND,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
}

impl YtLoginWindow {
    pub fn open(monitor: &MonitorInfo, dark: bool) -> Result<Self> {
        let scale = (monitor.dpi as f32 / 96.0).max(1.0);
        let w = (520.0 * scale) as i32;
        let h = (680.0 * scale) as i32;
        let x = monitor.work.left + ((monitor.work.right - monitor.work.left) - w) / 2;
        let y = monitor.work.top + ((monitor.work.bottom - monitor.work.top) - h) / 2;

        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                YTM_LOGIN_CLASS,
                w!("NotchNeik — YouTube Music"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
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

        let dark_on = BOOL::from(dark);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_DARK,
                &dark_on as *const BOOL as *const _,
                std::mem::size_of::<BOOL>() as u32,
            );
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }

        begin_login_webview_init(hwnd);
        Ok(Self {
            hwnd,
            controller: None,
            webview: None,
        })
    }

    pub fn bring_to_front(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn attach_webview(&mut self, controller: ICoreWebView2Controller, webview: ICoreWebView2) {
        unsafe {
            if let Ok(settings) = webview.Settings() {
                let _ = settings.SetAreDefaultContextMenusEnabled(false);
                let _ = settings.SetAreDevToolsEnabled(false);
                let _ = settings.SetIsStatusBarEnabled(false);
                let _ = settings.SetIsZoomControlEnabled(false);
                if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                    let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
                }
            }
            let nav_hwnd = self.hwnd;
            let completed = Arc::new(AtomicBool::new(false));
            let mut token = EventRegistrationToken::default();
            let _ = webview.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |wv, _args| {
                    if completed.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let Some(wv) = wv else {
                        return Ok(());
                    };
                    let mut raw_url = PWSTR(ptr::null_mut());
                    if wv.Source(&mut raw_url).is_ok() && !raw_url.is_null() {
                        let url = take_pwstr(raw_url);
                        if url.starts_with("https://music.youtube.com") {
                            probe_ytmusic_cookies(&wv, nav_hwnd, Arc::clone(&completed));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );

            self.resize_bounds_with(&controller);
            let _ = controller.SetIsVisible(true);
            let url_pw = CoTaskMemPWSTR::from(YTM_LOGIN_URL);
            let _ = webview.Navigate(*url_pw.as_ref().as_pcwstr());
        }
        self.controller = Some(controller);
        self.webview = Some(webview);
    }

    fn resize_bounds(&self) {
        if let Some(ctrl) = &self.controller {
            self.resize_bounds_with(ctrl);
        }
    }

    fn resize_bounds_with(&self, ctrl: &ICoreWebView2Controller) {
        let mut rc = RECT::default();
        unsafe {
            if GetClientRect(self.hwnd, &mut rc).is_ok() {
                let _ = ctrl.SetBounds(rc);
            }
        }
    }

    /// Trả về `(Option<LRESULT>, closed)`.
    pub fn handle_wndproc(&mut self, msg: u32, _wp: WPARAM, _lp: LPARAM) -> (Option<LRESULT>, bool) {
        match msg {
            WM_SIZE => {
                self.resize_bounds();
                (Some(LRESULT(0)), false)
            }
            WM_MOVE => {
                if let Some(ctrl) = &self.controller {
                    unsafe {
                        let _ = ctrl.NotifyParentWindowPositionChanged();
                    }
                }
                (None, false)
            }
            WM_CLOSE => {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
                (Some(LRESULT(0)), true)
            }
            WM_NCDESTROY => (Some(LRESULT(0)), true),
            _ => (None, false),
        }
    }
}

impl Drop for YtLoginWindow {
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

fn begin_login_webview_init(hwnd: HWND) {
    let user_data_dir = paths::webview2_yt_auth_dir();
    let _ = std::fs::create_dir_all(&user_data_dir);
    let udf_wide: Vec<u16> = user_data_dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();

    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
        if let Err(e) = res {
            crate::pwarn!("yt_login: WebView2 env error ({e})");
            return Ok(());
        }
        let Some(env) = env else { return Ok(()) };
        if !unsafe { IsWindow(hwnd).as_bool() } {
            return Ok(());
        }
        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |c_res, ctrl| {
            if let Err(e) = c_res {
                crate::pwarn!("yt_login: controller error ({e})");
                return Ok(());
            }
            let Some(ctrl) = ctrl else { return Ok(()) };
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
                app.attach_yt_login_webview(hwnd, ctrl, wv);
            });
            Ok(())
        }));
        unsafe {
            let _ = env.CreateCoreWebView2Controller(hwnd, &ctrl_handler);
        }
        Ok(())
    }));

    unsafe {
        let _ = CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), PCWSTR(udf_wide.as_ptr()), None, &env_handler);
    }
}

fn probe_ytmusic_cookies(wv: &ICoreWebView2, hwnd: HWND, completed: Arc<AtomicBool>) {
    let Ok(wv2) = wv.cast::<ICoreWebView2_2>() else {
        return;
    };
    let Ok(mgr) = (unsafe { wv2.CookieManager() }) else {
        return;
    };
    let handler = GetCookiesCompletedHandler::create(Box::new(move |res, list| {
        if res.is_err() || completed.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Some(list) = list else { return Ok(()) };
        let mut count = 0u32;
        if unsafe { list.Count(&mut count) }.is_err() {
            return Ok(());
        }

        let mut pairs = Vec::with_capacity(count as usize);
        let mut sapisid = String::new();
        let mut has_sid = false;

        for i in 0..count {
            let Ok(cookie) = (unsafe { list.GetValueAtIndex(i) }) else {
                continue;
            };
            let mut raw_name = PWSTR(ptr::null_mut());
            let mut raw_val = PWSTR(ptr::null_mut());
            if unsafe { cookie.Name(&mut raw_name) }.is_ok()
                && unsafe { cookie.Value(&mut raw_val) }.is_ok()
                && !raw_name.is_null()
                && !raw_val.is_null()
            {
                let name = take_pwstr(raw_name);
                let val = take_pwstr(raw_val);
                if name == "__Secure-3PAPISID" || (name == "SAPISID" && sapisid.is_empty()) {
                    sapisid = val.clone();
                }
                if name == "SID" || name == "__Secure-3PSID" {
                    has_sid = true;
                }
                if !name.is_empty() {
                    pairs.push(format!("{name}={val}"));
                }
            }
        }

        if has_sid && !sapisid.is_empty() && !completed.swap(true, Ordering::SeqCst) {
            let session = YtAuthSession {
                cookie: pairs.join("; "),
                sapisid,
            };
            if let Err(e) = save_session(&session) {
                crate::pwarn!("yt_login: save_session failed ({e})");
            }
            crate::app::with_app(|app| {
                app.complete_yt_login(hwnd, session);
            });
        }
        Ok(())
    }));

    unsafe {
        let _ = mgr.GetCookies(w!("https://music.youtube.com"), &handler);
    }
}
