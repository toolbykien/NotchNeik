//! Quản lý địa chỉ lịch iCal (`.ics`) và lọc sự kiện sắp diễn ra:
//! kiểm tra tính hợp lệ của địa chỉ (`https://`, `webcal://`, `webcals://`),
//! kiểm soát chuyển hướng an toàn và trích xuất tên máy chủ hiển thị mà không
//! bao giờ làm lộ đường dẫn token bí mật của người dùng.

use crate::datetime::Date;
use crate::ical::{occurrences, Event, Occurrence, ToLocal};

/// Số lượng lịch tối đa người dùng có thể đăng ký đồng thời.
pub const MAX_CALENDARS: usize = 5;
/// Độ dài tối đa của URL lịch iCal (Google ~150 ký tự, Outlook ~250 ký tự).
pub const MAX_ADDRESS: usize = 2000;
const DAY: i64 = 24 * 60;

/// Lý do từ chối một địa chỉ URL lịch (không chứa chuỗi URL bên trong để bảo mật).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Không đúng cú pháp địa chỉ URL lịch.
    NotAnAddress,
    /// Dùng `http://` không mã hóa khiến token lịch có nguy cơ lộ trên đường truyền.
    NotSafe,
}

/// Kiểm tra và chuẩn hóa URL lịch: `webcal://` hoặc `webcals://` được chuyển thành `https://`.
pub fn accept_address(text: &str) -> Result<String, Refusal> {
    let text = text.trim();
    if text.chars().count() > MAX_ADDRESS || text.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err(Refusal::NotAnAddress);
    }
    let (scheme, rest) = text.split_once("://").ok_or(Refusal::NotAnAddress)?;
    match scheme.to_ascii_lowercase().as_str() {
        "https" | "webcal" | "webcals" => {}
        "http" => return Err(Refusal::NotSafe),
        _ => return Err(Refusal::NotAnAddress),
    }
    let rest = rest.split('#').next().unwrap_or(rest);
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let fine = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
    if !host.starts_with(|c: char| c.is_alphanumeric() || c == '[') || !host.chars().all(fine) {
        return Err(Refusal::NotAnAddress);
    }
    Ok(format!("https://{rest}"))
}

/// Chỉ cho phép theo dõi HTTP redirect sang một địa chỉ `https://` hợp lệ khác.
pub fn may_follow(address: &str) -> bool {
    let safe = address.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"));
    safe && accept_address(address).is_ok()
}

/// Tên máy chủ hiển thị cho người dùng khi lịch không khai báo `X-WR-CALNAME`.
pub fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, r)| r);
    rest.split(['/', '?', '#', ':']).next().unwrap_or("")
}

fn fnv1a(parts: &[&[u8]]) -> u64 {
    let bytes = parts.iter().flat_map(|p| p.iter().copied().chain([0]));
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Mã định danh 64-bit ổn định của một URL lịch (dùng đặt tên tệp `.bin` trên đĩa).
pub fn id_of(address: &str) -> u64 {
    fnv1a(&[address.as_bytes()])
}

/// Chọn sự kiện gần nhất để hiển thị trên thẻ Lịch ở trang Tổng quan (Dashboard):
/// ưu tiên sự kiện có giờ chưa qua của hôm nay → sự kiện cả ngày hôm nay → sự kiện đầu tiên ngày mai.
pub fn next_dashboard_event(events: &[Event], today: Date, now_min: u16, to_local: ToLocal) -> Option<Occurrence> {
    let tomorrow = today.add_days(1);
    let list = occurrences(events, today, tomorrow, to_local);
    // 1. Sự kiện có giờ trong hôm nay chưa trễ quá 30 phút.
    if let Some(o) = list.iter().find(|o| o.day == today && o.time.is_some_and(|m| m + 30 >= now_min)) {
        return Some(o.clone());
    }
    // 2. Sự kiện cả ngày của hôm nay.
    if let Some(o) = list.iter().find(|o| o.day == today && o.time.is_none()) {
        return Some(o.clone());
    }
    // 3. Sự kiện đầu tiên của ngày mai.
    list.into_iter().find(|o| o.day == tomorrow)
}

/// Giờ phút tính theo UTC (số phút kể từ 1970-01-01) của một thời điểm địa phương.
pub fn instant(day: Date, minute: u16, to_local: ToLocal) -> i64 {
    let here = day.days() * DAY + minute as i64;
    let offset = |utc: i64| {
        let (d, m) = to_local(Date::from_days(utc.div_euclid(DAY)), utc.rem_euclid(DAY) as u16);
        d.days() * DAY + m as i64 - utc
    };
    let (before, after) = (offset(here - DAY), offset(here + DAY));
    let tries = [here - before.max(after), here - before.min(after)];
    let real = tries.into_iter().find(|u| u + offset(*u) == here);
    real.unwrap_or(here - before)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ical::parse;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn validates_https_and_webcal_addresses() {
        let ok = |s: &str| accept_address(s).unwrap();
        assert_eq!(
            ok("  https://example.com/a/basic.ics?k=1#top "),
            "https://example.com/a/basic.ics?k=1"
        );
        assert_eq!(ok("webcal://example.com/x.ics"), "https://example.com/x.ics");
        assert_eq!(
            ok("WebCal://p01.example.com/published/2/abc"),
            "https://p01.example.com/published/2/abc"
        );
        assert_eq!(accept_address("http://example.com/x.ics"), Err(Refusal::NotSafe));
        for bad in [
            "",
            "example.com/x.ics",
            "https://",
            "file:///C:/x.ics",
            "https://me:pass@example.com/x",
            "https://example.com/a b",
        ] {
            assert_eq!(accept_address(bad), Err(Refusal::NotAnAddress), "{bad:?}");
        }
    }

    #[test]
    fn redirect_and_host_extraction() {
        assert!(may_follow("https://other.example.com/x.ics"));
        assert!(!may_follow("http://example.com/x.ics"));
        assert!(!may_follow("webcal://example.com/x.ics"));
        assert_eq!(
            host("https://calendar.google.com/calendar/ical/secret/basic.ics"),
            "calendar.google.com"
        );
        assert_eq!(id_of(""), 0xaf63_bd4c_8601_b7df);
    }

    #[test]
    fn picks_upcoming_today_or_tomorrow_for_dashboard() {
        let ics = "BEGIN:VCALENDAR\n\
            BEGIN:VEVENT\nSUMMARY:Morning\nDTSTART:20261210T080000\nEND:VEVENT\n\
            BEGIN:VEVENT\nSUMMARY:Afternoon\nDTSTART:20261210T143000\nEND:VEVENT\n\
            BEGIN:VEVENT\nSUMMARY:Tomorrow\nDTSTART:20261211T090000\nEND:VEVENT\n\
            END:VCALENDAR";
        let evs = parse(ics);
        let id_tz = |day: Date, m: u16| (day, m);
        assert_eq!(
            next_dashboard_event(&evs, d(2026, 12, 10), 10 * 60, &id_tz).unwrap().title,
            "Afternoon"
        );
        assert_eq!(
            next_dashboard_event(&evs, d(2026, 12, 10), 18 * 60, &id_tz).unwrap().title,
            "Tomorrow"
        );
    }
}
