//! Backend Kính mờ DWM gốc (`SetWindowCompositionAttribute` — Acrylic Blur
//! Behind), tải động từ `user32.dll` System32. Không yêu cầu DXGI Desktop
//! Duplication hay `WDA_EXCLUDEFROMCAPTURE`, hoạt động cả trên Remote Desktop
//! và màn hình xoay.

use std::ffi::c_void;
use windows::core::{s, w};
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
const DWMWA_WINDOW_CORNER_PREFERENCE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(33);
const DWMWCP_ROUND: u32 = 2;

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

fn load_fn() -> Option<SetWindowCompositionAttributeFn> {
    static FN: std::sync::OnceLock<Option<SetWindowCompositionAttributeFn>> = std::sync::OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("user32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let proc = GetProcAddress(lib, s!("SetWindowCompositionAttribute"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            SetWindowCompositionAttributeFn,
        >(proc))
    })
}

/// Bật hoặc tắt lớp làm mờ DWM Acrylic gốc cho `hwnd`.
pub fn apply_native_frost(hwnd: HWND, enable: bool, dark: bool, tint_alpha: u8) -> bool {
    let Some(set_attr) = load_fn() else {
        return false;
    };
    let (accent_state, gradient_color) = if enable {
        // ABGR: Windows Acrylic lấy alpha ở byte cao nhất (24..32).
        let (r, g, b) = if dark {
            (0x14u32, 0x16u32, 0x1Eu32)
        } else {
            (0xF2u32, 0xF4u32, 0xF8u32)
        };
        let a = (tint_alpha.max(1)) as u32;
        (ACCENT_ENABLE_ACRYLICBLURBEHIND, (a << 24) | (b << 16) | (g << 8) | r)
    } else {
        (ACCENT_DISABLED, 0)
    };
    let mut policy = AccentPolicy {
        accent_state,
        accent_flags: 2,
        gradient_color,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: WCA_ACCENT_POLICY,
        pv_data: &mut policy as *mut AccentPolicy as *mut c_void,
        cb_data: std::mem::size_of::<AccentPolicy>(),
    };
    let ok = unsafe { set_attr(hwnd, &mut data) }.as_bool();
    if enable {
        let pref = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
    ok
}
