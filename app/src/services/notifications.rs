//! Dịch vụ theo dõi toast thông báo ứng dụng Windows 10/11 bằng UI Automation.
//!
//! Dùng `CUIAutomation` thay vì WinRT `UserNotificationListener` vì app là tệp
//! `.exe` Win32 không đóng gói MSIX (không có package identity).

use crate::events::{AppEvent, EventSink};
use notchneik_core::app_notify::{normalize_notice, NoticeDeduper};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{Result, PWSTR, VARIANT};
use windows::Win32::Foundation::{CloseHandle, BOOL, E_FAIL, HWND, LPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_TextControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible};

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const DEDUPE_WINDOW_S: f64 = 12.0;

pub struct NotificationService {
    stop: Arc<AtomicBool>,
    wake_tx: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl NotificationService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let (wake_tx, wake_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notchneik-notify".into())
            .spawn(move || worker(sink, stop_bg, wake_rx))
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("notify thread: {e}")))?;
        Ok(Self {
            stop,
            wake_tx,
            thread: Some(thread),
        })
    }
}

impl Drop for NotificationService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.wake_tx.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct ComMta(bool);
impl ComMta {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}
impl Drop for ComMta {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn worker(sink: EventSink, stop: Arc<AtomicBool>, wake_rx: mpsc::Receiver<()>) {
    super::background_thread();
    let _com = ComMta::enter();
    let Ok(uia) = (unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }) else {
        crate::pwarn!("notify: UIAutomation unavailable");
        return;
    };
    let Ok(cond) = (unsafe { uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TextControlTypeId.0)) }) else {
        return;
    };
    let mut deduper = NoticeDeduper::new(DEDUPE_WINDOW_S);

    while !stop.load(Ordering::Relaxed) {
        let hwnds = find_toast_windows();
        let now = crate::clock::mono();
        for hwnd in hwnds {
            if let Some((app, title, body)) = read_toast_texts(&uia, &cond, hwnd) {
                if let Some(notice) = normalize_notice(&app, &title, &body) {
                    if deduper.accept(&notice, now) {
                        sink.send(AppEvent::AppNotice(notice));
                    }
                }
            }
        }
        match wake_rx.recv_timeout(POLL_INTERVAL) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn find_toast_windows() -> Vec<HWND> {
    let mut out: Vec<HWND> = Vec::new();
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        if !unsafe { IsWindowVisible(hwnd).as_bool() } {
            return BOOL(1);
        }
        let mut cls = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut cls) };
        if len <= 0 {
            return BOOL(1);
        }
        let class_name = String::from_utf16_lossy(&cls[..len as usize]);
        if class_name != "Windows.UI.Core.CoreWindow" {
            return BOOL(1);
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if is_shell_experience_host(pid) {
            let list = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
            list.push(hwnd);
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut Vec<HWND> as isize));
    }
    out
}

fn is_shell_experience_host(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Ok(proc_h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) };
    unsafe {
        let _ = CloseHandle(proc_h);
    }
    if ok.is_err() || len == 0 {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
    path.ends_with("\\shellexperiencehost.exe")
}

fn read_toast_texts(
    uia: &IUIAutomation,
    cond: &windows::Win32::UI::Accessibility::IUIAutomationCondition,
    hwnd: HWND,
) -> Option<(String, String, String)> {
    let elem = unsafe { uia.ElementFromHandle(hwnd) }.ok()?;
    let found = unsafe { elem.FindAll(TreeScope_Descendants, cond) }.ok()?;
    let count = unsafe { found.Length() }.ok()?;
    let mut app = String::new();
    let mut title = String::new();
    let mut body = String::new();
    let mut fallback: Vec<String> = Vec::new();
    for i in 0..count.min(24) {
        let Ok(el) = (unsafe { found.GetElement(i) }) else {
            continue;
        };
        let aid = unsafe { el.CurrentAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
        let name = unsafe { el.CurrentName() }.map(|b| b.to_string()).unwrap_or_default();
        let text = name.trim();
        if text.is_empty() {
            continue;
        }
        match aid.as_str() {
            "AppNameText" => {
                if app.is_empty() {
                    app = text.to_string();
                }
            }
            "TitleText" => {
                if title.is_empty() {
                    title = text.to_string();
                }
            }
            "MessageText" => {
                if body.is_empty() {
                    body = text.to_string();
                }
            }
            _ => fallback.push(text.to_string()),
        }
    }
    if app.is_empty() {
        return None;
    }
    if title.is_empty() && body.is_empty() {
        if let Some(t) = fallback.first() {
            title = t.clone();
        }
        if let Some(b) = fallback.get(1) {
            body = b.clone();
        }
    }
    if title.is_empty() && body.is_empty() {
        return None;
    }
    Some((app, title, body))
}
