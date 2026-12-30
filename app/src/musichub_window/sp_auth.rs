//! Cửa sổ đăng nhập Spotify bằng WebView2 và lưu trữ phiên token an toàn bằng Windows DPAPI.
//!
//! Thay vì tự tạo chữ ký TOTP ngoài, cửa sổ WebView2 chạy chính trang `open.spotify.com`
//! để người dùng đăng nhập (kể cả Google/Apple/2FA), sau đó bắt lại Bearer token đã xác thực
//! khi xác nhận có cookie `sp_dc` của phiên đăng nhập.

use crate::paths;
use crate::window::MonitorInfo;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler, CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, GetCookiesCompletedHandler, WebMessageReceivedEventHandler,
};
use windows::core::{w, Interface, Result, PCWSTR, PWSTR};
use windows::Win32::Foundation::{LocalFree, BOOL, HLOCAL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::EventRegistrationToken;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const SP_LOGIN_CLASS: PCWSTR = w!("NotchNeik.SpLogin");

const SP_LOGIN_URL: &str = "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";
const DWMWA_DARK: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);

/// Script tiêm trước khi tài liệu khởi chạy để bắt Bearer token đã đăng nhập trên `open.spotify.com`.
const SP_TOKEN_HOOK_JS: &str = r#"
(() => {
  if (window.__nnSpHooked) return;
  window.__nnSpHooked = true;
  let sent = '';
  const report = (tok) => {
    if (!tok || typeof tok !== 'string') return;
    const clean = tok.replace(/^Bearer\s+/i, '').trim();
    if (clean.length < 40 || clean === sent) return;
    if (location.hostname !== 'open.spotify.com') return;
    sent = clean;
    try {
      window.chrome.webview.postMessage(JSON.stringify({ type: 'sp_token', token: clean }));
    } catch (_) {}
  };

  const origFetch = window.fetch;
  if (typeof origFetch === 'function') {
    window.fetch = function(input, init) {
      try {
        const url = typeof input === 'string' ? input : (input && input.url) || '';
        if (url.includes('api.spotify.com') || url.includes('api-partner.spotify.com')) {
          const hdrs = (init && init.headers) || (input && input.headers);
          if (hdrs) {
            let auth = '';
            if (typeof hdrs.get === 'function') auth = hdrs.get('authorization') || hdrs.get('Authorization') || '';
            else if (Array.isArray(hdrs)) {
              const found = hdrs.find((kv) => String(kv[0]).toLowerCase() === 'authorization');
              if (found) auth = found[1];
            } else {
              auth = hdrs.Authorization || hdrs.authorization || '';
            }
            if (/^Bearer\s+/i.test(auth)) report(auth);
          }
        }
      } catch (_) {}
      return origFetch.apply(this, arguments);
    };
  }

  const origSetHdr = XMLHttpRequest.prototype.setRequestHeader;
  XMLHttpRequest.prototype.setRequestHeader = function(name, value) {
    try {
      if (String(name).toLowerCase() === 'authorization' && /^Bearer\s+/i.test(String(value))) {
        report(String(value));
      }
    } catch (_) {}
    return origSetHdr.apply(this, arguments);
  };

  const scanSessionScript = () => {
    if (location.hostname !== 'open.spotify.com') return;
    const el = document.getElementById('session');
    if (el && el.textContent) {
      try {
        const data = JSON.parse(el.textContent);
        if (data && data.accessToken && data.isAnonymous === false) {
          report(data.accessToken);
        }
      } catch (_) {}
    }
  };
  document.addEventListener('DOMContentLoaded', scanSessionScript);
  window.addEventListener('load', scanSessionScript);
})();
"#;

/// Phiên xác thực Spotify lưu bằng DPAPI.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SpAuthSession {
    pub access_token: String,
    pub sp_dc: String,
}

impl SpAuthSession {
    pub fn is_valid(&self) -> bool {
        !self.access_token.trim().is_empty() && !self.sp_dc.trim().is_empty()
    }
}

/// Mã hóa và lưu phiên đăng nhập Spotify theo phạm vi tài khoản Windows hiện tại (DPAPI).
pub fn save_session(session: &SpAuthSession) -> std::io::Result<()> {
    let plain = serde_json::to_vec(session).map_err(std::io::Error::other)?;
    let encrypted = dpapi_protect(&plain)?;
    let path = paths::sp_auth_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, encrypted)
}

/// Đọc và giải mã phiên đăng nhập Spotify đã lưu (nếu có).
pub fn load_session() -> Option<SpAuthSession> {
    let raw = std::fs::read(paths::sp_auth_path()).ok()?;
    let plain = dpapi_unprotect(&raw).ok()?;
    let session: SpAuthSession = serde_json::from_slice(&plain).ok()?;
    session.is_valid().then_some(session)
}

/// Chỉ xóa tệp token (giữ lại hồ sơ WebView2 để làm mới nhanh khi token hết hạn).
pub fn clear_token_only() {
    let _ = std::fs::remove_file(paths::sp_auth_path());
}

/// Đăng xuất hoàn toàn: xóa cả token lẫn hồ sơ cookie WebView2 để chọn tài khoản khác.
pub fn clear_session() {
    let _ = std::fs::remove_file(paths::sp_auth_path());
    let _ = std::fs::remove_dir_all(paths::webview2_sp_auth_dir());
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
            w!("NotchNeik.SpotifyAuth"),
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

/// Cửa sổ WebView2 độc lập dùng để người dùng đăng nhập Spotify.
pub struct SpLoginWindow {
    pub hwnd: HWND,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
}

impl SpLoginWindow {
    pub fn open(monitor: &MonitorInfo, dark: bool) -> Result<Self> {
        let scale = (monitor.dpi as f32 / 96.0).max(1.0);
        let w = (520.0 * scale) as i32;
        let h = (680.0 * scale) as i32;
        let x = monitor.work.left + ((monitor.work.right - monitor.work.left) - w) / 2;
        let y = monitor.work.top + ((monitor.work.bottom - monitor.work.top) - h) / 2;

        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                SP_LOGIN_CLASS,
                w!("NotchNeik — Spotify"),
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

        begin_sp_login_webview_init(hwnd);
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
                let _ = settings.SetIsWebMessageEnabled(true);
                if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                    let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
                }
            }
            let nav_hwnd = self.hwnd;
            let completed = Arc::new(AtomicBool::new(false));
            let mut msg_tok = EventRegistrationToken::default();
            let _ = webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |wv, args| {
                    if completed.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let (Some(wv), Some(args)) = (wv, args) else {
                        return Ok(());
                    };
                    let mut raw_msg = PWSTR(ptr::null_mut());
                    if args.TryGetWebMessageAsString(&mut raw_msg).is_ok() && !raw_msg.is_null() {
                        let json_str = take_pwstr(raw_msg);
                        if let Ok(val) = serde_json::from_str::<Value>(&json_str) {
                            if val.get("type").and_then(Value::as_str) == Some("sp_token") {
                                if let Some(tok) = val.get("token").and_then(Value::as_str).filter(|s| s.len() >= 40) {
                                    verify_sp_cookie_and_complete(&wv, nav_hwnd, tok.to_string(), Arc::clone(&completed));
                                }
                            }
                        }
                    }
                    Ok(())
                })),
                &mut msg_tok,
            );

            let script_pw = CoTaskMemPWSTR::from(SP_TOKEN_HOOK_JS);
            let wv_for_nav = webview.clone();
            let _ = webview.AddScriptToExecuteOnDocumentCreated(
                *script_pw.as_ref().as_pcwstr(),
                &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_res, _id| {
                    let url_pw = CoTaskMemPWSTR::from(SP_LOGIN_URL);
                    let _ = wv_for_nav.Navigate(*url_pw.as_ref().as_pcwstr());
                    Ok(())
                })),
            );

            self.resize_bounds_with(&controller);
            let _ = controller.SetIsVisible(true);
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

impl Drop for SpLoginWindow {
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

fn begin_sp_login_webview_init(hwnd: HWND) {
    let user_data_dir = paths::webview2_sp_auth_dir();
    let _ = std::fs::create_dir_all(&user_data_dir);
    let udf_wide: Vec<u16> = user_data_dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();

    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
        if let Err(e) = res {
            crate::pwarn!("sp_login: WebView2 env error ({e})");
            return Ok(());
        }
        let Some(env) = env else { return Ok(()) };
        if !unsafe { IsWindow(hwnd).as_bool() } {
            return Ok(());
        }
        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |c_res, ctrl| {
            if let Err(e) = c_res {
                crate::pwarn!("sp_login: controller error ({e})");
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
                app.attach_sp_login_webview(hwnd, ctrl, wv);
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

/// Chỉ xác nhận hoàn tất đăng nhập khi vừa có Bearer token vừa có cookie `sp_dc` (đã đăng nhập thật, không phải khách).
fn verify_sp_cookie_and_complete(wv: &ICoreWebView2, hwnd: HWND, access_token: String, completed: Arc<AtomicBool>) {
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
        if unsafe { list.Count(&mut count) }.is_err() || count == 0 {
            return Ok(());
        }
        let mut sp_dc = String::new();
        for i in 0..count {
            let Ok(cookie) = (unsafe { list.GetValueAtIndex(i) }) else {
                continue;
            };
            let mut n_raw = PWSTR(ptr::null_mut());
            let mut v_raw = PWSTR(ptr::null_mut());
            if unsafe { cookie.Name(&mut n_raw) }.is_ok() && unsafe { cookie.Value(&mut v_raw) }.is_ok() {
                let name = if n_raw.is_null() { String::new() } else { take_pwstr(n_raw) };
                let val = if v_raw.is_null() { String::new() } else { take_pwstr(v_raw) };
                if name == "sp_dc" && !val.trim().is_empty() {
                    sp_dc = val;
                    break;
                }
            }
        }

        if !sp_dc.is_empty() && !completed.swap(true, Ordering::SeqCst) {
            let session = SpAuthSession { access_token, sp_dc };
            if let Err(e) = save_session(&session) {
                crate::pwarn!("sp_login: save_session failed ({e})");
            }
            crate::app::with_app(|app| {
                app.complete_sp_login(hwnd, session);
            });
        }
        Ok(())
    }));

    let uri_pw = CoTaskMemPWSTR::from("https://open.spotify.com/");
    unsafe {
        let _ = mgr.GetCookies(*uri_pw.as_ref().as_pcwstr(), &handler);
    }
}
