//! "Start with Windows": một giá trị trong HKCU\Software\Microsoft\Windows\CurrentVersion\Run.

use crate::events::{AppEvent, EventSink};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("NotchNeik");
/// Các tên cũ trước đây (D115).
const LEGACY_VALUES: &[PCWSTR] = &[w!("Notchi"), w!("StaBar")];

/// Thiết lập (nếu `set` là Some), sau đó đọc lại trên một luồng riêng và gửi
/// kết quả qua `AppEvent::Autostart`. Notch vẫn tiếp tục vẽ trong lúc đó.
pub fn report(sink: EventSink, set: Option<bool>) {
    let spawned = std::thread::Builder::new().name("autostart".into()).spawn(move || {
        crate::services::background_thread();
        let legacy = remove_legacy();
        if legacy {
            crate::pinfo!("autostart: removed a legacy Run value");
        }
        if let Some(on) = after_legacy(set, legacy) {
            if let Err(e) = set_enabled(on) {
                crate::pwarn!("autostart: turning it {} failed: {e}", if on { "on" } else { "off" });
            }
        } else if is_enabled() {
            heal();
        }
        sink.send(AppEvent::Autostart(is_enabled()));
    });
    if let Err(e) = spawned {
        crate::pwarn!("autostart: no thread to read it on: {e}");
    }
}

/// Khi gỡ cài đặt (D151): xóa giá trị `NotchNeik` nếu nó trỏ vào bên trong
/// `root`, thư mục mà Rusty Files sắp xóa. `true` nếu đã xóa.
pub fn forget_inside(root: &std::path::Path) -> bool {
    match read_value() {
        Some(v) if notchneik_core::addon::run_value_inside(&v, root) => set_enabled(false).is_ok(),
        _ => false,
    }
}

pub fn is_enabled() -> bool {
    let Ok(key) = open_run_key(KEY_READ) else { return false };
    let mut size = 0u32;
    let ok = unsafe { RegQueryValueExW(key, VALUE, None, None, None, Some(&mut size)) }.is_ok();
    unsafe {
        let _ = RegCloseKey(key);
    }
    ok && size > 0
}

/// Giá trị phải trỏ tới đâu: với tiện ích bổ sung của Rusty Files thì trỏ tới
/// trình khởi chạy ổn định (được cập nhật tại đây; D141); nếu không thì trỏ tới exe này.
fn wanted_target() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let layout = crate::addon::layout();
    if layout.is_addon() {
        if let Some(launcher) = crate::addon::refresh_launcher() {
            return launcher;
        }
        if matches!(layout, notchneik_core::addon::Layout::Addon { .. }) {
            // Không có trình khởi chạy (đầy đĩa, thiếu quyền): dùng exe này, chạy
            // được cho đến lần cập nhật tiếp theo.
            return exe;
        }
    }
    layout.run_target(&exe)
}

/// Đang bật khi khởi động: nếu giá trị trỏ sai chỗ (phiên bản khác của
/// tiện ích bổ sung, một exe không còn tồn tại), ghi lại (D141).
fn heal() {
    let Some(current) = read_value() else { return };
    let wanted = wanted_target();
    let addon = crate::addon::layout().is_addon();
    if notchneik_core::addon::should_rewrite_run(&current, &wanted, addon, |p| p.is_file()) {
        match set_enabled(true) {
            Ok(()) => crate::pinfo!("autostart: value pointed elsewhere; rewritten"),
            Err(e) => crate::pwarn!("autostart: rewriting the value failed: {e}"),
        }
    }
}

/// Chuỗi văn bản của giá trị `NotchNeik`, nếu có.
fn read_value() -> Option<String> {
    let key = open_run_key(KEY_READ).ok()?;
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let ok = unsafe { RegQueryValueExW(key, VALUE, None, None, Some(buf.as_mut_ptr() as *mut u8), Some(&mut size)) }.is_ok();
    unsafe {
        let _ = RegCloseKey(key);
    }
    if !ok {
        return None;
    }
    let n = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..n]);
    Some(text.trim_end_matches('\0').to_string())
}

pub fn set_enabled(on: bool) -> Result<()> {
    let key = open_run_key(KEY_READ | KEY_WRITE)?;
    let res = if on {
        let value = notchneik_core::addon::run_value(&wanted_target());
        let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        unsafe { RegSetValueExW(key, VALUE, 0, REG_SZ, Some(bytes)).ok() }
    } else {
        match unsafe { RegDeleteValueW(key, VALUE) }.ok() {
            Err(e) if e.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() => Ok(()),
            r => r,
        }
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    res
}

fn open_run_key(access: REG_SAM_FLAGS) -> Result<HKEY> {
    let mut key = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, access, &mut key).ok()? };
    Ok(key)
}

/// Giá trị cần đặt vào khóa Run khi biết có giá trị cũ (Notchi hoặc StaBar)
/// hay không: nếu trước đó tự khởi động cùng Windows thì NotchNeik cũng vậy (D115).
fn after_legacy(set: Option<bool>, legacy_found: bool) -> Option<bool> {
    set.or(legacy_found.then_some(true))
}

/// Các giá trị mà Notchi hoặc StaBar để lại trong khóa Run: xóa chúng đi và
/// cho biết có cái nào tồn tại không.
fn remove_legacy() -> bool {
    let Ok(key) = open_run_key(KEY_READ | KEY_WRITE) else {
        return false;
    };
    let mut found = false;
    for legacy in LEGACY_VALUES {
        if unsafe { RegDeleteValueW(key, *legacy) }.is_ok() {
            found = true;
        }
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_legacy_value_carries_over() {
        assert_eq!(
            after_legacy(None, true),
            Some(true),
            "giá trị cũ đã bật tự khởi động: NotchNeik cũng vậy"
        );
        assert_eq!(after_legacy(None, false), None);
        assert_eq!(
            after_legacy(Some(false), true),
            Some(false),
            "lựa chọn được yêu cầu phải được ưu tiên"
        );
    }

    #[test]
    fn run_value_is_the_product_name() {
        assert_eq!(unsafe { VALUE.to_string() }.unwrap(), "NotchNeik");
    }
}
