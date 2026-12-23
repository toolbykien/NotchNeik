//! Đồng hồ: giây đơn điệu cho hoạt ảnh và bộ đếm giờ, giờ địa phương để hiển thị.

use notchneik_core::datetime::LocalDateTime;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::SystemInformation::GetLocalTime;

static START: OnceLock<Instant> = OnceLock::new();

/// Số giây đơn điệu kể từ khi tiến trình khởi động.
pub fn mono() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[allow(dead_code)] // được dùng cho các kế hoạch sau này
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Số tick 100 ns từ 1601-01-01 UTC (FILETIME của Windows / DateTime của WinRT).
pub fn filetime_now() -> i64 {
    let unix_100ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64 / 100)
        .unwrap_or(0);
    unix_100ns + 116_444_736_000_000_000
}

/// Số giây (kèm phần lẻ) từ 1970-01-01 UTC: đồng hồ tường, vẫn tiếp tục
/// đếm khi PC ngủ (Pomodoro dùng giá trị này, D44).
pub fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn local_now() -> LocalDateTime {
    let st = unsafe { GetLocalTime() };
    LocalDateTime {
        year: st.wYear as i32,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond as u8,
    }
}
