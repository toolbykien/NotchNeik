//! Caps Lock và bố cục bàn phím (spec thông báo và HUD, 6.4; D98).
//!
//! Một hook `WH_KEYBOARD_LL` trên luồng riêng, `notchneik-keys`, không làm gì
//! khác: nhờ vậy phím bấm không bao giờ phải chờ luồng UI (một frame nặng, một
//! menu đang mở) và Windows không coi nó bị treo. Hook không lưu, không đếm và
//! không ghi lại bất kỳ phím nào: nó chỉ xem đó có phải Caps Lock hoặc phím bổ
//! trợ vừa nhả hay không, báo cho luồng của mình qua một thông điệp rồi gọi
//! `CallNextHookEx` ngay lập tức. Không bao giờ nuốt phím.
//!
//! Luồng đọc trạng thái ngay sau đó (bộ đếm thời gian 40 ms để Windows kịp
//! xử lý phím bấm) và gửi `AppEvent::CapsLock` hoặc `AppEvent::Language`. Lúc
//! khởi động nó gửi các giá trị hiện tại để app lưu lại mà không hiện thông báo.

use crate::events::{AppEvent, EventSink};
use notchneik_core::sysnews::{klid_from_hkl, short_lang, KeyEdge, Klid, LayoutWatch};
use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SENGLISHLANGUAGENAME, LOCALE_SLOCALIZEDLANGUAGENAME};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, VK_CAPITAL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
    VK_SPACE,
};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_QUIT,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};

/// Từ hook gửi tới luồng của nó: vừa nhấn Caps Lock / vừa nhả phím bổ trợ.
const WM_CAPS: u32 = WM_APP + 20;
const WM_LANG: u32 = WM_APP + 21;
/// Từ hook gửi tới luồng của nó: vừa nhấn phím bổ trợ; kiểm tra bố cục hiện
/// tại trước khi có thể đổi (nếu đổi qua đường khác, như thanh tác vụ, vẫn
/// tính là thay đổi mới).
const WM_LANG_BEFORE: u32 = WM_APP + 22;
/// Khoảng thời gian chờ Windows xử lý xong phím bấm.
const SETTLE_MS: u32 = 40;
/// `LOCALE_SISO639LANGNAME2` ("spa", "eng"); windows 0.58 không export hằng số này.
const LOCALE_SISO639LANGNAME2: u32 = 0x67;

thread_local! {
    /// Trạng thái của luồng phím (chỉ luồng này chạm tới).
    static KEYS: RefCell<Keys> = RefCell::new(Keys::default());
}

#[derive(Default)]
struct Keys {
    tid: u32,
    caps: KeyEdge,
    caps_timer: usize,
    lang_timer: usize,
    layout: LayoutWatch,
}

pub struct KeysService {
    tid: u32,
    thread: Option<JoinHandle<()>>,
}

impl KeysService {
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notchneik-keys".into())
            .spawn(move || run(sink, ready_tx))
            .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("keys thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(tid)) => Ok(Self { tid, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "keys thread died")),
        }
    }
}

impl Drop for KeysService {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(sink: EventSink, ready: mpsc::Sender<windows::core::Result<u32>>) {
    let tid = unsafe { GetCurrentThreadId() };
    // Luồng này hầu như không làm gì nặng, nhưng mọi phím hệ thống đều chờ nó:
    // khi CPU đầy (chơi game), nó không được mất lượt hoặc vượt quá
    // `LowLevelHooksTimeout`, nếu không Windows sẽ âm thầm gỡ bỏ hook (D98).
    if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) } {
        crate::pwarn!("keys: could not raise the hook thread priority ({e})");
    }
    let hook = unsafe {
        let hmod = GetModuleHandleW(None).unwrap_or_default();
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), hmod, 0)
    };
    let hook = match hook {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    KEYS.with(|k| k.borrow_mut().tid = tid);
    let _ = ready.send(Ok(tid));
    // Các giá trị hiện tại: app lưu lại mà không hiện thông báo.
    sink.send(AppEvent::CapsLock(caps_on()));
    if let Some((hwnd, hkl)) = foreground_layout() {
        KEYS.with(|k| k.borrow_mut().layout.update(hwnd, hkl));
        if let Some((short, layout)) = layout_names(hkl) {
            sink.send(AppEvent::Language { short, layout });
        }
    }
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) }.as_bool() {
        match msg.message {
            WM_CAPS => KEYS.with(|k| {
                let mut k = k.borrow_mut();
                let t = k.caps_timer;
                k.caps_timer = unsafe { SetTimer(HWND::default(), t, SETTLE_MS, None) };
            }),
            WM_LANG => KEYS.with(|k| {
                let mut k = k.borrow_mut();
                let t = k.lang_timer;
                k.lang_timer = unsafe { SetTimer(HWND::default(), t, SETTLE_MS * 4, None) };
            }),
            WM_LANG_BEFORE => lang_check(&sink),
            WM_TIMER => {
                let id = msg.wParam.0;
                let (caps, lang) = KEYS.with(|k| {
                    let k = k.borrow();
                    (id == k.caps_timer, id == k.lang_timer)
                });
                unsafe {
                    let _ = KillTimer(HWND::default(), id);
                }
                if caps {
                    KEYS.with(|k| k.borrow_mut().caps_timer = 0);
                    sink.send(AppEvent::CapsLock(caps_on()));
                } else if lang {
                    KEYS.with(|k| k.borrow_mut().lang_timer = 0);
                    lang_check(&sink);
                }
            }
            _ => unsafe {
                DispatchMessageW(&msg);
            },
        }
    }
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
}

/// Hook: kiểm tra phím, báo cho luồng của mình rồi cho đi qua. Không làm gì thêm.
unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: với HC_ACTION, lParam trỏ tới một KBDLLHOOKSTRUCT hợp lệ
        // trong suốt lời gọi; chỉ đọc mã phím.
        let vk = unsafe { (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let up = matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP);
        if vk == VK_CAPITAL.0 as u32 && (down || up) {
            KEYS.with(|k| {
                let mut k = k.borrow_mut();
                if k.caps.press(down) {
                    let _ = unsafe { PostThreadMessageW(k.tid, WM_CAPS, WPARAM(0), LPARAM(0)) };
                }
            });
        } else if (up || down) && is_switch_key(vk) {
            let msg = if up { WM_LANG } else { WM_LANG_BEFORE };
            KEYS.with(|k| {
                let _ = unsafe { PostThreadMessageW(k.borrow().tid, msg, WPARAM(0), LPARAM(0)) };
            });
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Kiểm tra bố cục của cửa sổ tiền cảnh và, nếu đổi trong cùng cửa sổ đó,
/// thì gửi sự kiện đi.
fn lang_check(sink: &EventSink) {
    if let Some((hwnd, hkl)) = foreground_layout() {
        let news = KEYS.with(|k| k.borrow_mut().layout.update(hwnd, hkl));
        if let Some((short, layout)) = news.then(|| layout_names(hkl)).flatten() {
            sink.send(AppEvent::Language { short, layout });
        }
    }
}

/// Các phím mà khi nhả ra có thể đã làm đổi bố cục bàn phím
/// (Alt+Shift, Ctrl+Shift, Win+Space).
fn is_switch_key(vk: u32) -> bool {
    [
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LMENU,
        VK_RMENU,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_LWIN,
        VK_RWIN,
        VK_SPACE,
    ]
    .iter()
    .any(|k| k.0 as u32 == vk)
}

fn caps_on() -> bool {
    let state = unsafe { GetKeyState(VK_CAPITAL.0 as i32) };
    state & 1 != 0
}

/// Cửa sổ tiền cảnh và bố cục bàn phím của luồng sở hữu nó.
fn foreground_layout() -> Option<(isize, u64)> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    let tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
    let hkl = unsafe { GetKeyboardLayout(tid) };
    Some((hwnd.0 as isize, hkl.0 as usize as u64))
}

/// "SPA" và tên bố cục ("Spanish", "Latin American").
fn layout_names(hkl: u64) -> Option<(String, String)> {
    let lang = (hkl & 0xFFFF) as u32;
    let mut name = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(lang, Some(&mut name), 0) };
    if n <= 1 {
        return None;
    }
    let locale = PCWSTR(name.as_ptr());
    let info = |kind: u32| -> Option<String> {
        let mut buf = [0u16; 128];
        let n = unsafe { GetLocaleInfoEx(locale, kind, Some(&mut buf)) };
        (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
    };
    let short = short_lang(&info(LOCALE_SISO639LANGNAME2)?);
    // Khóa con chỉ được tìm một lần và dùng chung cho cả hai tên.
    let key = layout_key(klid_from_hkl(hkl));
    let layout = pick_layout_name(
        key.as_deref().and_then(layout_display_name),
        info(LOCALE_SLOCALIZEDLANGUAGENAME),
        key.as_deref()
            .and_then(|k| reg_string(k, "Layout Text"))
            .or_else(|| info(LOCALE_SENGLISHLANGUAGENAME)),
    )?;
    Some((short, layout))
}

const LAYOUTS: &str = "SYSTEM\\CurrentControlSet\\Control\\Keyboard Layouts";

/// Khóa con của bố cục trong Registry.
fn layout_key(klid: Klid) -> Option<String> {
    let key = match klid {
        Klid::Direct(k) => k,
        Klid::LayoutId(id) => find_layout_id(id)?,
    };
    Some(format!("{LAYOUTS}\\{key}"))
}

/// `Layout Display Name` (`@%SystemRoot%\system32\input.dll,-5030`), được
/// Windows phân giải theo ngôn ngữ hệ thống: ví dụ "Tiếng Việt". `Layout Text`
/// luôn ở tiếng Anh.
fn layout_display_name(key: &str) -> Option<String> {
    let raw = reg_string(key, "Layout Display Name")?;
    let mut buf = [0u16; 128];
    unsafe { SHLoadIndirectString(&HSTRING::from(raw.as_str()), &mut buf, None) }.ok()?;
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// Khóa con có `Layout Id` bằng `id` ("0002").
fn find_layout_id(id: u16) -> Option<String> {
    let want = format!("{id:04x}");
    let mut root = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(LAYOUTS), 0, KEY_READ, &mut root) }
        .ok()
        .ok()?;
    let mut found = None;
    for i in 0.. {
        let mut buf = [0u16; 16];
        let mut len = buf.len() as u32;
        let r = unsafe {
            RegEnumKeyExW(
                root,
                i,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                windows::core::PWSTR::null(),
                None,
                None,
            )
        };
        if r.is_err() {
            break;
        }
        let sub = String::from_utf16_lossy(&buf[..len as usize]);
        if reg_string(&format!("{LAYOUTS}\\{sub}"), "Layout Id").is_some_and(|v| v.eq_ignore_ascii_case(&want)) {
            found = Some(sub);
            break;
        }
    }
    unsafe {
        let _ = RegCloseKey(root);
    }
    found
}

fn reg_string(path: &str, value: &str) -> Option<String> {
    let mut buf = [0u16; 128];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let n = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n])).filter(|s| !s.is_empty())
}

/// Tên bố cục được hiển thị: tên của Windows theo ngôn ngữ của nó
/// (ví dụ "Tiếng Việt"); nếu không có thì lấy tên ngôn ngữ theo ngôn ngữ Windows;
/// và nếu vẫn không có thì lấy `Layout Text` trong Registry (luôn là tiếng Anh).
fn pick_layout_name(display: Option<String>, language: Option<String>, layout_text: Option<String>) -> Option<String> {
    [display, language, layout_text]
        .into_iter()
        .flatten()
        .find(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_name_wins_over_the_english_one() {
        let s = |x: &str| Some(x.to_string());
        assert_eq!(pick_layout_name(s("Tiếng Việt"), s("tiếng Việt"), s("Vietnamese")), s("Tiếng Việt"));
        assert_eq!(
            pick_layout_name(None, s("Tiếng Việt (Việt Nam)"), s("Vietnamese")),
            s("Tiếng Việt (Việt Nam)")
        );
        assert_eq!(pick_layout_name(None, None, s("Vietnamese")), s("Vietnamese"));
        assert_eq!(
            pick_layout_name(Some(String::new()), None, s("Vietnamese")),
            s("Vietnamese"),
            "giá trị rỗng không được tính"
        );
    }
}
