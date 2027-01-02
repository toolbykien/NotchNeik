//! Bộ nhớ đệm lời bài hát trên đĩa và chọn lời hiển thị: logic thuần túy;
//! dịch vụ `lyrics` của app đảm nhiệm việc đọc/ghi tệp và gửi yêu cầu mạng.

use crate::lrc::{parse_lrc, parse_lyricsfile, LyricLine, Lyrics};
use crate::lrclib::{speed_scale_ratio, timing_fits, LrclibRecord, SpeedVariant, MIN_LINES};
use crate::netease::{self, NeteaseLyricPayload};
use crate::sponsorblock;
use crate::unison::is_garbled_against;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Một phương án nguồn lời bài hát bổ sung được lưu kèm trong bộ nhớ đệm
/// (ví dụ `"Unison"`, `"YT Music"`, `"LRCLIB"`, `"NetEase"`) để người dùng chuyển đổi tức thì.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CachedLyricOption {
    pub source: String,
    pub lyrics: Lyrics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
}

/// Kết quả tìm thấy được kiểm tra lại sau 14 ngày để làm mới lời/bản dịch.
pub const POSITIVE_TTL_S: i64 = 14 * 24 * 3600;
/// Kết quả không tìm thấy được kiểm tra lại sau 3 ngày (LRCLIB cập nhật mỗi ngày).
pub const NEGATIVE_TTL_S: i64 = 3 * 24 * 3600;
/// Giới hạn tổng dung lượng bộ nhớ đệm đĩa (5 MB LRU).
pub const CACHE_MAX_BYTES: u64 = 5 * 1024 * 1024;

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
    /// Dấu thời gian Unix (giây) khi truy vấn.
    pub fetched_at: i64,
    /// Bản ghi LRCLIB khớp; `None` nếu không tìm thấy trên LRCLIB.
    #[serde(default)]
    pub record: Option<LrclibRecord>,
    /// Tên nguồn tìm được (`"LRCLIB"`, `"NetEase"`...).
    #[serde(default)]
    pub source: String,
    /// Dữ liệu dự phòng từ NetEase Cloud Music (YRC / LRC / tlyric).
    #[serde(default)]
    pub netease: Option<NeteaseLyricPayload>,
    /// Thời lượng gốc (giây) của bản studio (hữu ích cho NetEase).
    #[serde(default)]
    pub duration_s: Option<f64>,
    /// Phân đoạn `music_offtopic` từ SponsorBlock (lưu tách biệt để tránh dịch
    /// chuyển kép khi tái dựng `Lyrics`).
    #[serde(default)]
    pub offtopic_segments: Vec<(f64, f64)>,
    /// Biến thể tốc độ phát hiện từ tiêu đề gốc.
    #[serde(default)]
    pub speed_variant: SpeedVariant,
    /// Danh sách các nguồn lời bài hát khác tìm được cho bài hát này (Unison, YT Music, LRCLIB, NetEase...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<CachedLyricOption>,
}

impl CacheEntry {
    pub const VERSION: u32 = 1;
    /// Tăng giá trị này mỗi khi thuật toán tra cứu tìm được thêm bài hát từng
    /// bị bỏ sót (10: giữ nguyên khoảng trắng giữa các `<span>` TTML của Unison).
    pub const LOOKUP: u32 = 10;

    pub fn new(record: Option<LrclibRecord>, now: i64) -> Self {
        let source = if record.is_some() { "LRCLIB".to_string() } else { String::new() };
        let duration_s = record.as_ref().and_then(|r| r.duration);
        Self {
            v: Self::VERSION,
            lookup: Self::LOOKUP,
            fetched_at: now,
            record,
            source,
            netease: None,
            duration_s,
            offtopic_segments: Vec::new(),
            speed_variant: SpeedVariant::Normal,
            alternatives: Vec::new(),
        }
    }

    pub fn with_metadata(
        mut self,
        source: impl Into<String>,
        duration_s: Option<f64>,
        offtopic_segments: Vec<(f64, f64)>,
        speed_variant: SpeedVariant,
    ) -> Self {
        self.source = source.into();
        self.duration_s = duration_s;
        self.offtopic_segments = offtopic_segments;
        self.speed_variant = speed_variant;
        self
    }

    pub fn from_netease(
        payload: NeteaseLyricPayload,
        duration_s: Option<f64>,
        offtopic_segments: Vec<(f64, f64)>,
        speed_variant: SpeedVariant,
        now: i64,
    ) -> Self {
        Self {
            v: Self::VERSION,
            lookup: Self::LOOKUP,
            fetched_at: now,
            record: None,
            source: "NetEase".to_string(),
            netease: Some(payload),
            duration_s,
            offtopic_segments,
            speed_variant,
            alternatives: Vec::new(),
        }
    }

    pub fn from_candidates(
        candidates: Vec<CachedLyricOption>,
        offtopic_segments: Vec<(f64, f64)>,
        speed_variant: SpeedVariant,
        now: i64,
    ) -> Self {
        let primary_source = candidates.first().map(|c| c.source.clone()).unwrap_or_default();
        let primary_dur = candidates.first().and_then(|c| c.duration_s);
        Self {
            v: Self::VERSION,
            lookup: Self::LOOKUP,
            fetched_at: now,
            record: None,
            source: primary_source,
            netease: None,
            duration_s: primary_dur,
            offtopic_segments,
            speed_variant,
            alternatives: candidates,
        }
    }

    pub fn is_positive(&self) -> bool {
        self.record.is_some() || self.netease.is_some() || !self.alternatives.is_empty()
    }
}

/// Liệu `e` có thể dùng lại mà không cần truy vấn mạng nữa không.
pub fn is_fresh(e: &CacheEntry, now: i64) -> bool {
    if e.lookup < CacheEntry::LOOKUP
        && (!e.is_positive()
            || !e.offtopic_segments.is_empty()
            || e.record.as_ref().is_some_and(|r| !r.instrumental && !r.is_word_synced())
            || e.alternatives.iter().any(|a| a.source == crate::unison::SOURCE_UNISON))
    {
        // Làm mới lần hụt cũ, mục MV có SponsorBlock cũ, và bản LRCLIB chưa có Word Synced.
        return false;
    }
    let age = now - e.fetched_at;
    if age < -24 * 3600 {
        // Ghi ở "tương lai": đồng hồ hệ thống từng bị sai, không tin cậy.
        return false;
    }
    let ttl = if e.is_positive() { POSITIVE_TTL_S } else { NEGATIVE_TTL_S };
    age < ttl
}

/// Bản ghi có trả lời được truy vấn không (có lời hoặc xác định là nhạc không lời).
pub fn usable(r: &LrclibRecord) -> bool {
    r.instrumental || lyrics_from_record(r).is_some()
}

/// Lời bài hát cần hiển thị cho một bản ghi: ưu tiên đồng bộ từng từ (`lyricsfile`),
/// sau đó đồng bộ theo dòng, sau đó là thuần.
pub fn lyrics_from_record(r: &LrclibRecord) -> Option<Lyrics> {
    if r.instrumental {
        return None;
    }
    let lf = r.lyricsfile.as_deref().filter(|s| !s.trim().is_empty()).map(parse_lyricsfile);
    if let Some(l) = &lf {
        if l.synced && l.text_lines() >= MIN_LINES {
            return lf;
        }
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
    synced.map(trim_blank_edges).filter(|l| l.text_lines() >= MIN_LINES)
}

/// Lời bài hát hiển thị khi đang phát bản nhạc dài `playing_s` giây.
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
    let lines = l.lines.into_iter().map(|x| LyricLine::new(0.0, x.text)).collect();
    Some(trim_blank_edges(Lyrics {
        lines,
        synced: false,
        mv_shifted: false,
    }))
}

/// Chỉ áp dụng dịch chuyển SponsorBlock khi nó thực sự giúp thời lượng đang
/// phát khớp hơn (hoặc không lệch hơn > 2s) so với bản thu studio gốc.
pub fn should_apply_offtopic(studio_dur: Option<f64>, playing_s: u32, offtopic_s: f64) -> bool {
    if !offtopic_s.is_finite() || offtopic_s <= 0.05 {
        return false;
    }
    let Some(studio) = studio_dur.filter(|d| d.is_finite() && *d > 0.0) else {
        return true;
    };
    if playing_s == 0 {
        return true;
    }
    let diff_raw = (playing_s as f64 - studio).abs();
    let diff_adj = ((playing_s as f64 - offtopic_s) - studio).abs();
    diff_adj <= diff_raw + 2.0
}

/// Quyết định có dịch chuyển mốc thời gian bằng SponsorBlock hay không dựa trên
/// cả thời lượng lẫn vị trí dòng lời so với intro/hội thoại trong MV.
pub fn should_apply_offtopic_to_lyrics(lyrics: &Lyrics, studio_dur: Option<f64>, playing_s: u32, segments: &[(f64, f64)]) -> bool {
    let offtopic_s = sponsorblock::total_offtopic_s(segments);
    if !offtopic_s.is_finite() || offtopic_s <= 0.05 {
        return false;
    }
    if sponsorblock::lyrics_look_mv_timed(lyrics, studio_dur, playing_s, segments) {
        return false;
    }
    if let (Some(intro_end), Some(first_t)) = (sponsorblock::intro_end_s(segments), sponsorblock::first_lyric_time_s(lyrics)) {
        if first_t < intro_end - 1.5 {
            return true;
        }
    }
    should_apply_offtopic(studio_dur, playing_s, offtopic_s)
}

/// Căn chỉnh thời lượng, tốc độ `Slowed`/`SpedUp`, phân đoạn `music_offtopic` của SponsorBlock
/// và khoảng nghỉ nhạc cụ `> 5s` cho một bản `Lyrics` thô.
pub fn align_candidate_lyrics(
    mut lyrics: Lyrics,
    studio_dur: Option<f64>,
    playing_s: u32,
    speed_variant: SpeedVariant,
    offtopic_segments: &[(f64, f64)],
) -> Lyrics {
    if lyrics.synced {
        let offtopic_s = sponsorblock::total_offtopic_s(offtopic_segments);
        let apply_sb = should_apply_offtopic_to_lyrics(&lyrics, studio_dur, playing_s, offtopic_segments);
        let eff_playing_s = if apply_sb && playing_s > 0 {
            (playing_s as f64 - offtopic_s).max(0.0).round() as u32
        } else {
            playing_s
        };
        if let Some(ratio) = speed_scale_ratio(speed_variant, studio_dur, eff_playing_s) {
            lyrics.scale_timing(ratio);
        } else if !timing_fits(studio_dur, eff_playing_s) && !(apply_sb && timing_fits(studio_dur, playing_s)) {
            let lines = lyrics.lines.into_iter().map(|x| LyricLine::new(0.0, x.text)).collect();
            return trim_blank_edges(Lyrics {
                lines,
                synced: false,
                mv_shifted: false,
            });
        }
        if apply_sb {
            lyrics.apply_offtopic_segments(offtopic_segments);
        }
        lyrics.insert_instrumental_breaks();
    } else {
        lyrics = trim_blank_edges(lyrics);
    }
    lyrics
}

/// Dựng danh sách toàn bộ các nguồn `Lyrics` khả dụng từ `CacheEntry`, đã căn chỉnh thời gian
/// và sắp xếp ưu tiên theo chất lượng (có dấu đầy đủ + đồng bộ từng từ > đồng bộ dòng > lời thuần).
pub fn build_all_entry_sources(e: &CacheEntry, playing_s: u32) -> Vec<(String, Lyrics)> {
    if e.record.as_ref().is_some_and(|r| r.instrumental) {
        return Vec::new();
    }

    let mut raw_list: Vec<(String, Lyrics, Option<f64>)> = Vec::new();
    let mut push_unique = |src: String, lyr: Lyrics, dur: Option<f64>| {
        if lyr.is_empty() {
            return;
        }
        if let Some(existing) = raw_list.iter_mut().find(|(s, _, _)| s.eq_ignore_ascii_case(&src)) {
            // Giữ phiên bản chi tiết hơn nếu trùng tên nguồn.
            let upgrade = (lyr.is_word_synced() && !existing.1.is_word_synced()) || (lyr.synced && !existing.1.synced);
            if upgrade {
                *existing = (src, lyr, dur);
            }
        } else {
            raw_list.push((src, lyr, dur));
        }
    };

    for opt in &e.alternatives {
        push_unique(opt.source.clone(), opt.lyrics.clone(), opt.duration_s);
    }
    if let Some(r) = &e.record {
        if !r.instrumental {
            if let Some(lyr) = lyrics_from_record(r) {
                let src = if e.source.is_empty() || e.alternatives.iter().any(|a| a.source == e.source) {
                    "LRCLIB".to_string()
                } else {
                    e.source.clone()
                };
                push_unique(src, lyr, e.duration_s.or(r.duration));
            }
        }
    }
    if let Some(n) = &e.netease {
        if let Some(lyr) = netease::build_lyrics(n) {
            push_unique("NetEase".to_string(), lyr, e.duration_s);
        }
    }

    let mut aligned: Vec<(String, Lyrics)> = raw_list
        .into_iter()
        .map(|(src, lyr, dur)| {
            (
                src,
                align_candidate_lyrics(lyr, dur, playing_s, e.speed_variant, &e.offtopic_segments),
            )
        })
        .collect();

    if aligned.len() > 1 {
        let snapshot: Vec<Lyrics> = aligned.iter().map(|(_, l)| l.clone()).collect();
        let rank = |idx: usize, src: &str, lyr: &Lyrics| -> i32 {
            let others: Vec<Lyrics> = snapshot
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != idx)
                .map(|(_, l)| l.clone())
                .collect();
            let garbled_penalty = if is_garbled_against(lyr, &others) { -500 } else { 0 };
            let sync_tier = if lyr.is_word_synced() {
                300
            } else if lyr.synced {
                200
            } else {
                50
            };
            let trans_bonus = if lyr.lines.iter().any(|l| l.translation.is_some()) { 15 } else { 0 };
            let provider_tiebreak = match src {
                "Unison" => 8,
                "LRCLIB" => 7,
                "YT Music" => 6,
                "NetEase" => 5,
                _ => 4,
            };
            garbled_penalty + sync_tier + trans_bonus + provider_tiebreak
        };
        let mut indexed: Vec<(i32, String, Lyrics)> = aligned.into_iter().enumerate().map(|(i, (s, l))| (rank(i, &s, &l), s, l)).collect();
        indexed.sort_by_key(|a| std::cmp::Reverse(a.0));
        aligned = indexed.into_iter().map(|(_, s, l)| (s, l)).collect();
    }

    aligned
}

/// Dựng `Lyrics` hoàn chỉnh từ một mục cache (ưu tiên nguồn tốt nhất trong `build_all_entry_sources`).
pub fn build_entry_lyrics(e: &CacheEntry, playing_s: u32) -> Option<Lyrics> {
    build_all_entry_sources(e, playing_s).into_iter().next().map(|(_, l)| l)
}

/// Bỏ các dòng trống ở đầu và cuối lời không đồng bộ.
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

/// Thời gian chờ trước lần thử lại trễ thứ n.
pub fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs(if attempt == 0 { 30 } else { 120 })
}

/// Chọn các tệp bộ nhớ đệm cần xóa theo số lượng (giữ tương thích test/helper cũ).
#[allow(dead_code)]
pub fn prune_victims(mut files: Vec<(Option<SystemTime>, PathBuf)>, max: usize, keep: usize) -> Vec<PathBuf> {
    if files.len() <= max {
        return Vec::new();
    }
    files.sort_by_key(|(t, _)| *t);
    let excess = files.len() - keep.min(files.len());
    files.into_iter().take(excess).map(|(_, p)| p).collect()
}

/// Chọn các tệp bộ nhớ đệm cũ nhất cần xóa khi tổng dung lượng vượt `max_bytes`,
/// hạ xuống mục tiêu `80%` (`max_bytes * 4 / 5`) để không phải quét liên tục.
pub fn prune_victims_by_bytes(mut files: Vec<(Option<SystemTime>, u64, PathBuf)>, max_bytes: u64) -> Vec<PathBuf> {
    let mut total: u64 = files.iter().map(|(_, sz, _)| *sz).sum();
    if total <= max_bytes {
        return Vec::new();
    }
    let target = max_bytes * 4 / 5;
    files.sort_by_key(|(t, _, _)| *t);
    let mut victims = Vec::new();
    for (_, sz, path) in files {
        if total <= target {
            break;
        }
        total = total.saturating_sub(sz);
        victims.push(path);
    }
    victims
}

/// Bộ ngắt mạch của nguồn lời bài hát (O4).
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
        assert_eq!(breaker_wait(1, Some(30)), None);
        assert_eq!(breaker_wait(2, None), Some(Duration::from_secs(60)));
        assert_eq!(breaker_wait(3, None), Some(Duration::from_secs(120)));
        assert_eq!(breaker_wait(4, None), Some(Duration::from_secs(300)));
        assert_eq!(breaker_wait(9, None), Some(Duration::from_secs(900)));
        assert_eq!(breaker_wait(2, Some(400)), Some(Duration::from_secs(400)));
        assert_eq!(breaker_wait(2, Some(9999)), Some(Duration::from_secs(900)));
    }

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
            has_word_sync: false,
            lyricsfile: None,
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
        r.duration = Some(201.0);
        assert!(lyrics_for(&r, 200).unwrap().synced);
    }

    #[test]
    fn builds_mv_shifted_and_slowed_entries() {
        let e = CacheEntry::new(Some(rec(Some(SYNCED), Some(PLAIN), false)), 100).with_metadata(
            "LRCLIB",
            Some(201.0),
            vec![(0.0, 30.0)],
            SpeedVariant::Normal,
        );
        let l = build_entry_lyrics(&e, 231).unwrap();
        assert!(l.synced);
        assert!(l.mv_shifted);
        assert!((l.lines[0].time_s - 31.0).abs() < 1e-9);

        let slowed = CacheEntry::new(Some(rec(Some(SYNCED), Some(PLAIN), false)), 100).with_metadata(
            "LRCLIB",
            Some(200.0),
            Vec::new(),
            SpeedVariant::Slowed,
        );
        let ls = build_entry_lyrics(&slowed, 250).unwrap();
        assert!(ls.synced);
        assert!((ls.lines[0].time_s - 1.25).abs() < 1e-9);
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
    }

    #[test]
    fn instrumental_empty_and_stub_records_have_no_lyrics() {
        assert!(lyrics_from_record(&rec(Some(SYNCED), None, true)).is_none());
        assert!(usable(&rec(None, None, true)));
        assert!(lyrics_from_record(&rec(None, None, false)).is_none());
        assert!(!usable(&rec(None, Some("  \n "), false)));
        assert!(usable(&rec(None, Some(PLAIN), false)));
        assert!(!usable(&rec(None, Some("only row"), false)));
        assert!(!usable(&rec(Some("[00:00.00]Paper Boats"), None, false)));
    }

    #[test]
    fn freshness_rules_use_14d_positive_and_3d_negative() {
        let now = 1_800_000_000;
        let day = 24 * 3600;
        let miss = CacheEntry::new(None, now - 2 * day);
        assert!(is_fresh(&miss, now));
        let miss = CacheEntry::new(None, now - 3 * day);
        assert!(!is_fresh(&miss, now));
        let synced = CacheEntry::new(Some(rec(Some("[00:01.00]x"), None, false)), now - 13 * day);
        assert!(is_fresh(&synced, now));
        let stale_synced = CacheEntry::new(Some(rec(Some("[00:01.00]x"), None, false)), now - 15 * day);
        assert!(!is_fresh(&stale_synced, now));
        let future = CacheEntry::new(None, now + 2 * day);
        assert!(!is_fresh(&future, now));
        let old_miss = CacheEntry {
            lookup: CacheEntry::LOOKUP - 1,
            ..CacheEntry::new(None, now - day)
        };
        assert!(!is_fresh(&old_miss, now));
    }

    #[test]
    fn cache_entry_roundtrips_with_legacy_json() {
        let e = CacheEntry::new(Some(rec(Some("[00:01.00]x"), Some("x"), false)), 42);
        let json = serde_json::to_string(&e).unwrap();
        let back: CacheEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back, e);
        let miss: CacheEntry = serde_json::from_str(r#"{"v":1,"fetched_at":7,"record":null}"#).unwrap();
        assert_eq!(miss.lookup, 0);
        assert!(miss.offtopic_segments.is_empty());
        assert_eq!(miss.speed_variant, SpeedVariant::Normal);
    }

    #[test]
    fn prunes_oldest_first_by_bytes() {
        use std::time::UNIX_EPOCH;
        let at = |s: u64| Some(UNIX_EPOCH + Duration::from_secs(s));
        let files = vec![
            (at(30), 400, PathBuf::from("c")),
            (at(10), 400, PathBuf::from("a")),
            (at(20), 400, PathBuf::from("b")),
        ];
        assert!(prune_victims_by_bytes(files.clone(), 1500).is_empty());
        assert_eq!(prune_victims_by_bytes(files, 1000), vec![PathBuf::from("a")]);
    }

    #[test]
    fn prefers_lyricsfile_and_refreshes_old_non_word_synced_cache() {
        let mut r = rec(Some(SYNCED), Some(PLAIN), false);
        r.lyricsfile = Some(
            "version: '1.0'\nlines:\n- text: one\n  start_ms: 1000\n  words:\n  - text: one\n    start_ms: 1000\n- text: two\n  start_ms: 2000\n- text: three\n  start_ms: 3000\n- text: four\n  start_ms: 4000\n".into(),
        );
        let l = lyrics_from_record(&r).unwrap();
        assert!(l.synced);
        assert_eq!(l.lines[0].words.len(), 1);
        assert_eq!(l.lines[0].words[0].text, "one");

        let now = 1_800_000_000;
        let old_line_synced = CacheEntry {
            lookup: CacheEntry::LOOKUP - 1,
            ..CacheEntry::new(Some(rec(Some(SYNCED), None, false)), now - 60)
        };
        assert!(!is_fresh(&old_line_synced, now));

        let fresh_line_synced = CacheEntry::new(Some(rec(Some(SYNCED), None, false)), now - 60);
        assert!(is_fresh(&fresh_line_synced, now));
    }

    #[test]
    fn should_apply_offtopic_only_when_it_improves_duration_match() {
        // MV 172s vs studio 155s với 20.6s offtopic -> khớp hơn rõ rệt.
        assert!(should_apply_offtopic(Some(155.0), 172, 20.6));
        // Bản studio 155s vs 155s -> không dịch chuyển dù có offtopic gắn nhầm.
        assert!(!should_apply_offtopic(Some(155.0), 155, 20.6));
        assert!(!should_apply_offtopic(Some(155.0), 172, 0.0));
    }

    #[test]
    fn build_entry_lyrics_skips_shift_for_mv_timed_and_shifts_mislabeled_intro() {
        // Blinding Lights MV-timed (263s, intro [0..23.1], lời đầu 35.99s) -> không dịch chuyển.
        let mv_lrc = "[00:35.99]first row\n[00:40.00]second row\n[00:45.00]third row\n[00:50.00]fourth row\n";
        let mut r_mv = rec(Some(mv_lrc), None, false);
        r_mv.duration = Some(263.0);
        let e_mv = CacheEntry::new(Some(r_mv), 100).with_metadata(
            "LRCLIB",
            Some(263.0),
            vec![(0.0, 23.09), (241.65, 262.52)],
            SpeedVariant::Normal,
        );
        let l_mv = build_entry_lyrics(&e_mv, 263).unwrap();
        assert!(l_mv.synced);
        assert!(!l_mv.mv_shifted);
        assert!((l_mv.lines[0].time_s - 35.99).abs() < 1e-6);

        // Sugar/Lạc Trôi: record có duration MV nhưng mốc thời gian studio (lời đầu 7.74s < 26.44s intro).
        let studio_lrc = "[00:07.74]first row\n[00:12.00]second row\n[00:16.00]third row\n[00:20.00]fourth row\n";
        let mut r_mis = rec(Some(studio_lrc), None, false);
        r_mis.duration = Some(301.0);
        let e_mis = CacheEntry::new(Some(r_mis), 100).with_metadata(
            "LRCLIB",
            Some(301.0),
            vec![(0.0, 26.44), (266.52, 301.38)],
            SpeedVariant::Normal,
        );
        let l_mis = build_entry_lyrics(&e_mis, 301).unwrap();
        assert!(l_mis.synced);
        assert!(l_mis.mv_shifted);
        assert!((l_mis.lines[0].time_s - (7.74 + 26.44)).abs() < 1e-6);
    }

    #[test]
    fn is_fresh_refreshes_lookup_7_mv_entries_but_keeps_word_synced_studio() {
        let now = 1_800_000_000;
        let mut r_word = rec(Some(SYNCED), None, false);
        r_word.has_word_sync = true;

        let old_mv = CacheEntry {
            lookup: 7,
            offtopic_segments: vec![(197.363, 209.247), (246.353, 272.461)],
            ..CacheEntry::new(Some(r_word.clone()), now - 60)
        };
        assert!(!is_fresh(&old_mv, now));

        let old_studio = CacheEntry {
            lookup: 7,
            offtopic_segments: Vec::new(),
            ..CacheEntry::new(Some(r_word), now - 60)
        };
        assert!(is_fresh(&old_studio, now));
    }
}
