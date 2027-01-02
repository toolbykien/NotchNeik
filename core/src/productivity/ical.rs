//! Bộ phân tích lịch iCalendar (`.ics`, RFC 5545) thuần túy:
//! đọc các sự kiện `VEVENT` gồm `SUMMARY`, `LOCATION`, `DTSTART`, `DTEND` hoặc `DURATION`
//! (cả ngày hoặc có giờ cụ thể); hỗ trợ lặp lại `RRULE` theo ngày, tuần (`BYDAY`),
//! tháng (bao gồm thứ N trong tháng như "thứ Hai thứ hai" hoặc "thứ Sáu cuối cùng") và năm,
//! kèm `INTERVAL`, `COUNT`, `UNTIL`, ngày loại trừ `EXDATE`, sự kiện dời lẻ `RECURRENCE-ID`
//! và trạng thái hủy `STATUS:CANCELLED`.
//!
//! Dựa trên bộ đọc iCalendar của Rusty Files (MIT, gelenmedya) và Brimsy (MIT, LucasDelcloo).

use crate::datetime::{add_months, days_in_month, Date};
use serde::{Deserialize, Serialize};

/// Thời điểm bắt đầu của một sự kiện (số phút tính từ nửa đêm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Day(Date),
    Local(Date, u16),
    Utc(Date, u16),
}

/// Hàm chuyển đổi ngày & phút từ UTC sang giờ địa phương của máy tính (hỗ trợ DST).
pub type ToLocal<'a> = &'a dyn Fn(Date, u16) -> (Date, u16);

impl When {
    fn local(self, to_local: ToLocal) -> (Date, Option<u16>) {
        match self {
            When::Day(d) => (d, None),
            When::Local(d, m) => (d, Some(m)),
            When::Utc(d, m) => {
                let (d, m) = to_local(d, m);
                (d, Some(m))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    freq: Freq,
    interval: u32,
    count: Option<u32>,
    until: Option<When>,
    /// Lặp theo tuần: danh sách thứ (0 = Thứ Hai); rỗng nghĩa là lấy thứ của ngày bắt đầu.
    days: Vec<u8>,
    /// Lặp theo tháng: vd. `(2, 0)` = Thứ Hai lần thứ 2; `(-1, 4)` = Thứ Sáu cuối cùng.
    nth: Option<(i8, u8)>,
}

/// Một sự kiện gốc sau khi phân tích từ tệp `.ics` (bao gồm quy tắc lặp nếu có).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    uid: String,
    title: String,
    place: String,
    start: When,
    /// Với sự kiện cả ngày, đây là ngày kế sau ngày kết thúc cuối cùng (exclusive).
    end_day: Option<Date>,
    rule: Option<Rule>,
    except: Vec<When>,
}

/// Một lần diễn ra cụ thể của sự kiện trên một ngày.
/// Văn bản bên trong thuộc dữ liệu cá nhân nên `Debug` không in nội dung tiêu đề/địa điểm.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Occurrence {
    pub day: Date,
    /// Số phút từ 00:00; `None` là sự kiện cả ngày.
    #[serde(default)]
    pub time: Option<u16>,
    pub title: String,
    #[serde(default)]
    pub place: String,
}

impl std::fmt::Debug for Occurrence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Occurrence({})", self.day)
    }
}

const MAX_SPAN: i64 = 366;
const MAX_STEPS: u32 = 50_000;
const MAX_DAYS: i64 = 4_000_000;

fn later(d: Date, days: i64) -> Option<Date> {
    (days.abs() <= MAX_DAYS).then(|| d.add_days(days))
}

/// Phân tích danh sách sự kiện từ chuỗi `.ics`. Các dòng lỗi hoặc lạ sẽ được bỏ qua an toàn.
pub fn parse(text: &str) -> Vec<Event> {
    let mut events: Vec<Event> = Vec::new();
    let mut moved: Vec<(String, When)> = Vec::new();
    let mut cur: Option<Draft> = None;
    for line in unfold(text) {
        let Some((name, params, value)) = split_property(&line) else {
            continue;
        };
        match (name.as_str(), &mut cur) {
            ("BEGIN", None) if value.eq_ignore_ascii_case("VEVENT") => cur = Some(Draft::default()),
            ("END", Some(_)) if value.eq_ignore_ascii_case("VEVENT") => {
                let d = cur.take().unwrap_or_default();
                if let Some(day) = d.replaces {
                    moved.push((d.uid.clone(), day));
                }
                if let Some(start) = d.start.filter(|_| !d.cancelled) {
                    events.push(Event {
                        uid: d.uid,
                        title: d.title,
                        place: d.place,
                        start,
                        end_day: d.end_day,
                        rule: d.rule.filter(|_| d.replaces.is_none()),
                        except: d.except,
                    });
                }
            }
            ("BEGIN", Some(d)) => d.inside += 1,
            ("END", Some(d)) => d.inside = d.inside.saturating_sub(1),
            (_, Some(d)) if d.inside == 0 => d.take(&name, &params, &value),
            _ => {}
        }
    }
    for e in events.iter_mut().filter(|e| e.rule.is_some()) {
        for (uid, day) in &moved {
            if *uid == e.uid && !e.except.contains(day) {
                e.except.push(*day);
            }
        }
    }
    events
}

/// Kiểm tra xem văn bản có thực sự là tệp iCalendar (`BEGIN:VCALENDAR`) hay không.
pub fn is_calendar(text: &str) -> bool {
    const FIRST: &str = "BEGIN:VCALENDAR";
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.get(..FIRST.len()).is_some_and(|t| t.eq_ignore_ascii_case(FIRST))
}

/// Trích xuất tên lịch (`X-WR-CALNAME`) ở phần mở đầu tệp `.ics` nếu có.
pub fn calendar_name(text: &str) -> Option<String> {
    let head = text.split("BEGIN:VEVENT").next()?;
    unfold(head)
        .iter()
        .filter_map(|l| split_property(l))
        .find(|(name, _, _)| name == "X-WR-CALNAME")
        .map(|(_, _, value)| one_line(&value).chars().take(60).collect::<String>())
        .filter(|n| !n.trim().is_empty())
}

#[derive(Default)]
struct Draft {
    uid: String,
    title: String,
    place: String,
    start: Option<When>,
    end_day: Option<Date>,
    lasts: Option<i64>,
    rule: Option<Rule>,
    except: Vec<When>,
    replaces: Option<When>,
    cancelled: bool,
    inside: u32,
}

impl Draft {
    fn take(&mut self, name: &str, params: &str, value: &str) {
        match name {
            "UID" => self.uid = value.to_string(),
            "SUMMARY" => self.title = one_line(value),
            "LOCATION" => self.place = one_line(value),
            "STATUS" => self.cancelled = value.eq_ignore_ascii_case("CANCELLED"),
            "DTSTART" => {
                self.start = when(params, value);
                self.apply_duration();
            }
            "DTEND" => {
                if let Some(When::Day(d)) = when(params, value) {
                    self.end_day = Some(d);
                }
            }
            "DURATION" => {
                self.lasts = whole_days(value);
                self.apply_duration();
            }
            "RRULE" => self.rule = rule(value),
            "EXDATE" => self.except.extend(value.split(',').filter_map(|v| when(params, v))),
            "RECURRENCE-ID" => self.replaces = when(params, value),
            _ => {}
        }
    }

    fn apply_duration(&mut self) {
        if let (Some(When::Day(d)), Some(n)) = (self.start, self.lasts) {
            self.end_day = later(d, n);
        }
    }
}

/// Trải các sự kiện rơi vào khoảng `from..=to`, sắp theo ngày và giờ (sự kiện cả ngày đứng trước).
pub fn occurrences(events: &[Event], from: Date, to: Date, to_local: ToLocal) -> Vec<Occurrence> {
    let mut out = Vec::new();
    for e in events {
        let (first, time) = e.start.local(to_local);
        let span = match (e.start, e.end_day) {
            (When::Day(s), Some(end)) => (end.days() - s.days()).clamp(1, MAX_SPAN),
            _ => 1,
        };
        let mut push = |start: Date| {
            for day in (0..span).map(|k| start.add_days(k)).filter(|d| (from..=to).contains(d)) {
                out.push(Occurrence {
                    day,
                    time,
                    title: e.title.clone(),
                    place: e.place.clone(),
                });
            }
        };
        match &e.rule {
            None => push(first),
            Some(r) => {
                let except: Vec<Date> = e.except.iter().map(|w| w.local(to_local).0).collect();
                let last = r.until.map_or(to, |u| u.local(to_local).0.min(to));
                for start in starts(first, r, last) {
                    if !except.contains(&start) && start.days() + span > from.days() {
                        push(start);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| (a.day, a.time, &a.title, &a.place).cmp(&(b.day, b.time, &b.title, &b.place)));
    out.dedup();
    out
}

fn starts(first: Date, r: &Rule, last: Date) -> Vec<Date> {
    let mut out = Vec::new();
    let every = r.interval.max(1) as i64;
    let full = |n: usize| r.count.is_some_and(|c| n >= c as usize);
    if r.freq == Freq::Weekly && !r.days.is_empty() {
        let monday = first.add_days(-((first.weekday() as i64 + 6) % 7));
        for step in 0..MAX_STEPS as i64 {
            let Some(week) = later(monday, step * every * 7).filter(|w| *w <= last) else {
                break;
            };
            for day in r.days.iter().map(|d| week.add_days(*d as i64)).filter(|d| *d >= first) {
                if day > last || full(out.len()) {
                    return out;
                }
                out.push(day);
            }
        }
        return out;
    }
    for step in 0..MAX_STEPS as i64 {
        let n = step * every;
        let day = match r.freq {
            Freq::Daily => later(first, n),
            Freq::Weekly => later(first, n * 7),
            Freq::Monthly | Freq::Yearly => {
                let months = if r.freq == Freq::Yearly { n * 12 } else { n };
                let Some(months) = i32::try_from(months).ok().filter(|m| *m as i64 * 30 < MAX_DAYS) else {
                    break;
                };
                let (year, month) = add_months(first.year, first.month, months);
                if (Date { year, month, day: 1 }) > last {
                    break;
                }
                let day = match r.nth {
                    Some((n, weekday)) => nth_weekday(year, month, n, weekday),
                    None => (first.day <= days_in_month(year, month)).then_some(Date {
                        year,
                        month,
                        day: first.day,
                    }),
                };
                match day.filter(|d| *d >= first) {
                    None => continue,
                    d => d,
                }
            }
        };
        let Some(day) = day.filter(|d| *d <= last && !full(out.len())) else {
            break;
        };
        out.push(day);
    }
    out
}

fn nth_weekday(year: i32, month: u8, n: i8, weekday: u8) -> Option<Date> {
    let len = days_in_month(year, month) as i64;
    let first = Date { year, month, day: 1 };
    let monday_based = |d: Date| (d.weekday() as i64 + 6) % 7;
    let lead = (weekday as i64 - monday_based(first)).rem_euclid(7);
    let day = if n > 0 {
        1 + lead + (n as i64 - 1) * 7
    } else {
        let last = 1 + lead + (len - 1 - lead) / 7 * 7;
        last + (n as i64 + 1) * 7
    };
    (n != 0 && (1..=len).contains(&day)).then_some(Date {
        year,
        month,
        day: day as u8,
    })
}

fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        match (line.strip_prefix([' ', '\t']), out.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => out.push(line.to_string()),
        }
    }
    out
}

fn split_property(line: &str) -> Option<(String, String, String)> {
    let mut quoted = false;
    let colon = line.char_indices().find(|&(_, c)| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let (head, value) = (&line[..colon.0], &line[colon.0 + 1..]);
    let (name, params) = head.split_once(';').unwrap_or((head, ""));
    Some((
        name.trim().to_ascii_uppercase(),
        params.to_ascii_uppercase(),
        value.trim().to_string(),
    ))
}

fn one_line(v: &str) -> String {
    let mut raw = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => raw.push(' '),
                Some(other) => raw.push(other),
                None => {}
            },
            c => raw.push(c),
        }
    }
    raw.chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn when(params: &str, value: &str) -> Option<When> {
    let v = value.trim();
    let day = |s: &str| {
        let s = s.get(..8).filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?;
        Date::parse(&format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]))
    };
    let whole = params.contains("VALUE=DATE") && !params.contains("VALUE=DATE-TIME");
    if whole || v.len() == 8 {
        return day(v).map(When::Day);
    }
    let (body, utc) = match v.strip_suffix(['Z', 'z']) {
        Some(b) => (b, true),
        None => (v, false),
    };
    let t = body.get(8..)?.strip_prefix('T')?;
    if t.len() != 6 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u16, u16) = (t[..2].parse().ok()?, t[2..4].parse().ok()?);
    let (d, m) = (day(body)?, (h < 24 && m < 60).then_some(h * 60 + m)?);
    Some(if utc { When::Utc(d, m) } else { When::Local(d, m) })
}

fn whole_days(v: &str) -> Option<i64> {
    let body = v.trim().trim_start_matches('+').strip_prefix('P')?;
    if let Some(w) = body.strip_suffix('W') {
        return w.parse::<i64>().ok()?.checked_mul(7);
    }
    body.strip_suffix('D')?.parse().ok()
}

fn weekday(s: &str) -> Option<u8> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .position(|d| s.eq_ignore_ascii_case(d))
        .map(|i| i as u8)
}

fn rule(v: &str) -> Option<Rule> {
    let mut freq = None;
    let (mut interval, mut count, mut until) = (1, None, None);
    let (mut days, mut nth) = (Vec::new(), None);
    for part in v.split(';').filter(|p| !p.trim().is_empty()) {
        let (k, val) = part.split_once('=')?;
        let val = val.trim();
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = match val.to_ascii_uppercase().as_str() {
                    "DAILY" => Some(Freq::Daily),
                    "WEEKLY" => Some(Freq::Weekly),
                    "MONTHLY" => Some(Freq::Monthly),
                    "YEARLY" => Some(Freq::Yearly),
                    _ => None,
                }
            }
            "INTERVAL" => interval = val.parse().unwrap_or(1),
            "COUNT" => count = val.parse().ok(),
            "UNTIL" => until = when("", val),
            "BYDAY" => {
                for d in val.split(',').map(str::trim) {
                    let Some(at) = d.len().checked_sub(2).filter(|i| d.is_char_boundary(*i)) else {
                        continue;
                    };
                    let Some(w) = weekday(&d[at..]) else { continue };
                    match d[..at].trim_start_matches('+').parse::<i8>() {
                        Ok(n) if nth.is_none() => nth = Some((n, w)),
                        _ if at == 0 => days.push(w),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let freq = freq?;
    days.sort_unstable();
    days.dedup();
    if freq != Freq::Weekly {
        days.clear();
    }
    Some(Rule {
        freq,
        interval,
        count,
        until,
        days,
        nth: nth.filter(|_| freq == Freq::Monthly),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    fn at(minutes: i64) -> impl Fn(Date, u16) -> (Date, u16) {
        move |d, m| {
            let t = d.days() * 1440 + m as i64 + minutes;
            (Date::from_days(t.div_euclid(1440)), t.rem_euclid(1440) as u16)
        }
    }

    fn event(lines: &str) -> String {
        format!("BEGIN:VEVENT\n{lines}\nEND:VEVENT\n")
    }

    fn december(text: &str, minutes: i64) -> Vec<Occurrence> {
        occurrences(&parse(text), d(2026, 12, 1), d(2026, 12, 31), &at(minutes))
    }

    fn days(all: &[Occurrence], title: &str) -> Vec<u8> {
        all.iter().filter(|o| o.title == title).map(|o| o.day.day).collect()
    }

    #[test]
    fn a_published_calendar_is_read_into_its_days() {
        let text = [
            "UID:a\r\nSUMMARY:Dentist\\, Dr. Ay\r\nLOCATION:Main street\\n4\r\nDTSTART:20261207T233000Z\r\nDTEND:20261208T003000Z\r\nBEGIN:VALARM\r\nSUMMARY:Alarm\r\nEND:VALARM",
            "SUMMARY:Trip with a long\r\n  name\r\nDTSTART;VALUE=DATE:20261210\r\nDTEND;VALUE=DATE:20261213",
            "UID:c\r\nSUMMARY:Gym\r\nDTSTART;TZID=Europe/Brussels:20261201T180000\r\nRRULE:FREQ=WEEKLY;BYDAY=TU,TH;UNTIL=20261231T000000Z\r\nEXDATE;TZID=Europe/Brussels:20261208T180000",
            "UID:c\r\nSUMMARY:Gym (moved)\r\nRECURRENCE-ID;TZID=Europe/Brussels:20261215T180000\r\nDTSTART;TZID=Europe/Brussels:20261216T190000",
            "SUMMARY:Called off\r\nSTATUS:CANCELLED\r\nDTSTART:20261209T120000",
        ]
        .map(event)
        .concat();
        let all = december(&text, 60);
        let o = all.iter().find(|o| o.title == "Dentist, Dr. Ay").unwrap();
        assert_eq!((o.day, o.time, o.place.as_str()), (d(2026, 12, 8), Some(30), "Main street 4"));
        assert_eq!(days(&all, "Trip with a long name"), [10, 11, 12]);
        assert_eq!(days(&all, "Gym"), [1, 3, 10, 17, 22, 24, 29, 31]);
        assert_eq!(days(&all, "Gym (moved)"), [16]);
        assert!(days(&all, "Called off").is_empty());
    }

    #[test]
    fn repeats_by_month_and_by_year() {
        let text = [
            "SUMMARY:31st\nDTSTART;VALUE=DATE:20260131\nRRULE:FREQ=MONTHLY",
            "SUMMARY:second Monday\nDTSTART:20260112T090000\nRRULE:FREQ=MONTHLY;BYDAY=2MO",
            "SUMMARY:last Friday\nDTSTART:20260130T090000\nRRULE:FREQ=MONTHLY;BYDAY=-1FR",
            "SUMMARY:29 February\nDTSTART;VALUE=DATE:19920229\nRRULE:FREQ=YEARLY",
            "SUMMARY:three times\nDTSTART;VALUE=DATE:20261201\nRRULE:FREQ=DAILY;INTERVAL=2;COUNT=3",
        ]
        .map(event)
        .concat();
        let events = parse(&text);
        let year = occurrences(&events, d(2026, 1, 1), d(2026, 12, 31), &at(0));
        assert_eq!(days(&year, "31st").len(), 7);
        assert_eq!(days(&year, "second Monday"), [12, 9, 9, 13, 11, 8, 13, 10, 14, 12, 9, 14]);
        assert_eq!(days(&year, "last Friday"), [30, 27, 27, 24, 29, 26, 31, 28, 25, 30, 27, 25]);
        assert_eq!(days(&year, "three times"), [1, 3, 5]);
        assert!(days(&year, "29 February").is_empty());
        let leap = occurrences(&events, d(2028, 2, 1), d(2028, 2, 29), &at(0));
        assert_eq!(days(&leap, "29 February"), [29]);
    }

    #[test]
    fn all_day_comes_first_and_duplicates_dedup() {
        let late = event("SUMMARY:late\nDTSTART:20261205T200000");
        let text = [late.clone(), event("SUMMARY:all day\nDTSTART;VALUE=DATE:20261205"), late].concat();
        let all = december(&text, 0);
        let names: Vec<&str> = all.iter().map(|o| o.title.as_str()).collect();
        assert_eq!(names, ["all day", "late"]);
        assert!(!format!("{all:?}").contains("late"));
    }

    #[test]
    fn calendar_header_and_name() {
        let text =
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Family\\, and\r\n  friends\r\nBEGIN:VEVENT\r\nEND:VEVENT\r\nEND:VCALENDAR";
        assert!(is_calendar(text) && is_calendar(&format!("\u{feff}\n{text}")));
        assert_eq!(calendar_name(text).as_deref(), Some("Family, and friends"));
        assert!(!is_calendar("<html>BEGIN:VCALENDAR") && !is_calendar(""));
        assert_eq!(calendar_name("BEGIN:VCALENDAR\nX-WR-CALNAME: \nEND:VCALENDAR"), None);
        assert_eq!(calendar_name("BEGIN:VCALENDAR\nBEGIN:VEVENT\nX-WR-CALNAME:No\nEND:VEVENT"), None);
    }

    #[test]
    fn malformed_inputs_never_panic() {
        for t in [
            "",
            "BEGIN:VEVENT",
            "DTSTART:garbage",
            "DTSTART;VALUE=DATE:2026\nRRULE:FREQ=DAILY;INTERVAL=0",
            "DTSTART;VALUE=DATE:20260101\nDTEND;VALUE=DATE:29991231\nRRULE:FREQ=WEEKLY;BYDAY=XX,2MO,€",
            "DTSTART;VALUE=DATE:€€€",
            "DTSTART:20260101T€€€",
            "DTSTART;VALUE=DATE:20260101\nRRULE:FREQ=DAILY;INTERVAL=4294967295",
            "DTSTART;VALUE=DATE:20260101\nRRULE:FREQ=YEARLY;INTERVAL=4294967295",
            "DTSTART;VALUE=DATE:20260101\nRRULE:FREQ=MONTHLY;BYDAY=9MO",
            "DTSTART;VALUE=DATE:20260101\nDURATION:P999999999999999999W",
        ] {
            let _ = december(&event(t), 0);
        }
        let e = parse(&event("DTSTART;VALUE=DATE:20260101\nDTEND;VALUE=DATE:29991231"));
        assert_eq!(occurrences(&e, d(2026, 1, 1), d(2030, 12, 31), &at(0)).len(), MAX_SPAN as usize);
    }
}
