//! Bộ nhớ đệm lời bài hát trên đĩa và chọn lời hiển thị: logic thuần túy;
//! dịch vụ `lyrics` của app đảm nhiệm việc đọc/ghi tệp và gửi yêu cầu mạng.

use crate::lrc::{parse_lrc, LyricLine, Lyrics};
use crate::lrclib::{timing_fits, LrclibRecord, MIN_LINES};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Kết quả không tìm thấy được kiểm tra lại sau 3 ngày (LRCLIB cập nhật mỗi ngày).
pub const NEGATIVE_TTL_S: i64 = 3 * 24 * 3600;
/// Kết quả chỉ có lời thuần được kiểm tra lại sau 30 ngày phòng khi có lời đồng bộ mới.
pub const PLAIN_TTL_S: i64 = 30 * 24 * 3600;

/// Một tệp trong bộ nhớ đệm lời bài hát.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CacheEntry {
    /// Phiên bản định dạng.
    #[serde(default)]
    pub v: u32,
    /// Phiên bản tra cứu đã ghi tệp này ([`CacheEntry::LOOKUP`]); 0 với các tệp
    /// cũ trước khi trường này được lưu.
    #[serde(default)]
    pub lookup: u32,
    /// Dấu thời gian Unix (giây) khi truy vấn LRCLIB.
    pub fetched_at: i64,
    /// Bản ghi khớp; `None` ghi nhận không tìm thấy.
    #[serde(default)]
    pub record: Option<LrclibRecord>,
}

impl CacheEntry {
    pub const VERSION: u32 = 1;
    /// Tăng giá trị này mỗi khi thuật toán tra cứu tìm được thêm bài hát từng
    /// bị bỏ sót (2: thẻ phụ đề và tiêu đề video "Song - Artist"; 3: nghệ sĩ
    /// nối bằng "y" và tìm theo tên bài riêng lẻ, D119; 4: dấu phân cách `|`
    /// và giữ tên kênh trong `title_guesses`), để các lần hụt từ thuật toán cũ
    /// được hỏi lại ngay thay vì giữ suốt 3 ngày.
    pub const LOOKUP: u32 = 4;

    pub fn new(record: Option<LrclibRecord>, now: i64) -> Self {
        Self {
            v: Self::VERSION,
            lookup: Self::LOOKUP,
            fetched_at: now,
            record,
        }
    }
}

/// Liệu `e` có thể dùng lại mà không cần truy vấn LRCLIB nữa không.
pub fn is_fresh(e: &CacheEntry, now: i64) -> bool {
    if let Some(r) = &e.record {
        // Lời đồng bộ và cờ nhạc không lời không bao giờ hết hạn.
        if r.has_synced() || r.instrumental {
            return true;
        }
    } else if e.lookup < CacheEntry::LOOKUP {
        // Lần hụt từ thuật toán tra cứu cũ biết ít cách tìm hơn.
        return false;
    }
    let age = now - e.fetched_at;
    if age < -24 * 3600 {
        // Ghi ở "tương lai": đồng hồ hệ thống từng bị sai, không tin cậy.
        return false;
    }
    let ttl = if e.record.is_some() { PLAIN_TTL_S } else { NEGATIVE_TTL_S };
    age < ttl
}

/// Bản ghi có trả lời được truy vấn không (có lời hoặc xác định là nhạc không lời).
pub fn usable(r: &LrclibRecord) -> bool {
    r.instrumental || lyrics_from_record(r).is_some()
}

/// Lời bài hát cần hiển thị cho một bản ghi: ưu tiên đồng bộ, sau đó là thuần.
/// Trả về `None` với nhạc không lời và bản ghi không có nội dung thực (ít hơn
/// `MIN_LINES` dòng: chỉ có tiêu đề hoặc một ký tự "♪").
pub fn lyrics_from_record(r: &LrclibRecord) -> Option<Lyrics> {
    if r.instrumental {
        return None;
    }
    let synced = r.synced_lyrics.as_deref().filter(|s| !s.trim().is_empty()).map(parse_lrc);
    if let Some(l) = &synced {
        if l.synced && l.text_lines() >= MIN_LINES {
            return synced;
        }
    }
    if let Some(text) = r.plain_lyrics.as_deref().filter(|s| !s.trim().is_empty()) {
        let l = trim_blank_edges(Lyrics::plain(text));
        if l.text_lines() >= MIN_LINES {
            return Some(l);
        }
    }
    // Văn bản gắn nhãn "synced" nhưng không có dấu thời gian vẫn đọc như lời thuần.
    synced.map(trim_blank_edges).filter(|l| l.text_lines() >= MIN_LINES)
}

/// Lời bài hát hiển thị khi đang phát bản nhạc dài `playing_s` giây. Lời đồng
/// bộ chỉ giữ đồng bộ khi thời lượng bản ghi xấp xỉ bài đang phát; nếu không
/// (MV có đoạn mở đầu, bản radio edit) chúng sẽ sáng sai dòng, nên hiển thị ở
/// dạng không đồng bộ.
pub fn lyrics_for(r: &LrclibRecord, playing_s: u32) -> Option<Lyrics> {
    let l = lyrics_from_record(r)?;
    if !l.synced || timing_fits(r.duration, playing_s) {
        return Some(l);
    }
    if let Some(text) = r.plain_lyrics.as_deref() {
        let plain = trim_blank_edges(Lyrics::plain(text));
        if plain.text_lines() >= MIN_LINES {
            return Some(plain);
        }
    }
    let lines = l.lines.into_iter().map(|x| LyricLine { time_s: 0.0, text: x.text }).collect();
    Some(trim_blank_edges(Lyrics { lines, synced: false }))
}

/// Bỏ các dòng trống ở đầu và cuối lời không đồng bộ (dòng trống ở giữa là
/// khoảng ngắt đoạn nên giữ nguyên).
pub fn trim_blank_edges(mut l: Lyrics) -> Lyrics {
    if !l.synced {
        while l.lines.last().is_some_and(|x| x.text.trim().is_empty()) {
            l.lines.pop();
        }
        let lead = l.lines.iter().take_while(|x| x.text.trim().is_empty()).count();
        l.lines.drain(..lead);
    }
    l
}

/// Làm tròn sang giây nguyên để so khớp thời lượng LRCLIB; 0 khi không rõ.
pub fn duration_secs(d: f64) -> u32 {
    if d.is_finite() && d > 0.5 {
        d.round().min(u32::MAX as f64) as u32
    } else {
        0
    }
}

/// Thời gian chờ trước lần thử lại trễ thứ n (chỉ số lần thử vừa thất bại tính từ 0).
pub fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs(if attempt == 0 { 30 } else { 120 })
}

/// Chọn các tệp bộ nhớ đệm cần xóa: không xóa khi `files.len() <= max`, ngược
/// lại xóa các tệp cũ nhất (không rõ thời gian xếp trước) cho tới còn `keep`.
pub fn prune_victims(mut files: Vec<(Option<SystemTime>, PathBuf)>, max: usize, keep: usize) -> Vec<PathBuf> {
    if files.len() <= max {
        return Vec::new();
    }
    files.sort_by_key(|(t, _)| *t);
    let excess = files.len() - keep.min(files.len());
    files.into_iter().take(excess).map(|(_, p)| p).collect()
}

/// Bộ ngắt mạch của LRCLIB (O4): sau `fails` lần lỗi liên tiếp từ máy chủ hoặc
/// mạng mà không có phản hồi thành công nào xen giữa, trả về thời gian cần chờ
/// trước yêu cầu tiếp theo bất kể bài hát nào. Một lỗi đơn lẻ không chặn gì;
/// từ lần thứ hai trở đi là 60 giây, 2, 5 và 15 phút, hoặc theo `Retry-After`
/// của máy chủ nếu lớn hơn (vẫn giữ trần 15 phút).
pub fn breaker_wait(fails: u32, retry_after_s: Option<u64>) -> Option<Duration> {
    const STEPS: [u64; 4] = [60, 120, 300, 900];
    if fails < 2 {
        return None;
    }
    let step = STEPS[(fails as usize - 2).min(STEPS.len() - 1)];
    Some(Duration::from_secs(step.max(retry_after_s.unwrap_or(0)).min(900)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_breaker_opens_on_the_second_failure_and_grows() {
        assert_eq!(breaker_wait(0, None), None);
        assert_eq!(breaker_wait(1, Some(30)), None, "một lỗi đơn lẻ không chặn");
        assert_eq!(breaker_wait(2, None), Some(Duration::from_secs(60)));
        assert_eq!(breaker_wait(3, None), Some(Duration::from_secs(120)));
        assert_eq!(breaker_wait(4, None), Some(Duration::from_secs(300)));
        assert_eq!(breaker_wait(9, None), Some(Duration::from_secs(900)));
        assert_eq!(
            breaker_wait(2, Some(400)),
            Some(Duration::from_secs(400)),
            "ưu tiên Retry-After nếu lớn hơn"
        );
        assert_eq!(breaker_wait(2, Some(9999)), Some(Duration::from_secs(900)), "có giới hạn trần");
    }

    // Dữ liệu test là văn bản giả gốc, không phải lời bài hát thật.
    fn rec(synced: Option<&str>, plain: Option<&str>, instrumental: bool) -> LrclibRecord {
        LrclibRecord {
            id: 1,
            track_name: "Paper Boats".into(),
            artist_name: "The Lanterns".into(),
            album_name: None,
            duration: Some(201.0),
            instrumental,
            plain_lyrics: plain.map(Into::into),
            synced_lyrics: synced.map(Into::into),
        }
    }

    const SYNCED: &str = "[00:01.00]first row\n[00:04.50]second row\n[00:08.00]third row\n[00:12.00]fourth row\n";
    const PLAIN: &str = "first row\nsecond row\nthird row\nfourth row";

    #[test]
    fn a_record_much_longer_than_the_track_is_shown_unsynced() {
        let mut r = rec(Some(SYNCED), None, false);
        r.duration = Some(400.0);
        let l = lyrics_for(&r, 200).unwrap();
        assert!(!l.synced);
        assert_eq!(l.text_lines(), 4);
        // Với đúng thời lượng thì vẫn giữ đồng bộ.
        r.duration = Some(201.0);
        assert!(lyrics_for(&r, 200).unwrap().synced);
    }

    #[test]
    fn prefers_synced_then_plain() {
        let r = rec(Some(SYNCED), Some(PLAIN), false);
        let l = lyrics_from_record(&r).unwrap();
        assert!(l.synced);
        assert_eq!(l.lines.len(), 4);
        assert!((l.lines[1].time_s - 4.5).abs() < 1e-9);

        let r = rec(None, Some("\n\nfirst row\n\nsecond row\nthird row\nfourth row\n\n"), false);
        let l = lyrics_from_record(&r).unwrap();
        assert!(!l.synced);
        let rows: Vec<&str> = l.lines.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(rows, vec!["first row", "", "second row", "third row", "fourth row"]);

        // Lời đồng bộ rỗng hoặc cụt thì rơi về lời thuần.
        let r = rec(Some("   "), Some(PLAIN), false);
        assert!(!lyrics_from_record(&r).unwrap().synced);
        let r = rec(Some("[00:00.00]Paper Boats"), Some(PLAIN), false);
        assert!(!lyrics_from_record(&r).unwrap().synced);
        // Văn bản gắn nhãn "synced" không có dấu thời gian vẫn hiện như lời thuần.
        let r = rec(Some(PLAIN), None, false);
        let l = lyrics_from_record(&r).unwrap();
        assert!(!l.synced);
        assert_eq!(l.lines[0].text, "first row");
    }

    #[test]
    fn instrumental_empty_and_stub_records_have_no_lyrics() {
        assert!(lyrics_from_record(&rec(Some(SYNCED), None, true)).is_none());
        assert!(usable(&rec(None, None, true)));
        assert!(lyrics_from_record(&rec(None, None, false)).is_none());
        assert!(!usable(&rec(None, Some("  \n "), false)));
        assert!(usable(&rec(None, Some(PLAIN), false)));
        // Ít hơn MIN_LINES dòng chữ: bản cụt, không phải lời bài hát.
        assert!(!usable(&rec(None, Some("only row"), false)));
        assert!(!usable(&rec(Some("[00:00.00]Paper Boats"), None, false)));
    }

    #[test]
    fn synced_only_when_the_lengths_match() {
        // rec() dài 201 giây.
        let r = rec(Some(SYNCED), Some(PLAIN), false);
        assert!(lyrics_for(&r, 203).unwrap().synced);
        assert!(lyrics_for(&r, 0).unwrap().synced);
        // MV dài hơn 40 giây: hiện lời thuần, không đồng bộ.
        let l = lyrics_for(&r, 241).unwrap();
        assert!(!l.synced);
        assert_eq!(l.lines.len(), 4);
        // Không có lời thuần thì các dòng đồng bộ bị bỏ dấu thời gian.
        let l = lyrics_for(&rec(Some(SYNCED), None, false), 160).unwrap();
        assert!(!l.synced);
        assert!(l.lines.iter().all(|x| x.time_s == 0.0));
        assert_eq!(l.lines[3].text, "fourth row");
    }

    #[test]
    fn freshness_rules() {
        let now = 1_800_000_000;
        let day = 24 * 3600;
        let miss = CacheEntry::new(None, now - 2 * day);
        assert!(is_fresh(&miss, now));
        let miss = CacheEntry::new(None, now - 3 * day);
        assert!(!is_fresh(&miss, now));
        let synced = CacheEntry::new(Some(rec(Some("[00:01.00]x"), None, false)), now - 900 * day);
        assert!(is_fresh(&synced, now));
        let instrumental = CacheEntry::new(Some(rec(None, None, true)), now - 900 * day);
        assert!(is_fresh(&instrumental, now));
        let plain = CacheEntry::new(Some(rec(None, Some("row"), false)), now - 10 * day);
        assert!(is_fresh(&plain, now));
        let plain = CacheEntry::new(Some(rec(None, Some("row"), false)), now - 31 * day);
        assert!(!is_fresh(&plain, now));
        // Dấu thời gian quá xa trong tương lai không đáng tin.
        let future = CacheEntry::new(None, now + 2 * day);
        assert!(!is_fresh(&future, now));
        // Lần hụt từ thuật toán tra cứu cũ sẽ được hỏi lại; kết quả trúng vẫn giữ.
        let old_miss = CacheEntry {
            lookup: CacheEntry::LOOKUP - 1,
            ..CacheEntry::new(None, now - day)
        };
        assert!(!is_fresh(&old_miss, now));
        let old_synced = CacheEntry {
            lookup: 0,
            ..CacheEntry::new(Some(rec(Some("[00:01.00]x"), None, false)), now - day)
        };
        assert!(is_fresh(&old_synced, now));
    }

    #[test]
    fn cache_entry_roundtrips() {
        let e = CacheEntry::new(Some(rec(Some("[00:01.00]x"), Some("x"), false)), 42);
        let json = serde_json::to_string(&e).unwrap();
        let back: CacheEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back, e);
        // Tệp tạo trước khi lưu trường lookup được đọc thành lookup 0.
        let miss: CacheEntry = serde_json::from_str(r#"{"v":1,"fetched_at":7,"record":null}"#).unwrap();
        assert_eq!(
            miss,
            CacheEntry {
                lookup: 0,
                ..CacheEntry::new(None, 7)
            }
        );
    }

    #[test]
    fn durations_round_or_zero() {
        assert_eq!(duration_secs(201.4), 201);
        assert_eq!(duration_secs(201.5), 202);
        assert_eq!(duration_secs(0.0), 0);
        assert_eq!(duration_secs(0.4), 0);
        assert_eq!(duration_secs(-3.0), 0);
        assert_eq!(duration_secs(f64::NAN), 0);
        assert_eq!(duration_secs(f64::INFINITY), 0);
    }

    #[test]
    fn retry_backoff_grows() {
        assert!(retry_delay(1) > retry_delay(0));
    }

    #[test]
    fn prunes_oldest_first() {
        use std::time::UNIX_EPOCH;
        let at = |s: u64| Some(UNIX_EPOCH + Duration::from_secs(s));
        let files = vec![
            (at(30), PathBuf::from("c")),
            (at(10), PathBuf::from("a")),
            (None, PathBuf::from("unknown")),
            (at(20), PathBuf::from("b")),
        ];
        assert!(prune_victims(files.clone(), 4, 2).is_empty());
        assert_eq!(prune_victims(files, 3, 2), vec![PathBuf::from("unknown"), PathBuf::from("a")]);
    }
}
