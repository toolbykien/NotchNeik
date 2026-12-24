//! Mở tệp và thư mục từ Shelf bằng chương trình mặc định (spec của Shelf 6.3,
//! D84), và đưa cửa sổ của trình đang phát lên trên cùng (D159, ở cuối tệp).
//!
//! `ShellExecuteW` không bao giờ chạy trên luồng UI: một shell handler có thể
//! mở vòng lặp modal tại đó và nuốt hết thông điệp của notch, còn đường dẫn
//! UNC có thể treo nhiều giây trong lúc mạng chờ hết thời gian. Mỗi lệnh chạy
//! trong một luồng `notchneik-shell` ngắn (một STA). Chỉ mở đường dẫn tuyệt
//! đối (`C:\…` hoặc `\\máy_chủ\tài_nguyên\…`); không mở `ms-settings:`, `http:`
//! hay tên tương đối vốn sẽ tìm trong `PATH`. Log không ghi đường dẫn.

use notchneik_core::nowplaying::{pick_window, WindowInfo};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{w, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetLastActivePopup, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, ASFW_ANY, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, SW_SHOWNORMAL,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

/// Số lời gọi Shell đồng thời. Những lệnh bị kẹt trên tài nguyên mạng không
/// phản hồi sẽ chiếm mỗi lệnh một luồng; vượt quá mức này sẽ từ chối lệnh mới
/// thay vì chất đống luồng.
const MAX_IN_FLIGHT: usize = 8;
/// Đường dẫn dài nhất được chấp nhận (giới hạn của đường dẫn mở rộng).
const MAX_PATH_CHARS: usize = 32_767;

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Kiểm tra `path` có phải đường dẫn tuyệt đối giao được cho Shell không:
/// một ổ đĩa kèm dấu phân cách (`C:\`) hoặc đường dẫn UNC có máy chủ và vùng chia sẻ.
fn openable(path: &str) -> bool {
    if path.is_empty() || path.chars().count() > MAX_PATH_CHARS {
        return false;
    }
    let b = path.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        return true;
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        let mut parts = rest.split('\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        return !server.is_empty() && !share.is_empty() && !server.starts_with('?') && !server.starts_with('.');
    }
    false
}

/// Mở một tệp hoặc thư mục bằng chương trình của nó, không chờ.
pub fn open(path: &str) {
    // Một ứng dụng từ thư mục "Applications" (`shell:AppsFolder\id`, D131) không
    // phải đường dẫn, nhưng Shell vẫn mở được; ngoài ra không mở gì khác.
    let shell_app = notchneik_core::shell_app::is_shell_app(path);
    if !openable(path) && !shell_app {
        crate::pwarn!("shell: open refused (not an absolute path)");
        return;
    }
    if IN_FLIGHT.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open refused ({MAX_IN_FLIGHT} calls still running)");
        return;
    }
    let target = path.to_string();
    let spawned = std::thread::Builder::new().name("notchneik-shell".into()).spawn(move || {
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
            if !shell_app && std::fs::metadata(&target).is_err() {
                crate::pwarn!("shell: open refused (not found)");
            } else {
                // Cú nhấp chuột diễn ra trên notch vốn không bao giờ được kích hoạt:
                // thiếu lệnh này, cửa sổ vừa mở có thể nằm sau cửa sổ đang ở trên.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let r = ShellExecuteW(None, w!("open"), &HSTRING::from(target.as_str()), None, None, SW_SHOWNORMAL);
                if (r.0 as isize) <= 32 {
                    crate::pwarn!("shelf: open failed ({})", r.0 as isize);
                }
            }
            if com {
                CoUninitialize();
            }
        }
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open thread failed to start: {e}");
    }
}

/// Mở một liên kết `https://` hoặc `http://` bằng trình duyệt mặc định, không chờ.
pub fn open_url(url: &str) {
    let valid_scheme = url.starts_with("https://") || url.starts_with("http://");
    if !valid_scheme || url.len() > 2048 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        crate::pwarn!("shell: open_url refused (invalid URL)");
        return;
    }
    if IN_FLIGHT.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open_url refused ({MAX_IN_FLIGHT} calls still running)");
        return;
    }
    let target = url.to_string();
    let spawned = std::thread::Builder::new().name("notchneik-shell".into()).spawn(move || {
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let r = ShellExecuteW(None, w!("open"), &HSTRING::from(target.as_str()), None, None, SW_SHOWNORMAL);
            if (r.0 as isize) <= 32 {
                crate::pwarn!("shell: open_url failed ({})", r.0 as isize);
            }
            if com {
                CoUninitialize();
            }
        }
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open_url thread failed to start: {e}");
    }
}

/// `System.AppUserModel.ID`: ứng dụng sở hữu cửa sổ.
const PKEY_APP_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

/// Đưa cửa sổ của ứng dụng `app_id` đang phát `media_title` lên trên cùng
/// (D159). Chỉ duyệt các cửa sổ tại đây khi bấm nút và trên luồng UI: Windows
/// chỉ cho phép đổi cửa sổ phía trước với luồng đã nhận cú nhấp. Log không
/// ghi bất kỳ tiêu đề nào.
pub fn show_media_window(app_id: &str, media_title: &str) {
    let mut windows = desktop_windows();
    // Xếp ra sau những cửa sổ không hiển thị ở đây (desktop khác, app đang tạm
    // dừng) và cửa sổ ghim trên cùng (picture-in-picture): chỉ chọn khi không còn cái nào tốt hơn.
    windows.sort_by_key(|w| w.aside);
    let infos: Vec<WindowInfo> = windows.iter().map(|w| w.info.clone()).collect();
    let Some(i) = pick_window(&infos, app_id, media_title) else {
        crate::pinfo!("shell: media window not found");
        return;
    };
    let root = windows[i].hwnd;
    let shown = unsafe {
        if IsIconic(root).as_bool() {
            // Không chờ: cửa sổ của chương trình khác có thể đang bị treo.
            let _ = ShowWindowAsync(root, SW_RESTORE);
        }
        // Nếu có hộp thoại đang mở, cửa sổ nhận tương tác là hộp thoại đó.
        let popup = GetLastActivePopup(root);
        let target = if IsWindowVisible(popup).as_bool() { popup } else { root };
        SetForegroundWindow(target).as_bool()
    };
    if shown {
        crate::pinfo!("shell: media window shown");
    } else {
        crate::pwarn!("shell: Windows did not let the media window come to the front");
    }
}

struct DesktopWindow {
    hwnd: HWND,
    info: WindowInfo,
    aside: bool,
}

/// Các cửa sổ của chương trình khác xuất hiện trên thanh tác vụ, từ trên xuống dưới.
fn desktop_windows() -> Vec<DesktopWindow> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        let out = &mut *(out.0 as *mut Vec<DesktopWindow>);
        out.extend(describe(hwnd));
        TRUE
    }
    // Kho thuộc tính của cửa sổ là đối tượng COM: nếu không có apartment riêng,
    // nó sẽ dùng chung của luồng khác vốn có thể bị đóng giữa chừng.
    let _com = crate::services::imaging::ComInit::new(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    let mut out: Vec<DesktopWindow> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

unsafe fn describe(hwnd: HWND) -> Option<DesktopWindow> {
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
    if !IsWindowVisible(hwnd).as_bool() || owned || style & WS_EX_TOOLWINDOW.0 != 0 {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        return None;
    }
    // Không gửi thông điệp liên tiến trình: tránh bị kẹt chờ một cửa sổ đang treo.
    let mut title = [0u16; 512];
    let n = GetWindowTextW(hwnd, &mut title).max(0) as usize;
    if n == 0 {
        return None;
    }
    let (exe_stem, package_id) = process_identity(pid).unwrap_or_default();
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
    Some(DesktopWindow {
        hwnd,
        info: WindowInfo {
            title: String::from_utf16_lossy(&title[..n]),
            exe_stem,
            app_id: window_app_id(hwnd).or(package_id).unwrap_or_default(),
        },
        aside: cloaked != 0 || style & WS_EX_TOPMOST.0 != 0,
    })
}

/// Chương trình của tiến trình `pid`, bỏ thư mục và phần mở rộng, kèm mã định
/// danh ứng dụng nếu nằm trong gói (Spotify từ Store).
fn process_identity(pid: u32) -> Option<(String, Option<String>)> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let mut id = [0u16; 256];
    let mut id_len = id.len() as u32;
    let packaged = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let packaged = GetApplicationUserModelId(process, &mut id_len, PWSTR(id.as_mut_ptr())).is_ok();
        let _ = CloseHandle(process);
        read.ok()?;
        packaged
    };
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let stem = std::path::Path::new(&path).file_stem()?.to_string_lossy().into_owned();
    // `id_len` bao gồm ký tự null kết thúc.
    let id = packaged.then(|| String::from_utf16_lossy(&id[..id_len.saturating_sub(1) as usize]));
    Some((stem, id))
}

/// Mã định danh ứng dụng gắn trên cửa sổ (các ứng dụng Store đều chạy trong
/// `ApplicationFrameHost`, và một số ứng dụng desktop).
unsafe fn window_app_id(hwnd: HWND) -> Option<String> {
    let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
    let id = store.GetValue(&PKEY_APP_ID).ok()?.to_string();
    (!id.is_empty()).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_of_this_process_is_never_offered() {
        // Duyệt màn hình thật (có thể không có cửa sổ nào): những cửa sổ trả về
        // đều thuộc chương trình khác, có tiêu đề và tên exe riêng.
        let (me, _) = process_identity(std::process::id()).expect("tệp exe của các test");
        assert!(!me.is_empty() && !me.ends_with(".exe"));
        for w in desktop_windows() {
            assert!(!w.info.title.is_empty());
            assert_ne!(w.info.exe_stem, me);
        }
    }

    #[test]
    fn openable_only_absolute_paths() {
        assert!(openable(r"C:\a.txt"));
        assert!(openable(r"c:/Users/x"));
        assert!(openable(r"\\srv\share\a"));
        assert!(!openable("a.txt"));
        assert!(!openable(r"C:a.txt"));
        assert!(!openable("ms-settings:"));
        assert!(!openable("http://x"));
        assert!(!openable(r"\\srv"));
        assert!(!openable(""));
        assert!(!openable(&format!("C:\\{}", "a".repeat(40_000))));
    }
}
