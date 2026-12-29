//! Giao tiếp đơn phiên bản (single-instance) trên Windows: gửi lệnh từ xa qua
//! `WM_APP_REMOTE`, chờ mutex bàn giao khi nâng cấp và dọn dẹp khi `--uninstall`.

use notchneik_core::instance::{pack_version, Remote};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG,
};

use crate::events::WM_APP_REMOTE;
use crate::window::HELPER_CLASS;

/// Phiên bản của tệp exe hiện tại, được đóng gói để so sánh.
pub fn my_version() -> u32 {
    pack_version(env!("CARGO_PKG_VERSION"))
}

/// Gửi `remote` tới phiên bản đang chạy. Trả về `Some(true)` nếu bản đang chạy
/// sắp thoát (bàn giao hoặc `--quit`), `Some(false)` nếu đã xử lý lệnh, `None`
/// nếu không tìm thấy hoặc không phản hồi.
pub fn signal_running(remote: Remote) -> Option<bool> {
    // SAFETY: các lời gọi Win32 không giữ con trỏ nào vượt quá thời gian gọi.
    unsafe {
        let hwnd = FindWindowW(HELPER_CLASS, PCWSTR::null()).ok()?;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            // Lệnh đến từ thao tác của người dùng: cho phép bản đang chạy đưa Cài đặt lên trên cùng.
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut result = 0usize;
        let ok = SendMessageTimeoutW(
            hwnd,
            WM_APP_REMOTE,
            WPARAM(remote as usize),
            LPARAM(my_version() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut result),
        );
        (ok.0 != 0).then_some(result == 1)
    }
}

/// `--uninstall`: gỡ khóa `Run`, dọn tiến trình phụ chụp màn hình và đóng phiên
/// bản đang chạy (tự lưu khi thoát), chờ tối đa 3 giây để thoát hẳn.
pub fn uninstall() -> i32 {
    let _ = crate::autostart::set_enabled(false);
    crate::services::capture_helper::cleanup_on_uninstall();
    if signal_running(Remote::Uninstall).is_some() {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        // SAFETY: chỉ tìm cửa sổ theo tên lớp.
        while unsafe { FindWindowW(HELPER_CLASS, PCWSTR::null()) }.is_ok() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        crate::pinfo!("uninstall: running instance closed");
    }
    0
}

/// Chờ phiên bản đang thoát nhả mutex `handle` (tối đa `ms`). `true` nếu mutex
/// đã thuộc về tiến trình này.
pub fn wait_for_mutex(handle: HANDLE, ms: u32) -> bool {
    // SAFETY: `handle` là mutex vừa mở và vẫn đang mở.
    let r = unsafe { WaitForSingleObject(handle, ms) };
    r == WAIT_OBJECT_0 || r == WAIT_ABANDONED
}
