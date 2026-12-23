//! Bộ cân bằng âm thanh (equalizer) khi notch đóng: chiều cao các thanh theo
//! thời gian, có tính tất định và không lưu trạng thái (giống hoạt ảnh CSS của
//! trang landing tham chiếu: ba sóng sin lệch pha cho mỗi thanh).

/// Chu kỳ cơ sở của hoạt ảnh, tính bằng giây.
pub const PERIOD_S: f64 = 0.9;
/// Số khung hình mỗi giây của equalizer khi notch đóng (bộ đếm khung hình
/// làm tròn lên ước số của tần số quét màn hình ngay phía trên).
pub const FPS: f64 = 8.0;
/// Chiều cao (0..=1) của các thanh khi tạm dừng.
pub const REST_LEVEL: f32 = 0.3;

/// Chiều cao (0..=1) của `n` thanh tại thời điểm `t` (giây). Đứng yên và
/// thấp (`REST_LEVEL`) nếu không có âm thanh phát.
pub fn heights(t: f64, playing: bool, n: usize) -> Vec<f32> {
    if !playing {
        return vec![REST_LEVEL; n];
    }
    let w = std::f64::consts::TAU / PERIOD_S;
    (0..n)
        .map(|i| {
            let phase = i as f64 * 1.7;
            // Ba sóng sin với chu kỳ khác nhau, lệch pha theo từng thanh, cộng lại
            // rồi đưa về khoảng 0.15..1.
            let s = (w * t + phase).sin() * 0.5 + (1.9 * w * t + 2.0 * phase).sin() * 0.3 + (0.7 * w * t + 0.5 * phase).sin() * 0.2;
            (0.575 + 0.425 * s as f32).clamp(0.15, 1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_stay_in_range_and_move_while_playing() {
        let a = heights(0.0, true, 5);
        let b = heights(0.3, true, 5);
        assert_eq!(a.len(), 5);
        assert!(a.iter().chain(&b).all(|h| (0.0..=1.0).contains(h)));
        assert!(a != b);
        // Các thanh không chuyển động đồng loạt.
        assert!(a.iter().any(|h| (h - a[0]).abs() > 0.05));
        // Không bao giờ biến mất hoàn toàn.
        assert!(a.iter().chain(&b).all(|h| *h >= 0.1));
    }

    #[test]
    fn bars_rest_low_and_still_when_paused() {
        assert_eq!(heights(0.0, false, 5), heights(5.0, false, 5));
        assert!(heights(0.0, false, 5).iter().all(|h| *h <= REST_LEVEL));
    }

    #[test]
    fn closed_fps_stays_near_8_on_common_displays() {
        for hz in [59.0, 60.0, 75.0, 120.0, 144.0, 165.0, 240.0] {
            let fps = hz / crate::frametime::ambient_divisor(hz, FPS) as f64;
            assert!((8.0..9.0).contains(&fps), "{hz} Hz -> {fps:.2} fps");
        }
    }
}
