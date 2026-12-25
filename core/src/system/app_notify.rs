//! Chuẩn hóa và khử trùng lặp thông báo ứng dụng Windows (toast banner).

/// Thông báo ứng dụng đã được làm sạch để hiển thị trên Notch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppNotice {
    pub app: String,
    pub title: String,
    pub body: String,
}

const MAX_APP_CHARS: usize = 40;
const MAX_TITLE_CHARS: usize = 80;
const MAX_BODY_CHARS: usize = 120;

fn clean_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    let trimmed = out.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    cut = cut.trim_end().to_string();
    cut.push('…');
    cut
}

/// Chuẩn hóa chuỗi thô từ toast Windows. Bỏ qua thông báo trống hoặc từ chính
/// NotchNeik để tránh vòng lặp tự hiển thị.
pub fn normalize_notice(app: &str, title: &str, body: &str) -> Option<AppNotice> {
    let app = clean_text(app, MAX_APP_CHARS);
    if app.eq_ignore_ascii_case("notchneik") {
        return None;
    }
    let title = clean_text(title, MAX_TITLE_CHARS);
    let body = clean_text(body, MAX_BODY_CHARS);
    if title.is_empty() && body.is_empty() {
        return None;
    }
    Some(AppNotice { app, title, body })
}

/// Bộ lọc khử trùng lặp trong cửa sổ thời gian `window_s` giây.
#[derive(Clone, Debug)]
pub struct NoticeDeduper {
    recent: Vec<(String, f64)>,
    window_s: f64,
}

impl NoticeDeduper {
    pub fn new(window_s: f64) -> Self {
        Self {
            recent: Vec::new(),
            window_s: window_s.max(0.5),
        }
    }

    pub fn accept(&mut self, notice: &AppNotice, now: f64) -> bool {
        self.recent.retain(|(_, ts)| now - *ts < self.window_s);
        let key = format!("{}\u{1}{}\u{1}{}", notice.app, notice.title, notice.body);
        if self.recent.iter().any(|(k, _)| k == &key) {
            return false;
        }
        if self.recent.len() >= 32 {
            self.recent.remove(0);
        }
        self.recent.push((key, now));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_whitespace_and_filters_self() {
        assert_eq!(normalize_notice("NotchNeik", "Hi", "There"), None);
        assert_eq!(normalize_notice("notchneik", "Hi", ""), None);
        assert_eq!(normalize_notice("Mail", "   \n\t ", ""), None);

        let n = normalize_notice("  Discord\n", "  Alice\t\nBob  ", "line1\n  line2").unwrap();
        assert_eq!(n.app, "Discord");
        assert_eq!(n.title, "Alice Bob");
        assert_eq!(n.body, "line1 line2");
    }

    #[test]
    fn truncates_long_fields() {
        let long_app = "A".repeat(60);
        let long_title = "T".repeat(120);
        let long_body = "B".repeat(200);
        let n = normalize_notice(&long_app, &long_title, &long_body).unwrap();
        assert_eq!(n.app.chars().count(), MAX_APP_CHARS);
        assert!(n.app.ends_with('…'));
        assert_eq!(n.title.chars().count(), MAX_TITLE_CHARS);
        assert!(n.title.ends_with('…'));
        assert_eq!(n.body.chars().count(), MAX_BODY_CHARS);
        assert!(n.body.ends_with('…'));
    }

    #[test]
    fn deduplicates_within_window() {
        let mut d = NoticeDeduper::new(12.0);
        let a = normalize_notice("Slack", "Ping", "Check PR").unwrap();
        let b = normalize_notice("Slack", "Ping", "Different").unwrap();

        assert!(d.accept(&a, 10.0));
        assert!(!d.accept(&a, 15.0));
        assert!(d.accept(&b, 15.0));
        assert!(!d.accept(&a, 21.9));
        assert!(d.accept(&a, 22.0));
    }
}
