//! NotchNeik: Thanh notch sống động cho Windows 10/11.
//!
//! Kiến trúc (docs/superpowers/specs/2026-10-27-notch-app-design.md):
//! - Một luồng UI sở hữu cửa sổ phân lớp luôn nổi trên cùng, trình kết xuất
//!   Direct2D và trạng thái. Chỉ vẽ khi có thứ gì đó đang chuyển động.
//! - Các dịch vụ (đa phương tiện, nguồn điện, Bluetooth…) chạy trên luồng riêng
//!   và giao tiếp với UI thông qua [`events::EventSink`].

#[macro_use]
mod platform;
pub(crate) use platform::{autostart, clock, dragdrop, instance, language, paths, plog, saver, shell, tray, window, winfmt};

mod activities;
mod app;
mod capture_window;
mod commands;
mod events;
mod gfx;
mod glass;
#[cfg(test)]
mod i18n_guard;
mod icons;
mod island;
mod mascot;
mod musichub_window;
mod pages;
mod services;
mod settings_window;
mod sim;
mod state;
mod ui;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

pub fn entry() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if services::sing::is_sing_worker_cli(&args) {
        return services::sing::run_sing_worker_cli(&args);
    }
    if services::capture_helper::is_helper_cli(&args) {
        plog::init(paths::cache_dir().join("capture_helper.log"));
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        return services::capture_helper::run_cli(&args);
    }
    plog::init(paths::log_path());
    services::updater::cleanup_old_exe();
    pinfo!("NotchNeik {} starting (args: {:?})", env!("CARGO_PKG_VERSION"), args);
    std::panic::set_hook(Box::new(|info| {
        perror!("panic: {info}");
    }));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if notchneik_core::instance::Remote::from_args(&args) == notchneik_core::instance::Remote::Uninstall {
        return instance::uninstall();
    }
    // Thể hiện duy nhất: mutex tồn tại suốt vòng đời tiến trình. Nếu đã có một
    // bản đang chạy, gửi lệnh từ tham số cho nó (Open sẽ mở Cài đặt; phiên
    // bản mới hơn sẽ thay thế bản cũ).
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\NotchNeik.Island")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let remote = notchneik_core::instance::Remote::from_args(&args);
        let leaving = instance::signal_running(remote);
        let takes_over = leaving == Some(true) && remote != notchneik_core::instance::Remote::Quit;
        let ours = takes_over && mutex.as_ref().is_ok_and(|m| instance::wait_for_mutex(*m, 8000));
        if !ours {
            pinfo!("another instance is running ({remote:?}, leaving: {leaving:?}); exiting");
            return 0;
        }
        pinfo!("took over from an older version");
    } else if notchneik_core::instance::Remote::from_args(&args) == notchneik_core::instance::Remote::Quit {
        pinfo!("--quit with nothing running; exiting");
        return 0;
    }
    let _mutex = mutex;
    if let Err(e) = unsafe { OleInitialize(None) } {
        perror!("OleInitialize failed: {e}");
        return 2;
    }
    let code = app::main_entry();
    unsafe { OleUninitialize() };
    pinfo!("NotchNeik exiting with code {code}");
    code
}
