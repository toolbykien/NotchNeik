//! Thời điểm hỏi thăm dò các thiết bị (spec 5.3).

/// Chu kỳ thăm dò nền nếu có thiết bị cần hỏi.
pub const POLL_EVERY_S: f64 = 300.0;
/// Khi mở notch, dữ liệu đọc cũ hơn ngưỡng này sẽ kích hoạt một đợt hỏi mới.
pub const STALE_AFTER_S: f64 = 60.0;
/// Sau một sự kiện từ Windows hoặc từ thiết bị, chờ khoảng ngắn để gom các sự kiện kế tiếp.
pub const SETTLE_S: f64 = 1.0;
/// Thời gian chờ tối đa cho mỗi lần truy vấn thiết bị.
pub const QUERY_TIMEOUT_MS: u32 = 500;

pub fn stale(last_round_s: Option<f64>, now_s: f64) -> bool {
    last_round_s.is_none_or(|t| now_s - t > STALE_AFTER_S)
}

/// Thời điểm diễn ra đợt thăm dò nền tiếp theo; `None` nếu không cần hỏi thiết bị nào.
pub fn next_round(last_round_s: Option<f64>, now_s: f64, any_polled: bool) -> Option<f64> {
    if !any_polled {
        return None;
    }
    Some(last_round_s.map_or(now_s, |t| t + POLL_EVERY_S))
}

/// Thời điểm xử lý khi thiết bị tự thức dậy hoặc báo đổi pin: phản hồi sớm (`SETTLE_S`),
/// nhưng không chạy dồn dập khi lượt trước còn mới hơn `STALE_AFTER_S`.
pub fn wake_round(last_round_s: Option<f64>, now_s: f64) -> f64 {
    let soon = now_s + SETTLE_S;
    last_round_s.map_or(soon, |t| soon.max(t + STALE_AFTER_S))
}

/// Khoảng cách kiểm tra đầu thu 2.4 GHz không tự phát thông báo kết nối.
pub fn look_again(here: bool, since_s: f64) -> f64 {
    match (here, since_s < 30.0) {
        (true, _) => 10.0,
        (false, true) => 2.0,
        (false, false) => 20.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_receiver_is_asked_often_only_at_first() {
        assert_eq!(look_again(false, 0.0), 2.0);
        assert_eq!(look_again(false, 29.0), 2.0);
        assert_eq!(look_again(false, 600.0), 20.0);
        assert_eq!(look_again(true, 600.0), 10.0);
    }

    #[test]
    fn stale_after_60s() {
        assert!(stale(None, 5.0));
        assert!(stale(Some(0.0), 61.0));
        assert!(!stale(Some(0.0), 59.0));
    }

    #[test]
    fn a_device_that_wakes_up_does_not_quicken_the_pace() {
        assert_eq!(wake_round(None, 5.0), 6.0);
        assert_eq!(wake_round(Some(0.0), 100.0), 101.0);
        assert_eq!(wake_round(Some(90.0), 100.0), 150.0);
    }

    #[test]
    fn next_round_every_300s_only_when_polled() {
        assert_eq!(next_round(Some(10.0), 20.0, true), Some(310.0));
        assert_eq!(next_round(None, 20.0, true), Some(20.0));
        assert_eq!(next_round(Some(10.0), 20.0, false), None);
    }
}
