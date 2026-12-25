//! NotchNeik: Thanh notch sống động cho Windows 10/11.
//!
//! Kiến trúc (docs/superpowers/specs/2026-10-27-notch-app-design.md):
//! - Một luồng UI sở hữu cửa sổ phân lớp luôn nổi trên cùng, trình kết xuất
//!   Direct2D và trạng thái. Chỉ vẽ khi có thứ gì đó đang chuyển động.
//! - Các dịch vụ (đa phương tiện, nguồn điện, Bluetooth…) chạy trên luồng riêng
//!   và giao tiếp với UI thông qua [`events::EventSink`].

#[macro_use]
mod platform;
pub(crate) use platform::{addon, autostart, clock, dragdrop, language, paths, plog, saver, shell, tray, window, winfmt};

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
    if services::capture_helper::is_helper_cli(&args) {
        plog::init(paths::cache_dir().join("capture_helper.log"));
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        return services::capture_helper::run_cli(&args);
    }
    // Trước khi khởi tạo log: các thư mục của Notchi hoặc StaBar được đổi thành NotchNeik (D115).
    let moved = paths::migrate_from_legacy();
    plog::init(paths::log_path());
    for m in &moved {
        pinfo!("rename: {m}");
    }
    pinfo!("NotchNeik {} starting (args: {:?})", env!("CARGO_PKG_VERSION"), args);
    addon::remember_launch(&args);
    std::panic::set_hook(Box::new(|info| {
        perror!("panic: {info}");
    }));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // Trước khi Rusty Files xóa thư mục (D151).
    if notchneik_core::addon::Remote::from_args(&args) == notchneik_core::addon::Remote::Uninstall {
        return addon::uninstall();
    }
    // Trình khởi chạy của Rusty Files chỉ khởi chạy phiên bản đã cài đặt (D141).
    if let Some(code) = addon::delegate_if_launcher(&args) {
        return code;
    }
    // Thể hiện duy nhất: mutex tồn tại suốt vòng đời tiến trình. Nếu đã có một
    // bản đang chạy, gửi lệnh từ tham số cho nó (Open sẽ mở Cài đặt; phiên
    // bản mới hơn sẽ thay thế bản cũ; D141).
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\NotchNeik.Island")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let remote = notchneik_core::addon::Remote::from_args(&args);
        let leaving = addon::signal_running(remote);
        let takes_over = leaving == Some(true) && remote != notchneik_core::addon::Remote::Quit;
        let ours = takes_over && mutex.as_ref().is_ok_and(|m| addon::wait_for_mutex(*m, 8000));
        if !ours {
            pinfo!("another instance is running ({remote:?}, leaving: {leaving:?}); exiting");
            return 0;
        }
        pinfo!("took over from an older version");
    } else if notchneik_core::addon::Remote::from_args(&args) == notchneik_core::addon::Remote::Quit {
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
