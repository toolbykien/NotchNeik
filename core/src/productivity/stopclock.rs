//! Bộ hẹn giờ đếm ngược tự do (1–180 phút) và đồng hồ bấm giờ, đồng hành cùng
//! Pomodoro trên cùng một trang và hiển thị đếm song song trên thanh Notch đóng.
//! Giống Pomodoro, thời gian dựa trên đồng hồ thực (`wall`): thời gian máy ngủ
//! vẫn được tính. Trạng thái không lưu giữa các lần khởi động ứng dụng.

use crate::datetime::fmt_countdown;
use crate::pomodoro::{Pomodoro, RunState};

/// Giới hạn thời lượng đếm ngược (phút) và giá trị khởi tạo mặc định.
pub const MIN_MINUTES: u32 = 1;
pub const MAX_MINUTES: u32 = 180;
const FIRST_MINUTES: u32 = 5;
/// Các mức thời lượng chọn nhanh bằng một nhấp chuột.
pub const PRESETS: [u32; 5] = [1, 5, 10, 15, 30];
/// Mức đếm tối đa của đồng hồ bấm giờ (99:59:59).
pub const MAX_ELAPSED_S: f64 = 359_999.0;

/// Chế độ đang hiển thị trên trang hẹn giờ đa năng.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Focus,
    Timer,
    Stopwatch,
}

impl Choice {
    pub const ALL: [Choice; 3] = [Choice::Focus, Choice::Timer, Choice::Stopwatch];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// Số giây còn lại cho tới khi phần nguyên của `secs` thay đổi (đếm tiến hoặc đếm lùi).
fn to_second(secs: f64, up: bool) -> f64 {
    let frac = secs - secs.floor();
    let left = if up { 1.0 - frac } else { frac };
    // Ngay sát ranh giới giây thì nhảy sang giây kế tiếp để không thức dậy 2 lần.
    if left < 1e-3 {
        left + 1.0
    } else {
        left
    }
}

/// Bộ đếm ngược tự do (1–180 phút). Khi hết giờ sẽ dừng ở `00:00` và báo chuông.
#[derive(Clone, Debug)]
pub struct Timer {
    minutes: u32,
    run: RunState,
    rang: bool,
    /// Lượng cuộn tích lũy từ chuột/touchpad khi chưa đủ 1 nấc nguyên.
    turned: f32,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            minutes: FIRST_MINUTES,
            run: RunState::Idle,
            rang: false,
            turned: 0.0,
        }
    }
}

impl Timer {
    pub fn minutes(&self) -> u32 {
        self.minutes
    }

    fn total(&self) -> f64 {
        self.minutes as f64 * 60.0
    }

    pub fn is_running(&self) -> bool {
        matches!(self.run, RunState::Running { .. })
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.run, RunState::Paused { .. })
    }

    /// Đã hết giờ và chưa có thao tác đặt lại / chạy tiếp.
    pub fn rang(&self) -> bool {
        self.rang
    }

    /// Chỉ cho phép đổi số phút khi chưa bắt đầu đếm (tránh lăn chuột nhầm lúc đang chạy).
    pub fn can_set(&self) -> bool {
        self.run == RunState::Idle
    }

    pub fn set_minutes(&mut self, minutes: u32) {
        if self.can_set() {
            self.minutes = minutes.clamp(MIN_MINUTES, MAX_MINUTES);
            self.rang = false;
            self.turned = 0.0;
        }
    }

    /// Cuộn bánh xe chuột trên con số: mỗi nấc nguyên tăng/giảm 1 phút.
    pub fn turn(&mut self, notches: f32) {
        if !self.can_set() || !notches.is_finite() {
            return;
        }
        if self.turned * notches < 0.0 {
            self.turned = 0.0;
        }
        let turned = self.turned + notches;
        let whole = turned.trunc();
        if whole != 0.0 {
            self.set_minutes((self.minutes as f32 + whole).max(0.0) as u32);
        }
        self.turned = turned - whole;
    }

    pub fn remaining(&self, now: f64) -> f64 {
        match self.run {
            RunState::Idle if self.rang => 0.0,
            RunState::Idle => self.total(),
            RunState::Running { ends_at } => (ends_at - now).max(0.0),
            RunState::Paused { remaining } => remaining,
        }
    }

    /// Tỉ lệ đã trôi qua (`0.0..=1.0`).
    pub fn progress(&self, now: f64) -> f32 {
        (1.0 - self.remaining(now) / self.total()).clamp(0.0, 1.0) as f32
    }

    pub fn toggle(&mut self, now: f64) {
        self.run = match self.run {
            RunState::Idle => RunState::Running {
                ends_at: now + self.total(),
            },
            RunState::Paused { remaining } => RunState::Running { ends_at: now + remaining },
            RunState::Running { .. } => RunState::Paused {
                remaining: self.remaining(now),
            },
        };
        self.rang = false;
    }

    /// Cộng thêm `minutes` phút sau khi đồng hồ vừa reo (không làm đổi thời lượng gốc).
    pub fn snooze(&mut self, now: f64, minutes: u32) {
        if self.rang {
            self.run = RunState::Running {
                ends_at: now + minutes as f64 * 60.0,
            };
            self.rang = false;
        }
    }

    pub fn reset(&mut self) {
        self.run = RunState::Idle;
        self.rang = false;
    }

    /// Kiểm tra xem đồng hồ vừa đếm xong hay không (chỉ báo đúng một lần).
    pub fn tick(&mut self, now: f64) -> bool {
        let RunState::Running { ends_at } = self.run else {
            return false;
        };
        if now < ends_at {
            return false;
        }
        self.run = RunState::Idle;
        self.rang = true;
        true
    }

    /// Thời gian tới lần đánh thức tiếp theo: thời điểm kết thúc, hoặc giây kế tiếp nếu đang hiển thị.
    pub fn next_wake(&self, now: f64, visible: bool) -> Option<f64> {
        let RunState::Running { ends_at } = self.run else {
            return None;
        };
        let to_end = (ends_at - now).max(0.0);
        Some(if visible { to_second(to_end, false).min(to_end) } else { to_end })
    }
}

/// Đồng hồ bấm giờ.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stopwatch {
    #[default]
    Idle,
    Running {
        since: f64,
    },
    Paused {
        elapsed: f64,
    },
}

impl Stopwatch {
    pub fn is_running(&self) -> bool {
        matches!(self, Stopwatch::Running { .. })
    }

    pub fn is_paused(&self) -> bool {
        matches!(self, Stopwatch::Paused { .. })
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        match *self {
            Stopwatch::Idle => 0.0,
            Stopwatch::Running { since } => (now - since).clamp(0.0, MAX_ELAPSED_S),
            Stopwatch::Paused { elapsed } => elapsed,
        }
    }

    pub fn toggle(&mut self, now: f64) {
        *self = match *self {
            Stopwatch::Running { .. } => Stopwatch::Paused {
                elapsed: self.elapsed(now),
            },
            _ => Stopwatch::Running {
                since: now - self.elapsed(now),
            },
        };
    }

    pub fn reset(&mut self) {
        *self = Stopwatch::Idle;
    }

    /// Đồng hồ vẫn đang tăng (chưa chạm ngưỡng trần `MAX_ELAPSED_S`).
    pub fn moves(&self, now: f64) -> bool {
        self.is_running() && self.elapsed(now) < MAX_ELAPSED_S
    }

    pub fn next_wake(&self, now: f64) -> Option<f64> {
        self.moves(now).then(|| to_second(self.elapsed(now), true))
    }
}

/// Định dạng thời gian bấm giờ `"03:07"` hoặc `"1:02:03"`.
pub fn fmt_elapsed(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Phần mười giây kèm dấu phân cách thập phân theo ngôn ngữ (`".4"` hoặc `",4"`).
pub fn fmt_tenth(secs: f64) -> String {
    let sep = if crate::i18n::is_en() { '.' } else { ',' };
    format!("{sep}{}", (secs.max(0.0) * 10.0) as u64 % 10)
}

/// Vị trí hiển thị hiện tại của các bộ đếm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Nowhere,
    /// Đang mở trang Pomodoro/Hẹn giờ.
    Page,
    /// Đang hiển thị song song trên thanh Notch đóng.
    Closed,
}

/// Tổ hợp trạng thái lựa chọn tab con, Timer đếm ngược và Stopwatch bấm giờ.
#[derive(Clone, Debug, Default)]
pub struct Clocks {
    pub chosen: Choice,
    pub timer: Timer,
    pub watch: Stopwatch,
}

impl Clocks {
    /// Khi mở trang: ưu tiên hiển thị bộ đếm đang chạy, nếu không có thì giữ tab gần nhất.
    pub fn open(&mut self, pomodoro_running: bool) {
        let runs = |c: Choice| match c {
            Choice::Focus => pomodoro_running,
            Choice::Timer => self.timer.is_running(),
            Choice::Stopwatch => self.watch.is_running(),
        };
        if !runs(self.chosen) {
            self.chosen = Choice::ALL.into_iter().find(|c| runs(*c)).unwrap_or(self.chosen);
        }
    }

    pub fn any_running(&self) -> bool {
        self.timer.is_running() || self.watch.is_running()
    }

    /// Danh sách tất cả bộ đếm đang chạy song song để hiển thị trên thanh Notch đóng
    /// (Pomodoro, Timer tự do, và Stopwatch có thể cùng đếm song song cạnh giờ/nhạc).
    pub fn closed_items(&self, pomodoro: &Pomodoro, now: f64) -> Vec<(Choice, String)> {
        let mut out = Vec::new();
        if pomodoro.is_running() {
            out.push((Choice::Focus, fmt_countdown(pomodoro.remaining(now))));
        }
        if self.timer.is_running() {
            out.push((Choice::Timer, fmt_countdown(self.timer.remaining(now))));
        }
        if self.watch.is_running() {
            out.push((Choice::Stopwatch, fmt_elapsed(self.watch.elapsed(now))));
        }
        out
    }

    /// Số giây tới lần đánh thức kế tiếp cho Timer và Stopwatch.
    pub fn next_wake(&self, now: f64, seen: Seen) -> Option<f64> {
        let timer_visible = match seen {
            Seen::Nowhere => false,
            Seen::Page => self.chosen == Choice::Timer,
            Seen::Closed => self.timer.is_running(),
        };
        let timer = self.timer.next_wake(now, timer_visible);
        let watch = match seen {
            Seen::Closed if self.watch.is_running() => self.watch.next_wake(now),
            _ => None,
        };
        earliest(timer, watch)
    }
}

/// Lấy mốc sớm hơn trong hai khoảng chờ.
pub fn earliest(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PomodoroSettings;

    fn timer(minutes: u32) -> Timer {
        let mut t = Timer::default();
        t.set_minutes(minutes);
        t
    }

    #[test]
    fn snooze_rings_again_and_keeps_original_length() {
        let mut t = timer(10);
        t.snooze(0.0, 1);
        assert!(!t.is_running());
        t.toggle(0.0);
        assert!(t.tick(600.0));
        t.snooze(605.0, 1);
        assert_eq!((t.rang(), t.remaining(605.0), t.minutes()), (false, 60.0, 10));
        assert!(!t.tick(664.0) && t.tick(665.0));
        t.reset();
        assert_eq!(t.remaining(700.0), 600.0);
    }

    #[test]
    fn timer_runs_pauses_and_resumes() {
        let mut t = timer(10);
        assert_eq!((t.remaining(0.0), t.is_running()), (600.0, false));
        t.toggle(0.0);
        assert_eq!(t.remaining(100.0), 500.0);
        t.toggle(100.0);
        assert_eq!(t.remaining(900.0), 500.0);
        assert!(!t.tick(9_999.0));
        t.toggle(1_000.0);
        assert_eq!(t.remaining(1_100.0), 400.0);
        assert!((t.progress(1_100.0) - 1.0 / 3.0).abs() < 1e-6);
        t.reset();
        assert_eq!((t.remaining(1_200.0), t.is_running()), (600.0, false));
    }

    #[test]
    fn timer_rings_once_and_clamps_limits() {
        let mut t = timer(0);
        assert_eq!(t.minutes(), 1);
        t.set_minutes(500);
        assert_eq!(t.minutes(), 180);
        t.set_minutes(1);
        t.toggle(0.0);
        t.set_minutes(5);
        t.turn(3.0);
        assert_eq!(t.minutes(), 1, "locked while running");
        assert!(!t.tick(59.9));
        assert!(t.tick(60.0));
        assert!(t.rang() && !t.is_running());
        assert_eq!(t.remaining(61.0), 0.0);
        assert!(!t.tick(61.0));
    }

    #[test]
    fn wheel_turns_accumulate_fractional_steps() {
        let mut t = timer(5);
        for _ in 0..4 {
            t.turn(0.25);
        }
        assert_eq!(t.minutes(), 6);
        t.turn(0.5);
        t.turn(-1.0);
        assert_eq!(t.minutes(), 5);
    }

    #[test]
    fn stopwatch_runs_pauses_and_caps_at_max() {
        let mut w = Stopwatch::default();
        w.toggle(100.0);
        assert_eq!(w.elapsed(130.5), 30.5);
        w.toggle(130.5);
        assert_eq!(w.elapsed(900.0), 30.5);
        w.toggle(1_000.0);
        assert_eq!(w.elapsed(1_010.0), 40.5);
        assert_eq!(w.elapsed(1e9), MAX_ELAPSED_S);
        assert!(!w.moves(1e9));
        assert_eq!(fmt_elapsed(MAX_ELAPSED_S), "99:59:59");
        w.reset();
        assert_eq!(w.elapsed(2_000.0), 0.0);
    }

    #[test]
    fn elapsed_and_tenth_follow_language() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::En);
        assert_eq!(fmt_elapsed(0.0), "00:00");
        assert_eq!(fmt_elapsed(3_723.0), "1:02:03");
        assert_eq!(fmt_tenth(12.39), ".3");
        let _vi = crate::i18n::scoped(crate::i18n::Lang::Vi);
        assert_eq!(fmt_tenth(12.39), ",3");
    }

    #[test]
    fn closed_items_lists_all_running_clocks_in_parallel() {
        let mut c = Clocks::default();
        let mut p = Pomodoro::new(PomodoroSettings::default());
        assert!(c.closed_items(&p, 0.0).is_empty());
        c.timer.toggle(0.0);
        c.watch.toggle(0.0);
        p.toggle(0.0);
        let items = c.closed_items(&p, 65.0);
        assert_eq!(
            items,
            vec![
                (Choice::Focus, "23:55".into()),
                (Choice::Timer, "03:55".into()),
                (Choice::Stopwatch, "01:05".into()),
            ]
        );
    }
}
