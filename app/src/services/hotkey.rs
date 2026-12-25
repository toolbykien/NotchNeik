//! Phím tắt chụp màn hình toàn hệ thống trên Windows (`RegisterHotKey` + `WH_KEYBOARD_LL` cho `PrtSc`).

use crate::events::{AppEvent, EventSink};
use notchneik_core::capture::hotkey::{normalize_combo, parse_hotkey_combo, HotkeyStatus, ParsedHotkey};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG,
    PM_NOREMOVE, WH_KEYBOARD_LL, WM_APP, WM_HOTKEY, WM_KEYDOWN, WM_SYSKEYDOWN,
};

const HOTKEY_ID_HIDE: i32 = 1;
const HOTKEY_ID_WITH: i32 = 2;
const HOTKEY_ID_REC_PRTSC: i32 = 101;
const HOTKEY_ID_REC_CTRL_PRTSC: i32 = 102;
const HOTKEY_ID_REC_ALT_PRTSC: i32 = 103;
const HOTKEY_ID_REC_SHIFT_PRTSC: i32 = 104;

const WM_RELOAD_HOTKEYS: u32 = WM_APP + 10;
const WM_HOOK_HOTKEY: u32 = WM_APP + 11;
const LLKHF_INJECTED: u32 = 0x10;
const PRTSC_HOOK_ACTIVE: u32 = 0x10;

/// Khe phím tắt chụp màn hình toàn cục.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeySlot {
    HideNotch,
    WithNotch,
}

/// Sự kiện phát ra từ luồng lắng nghe phím tắt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    Trigger { hide_notch: bool },
    Record(String),
    Status { hide_state: u8, with_state: u8 },
}

static SUSPENDED: AtomicBool = AtomicBool::new(false);
static DELEGATED: AtomicBool = AtomicBool::new(false);
static HIDE_STATE: AtomicU8 = AtomicU8::new(0);
static WITH_STATE: AtomicU8 = AtomicU8::new(0);
static PRTSC_HIDE_MASK: AtomicU32 = AtomicU32::new(0);
static PRTSC_WITH_MASK: AtomicU32 = AtomicU32::new(0);
static LAST_TRIGGER_MS: AtomicI64 = AtomicI64::new(0);
static HOTKEY_TID: AtomicU32 = AtomicU32::new(0);

static CURRENT_COMBOS: OnceLock<Mutex<(String, String)>> = OnceLock::new();

fn combos_store() -> &'static Mutex<(String, String)> {
    CURRENT_COMBOS.get_or_init(|| Mutex::new((String::new(), String::new())))
}

/// Khởi động luồng lắng nghe phím tắt toàn hệ thống (gọi 1 lần).
pub fn install(sink: EventSink, hide_combo: String, with_combo: String) {
    install_with_handler(
        move |ev| match ev {
            HotkeyEvent::Trigger { hide_notch } => sink.send(AppEvent::StartCapture { hide_notch }),
            HotkeyEvent::Record(combo) => sink.send(AppEvent::RecordHotkey(combo)),
            HotkeyEvent::Status { .. } => {}
        },
        hide_combo,
        with_combo,
    );
}

/// Khởi động luồng lắng nghe phím tắt với callback tùy chỉnh (dùng chung cho tiến trình chính và tiến trình phụ quyền Admin).
pub fn install_with_handler<F>(handler: F, hide_combo: String, with_combo: String)
where
    F: Fn(HotkeyEvent) + Send + 'static,
{
    {
        let mut g = combos_store().lock().unwrap_or_else(|e| e.into_inner());
        *g = (hide_combo, with_combo);
    }
    if HOTKEY_TID.load(Ordering::Relaxed) != 0 {
        notify_reload();
        return;
    }
    let _ = std::thread::Builder::new().name("notchneik-hotkeys".into()).spawn(move || unsafe {
        let tid = GetCurrentThreadId();
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        HOTKEY_TID.store(tid, Ordering::SeqCst);

        let mut hook = HHOOK::default();
        register_current(&mut hook, &handler);

        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                WM_RELOAD_HOTKEYS => {
                    register_current(&mut hook, &handler);
                }
                WM_HOTKEY | WM_HOOK_HOTKEY => {
                    let id = msg.wParam.0 as i32;
                    if SUSPENDED.load(Ordering::Relaxed) {
                        let rec = match id {
                            HOTKEY_ID_REC_PRTSC => Some("prtsc"),
                            HOTKEY_ID_REC_CTRL_PRTSC => Some("ctrl+prtsc"),
                            HOTKEY_ID_REC_ALT_PRTSC => Some("alt+prtsc"),
                            HOTKEY_ID_REC_SHIFT_PRTSC => Some("shift+prtsc"),
                            _ => None,
                        };
                        if let Some(combo) = rec {
                            handler(HotkeyEvent::Record(combo.to_string()));
                        }
                        continue;
                    }
                    let now_ms = (crate::clock::mono() * 1000.0) as i64;
                    let prev = LAST_TRIGGER_MS.load(Ordering::Relaxed);
                    if now_ms.saturating_sub(prev) < 250 {
                        continue;
                    }
                    LAST_TRIGGER_MS.store(now_ms, Ordering::Relaxed);
                    crate::pdebug!(
                        "hotkeys: triggered {} (id={id})",
                        if msg.message == WM_HOTKEY { "WM_HOTKEY" } else { "WH_KEYBOARD_LL" }
                    );
                    match id {
                        HOTKEY_ID_HIDE => handler(HotkeyEvent::Trigger { hide_notch: true }),
                        HOTKEY_ID_WITH => handler(HotkeyEvent::Trigger { hide_notch: false }),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        unregister_all();
        sync_prtsc_hook(&mut hook, false);
        HOTKEY_TID.store(0, Ordering::SeqCst);
    });
}

/// Ủy quyền việc đăng ký phím tắt cho tiến trình khác (vd tiến trình phụ quyền Admin).
pub fn set_delegated(delegated: bool) {
    if DELEGATED.swap(delegated, Ordering::SeqCst) != delegated {
        notify_reload();
    }
}

/// Cập nhật trạng thái phím tắt nhận từ tiến trình phụ quyền Admin để hiển thị trong Cài đặt.
pub fn set_remote_status(hide_state: u8, with_state: u8) {
    if DELEGATED.load(Ordering::SeqCst) {
        HIDE_STATE.store(hide_state, Ordering::Relaxed);
        WITH_STATE.store(with_state, Ordering::Relaxed);
    }
}

/// Cập nhật phím tắt chụp màn hình tức thì sau khi đổi cài đặt.
pub fn reload(hide_combo: String, with_combo: String) {
    {
        let mut g = combos_store().lock().unwrap_or_else(|e| e.into_inner());
        *g = (hide_combo, with_combo);
    }
    notify_reload();
}

/// Tạm dừng / khôi phục phím tắt toàn cục khi đang ghi phím tắt mới.
pub fn set_suspended(suspended: bool) {
    if SUSPENDED.swap(suspended, Ordering::SeqCst) != suspended {
        notify_reload();
    }
}

/// Kiểm tra trạng thái khả dụng của một khe phím tắt để hiện chấm xanh/đỏ.
pub fn probe_status(combo: &str, slot: HotkeySlot) -> HotkeyStatus {
    if combo.trim().is_empty() {
        return HotkeyStatus::Available;
    }
    let live = match slot {
        HotkeySlot::HideNotch => HIDE_STATE.load(Ordering::Relaxed),
        HotkeySlot::WithNotch => WITH_STATE.load(Ordering::Relaxed),
    };
    if live == 1 {
        return HotkeyStatus::Available;
    }
    if live == 2 {
        return HotkeyStatus::Occupied;
    }
    probe_combo_once(combo)
}

fn notify_reload() {
    let tid = HOTKEY_TID.load(Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_RELOAD_HOTKEYS, WPARAM(0), LPARAM(0));
        }
    }
}

fn parsed_mod_mask(parsed: &ParsedHotkey) -> u32 {
    let mut m = 0u32;
    if parsed.ctrl {
        m |= 0x01;
    }
    if parsed.alt {
        m |= 0x02;
    }
    if parsed.shift {
        m |= 0x04;
    }
    if parsed.meta {
        m |= 0x08;
    }
    m
}

unsafe fn current_mod_mask() -> u32 {
    let mut m = 0u32;
    if (GetAsyncKeyState(i32::from(VK_CONTROL.0)) as u16) & 0x8000 != 0 {
        m |= 0x01;
    }
    if (GetAsyncKeyState(i32::from(VK_MENU.0)) as u16) & 0x8000 != 0 {
        m |= 0x02;
    }
    if (GetAsyncKeyState(i32::from(VK_SHIFT.0)) as u16) & 0x8000 != 0 {
        m |= 0x04;
    }
    if ((GetAsyncKeyState(i32::from(VK_LWIN.0)) as u16) & 0x8000 != 0) || ((GetAsyncKeyState(i32::from(VK_RWIN.0)) as u16) & 0x8000 != 0) {
        m |= 0x08;
    }
    m
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && (wparam.0 as u32 == WM_KEYDOWN || wparam.0 as u32 == WM_SYSKEYDOWN) {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        if kb.vkCode == u32::from(VK_SNAPSHOT.0) && (kb.flags.0 & LLKHF_INJECTED) == 0 {
            let tid = HOTKEY_TID.load(Ordering::Relaxed);
            if tid != 0 {
                let mods = current_mod_mask();
                if SUSPENDED.load(Ordering::Relaxed) {
                    let rec_id = match mods {
                        0x00 => Some(HOTKEY_ID_REC_PRTSC),
                        0x01 => Some(HOTKEY_ID_REC_CTRL_PRTSC),
                        0x02 => Some(HOTKEY_ID_REC_ALT_PRTSC),
                        0x04 => Some(HOTKEY_ID_REC_SHIFT_PRTSC),
                        _ => None,
                    };
                    if let Some(id) = rec_id {
                        let _ = PostThreadMessageW(tid, WM_HOOK_HOTKEY, WPARAM(id as usize), LPARAM(0));
                        return LRESULT(1);
                    }
                } else {
                    let hide_m = PRTSC_HIDE_MASK.load(Ordering::Relaxed);
                    if (hide_m & PRTSC_HOOK_ACTIVE) != 0 && (hide_m & 0x0f) == mods {
                        let _ = PostThreadMessageW(tid, WM_HOOK_HOTKEY, WPARAM(HOTKEY_ID_HIDE as usize), LPARAM(0));
                        return LRESULT(1);
                    }
                    let with_m = PRTSC_WITH_MASK.load(Ordering::Relaxed);
                    if (with_m & PRTSC_HOOK_ACTIVE) != 0 && (with_m & 0x0f) == mods {
                        let _ = PostThreadMessageW(tid, WM_HOOK_HOTKEY, WPARAM(HOTKEY_ID_WITH as usize), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

fn key_to_vk(key: &str) -> Option<u32> {
    let k = key.trim().to_ascii_lowercase();
    if k.len() == 1 {
        let b = k.as_bytes()[0];
        if b.is_ascii_lowercase() {
            return Some(u32::from(b - b'a' + 0x41));
        }
        if b.is_ascii_digit() {
            return Some(u32::from(b));
        }
    }
    match k.as_str() {
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        "printscreen" | "snapshot" | "prtsc" => Some(0x2C),
        "insert" => Some(0x2D),
        "delete" => Some(0x2E),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "backspace" => Some(0x08),
        "," => Some(0xBC),
        "." => Some(0xBE),
        "/" => Some(0xBF),
        ";" => Some(0xBA),
        "'" => Some(0xDE),
        "[" => Some(0xDB),
        "]" => Some(0xDD),
        "\\" => Some(0xDC),
        "-" => Some(0xBD),
        "=" => Some(0xBB),
        "`" => Some(0xC0),
        _ => None,
    }
}

fn to_win32(parsed: &ParsedHotkey) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let vk = key_to_vk(&parsed.key)?;
    // Bỏ `MOD_NOREPEAT` với `VK_SNAPSHOT` vì Windows có thể bỏ qua/lỗi chặn
    // `IDHOT_SNAPDESKTOP` khi kèm cờ này; bộ đếm `LAST_TRIGGER_MS` đã chống lặp.
    let mut mods = if vk == u32::from(VK_SNAPSHOT.0) {
        HOT_KEY_MODIFIERS(0)
    } else {
        MOD_NOREPEAT
    };
    if parsed.ctrl {
        mods |= MOD_CONTROL;
    }
    if parsed.alt {
        mods |= MOD_ALT;
    }
    if parsed.shift {
        mods |= MOD_SHIFT;
    }
    if parsed.meta {
        mods |= MOD_WIN;
    }
    Some((mods, vk))
}

/// Chuyển mã phím ảo Win32 (`vk`) sang chuỗi tổ hợp chuẩn hóa khi đang ghi phím tắt trong Cài đặt.
pub fn vk_to_combo(vk: u32) -> Option<String> {
    let key = match vk {
        0x41..=0x5A => ((vk as u8 - 0x41 + b'a') as char).to_string(),
        0x30..=0x39 => (vk as u8 as char).to_string(),
        0x70..=0x7B => format!("f{}", vk - 0x6F),
        0x2C => "prtsc".to_string(),
        0x2D => "insert".to_string(),
        0x2E => "delete".to_string(),
        0x24 => "home".to_string(),
        0x23 => "end".to_string(),
        0x21 => "pageup".to_string(),
        0x22 => "pagedown".to_string(),
        0x20 => "space".to_string(),
        0x09 => "tab".to_string(),
        0x0D => "enter".to_string(),
        0x08 => "backspace".to_string(),
        0xBC => ",".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        0xBA => ";".to_string(),
        0xDE => "'".to_string(),
        0xDB => "[".to_string(),
        0xDD => "]".to_string(),
        0xDC => "\\".to_string(),
        0xBD => "-".to_string(),
        0xBB => "=".to_string(),
        0xC0 => "`".to_string(),
        _ => return None,
    };
    let mods = unsafe { current_mod_mask() };
    let mut parts = Vec::with_capacity(4);
    if (mods & 0x01) != 0 {
        parts.push("ctrl");
    }
    if (mods & 0x02) != 0 {
        parts.push("alt");
    }
    if (mods & 0x04) != 0 {
        parts.push("shift");
    }
    parts.push(&key);
    normalize_combo(&parts.join("+"))
}

fn probe_combo_once(combo: &str) -> HotkeyStatus {
    let Some(parsed) = parse_hotkey_combo(combo) else {
        return HotkeyStatus::Available;
    };
    let Some((mods, vk)) = to_win32(&parsed) else {
        return HotkeyStatus::Available;
    };
    if vk == u32::from(VK_SNAPSHOT.0) {
        return HotkeyStatus::Available;
    }
    unsafe {
        if RegisterHotKey(None, 0x4E50, mods, vk).is_ok() {
            let _ = UnregisterHotKey(None, 0x4E50);
            HotkeyStatus::Available
        } else {
            HotkeyStatus::Occupied
        }
    }
}

unsafe fn unregister_all() {
    let _ = UnregisterHotKey(None, HOTKEY_ID_HIDE);
    let _ = UnregisterHotKey(None, HOTKEY_ID_WITH);
    let _ = UnregisterHotKey(None, HOTKEY_ID_REC_PRTSC);
    let _ = UnregisterHotKey(None, HOTKEY_ID_REC_CTRL_PRTSC);
    let _ = UnregisterHotKey(None, HOTKEY_ID_REC_ALT_PRTSC);
    let _ = UnregisterHotKey(None, HOTKEY_ID_REC_SHIFT_PRTSC);
}

unsafe fn sync_prtsc_hook(hook: &mut HHOOK, need_hook: bool) {
    if need_hook && hook.is_invalid() {
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0) {
            Ok(h) => {
                *hook = h;
                crate::pinfo!("hotkeys: WH_KEYBOARD_LL enabled for PrtSc");
            }
            Err(e) => {
                crate::pwarn!("hotkeys: WH_KEYBOARD_LL failed ({e})");
            }
        }
    } else if !need_hook && !hook.is_invalid() {
        let _ = UnhookWindowsHookEx(*hook);
        *hook = HHOOK::default();
    }
}

unsafe fn register_current<F: Fn(HotkeyEvent)>(hook: &mut HHOOK, handler: &F) {
    unregister_all();
    PRTSC_HIDE_MASK.store(0, Ordering::SeqCst);
    PRTSC_WITH_MASK.store(0, Ordering::SeqCst);
    if DELEGATED.load(Ordering::SeqCst) {
        sync_prtsc_hook(hook, false);
        return;
    }
    HIDE_STATE.store(0, Ordering::Relaxed);
    WITH_STATE.store(0, Ordering::Relaxed);

    if SUSPENDED.load(Ordering::SeqCst) {
        sync_prtsc_hook(hook, true);
        let _ = RegisterHotKey(None, HOTKEY_ID_REC_PRTSC, HOT_KEY_MODIFIERS(0), u32::from(VK_SNAPSHOT.0));
        let _ = RegisterHotKey(None, HOTKEY_ID_REC_CTRL_PRTSC, MOD_CONTROL, u32::from(VK_SNAPSHOT.0));
        let _ = RegisterHotKey(None, HOTKEY_ID_REC_ALT_PRTSC, MOD_ALT, u32::from(VK_SNAPSHOT.0));
        let _ = RegisterHotKey(None, HOTKEY_ID_REC_SHIFT_PRTSC, MOD_SHIFT, u32::from(VK_SNAPSHOT.0));
        return;
    }

    let (hide_combo, with_combo) = combos_store().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut need_prtsc_hook = false;

    for (id, combo, label) in [
        (HOTKEY_ID_HIDE, hide_combo.as_str(), "hide_notch"),
        (HOTKEY_ID_WITH, with_combo.as_str(), "with_notch"),
    ] {
        let slot_atomic = if id == HOTKEY_ID_HIDE { &HIDE_STATE } else { &WITH_STATE };
        if combo.trim().is_empty() {
            slot_atomic.store(1, Ordering::Relaxed);
            continue;
        }
        if let Some(parsed) = parse_hotkey_combo(combo) {
            if let Some((mods, vk)) = to_win32(&parsed) {
                let is_prtsc = vk == u32::from(VK_SNAPSHOT.0);
                if is_prtsc {
                    need_prtsc_hook = true;
                    let mask = PRTSC_HOOK_ACTIVE | parsed_mod_mask(&parsed);
                    if id == HOTKEY_ID_HIDE {
                        PRTSC_HIDE_MASK.store(mask, Ordering::SeqCst);
                    } else {
                        PRTSC_WITH_MASK.store(mask, Ordering::SeqCst);
                    }
                }
                if RegisterHotKey(None, id, mods, vk).is_ok() {
                    slot_atomic.store(1, Ordering::Relaxed);
                    crate::pinfo!("hotkeys: registered {label} = {combo}");
                } else if is_prtsc {
                    slot_atomic.store(1, Ordering::Relaxed);
                    crate::pinfo!("hotkeys: RegisterHotKey({combo}) occupied; using WH_KEYBOARD_LL for {label}");
                } else {
                    slot_atomic.store(2, Ordering::Relaxed);
                    crate::pwarn!("hotkeys: {combo} ({label}) is occupied by another app");
                }
            }
        }
    }
    sync_prtsc_hook(hook, need_prtsc_hook);
    handler(HotkeyEvent::Status {
        hide_state: HIDE_STATE.load(Ordering::Relaxed),
        with_state: WITH_STATE.load(Ordering::Relaxed),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_win32_omits_norepeat_for_prtsc_only() {
        let (mods_prtsc, vk_prtsc) = to_win32(&parse_hotkey_combo("prtsc").unwrap()).unwrap();
        assert_eq!(vk_prtsc, u32::from(VK_SNAPSHOT.0));
        assert!(!mods_prtsc.contains(MOD_NOREPEAT));

        let (mods_ctrl_prtsc, vk_ctrl_prtsc) = to_win32(&parse_hotkey_combo("ctrl+prtsc").unwrap()).unwrap();
        assert_eq!(vk_ctrl_prtsc, u32::from(VK_SNAPSHOT.0));
        assert!(mods_ctrl_prtsc.contains(MOD_CONTROL));
        assert!(!mods_ctrl_prtsc.contains(MOD_NOREPEAT));

        let (mods_s, vk_s) = to_win32(&parse_hotkey_combo("ctrl+shift+s").unwrap()).unwrap();
        assert_eq!(vk_s, u32::from(b'S'));
        assert!(mods_s.contains(MOD_CONTROL));
        assert!(mods_s.contains(MOD_SHIFT));
        assert!(mods_s.contains(MOD_NOREPEAT));
    }
}
