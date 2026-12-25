//! Ngoại suy vị trí phát lại.
//!
//! Phiên media (Windows GSMTC) chỉ báo ảnh chụp vị trí tại thời điểm cập nhật,
//! và nhiều trình phát cập nhật rất thưa. Để thanh tiến độ và lời đồng bộ chạy
//! mượt, ta ngoại suy từ ảnh chụp đó.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timeline {
    /// Vị trí (giây) tại thời điểm `sampled_at`.
    pub position_s: f64,
    /// Thời lượng bài hát (giây, 0 khi không rõ).
    pub duration_s: f64,
    /// Đồng hồ đơn điệu (giây) khi `position_s` còn hợp lệ.
    pub sampled_at: f64,
    pub playing: bool,
    /// Tốc độ phát (1.0 bình thường, 0.0 đang phát nhưng bị treo/đệm).
    pub rate: f64,
}

/// Trả về `rate`, hoặc 1.0 nếu giá trị vô nghĩa. Giữ nguyên 0.0 cho video bị đệm.
pub fn usable_rate(rate: f64) -> f64 {
    if rate.is_finite() && rate >= 0.0 {
        rate
    } else {
        1.0
    }
}

impl Timeline {
    pub fn new(position_s: f64, duration_s: f64, sampled_at: f64, playing: bool) -> Self {
        Self {
            position_s,
            duration_s,
            sampled_at,
            playing,
            rate: 1.0,
        }
    }

    /// Vị trí ước tính ở thời gian đơn điệu `now`, kẹp trong độ dài bài.
    pub fn position_at(&self, now: f64) -> f64 {
        let mut p = self.position_s;
        if self.playing {
            let rate = usable_rate(self.rate);
            p += (now - self.sampled_at).max(0.0) * rate;
        }
        if self.duration_s > 0.0 {
            p = p.min(self.duration_s);
        }
        p.max(0.0)
    }

    /// Tiến độ 0..=1, hoặc 0 khi không rõ thời lượng.
    pub fn progress_at(&self, now: f64) -> f32 {
        if self.duration_s <= 0.0 {
            0.0
        } else {
            (self.position_at(now) / self.duration_s).clamp(0.0, 1.0) as f32
        }
    }

    pub fn has_duration(&self) -> bool {
        self.duration_s > 0.5
    }

    /// Bù dữ liệu cho báo cáo rỗng từ thông tin trước đó của cùng bài hát.
    ///
    /// Một số trình phát (Firefox và trình duyệt cùng nhân như Zen) đôi khi
    /// gửi timeline không có thời lượng giữa chừng bài, thường kèm cả vị trí
    /// rỗng. Nếu nhận nguyên trạng, thanh tiến độ và lời đồng bộ sẽ biến mất
    /// cho tới báo cáo đầy đủ kế tiếp (có khi phải chờ tạm dừng rồi phát lại).
    /// `shown` là timeline gần nhất của cùng bài: giữ lại thời lượng, và nếu
    /// vị trí cũng rỗng thì tiếp tục đếm từ chỗ của `shown` tại `now`. Báo cáo
    /// đã có thời lượng sẽ được giữ nguyên.
    pub fn or_length_of(self, shown: &Timeline, now: f64) -> Timeline {
        if self.has_duration() || !shown.has_duration() {
            return self;
        }
        let duration_s = shown.duration_s;
        if self.position_s > 0.0 {
            return Timeline {
                position_s: self.position_s.min(duration_s),
                duration_s,
                ..self
            };
        }
        Timeline {
            position_s: shown.position_at(now),
            duration_s,
            sampled_at: now,
            ..self
        }
    }
}

/// Lệnh tua mà trình phát chưa xác nhận.
///
/// Trình phát báo vị trí theo lịch riêng, nên vài báo cáo đầu sau khi tua vẫn
/// mang giá trị trước khi tua; nếu nhận luôn, thanh tiến độ và lời bài hát sẽ
/// bị kéo giật ngược lại. Các báo cáo lệch với vị trí tua sẽ bị chặn lại cho
/// đến khi có một báo cáo khớp hoặc quá [`PendingSeek::CONFIRM_S`] (lệnh tua
/// thất bại, khi đó tin theo trình phát).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingSeek {
    target_s: f64,
    at: f64,
}

impl PendingSeek {
    /// Thời gian tối đa chờ xác nhận lệnh tua.
    pub const CONFIRM_S: f64 = 3.0;
    /// Báo cáo nằm gần vị trí tua dự kiến trong ngưỡng này xem như đã xác nhận
    /// (Apple Music thường báo chậm khoảng nửa giây và không đều).
    pub const TOLERANCE_S: f64 = 1.5;

    /// Lệnh tua tới `target_s`, yêu cầu tại thời gian đơn điệu `now`.
    pub fn new(target_s: f64, now: f64) -> Self {
        Self { target_s, at: now }
    }

    pub fn target_s(&self) -> f64 {
        self.target_s
    }

    /// Đã hết thời gian chờ xác nhận.
    pub fn expired(&self, now: f64) -> bool {
        now - self.at >= Self::CONFIRM_S
    }

    /// Liệu `report` (đọc tại `now`) vẫn cũ hơn lệnh tua và cần giữ chặn không.
    pub fn holds(&self, report: &Timeline, now: f64) -> bool {
        if self.expired(now) {
            return false;
        }
        let mut expected = self.target_s;
        if report.playing {
            let rate = usable_rate(report.rate);
            expected += (now - self.at).max(0.0) * rate;
        }
        if report.duration_s > 0.0 {
            expected = expected.min(report.duration_s);
        }
        (report.position_at(now) - expected).abs() > Self::TOLERANCE_S
    }
}

/// Đồng hồ ổn định cho lời bài hát đồng bộ, nhận ước tính vị trí từ trình phát
/// ở mỗi khung hình.
///
/// Một số trình phát báo vị trí giật cục (Apple Music trên Windows tệ nhất):
/// mỗi báo cáo có thể lệch vài trăm mili-giây so với lần trước. Nếu bám trực
/// tiếp, lời sẽ khựng và nháy lùi một dòng. Đồng hồ này tự chạy theo tốc độ
/// phát và kéo dần về phía báo cáo, không bao giờ chạy lùi khi đang phát; độ
/// lệch lớn (tua bài, đổi bài) được nhận ngay.
#[derive(Clone, Copy, Debug, Default)]
pub struct LyricClock {
    t: f64,
    last_now: Option<f64>,
}

impl LyricClock {
    /// Độ lệch lớn hơn ngưỡng này là tua bài, không phải rung lắc.
    pub const JUMP_S: f64 = 1.0;
    /// Tốc độ đồng hồ kéo về phía báo cáo (hằng số thời gian, giây).
    pub const EASE_S: f64 = 0.6;
    /// Khoảng trống giữa hai khung hình dài đến mức này nghĩa là lời vừa bị ẩn.
    pub const GAP_S: f64 = 0.5;

    /// Xóa lịch sử (bài mới, hiện lại lời bài hát).
    pub fn reset(&mut self) {
        self.last_now = None;
    }

    /// Vị trí (giây) mà lời bài hát nên hiển thị tại `now`, dựa trên ước tính
    /// `pos` của trình phát và trạng thái phát ở tốc độ `rate`.
    pub fn tick(&mut self, now: f64, pos: f64, playing: bool, rate: f64) -> f64 {
        let dt = self.last_now.map_or(f64::INFINITY, |l| now - l);
        self.last_now = Some(now);
        if !playing || !pos.is_finite() || !self.t.is_finite() || !(0.0..=Self::GAP_S).contains(&dt) {
            self.t = pos;
            return self.t;
        }
        let rate = usable_rate(rate);
        let predicted = self.t + dt * rate;
        let err = pos - predicted;
        if err.abs() > Self::JUMP_S {
            self.t = pos;
            return self.t;
        }
        let eased = predicted + err * (1.0 - (-dt / Self::EASE_S).exp());
        self.t = eased.max(self.t);
        self.t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stalled_video_does_not_advance() {
        // Trình duyệt đang tải báo "đang phát" ở tốc độ 0: sau 10 giây vị trí
        // phải giữ nguyên tại chỗ đang đứng, chứ không phải vị trí ước tính tiếp.
        let t = Timeline {
            rate: 0.0,
            ..Timeline::new(401.6, 2081.0, 100.0, true)
        };
        assert_eq!(t.position_at(3700.0), 401.6);
        let odd = Timeline { rate: f64::NAN, ..t };
        assert_eq!(odd.position_at(110.0), 411.6);
    }

    #[test]
    fn extrapolates_while_playing() {
        let t = Timeline::new(10.0, 200.0, 100.0, true);
        assert!((t.position_at(105.0) - 15.0).abs() < 1e-9);
        assert!((t.progress_at(105.0) - 0.075).abs() < 1e-6);
    }

    #[test]
    fn frozen_while_paused() {
        let t = Timeline::new(10.0, 200.0, 100.0, false);
        assert_eq!(t.position_at(150.0), 10.0);
    }

    #[test]
    fn clamps_to_duration_and_zero() {
        let t = Timeline::new(190.0, 200.0, 0.0, true);
        assert_eq!(t.position_at(100.0), 200.0);
        let t = Timeline::new(-3.0, 0.0, 0.0, false);
        assert_eq!(t.position_at(0.0), 0.0);
        assert_eq!(t.progress_at(0.0), 0.0);
    }

    #[test]
    fn clock_going_backwards_does_not_rewind() {
        let t = Timeline::new(10.0, 200.0, 100.0, true);
        assert_eq!(t.position_at(90.0), 10.0);
    }

    #[test]
    fn pending_seek_holds_stale_reports_only() {
        // Ở giây 100, bài đang phát tại giây 30 được kéo tới giây 200.
        let seek = PendingSeek::new(200.0, 100.0);
        // Báo cáo tiếp theo của trình phát vẫn báo ~31 giây: bị chặn.
        assert!(seek.holds(&Timeline::new(30.0, 260.0, 99.0, true), 100.5));
        // Báo cáo sau lệnh tua, trễ nửa giây (kiểu Apple Music): cho qua.
        assert!(!seek.holds(&Timeline::new(200.7, 260.0, 101.2, true), 101.2));
        // Đang tạm dừng: đích không dịch chuyển.
        assert!(!seek.holds(&Timeline::new(200.0, 260.0, 100.0, false), 102.0));
        assert!(seek.holds(&Timeline::new(30.0, 260.0, 100.0, false), 102.0));
        // Tua vượt cuối bài sẽ đáp xuống đúng cuối bài.
        let end = PendingSeek::new(300.0, 100.0);
        assert!(!end.holds(&Timeline::new(260.0, 260.0, 100.5, true), 100.5));
        // Không được xác nhận suốt CONFIRM_S: quay lại tin trình phát.
        assert!(seek.expired(100.0 + PendingSeek::CONFIRM_S));
        assert!(!seek.holds(&Timeline::new(33.0, 260.0, 103.0, true), 100.0 + PendingSeek::CONFIRM_S));
    }

    #[test]
    fn lyric_clock_follows_a_steady_player() {
        let mut c = LyricClock::default();
        let mut out = 0.0;
        for i in 0..300 {
            let now = i as f64 / 60.0;
            out = c.tick(now, 10.0 + now, true, 1.0);
        }
        assert!((out - (10.0 + 299.0 / 60.0)).abs() < 1e-6);
    }

    #[test]
    fn lyric_clock_smooths_jitter_and_never_runs_back() {
        let mut c = LyricClock::default();
        let mut prev = f64::NEG_INFINITY;
        let mut worst: f64 = 0.0;
        for i in 0..600 {
            let now = i as f64 / 60.0;
            // Báo cáo nhảy +-0.3 giây mỗi nửa giây.
            let jitter = if (i / 30) % 2 == 0 { 0.3 } else { -0.3 };
            let t = c.tick(now, 5.0 + now + jitter, true, 1.0);
            assert!(t >= prev, "ran backwards at frame {i}: {t} < {prev}");
            prev = t;
            if i > 60 {
                worst = worst.max((t - (5.0 + now)).abs());
            }
        }
        assert!(worst < 0.3, "strays {worst:.3} s from the true position");
    }

    #[test]
    fn lyric_clock_takes_seeks_pauses_and_gaps_at_once() {
        let mut c = LyricClock::default();
        c.tick(0.0, 10.0, true, 1.0);
        c.tick(1.0 / 60.0, 10.0 + 1.0 / 60.0, true, 1.0);
        // Tua lùi 30 giây.
        assert_eq!(c.tick(2.0 / 60.0, 3.0, true, 1.0), 3.0);
        // Tạm dừng: lấy đúng vị trí trình phát, kể cả lùi lại.
        assert_eq!(c.tick(3.0 / 60.0, 2.5, false, 1.0), 2.5);
        // Bị ẩn một lúc: nhảy thẳng theo báo cáo.
        c.tick(4.0 / 60.0, 2.5, true, 1.0);
        assert_eq!(c.tick(10.0, 50.0, true, 1.0), 50.0);
    }

    #[test]
    fn blank_report_keeps_the_tracks_length_and_place() {
        // Đang hiển thị: giây 72 trong bài dài 212 giây ở mốc 100 giây, đang phát.
        let shown = Timeline::new(72.0, 212.0, 100.0, true);
        // Zen không gửi thời lượng lẫn vị trí tại mốc 130 giây: bài tiếp tục ở giây 102.
        let blank = Timeline::new(0.0, 0.0, 130.0, true);
        let t = blank.or_length_of(&shown, 130.0);
        assert!(t.has_duration());
        assert_eq!(t.duration_s, 212.0);
        assert!((t.position_at(130.0) - 102.0).abs() < 1e-9);
        assert!((t.position_at(131.0) - 103.0).abs() < 1e-9);
        // Tạm dừng trong cùng báo cáo rỗng: đứng yên đúng vị trí.
        let t = Timeline::new(0.0, 0.0, 130.0, false).or_length_of(&shown, 130.0);
        assert!(!t.playing);
        assert!((t.position_at(150.0) - 102.0).abs() < 1e-9);
    }

    #[test]
    fn report_with_a_position_but_no_length_keeps_its_position() {
        let shown = Timeline::new(72.0, 212.0, 100.0, true);
        let t = Timeline::new(95.0, 0.0, 120.0, true).or_length_of(&shown, 120.0);
        assert_eq!((t.position_s, t.duration_s, t.sampled_at), (95.0, 212.0, 120.0));
        // Không bao giờ vượt quá cuối bài.
        let t = Timeline::new(300.0, 0.0, 120.0, true).or_length_of(&shown, 120.0);
        assert_eq!(t.position_s, 212.0);
    }

    #[test]
    fn full_reports_and_lengthless_tracks_pass_unchanged() {
        let shown = Timeline::new(72.0, 212.0, 100.0, true);
        // Báo cáo đầy đủ (tua, chuyển bài) được dùng nguyên vẹn.
        let full = Timeline::new(5.0, 180.0, 120.0, true);
        assert_eq!(full.or_length_of(&shown, 120.0), full);
        // Luồng phát trực tiếp chưa từng có thời lượng thì vẫn không có.
        let live = Timeline::new(0.0, 0.0, 100.0, true);
        let blank = Timeline::new(0.0, 0.0, 120.0, true);
        assert_eq!(blank.or_length_of(&live, 120.0), blank);
    }
}
