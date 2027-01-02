//! Tác vụ nhanh hệ thống cho Panel Mạng & Tác vụ nhanh:
//! - **Chế độ tối (Dark Mode)**: đọc/ghi khóa `Themes\Personalize` và phát thông điệp `WM_SETTINGCHANGE`.
//! - **Ánh sáng đêm (Night Light)**: đọc/ghi `CloudStore` bằng định dạng nhị phân chuẩn Windows.
//! - **Chế độ nguồn (Power Mode)**: đọc/ghi overlay scheme qua `powrprof.dll` (Tiết kiệm / Cân bằng / Hiệu năng cao).

use notchneik_core::night_light;
use notchneik_core::panels::PowerMode;
use windows::core::{s, w, GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::{HMODULE, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_BINARY, REG_DWORD, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

const THEME_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const APPS_LIGHT: PCWSTR = w!("AppsUseLightTheme");
const SYSTEM_LIGHT: PCWSTR = w!("SystemUsesLightTheme");

/// Kiểm tra Windows hiện đang ở Chế độ tối hay không.
pub fn is_dark_mode() -> bool {
    let (mut v, mut size) = (1u32, 4u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            THEME_KEY,
            APPS_LIGHT,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && v == 0
}

/// Bật/tắt Chế độ tối cho toàn hệ thống và ứng dụng Windows.
pub fn set_dark_mode(on: bool) -> Result<(), String> {
    let light = u32::from(!on);
    for name in [APPS_LIGHT, SYSTEM_LIGHT] {
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                THEME_KEY,
                name,
                REG_DWORD.0,
                Some((&light as *const u32).cast()),
                4,
            )
        }
        .ok()
        .map_err(|e| e.to_string())?;
    }
    let _ = std::thread::Builder::new().name("notchneik-theme".into()).spawn(|| unsafe {
        let what = w!("ImmersiveColorSet");
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(what.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        )
    });
    Ok(())
}

const NIGHT_KEY: PCWSTR = w!(
    r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate"
);
const NIGHT_DATA: PCWSTR = w!("Data");

/// Đọc trạng thái Ánh sáng đêm; `None` nếu máy chưa từng khởi tạo khóa này.
pub fn night_light() -> Option<bool> {
    let mut data = [0u8; 256];
    let mut size = data.len() as u32;
    let into = Some(data.as_mut_ptr().cast());
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            NIGHT_KEY,
            NIGHT_DATA,
            RRF_RT_REG_BINARY,
            None,
            into,
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    night_light::is_on(&data[..size as usize])
}

/// Bật/tắt Ánh sáng đêm. Nếu khóa chưa khởi tạo, mở trang cài đặt Ánh sáng đêm của Windows để kích hoạt lần đầu.
pub fn set_night_light(on: bool) -> Result<(), String> {
    let Some(cur) = night_light() else {
        crate::platform::shell::open_settings_uri(crate::platform::shell::SettingsUri::NightLight);
        return Err("night light registry state not initialized".into());
    };
    if cur == on {
        return Ok(());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let blob = night_light::data(on, now);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            NIGHT_KEY,
            NIGHT_DATA,
            REG_BINARY.0,
            Some(blob.as_ptr().cast()),
            blob.len() as u32,
        )
    }
    .ok()
    .map_err(|e| e.to_string())
}

const OVERLAY_SAVER: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const OVERLAY_FAST: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);

fn mode_of(overlay: &GUID) -> PowerMode {
    match *overlay {
        OVERLAY_SAVER => PowerMode::Saver,
        OVERLAY_FAST => PowerMode::Fast,
        _ => PowerMode::Balanced,
    }
}

type OverlayFn = unsafe extern "system" fn(*mut GUID) -> u32;

fn powrprof_fn(name: PCSTR) -> Option<OverlayFn> {
    unsafe {
        static LIB: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
        let load = || Some(LoadLibraryExW(w!("powrprof.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?.0 as usize);
        let lib = HMODULE((*LIB.get_or_init(load))? as *mut _);
        let f = GetProcAddress(lib, name)?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, OverlayFn>(f))
    }
}

/// Đọc Chế độ nguồn hiện tại của Windows (nếu hệ thống hỗ trợ overlay power scheme).
pub fn power_mode() -> Option<PowerMode> {
    let get = powrprof_fn(s!("PowerGetEffectiveOverlayScheme"))?;
    let mut overlay = GUID::zeroed();
    (unsafe { get(&mut overlay) } == 0).then(|| mode_of(&overlay))
}

/// Chuyển Chế độ nguồn (Tiết kiệm pin / Cân bằng / Hiệu năng cao).
pub fn set_power_mode(mode: PowerMode) -> Result<(), String> {
    let set = powrprof_fn(s!("PowerSetActiveOverlayScheme")).ok_or("overlay power scheme unavailable")?;
    let mut overlay = match mode {
        PowerMode::Saver => OVERLAY_SAVER,
        PowerMode::Balanced => GUID::zeroed(),
        PowerMode::Fast => OVERLAY_FAST,
    };
    match unsafe { set(&mut overlay) } {
        0 => Ok(()),
        code => Err(format!("PowerSetActiveOverlayScheme failed: {code}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_overlay_guids_to_power_modes() {
        assert_eq!(mode_of(&OVERLAY_SAVER), PowerMode::Saver);
        assert_eq!(mode_of(&OVERLAY_FAST), PowerMode::Fast);
        assert_eq!(mode_of(&GUID::zeroed()), PowerMode::Balanced);
        let _ = is_dark_mode();
        let _ = power_mode();
    }
}
