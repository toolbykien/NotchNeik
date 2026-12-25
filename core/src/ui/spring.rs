//! Lò xo giảm chấn dùng cho mọi hoạt ảnh của notch (kích thước, bán kính góc,
//! độ mờ nội dung). Lò xo giữ nguyên quán tính khi mục tiêu đổi giữa chừng,
//! giúp notch chuyển động "sống động" thay vì chỉ nội suy tuyến tính.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(value: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            stiffness,
            damping,
        }
    }

    /// Lò xo giảm chấn nhẹ (vượt đích một chút), phù hợp cho viền notch.
    pub fn bouncy(value: f32) -> Self {
        Self::new(value, 420.0, 30.0)
    }

    /// Lò xo giảm chấn tới hạn (không vượt đích), phù hợp cho độ mờ.
    pub fn smooth(value: f32) -> Self {
        let k = 380.0f32;
        Self::new(value, k, 2.0 * k.sqrt())
    }

    /// Đổi độ cứng / độ giảm chấn khi đang chạy, giữ nguyên giá trị và vận tốc.
    pub fn retune(&mut self, stiffness: f32, damping: f32) {
        self.stiffness = stiffness;
        self.damping = damping;
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Tạo một cú hích: cộng `dv` vào vận tốc để lò xo tự bật về lại mục tiêu
    /// (hiệu ứng "nuốt" của Shelf, D83).
    pub fn kick(&mut self, dv: f32) {
        self.velocity += dv;
    }

    /// Nhảy thẳng tới `value` không kèm chuyển động.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Bước tiến `dt` giây (tích phân Euler bán ẩn với bước con cố định).
    pub fn step(&mut self, dt: f32) {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return;
        }
        let mut remaining = dt.clamp(0.0, 0.1);
        const H: f32 = 1.0 / 240.0;
        while remaining > 0.0 {
            let h = remaining.min(H);
            let force = -self.stiffness * (self.value - self.target) - self.damping * self.velocity;
            self.velocity += force * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    /// Coi như ổn định khi cách mục tiêu dưới 0,05 đơn vị và gần như đứng yên.
    /// Với lò xo độ mờ (0..1), nên gọi [`Spring::is_settled_eps`].
    pub fn is_settled(&self) -> bool {
        self.is_settled_eps(0.05)
    }

    pub fn is_settled_eps(&self, eps: f32) -> bool {
        (self.value - self.target).abs() < eps && self.velocity.abs() < eps * 4.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kick_moves_away_and_returns() {
        let mut s = Spring::bouncy(100.0);
        s.kick(-300.0);
        s.step(1.0 / 60.0);
        assert!(s.value < 100.0, "{}", s.value);
        for _ in 0..60 {
            s.step(1.0 / 60.0);
        }
        assert!(s.is_settled(), "{} {}", s.value, s.velocity);
        assert!((s.value - 100.0).abs() < 0.05);
    }

    #[test]
    fn converges_to_target() {
        let mut s = Spring::bouncy(0.0);
        s.set_target(100.0);
        let mut t = 0.0;
        while !s.is_settled() && t < 3.0 {
            s.step(1.0 / 60.0);
            t += 1.0 / 60.0;
        }
        assert!(s.is_settled(), "spring did not settle within 3s");
        assert_eq!(s.value, 100.0);
        assert!(t < 1.2, "spring too slow: {t}s");
    }

    #[test]
    fn bouncy_overshoots_a_little() {
        let mut s = Spring::bouncy(0.0);
        s.set_target(100.0);
        let mut max: f32 = 0.0;
        for _ in 0..180 {
            s.step(1.0 / 60.0);
            max = max.max(s.value);
        }
        assert!(max > 100.0 && max < 115.0, "overshoot {max}");
    }

    #[test]
    fn smooth_never_overshoots() {
        let mut s = Spring::smooth(0.0);
        s.set_target(1.0);
        for _ in 0..240 {
            s.step(1.0 / 60.0);
            assert!(s.value <= 1.0 + 1e-3);
        }
    }

    #[test]
    fn large_dt_is_stable() {
        let mut s = Spring::bouncy(0.0);
        s.set_target(50.0);
        s.step(5.0); // clamped to 0.1s internally
        assert!(s.value.is_finite());
    }
    #[test]
    fn bouncy_spring_settles_within_two_seconds() {
        let mut s = Spring::bouncy(0.0);
        s.set_target(420.0);
        for _ in 0..120 {
            s.step(1.0 / 60.0);
        }
        assert!(s.is_settled(), "value {} vel {}", s.value, s.velocity);
        assert!((s.value - 420.0).abs() < 0.5);
    }

    #[test]
    fn bouncy_spring_overshoots_target() {
        let mut s = Spring::bouncy(0.0);
        s.set_target(100.0);
        let max = (0..120)
            .map(|_| {
                s.step(1.0 / 60.0);
                s.value
            })
            .fold(f32::MIN, f32::max);
        assert!(max > 100.0);
    }
}
