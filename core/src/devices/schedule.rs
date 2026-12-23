//! Thời điểm hỏi thăm dò các thiết bị (spec 5.3).

/// Chu kỳ thăm dò nền nếu có thiết bị cần hỏi.
pub const POLL_EVERY_S: f64 = 300.0;
/// Khi mở notch, dữ liệu đọc cũ hơn ngưỡng này sẽ kích hoạt một đợt hỏi mới.
pub const STALE_AFTER_S: f64 = 60.0;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_after_60s() {
        assert!(stale(None, 5.0));
        assert!(stale(Some(0.0), 61.0));
        assert!(!stale(Some(0.0), 59.0));
    }

    #[test]
    fn next_round_every_300s_only_when_polled() {
        assert_eq!(next_round(Some(10.0), 20.0, true), Some(310.0));
        assert_eq!(next_round(None, 20.0, true), Some(20.0));
        assert_eq!(next_round(Some(10.0), 20.0, false), None);
    }
}
