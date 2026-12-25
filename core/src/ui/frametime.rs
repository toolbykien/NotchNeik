//! Định thời khung hình.
//!
//! Luồng đồng hồ khung hình thức dậy "ngay sau" mỗi nhịp vblank, nhưng độ trễ
//! thay đổi một phần nhỏ của mili-giây tùy bộ lập lịch luồng. Nếu đưa thẳng
//! vào các lò xo, độ rung này khiến mỗi khung hình tiến thêm một khoảng thời
//! gian hơi khác nhau: gây giật vi mô, thấy rõ nhất ở tần số quét cao khi mỗi
//! khung chỉ dài ~7 ms. [`VsyncTimeline`] khóa theo nhịp màn hình để các khung
//! liên tiếp luôn cách nhau đúng một số nguyên lần chu kỳ làm tươi.
//!
//! [`MotionStats`] đo độ mượt khi vẽ một chuyển động biến hình của island
//! (phục vụ nhật ký và bài kiểm tra khói CI).

/// Trục thời gian vblank khóa pha.
#[derive(Clone, Copy, Debug)]
pub struct VsyncTimeline {
    /// Ước tính chu kỳ làm tươi hiện tại (giây).
    period: f64,
    /// Chu kỳ do chế độ hiển thị báo (giây); dùng để giới hạn ước tính.
    nominal: f64,
    /// Vblank cuối cùng đã khóa vào (giây, đơn điệu).
    last: Option<f64>,
    /// Điểm phạt cho các lần thức dậy lệch nhịp (xa lưới hoặc thừa trong cùng
    /// chu kỳ); các lần đúng nhịp sẽ giảm dần điểm này.
    off_rhythm: u32,
}

/// Khoảng cách giữa hai lần thức dậy vượt quá số chu kỳ này sẽ khóa lại từ đầu.
const RESYNC_PERIODS: f64 = 30.0;
/// Hệ số kéo pha đã khóa về phía lần thức dậy mới.
const PHASE_GAIN: f64 = 0.1;
/// Hệ số hiệu chỉnh ước tính chu kỳ sau mỗi lần thức dậy.
const PERIOD_GAIN: f64 = 0.02;
/// Điểm [`VsyncTimeline::off_rhythm`] cao tới mức này nghĩa là cần đọc lại
/// tần số quét của màn hình. (Màn hình ổn định với độ rung 3 ms ở 144 Hz giữ
/// quanh 10; nếu đang khóa 60 Hz trên màn hình 144 Hz thì sẽ vượt 20 trong
/// khoảng một giây.)
pub const OFF_RHYTHM_LIMIT: u32 = 20;

impl VsyncTimeline {
    /// `period` tính bằng giây (vd. 1/144). Giá trị không hữu hạn hoặc bất hợp lý sẽ quay về 60 Hz.
    pub fn new(period: f64) -> Self {
        let p = sane_period(period);
        Self {
            period: p,
            nominal: p,
            last: None,
            off_rhythm: 0,
        }
    }

    pub fn period(&self) -> f64 {
        self.period
    }

    /// Chế độ hiển thị đã thay đổi (đổi màn hình, đổi tần số quét).
    pub fn set_nominal_period(&mut self, period: f64) {
        let p = sane_period(period);
        if (p - self.nominal).abs() > 1e-6 {
            self.nominal = p;
            self.period = p;
            self.last = None;
        }
        self.off_rhythm = 0;
    }

    /// Quên pha hiện tại (đồng hồ vừa nghỉ); lần thức dậy tiếp theo bắt đầu lại.
    pub fn reset(&mut self) {
        self.last = None;
        self.off_rhythm = 0;
    }

    /// Mức độ lệch nhịp của các lần thức dậy gần đây. Điểm cao kéo dài nghĩa là
    /// tần số quét màn hình đã thay đổi (60 <-> 144 Hz).
    pub fn off_rhythm(&self) -> u32 {
        self.off_rhythm
    }

    /// Nạp thời điểm chờ vblank vừa trả về. Trả về dấu thời gian đã khóa và số
    /// chu kỳ làm tươi đã trôi qua kể từ lần trước (0 = thức dậy giả lần hai
    /// trong cùng chu kỳ: bỏ qua).
    pub fn lock(&mut self, raw: f64) -> (f64, u32) {
        let Some(last) = self.last else {
            self.last = Some(raw);
            return (raw, 1);
        };
        let elapsed = raw - last;
        if !(elapsed.is_finite()) || elapsed < 0.0 || elapsed > RESYNC_PERIODS * self.period {
            self.last = Some(raw);
            return (raw, 1);
        }
        // Lần thức dậy chỉ có thể trễ chứ không bao giờ sớm: trễ tới 3/4 chu kỳ
        // vẫn thuộc vblank kế tiếp (nếu làm tròn sẽ đếm thành 2 rồi bỏ qua lần
        // đúng giờ tiếp theo vì tưởng là giả).
        let n = (elapsed / self.period + 0.25).floor();
        if n < 1.0 {
            self.off_rhythm += 1;
            return (last, 0);
        }
        let predicted = last + n * self.period;
        let err = raw - predicted;
        self.off_rhythm = if err.abs() > 0.3 * self.period {
            self.off_rhythm + 1
        } else {
            self.off_rhythm.saturating_sub(1)
        };
        // Bám theo độ trôi chậm (màn hình 59.94 Hz báo 60, lệch đồng hồ)
        // mà không truyền độ rung của từng khung hình sang.
        self.period = (self.period + PERIOD_GAIN * err / n).clamp(self.nominal * 0.97, self.nominal * 1.03);
        let locked = predicted + PHASE_GAIN * err;
        self.last = Some(locked);
        (locked, n as u32)
    }
}

fn sane_period(p: f64) -> f64 {
    if p.is_finite() && (1.0 / 500.0..=1.0 / 20.0).contains(&p) {
        p
    } else {
        1.0 / 60.0
    }
}

/// Đổi tần số quét (Hz) sang chu kỳ khung hình; 0/1 ("mặc định phần cứng") coi như 60 Hz.
pub fn period_for_hz(hz: u32) -> f64 {
    if hz >= 20 {
        1.0 / hz as f64
    } else {
        1.0 / 60.0
    }
}

/// Hiển thị chuyển động nền (bộ cân bằng âm, thanh tiến độ trôi) mỗi n nhịp
/// làm tươi để chạy gần `target_fps` mà vẫn giữ nhịp đều: 144 Hz ở 60 fps ->
/// mỗi 2 khung (72 fps), 60 Hz -> mỗi khung. Truyền tần số của chế độ hiển
/// thị thay vì tần số đo được để giá trị 59.94 hay 60.0001 Hz không nhảy qua
/// lại giữa hai ước số.
pub fn ambient_divisor(refresh_hz: f64, target_fps: f64) -> u32 {
    if !(refresh_hz.is_finite() && target_fps.is_finite()) || target_fps <= 0.0 {
        return 1;
    }
    ((refresh_hz / target_fps + 0.05).floor() as u32).max(1)
}

/// Mức độ mượt khi vẽ một chuyển động (một lần biến hình của island).
#[derive(Clone, Debug)]
pub struct MotionStats {
    pub name: &'static str,
    period: f64,
    start: f64,
    last: f64,
    pub frames: u32,
    /// Các khoảng cách giữa hai khung hình đã vẽ dài hơn 1.5 chu kỳ làm tươi.
    pub hitches: u32,
    /// Khoảng cách dài nhất giữa hai khung hình đã vẽ (giây).
    pub worst_gap: f64,
    /// Thời gian hoạt ảnh tiến thêm ở khung hình đầu tiên (giây).
    pub first_step: f64,
}

impl MotionStats {
    pub fn begin(name: &'static str, t: f64, period: f64, first_step: f64) -> Self {
        Self {
            name,
            period,
            start: t,
            last: t,
            frames: 1,
            hitches: 0,
            worst_gap: 0.0,
            first_step,
        }
    }

    pub fn frame(&mut self, t: f64) {
        let gap = t - self.last;
        if gap > 1.5 * self.period {
            self.hitches += 1;
        }
        self.worst_gap = self.worst_gap.max(gap);
        self.last = t;
        self.frames += 1;
    }

    pub fn duration(&self) -> f64 {
        self.last - self.start
    }

    /// Số khung hình trung bình mỗi giây trong suốt chuyển động.
    pub fn fps(&self) -> f64 {
        let d = self.duration();
        if d > 0.0 {
            (self.frames.saturating_sub(1)) as f64 / d
        } else {
            0.0
        }
    }

    /// Một dòng nhật ký, vd. `motion expand: 44 frames in 302 ms (143.7 fps at 144 Hz), 0 hitches, worst gap 7.1 ms, first step 6.9 ms`.
    pub fn summary(&self) -> String {
        format!(
            "motion {}: {} frames in {:.0} ms ({:.1} fps at {:.0} Hz), {} hitches, worst gap {:.1} ms, first step {:.1} ms",
            self.name,
            self.frames,
            self.duration() * 1000.0,
            self.fps(),
            1.0 / self.period,
            self.hitches,
            self.worst_gap * 1000.0,
            self.first_step * 1000.0
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Độ rung giả ngẫu nhiên tất định trong 0..1.
    fn jitter(i: u64) -> f64 {
        let x = i.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((x >> 33) % 10_000) as f64 / 10_000.0
    }

    #[test]
    fn jittered_wakeups_become_even_steps() {
        let p = 1.0 / 144.0;
        let mut tl = VsyncTimeline::new(p);
        let mut prev = None;
        for i in 0..2000u64 {
            // Thức dậy 0.1..0.9 ms sau mỗi vblank.
            let raw = 10.0 + i as f64 * p + 0.0001 + 0.0008 * jitter(i);
            let (t, n) = tl.lock(raw);
            if i > 0 {
                assert_eq!(n, 1, "frame {i}");
            }
            if let (Some(pt), true) = (prev, i > 200) {
                let step: f64 = t - pt;
                assert!((step - p).abs() < 0.00012, "step {step} vs period {p} at {i}");
            }
            prev = Some(t);
        }
        assert!((tl.period() - p).abs() < 1e-5, "period drifted to {}", tl.period());
        assert!(tl.off_rhythm() < 5, "steady display scored {} off rhythm", tl.off_rhythm());
    }

    #[test]
    fn missed_vblanks_count_whole_periods() {
        let p = 1.0 / 60.0;
        let mut tl = VsyncTimeline::new(p);
        tl.lock(1.0);
        let (_, n) = tl.lock(1.0 + p + 0.0002);
        assert_eq!(n, 1);
        let (t, n) = tl.lock(1.0 + 3.0 * p + 0.0003);
        assert_eq!(n, 2);
        assert!((t - (1.0 + 3.0 * p)).abs() < 0.0005);
    }

    #[test]
    fn a_late_wakeup_counts_once() {
        let p = 1.0 / 144.0;
        let mut tl = VsyncTimeline::new(p);
        tl.lock(1.0);
        // Trễ 0.6 chu kỳ (bộ lập lịch bận), rồi lần tiếp theo đúng giờ.
        let (_, n) = tl.lock(1.0 + 1.6 * p);
        assert_eq!(n, 1);
        let (_, n) = tl.lock(1.0 + 2.0 * p + 0.0001);
        assert_eq!(n, 1);
        let (_, n) = tl.lock(1.0 + 3.0 * p + 0.0001);
        assert_eq!(n, 1);
    }

    #[test]
    fn a_rate_change_shows_as_off_rhythm() {
        // Đang khóa ở 60 Hz, màn hình chuyển sang 144 Hz.
        let mut tl = VsyncTimeline::new(1.0 / 60.0);
        for i in 0..10 {
            tl.lock(i as f64 / 60.0);
        }
        assert_eq!(tl.off_rhythm(), 0);
        let t0 = 10.0 / 60.0;
        for i in 1..=144 {
            tl.lock(t0 + i as f64 / 144.0);
        }
        assert!(tl.off_rhythm() >= OFF_RHYTHM_LIMIT, "off rhythm {}", tl.off_rhythm());
        tl.set_nominal_period(1.0 / 144.0);
        assert_eq!(tl.off_rhythm(), 0);
    }

    #[test]
    fn spurious_early_wakeup_is_skipped() {
        let p = 1.0 / 120.0;
        let mut tl = VsyncTimeline::new(p);
        tl.lock(5.0);
        let (t, n) = tl.lock(5.0 + 0.2 * p);
        assert_eq!(n, 0);
        assert_eq!(t, 5.0);
        let (_, n) = tl.lock(5.0 + p);
        assert_eq!(n, 1);
    }

    #[test]
    fn long_gap_or_reset_resyncs() {
        let p = 1.0 / 60.0;
        let mut tl = VsyncTimeline::new(p);
        tl.lock(1.0);
        let (t, n) = tl.lock(9.0);
        assert_eq!((t, n), (9.0, 1));
        tl.reset();
        let (t, n) = tl.lock(9.5);
        assert_eq!((t, n), (9.5, 1));
    }

    #[test]
    fn tracks_a_slightly_slower_display() {
        // Báo cáo 60 Hz, thực tế là 59.94 Hz.
        let real = 1.0 / 59.94;
        let mut tl = VsyncTimeline::new(1.0 / 60.0);
        for i in 0..3000u64 {
            let (_, n) = tl.lock(i as f64 * real + 0.0003 * jitter(i));
            assert!(i == 0 || n == 1, "frame {i} counted {n} periods");
        }
        // Nằm trong phạm vi nhiễu rung (0.3 ms), khác xa con số 60 Hz báo cáo.
        assert!((tl.period() - real).abs() < 1e-5, "period {} vs {real}", tl.period());
    }

    #[test]
    fn insane_periods_fall_back_to_60_hz() {
        assert_eq!(VsyncTimeline::new(f64::NAN).period(), 1.0 / 60.0);
        assert_eq!(VsyncTimeline::new(0.0).period(), 1.0 / 60.0);
        assert_eq!(period_for_hz(1), 1.0 / 60.0);
        assert_eq!(period_for_hz(144), 1.0 / 144.0);
    }

    #[test]
    fn ambient_divisors() {
        assert_eq!(ambient_divisor(144.0, 60.0), 2);
        assert_eq!(ambient_divisor(120.0, 60.0), 2);
        assert_eq!(ambient_divisor(60.0, 60.0), 1);
        assert_eq!(ambient_divisor(59.94, 60.0), 1);
        assert_eq!(ambient_divisor(240.0, 60.0), 4);
        assert_eq!(ambient_divisor(144.0, 30.0), 4);
        assert_eq!(ambient_divisor(f64::NAN, 60.0), 1);
        // Tần số đo được hoặc số lẻ không bị nhảy qua lại giữa hai ước số.
        assert_eq!(ambient_divisor(59.94, 30.0), 2);
        assert_eq!(ambient_divisor(59.0, 30.0), 1 + 1);
        assert_eq!(ambient_divisor(60.0001, 30.0), 2);
        assert_eq!(ambient_divisor(119.88, 60.0), 2);
        assert_eq!(ambient_divisor(239.76, 60.0), 4);
        assert_eq!(ambient_divisor(165.0, 60.0), 2);
    }

    #[test]
    fn motion_stats_count_hitches() {
        let p = 1.0 / 144.0;
        let mut m = MotionStats::begin("expand", 0.0, p, p);
        for i in 1..=40 {
            m.frame(i as f64 * p);
        }
        m.frame(42.0 * p); // bỏ lỡ một vblank
        assert_eq!(m.frames, 42);
        assert_eq!(m.hitches, 1);
        assert!((m.worst_gap - 2.0 * p).abs() < 1e-9);
        assert!((m.fps() - 41.0 / (42.0 * p)).abs() < 1e-6);
        assert!(m.summary().starts_with("motion expand: 42 frames"));
    }
}
