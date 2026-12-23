//! Máy trạng thái hữu hạn (FSM) xử lý di chuột vào notch: đưa chuột qua sẽ mở
//! sau một khoảng trễ ngắn (nhờ vậy con trỏ lướt ngang cạnh trên mà không dừng
//! lại sẽ không mở notch), và đưa ra ngoài sẽ đóng sau một khoảng trễ khác
//! (nhờ vậy việc rời ra rồi quay lại nhanh không làm đóng hay nhấp nháy). Hàm
//! thuần túy: app truyền thời gian vào và đặt bộ đếm thời gian cho `next_deadline`.

/// Thời gian phải chờ trước khi mở khi con trỏ ở bên trong (giây).
pub const OPEN_DELAY_S: f64 = 0.12;
/// Thời gian phải chờ ở bên ngoài trước khi đóng (giây).
pub const CLOSE_DELAY_S: f64 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverEvent {
    Open,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Đang đóng, con trỏ ở ngoài.
    Idle,
    /// Đang đóng, con trỏ ở trong từ `since`: sẽ mở tại `since + OPEN_DELAY_S`.
    Arming { since: f64 },
    /// Đang mở, con trỏ ở trong.
    Open,
    /// Đang mở, con trỏ ở ngoài từ `since`: sẽ đóng tại `since + CLOSE_DELAY_S`.
    Leaving { since: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverFsm {
    state: State,
    /// Thời gian chờ con trỏ ở trong trước khi mở; `None`: chỉ mở khi nhấp
    /// chuột (tùy chỉnh "Open the notch", D105).
    open_delay: Option<f64>,
}

impl Default for HoverFsm {
    fn default() -> Self {
        Self::new()
    }
}

impl HoverFsm {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            open_delay: Some(OPEN_DELAY_S),
        }
    }

    /// Đổi độ trễ khi mở (`None`: di chuột không mở, nhấp chuột vẫn mở).
    pub fn set_open_delay(&mut self, delay: Option<f64>) {
        self.open_delay = delay;
        if delay.is_none() && matches!(self.state, State::Arming { .. }) {
            self.state = State::Idle;
        }
    }

    /// Con trỏ đang nằm trên notch tại `now`.
    pub fn pointer_inside(&mut self, now: f64) {
        self.state = match self.state {
            State::Idle if self.open_delay.is_none() => State::Idle,
            State::Idle => State::Arming { since: now },
            State::Leaving { .. } => State::Open,
            s => s,
        };
    }

    /// Con trỏ đã rời khỏi notch tại `now`.
    pub fn pointer_outside(&mut self, now: f64) {
        self.state = match self.state {
            State::Arming { .. } => State::Idle,
            State::Open => State::Leaving { since: now },
            s => s,
        };
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open | State::Leaving { .. })
    }

    /// Thời điểm cần gọi [`HoverFsm::tick`] để trạng thái chuyển tiếp.
    pub fn next_deadline(&self) -> Option<f64> {
        match self.state {
            State::Arming { since } => Some(since + self.open_delay.unwrap_or(OPEN_DELAY_S)),
            State::Leaving { since } => Some(since + CLOSE_DELAY_S),
            State::Idle | State::Open => None,
        }
    }

    /// Đẩy đồng hồ tới `now`: mở hoặc đóng nếu đã hết hạn chờ.
    pub fn tick(&mut self, now: f64) -> Option<HoverEvent> {
        match self.state {
            State::Arming { since } if now + 1e-9 >= since + self.open_delay.unwrap_or(OPEN_DELAY_S) => {
                self.state = State::Open;
                Some(HoverEvent::Open)
            }
            State::Leaving { since } if now + 1e-9 >= since + CLOSE_DELAY_S => {
                self.state = State::Idle;
                Some(HoverEvent::Close)
            }
            _ => None,
        }
    }

    /// Mở ngay lập tức, không chờ độ trễ: khi nhấp lên notch đang đóng, hoặc
    /// khi con trỏ quay lại lúc đang đóng dở. Rời chuột sau đó vẫn đóng lại
    /// như bình thường.
    pub fn open_now(&mut self) {
        self.state = State::Open;
    }

    /// Đóng ngay lập tức bằng mọi giá (toàn màn hình, Thoát, hoặc mở menu).
    pub fn force_close(&mut self) {
        self.state = State::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_pass_does_not_open() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        h.pointer_outside(0.05);
        assert_eq!(h.tick(0.2), None);
        assert!(!h.is_open());
    }

    #[test]
    fn dwell_opens_after_120ms() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        assert_eq!(h.tick(0.10), None);
        assert_eq!(h.next_deadline(), Some(0.12));
        assert_eq!(h.tick(0.12), Some(HoverEvent::Open));
        assert!(h.is_open());
        assert_eq!(h.next_deadline(), None);
    }

    #[test]
    fn brief_exit_and_return_keeps_open() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        assert_eq!(h.tick(0.12), Some(HoverEvent::Open));
        h.pointer_outside(1.0);
        h.pointer_inside(1.2);
        assert_eq!(h.tick(1.4), None);
        assert!(h.is_open());
    }

    #[test]
    fn exit_closes_after_350ms() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        h.tick(0.12);
        h.pointer_outside(1.0);
        assert_eq!(h.next_deadline(), Some(1.35));
        assert_eq!(h.tick(1.35), Some(HoverEvent::Close));
        assert!(!h.is_open());
    }

    #[test]
    fn force_close_resets_everything() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        h.tick(0.12);
        h.force_close();
        assert!(!h.is_open());
        assert_eq!(h.next_deadline(), None);
        assert_eq!(h.tick(5.0), None);
    }

    #[test]
    fn open_now_then_leaving_closes_after_350ms() {
        // Mở lại ngay lập tức (con trỏ quay lại lúc đang đóng) hoặc nhấp chuột:
        // FSM giữ trạng thái Open và việc rời chuột vẫn đóng nó lại như thường.
        let mut h = HoverFsm::new();
        h.open_now();
        assert!(h.is_open());
        assert_eq!(h.next_deadline(), None);
        h.pointer_outside(1.0);
        assert_eq!(h.next_deadline(), Some(1.35));
        assert_eq!(h.tick(1.35), Some(HoverEvent::Close));
        assert!(!h.is_open());
    }

    #[test]
    fn hover_click_only_never_arms() {
        let mut h = HoverFsm::new();
        h.set_open_delay(None);
        h.pointer_inside(1.0);
        assert_eq!(h.next_deadline(), None);
        assert_eq!(h.tick(11.0), None);
        h.open_now();
        assert!(h.is_open(), "nhấp chuột vẫn mở như thường");
    }

    #[test]
    fn a_slow_hover_waits_longer() {
        let mut h = HoverFsm::new();
        h.set_open_delay(Some(0.30));
        h.pointer_inside(1.0);
        assert_eq!(h.tick(1.2), None);
        assert_eq!(h.tick(1.3), Some(HoverEvent::Open));
    }
}
