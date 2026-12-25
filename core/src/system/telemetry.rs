//! Dữ liệu giám sát tài nguyên hệ thống (CPU, RAM, GPU VRAM, tốc độ mạng).

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TelemetrySnapshot {
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub gpu_vram_pct: Option<f32>,
    pub net_down_kbps: f32,
    pub net_up_kbps: f32,
}

/// Định dạng tốc độ mạng ngắn gọn (`KB/s` hoặc `MB/s`).
pub fn fmt_speed(kbps: f32) -> String {
    let v = if kbps.is_finite() { kbps.max(0.0) } else { 0.0 };
    if v < 1024.0 {
        format!("{v:.0} KB/s")
    } else {
        format!("{:.1} MB/s", v / 1024.0)
    }
}

/// Tính % CPU từ hai mẫu `GetSystemTimes` (trên Windows `kernel` đã bao gồm `idle`).
pub fn cpu_percent(prev_idle: u64, prev_kernel: u64, prev_user: u64, idle: u64, kernel: u64, user: u64) -> f32 {
    let d_idle = idle.saturating_sub(prev_idle);
    let d_kernel = kernel.saturating_sub(prev_kernel);
    let d_user = user.saturating_sub(prev_user);
    let total = d_kernel.saturating_add(d_user);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(d_idle);
    ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_cpu_percent_and_formats_speed() {
        assert!((cpu_percent(100, 200, 100, 150, 300, 200) - 75.0).abs() < 1e-4);
        assert_eq!(cpu_percent(10, 10, 10, 10, 10, 10), 0.0);
        assert_eq!(fmt_speed(0.0), "0 KB/s");
        assert_eq!(fmt_speed(512.4), "512 KB/s");
        assert_eq!(fmt_speed(2048.0), "2.0 MB/s");
        assert_eq!(fmt_speed(f32::NAN), "0 KB/s");
    }
}
