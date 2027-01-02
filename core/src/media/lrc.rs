//! Phân tích cú pháp và tra cứu LRC / LRC nâng cao / NetEase YRC.
//!
//! Hỗ trợ `[mm:ss.xx]`, `[mm:ss.xxx]`, `[mm:ss:xx]`, `[mm:ss]`, nhiều dấu
//! thời gian trên cùng một dòng, tách LRC thiếu xuống dòng nội tuyến,
//! `[offset:±ms]`, dấu thời gian theo từ (`<mm:ss.xx>` và NetEase YRC),
//! ghép bản dịch song ngữ, lọc credit rác, dịch chuyển MV SponsorBlock,
//! căn lại tốc độ và chèn khoảng nghỉ cho đoạn nhạc cụ dài hơn 5 giây.

use crate::sponsorblock;
use serde::{Deserialize, Serialize};

/// Chuyển các khoảng trắng không ngắt dòng (`\u{00A0}`, `\u{202F}`, `\u{2007}` — rất hay gặp
/// trong lời LRC/YRC của NetEase) về dấu cách ASCII `' '` để trình hiển thị xuống dòng tự nhiên.
fn normalize_lyric_spaces(s: &str) -> String {
    if !s.contains(['\u{00A0}', '\u{202F}', '\u{2007}']) {
        return s.to_string();
    }
    s.chars()
        .map(|c| match c {
            '\u{00A0}' | '\u{202F}' | '\u{2007}' => ' ',
            other => other,
        })
        .collect()
}

/// Một từ / âm tiết kèm mốc thời gian riêng (LRC nâng cao, TTML hoặc NetEase YRC).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LyricWord {
    pub time_s: f64,
    pub duration_s: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_s: f64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricWord>,
}

impl LyricLine {
    pub fn new(time_s: f64, text: impl Into<String>) -> Self {
        Self {
            time_s,
            text: text.into(),
            translation: None,
            words: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    pub lines: Vec<LyricLine>,
    /// `true` khi các dòng có dấu thời gian thật.
    #[serde(default)]
    pub synced: bool,
    /// `true` sau khi đã dịch chuyển theo phân đoạn `music_offtopic` của
    /// SponsorBlock để tránh dịch chuyển kép.
    #[serde(default)]
    pub mv_shifted: bool,
}

impl Lyrics {
    /// Có ít nhất một câu hát chứa mốc thời gian chi tiết đến từng từ / âm tiết.
    pub fn is_word_synced(&self) -> bool {
        self.synced && self.lines.iter().any(|l| !l.words.is_empty())
    }
    /// Lời bài hát không đồng bộ từ văn bản thuần (mỗi dòng một hàng, tất cả tại t=0).
    pub fn plain(text: &str) -> Lyrics {
        let norm = normalize_lyric_spaces(text);
        let lines = norm.lines().map(|l| LyricLine::new(0.0, l.trim())).collect();
        Lyrics {
            lines,
            synced: false,
            mv_shifted: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|l| l.text.trim().is_empty())
    }

    /// Số dòng có nội dung chữ (dòng trống ngắt đoạn không tính).
    pub fn text_lines(&self) -> usize {
        self.lines.iter().filter(|l| !l.text.trim().is_empty()).count()
    }

    /// Chỉ số dòng đang hiển thị ở giây `t`: dòng cuối cùng có thời gian
    /// `<= t`. Trả về `None` trước dòng đầu tiên hoặc với lời không đồng bộ.
    pub fn line_index_at(&self, t: f64) -> Option<usize> {
        if !self.synced || self.lines.is_empty() {
            return None;
        }
        let idx = self.lines.partition_point(|l| l.time_s <= t);
        if idx == 0 {
            None
        } else {
            Some(idx - 1)
        }
    }

    /// Thời điểm bắt đầu của dòng kế tiếp sau giây `t` (dùng cho lập lịch
    /// đánh thức hạt nhân 0% CPU giữa hai câu hát).
    pub fn next_change_after(&self, t: f64) -> Option<f64> {
        if !self.synced || self.lines.is_empty() {
            return None;
        }
        let idx = self.lines.partition_point(|l| l.time_s <= t);
        self.lines.get(idx).map(|l| l.time_s)
    }

    /// Tiến độ 0..=1 trong dòng `i` ở thời điểm `t` (dùng để cuộn mượt).
    pub fn line_progress(&self, i: usize, t: f64) -> f32 {
        let Some(line) = self.lines.get(i) else { return 0.0 };
        let next = self.lines.get(i + 1).map(|l| l.time_s).unwrap_or(line.time_s + 4.0);
        let span = (next - line.time_s).max(0.05);
        ((t - line.time_s) / span).clamp(0.0, 1.0) as f32
    }

    /// Ghép bản dịch song ngữ (`tlyric` dạng LRC) vào các dòng có mốc thời
    /// gian sát nhau nhất trong phạm vi `±0.25s`.
    pub fn merge_translation(&mut self, tlyric: &str) {
        if !self.synced || tlyric.trim().is_empty() {
            return;
        }
        let trans = parse_lrc(tlyric);
        if !trans.synced || trans.lines.is_empty() {
            return;
        }
        for line in &mut self.lines {
            if line.text.trim().is_empty() {
                continue;
            }
            let best = trans
                .lines
                .iter()
                .filter(|tl| !tl.text.trim().is_empty() && !is_credit_line(&tl.text))
                .map(|tl| ((tl.time_s - line.time_s).abs(), tl))
                .filter(|(d, _)| *d <= 0.25)
                .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((_, tl)) = best {
                if tl.text.trim() != line.text.trim() {
                    line.translation = Some(tl.text.trim().to_string());
                }
            }
        }
    }

    /// Chèn dòng rỗng khi khoảng lặng giữa lúc kết thúc câu hát hiện tại và
    /// câu kế tiếp lớn hơn 5 giây, để pill trên Notch đóng tự thu gọn trong
    /// đoạn giang tấu thay vì giữ mãi câu cũ.
    pub fn insert_instrumental_breaks(&mut self) {
        if !self.synced || self.lines.len() < 2 {
            return;
        }
        let mut out = Vec::with_capacity(self.lines.len() + 4);
        let len = self.lines.len();
        for i in 0..len {
            let cur = self.lines[i].clone();
            let cur_empty = cur.text.trim().is_empty();
            let end_s = if let Some(last) = cur.words.last() {
                last.time_s + last.duration_s.max(0.2)
            } else {
                let est = (cur.text.chars().count() as f64 * 0.085 + 1.8).clamp(2.5, 6.5);
                cur.time_s + est
            };
            out.push(cur);
            if !cur_empty && i + 1 < len {
                let next = &self.lines[i + 1];
                if !next.text.trim().is_empty() && next.time_s - end_s > 5.0 && end_s < next.time_s - 0.5 {
                    out.push(LyricLine::new(end_s, ""));
                }
            }
        }
        self.lines = out;
    }

    /// Co giãn toàn bộ dấu thời gian theo tỷ lệ `ratio` (Slowed / Sped Up /
    /// Nightcore / Daycore).
    pub fn scale_timing(&mut self, ratio: f64) {
        if !self.synced || !ratio.is_finite() || ratio <= 0.0 {
            return;
        }
        for line in &mut self.lines {
            line.time_s = (line.time_s * ratio).max(0.0);
            for w in &mut line.words {
                w.time_s = (w.time_s * ratio).max(0.0);
                w.duration_s = (w.duration_s * ratio).max(0.0);
            }
        }
    }

    /// Dịch chuyển dấu thời gian studio theo phân đoạn `music_offtopic` của
    /// SponsorBlock đúng một lần duy nhất (chống dịch chuyển kép).
    pub fn apply_offtopic_segments(&mut self, segments: &[(f64, f64)]) {
        if !self.synced || self.mv_shifted || segments.is_empty() {
            return;
        }
        self.mv_shifted = true;
        for line in &mut self.lines {
            line.time_s = sponsorblock::shift_studio_time(line.time_s, segments);
            for w in &mut line.words {
                w.time_s = sponsorblock::shift_studio_time(w.time_s, segments);
            }
        }
    }
}

/// Kiểm tra dòng metadata/credit rác (tác giả, phối khí, liên kết web).
fn is_credit_line(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let lc = t.to_lowercase();
    if lc.starts_with("http://") || lc.starts_with("https://") {
        return true;
    }
    for prefix in [
        "作词",
        "作曲",
        "编曲",
        "制作人",
        "混音",
        "母带",
        "和声",
        "录音",
        "监制",
        "出品",
        "lyrics by",
        "composed by",
        "arranged by",
        "produced by",
        "written by",
        "mixed by",
        "mastered by",
    ] {
        if lc.starts_with(prefix) {
            return true;
        }
    }
    false
}

/// Tách các dòng LRC bị dính liền không có ký tự xuống dòng:
/// `[00:01.00]Câu 1[00:04.50]Câu 2` → hai dòng riêng.
/// Giữ nguyên nhiều thẻ thời gian liên tiếp đầu dòng như `[00:05.50][00:20.00]repeat`.
fn split_inline_lrc_lines(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut saw_text = false;

    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(rel_end) = raw[i + 1..].find(']') {
                let inner = &raw[i + 1..i + 1 + rel_end];
                if parse_stamp(inner).is_some() {
                    if saw_text {
                        let seg = raw[start..i].trim_end();
                        if !seg.is_empty() {
                            out.push(seg);
                        }
                        start = i;
                        saw_text = false;
                    }
                    i += rel_end + 2;
                    continue;
                }
                i += rel_end + 2;
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            saw_text = true;
        }
        i += ch.len_utf8();
    }
    let tail = raw[start..].trim_end();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Phân tích văn bản LRC. Các dòng không có dấu thời gian sẽ bị bỏ qua khi có
/// ít nhất một dòng có dấu thời gian; nếu không, toàn bộ được xem là lời thuần.
pub fn parse_lrc(src: &str) -> Lyrics {
    let mut offset_ms: f64 = 0.0;
    let mut out: Vec<LyricLine> = Vec::new();
    let mut plain_rows: Vec<String> = Vec::new();

    for orig_raw in src.lines() {
        let trimmed_raw = orig_raw.trim_start_matches('\u{feff}').trim();
        for piece in split_inline_lrc_lines(trimmed_raw) {
            let mut rest = piece.trim();
            let mut stamps: Vec<f64> = Vec::new();
            let mut is_tag = false;
            while let Some(stripped) = rest.strip_prefix('[') {
                let Some(end) = stripped.find(']') else { break };
                let inner = &stripped[..end];
                if let Some(t) = parse_stamp(inner) {
                    stamps.push(t);
                } else if let Some((key, val)) = inner.split_once(':') {
                    is_tag = true;
                    if key.trim().eq_ignore_ascii_case("offset") {
                        offset_ms = val.trim().parse::<f64>().unwrap_or(0.0);
                    }
                } else {
                    break;
                }
                rest = stripped[end + 1..].trim_start();
            }
            if stamps.is_empty() {
                if !is_tag && !rest.is_empty() && !is_credit_line(rest) {
                    plain_rows.push(rest.to_string());
                }
                continue;
            }
            let (text, words) = parse_enhanced_words(&normalize_lyric_spaces(rest), stamps[0]);
            let clean = text.trim().to_string();
            if is_credit_line(&clean) {
                continue;
            }
            for &t in &stamps {
                let line_words = if stamps.len() == 1 { words.clone() } else { Vec::new() };
                out.push(LyricLine {
                    time_s: t,
                    text: clean.clone(),
                    translation: None,
                    words: line_words,
                });
            }
        }
    }

    if out.is_empty() {
        return Lyrics::plain(&plain_rows.join("\n"));
    }
    // Offset dương nghĩa là lời hiện sớm hơn (quy ước LRC).
    let shift = offset_ms / 1000.0;
    for l in &mut out {
        l.time_s = (l.time_s - shift).max(0.0);
        for w in &mut l.words {
            w.time_s = (w.time_s - shift).max(0.0);
        }
    }
    out.sort_by(|a, b| a.time_s.partial_cmp(&b.time_s).unwrap_or(std::cmp::Ordering::Equal));
    Lyrics {
        lines: out,
        synced: true,
        mv_shifted: false,
    }
}

/// Bỏ dấu nháy YAML (`'...'` với `''` → `'`, hoặc `"..."` với escape cơ bản)
/// và giữ nguyên khoảng trắng bên trong chuỗi có nháy (vd. `'Uh, '`).
fn unquote_yaml_scalar(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return t[1..t.len() - 1].replace("''", "'");
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let mut out = String::with_capacity(t.len() - 2);
        let mut chars = t[1..t.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    t.to_string()
}

/// Phân tích định dạng YAML `lyricsfile` (v1.0) của LRCLIB có dấu thời gian từng từ.
pub fn parse_lyricsfile(src: &str) -> Lyrics {
    struct RawLine {
        text: String,
        start_ms: Option<f64>,
        end_ms: Option<f64>,
        words: Vec<(String, Option<f64>, Option<f64>)>,
    }

    let flush_line = |raw: Option<RawLine>, out: &mut Vec<LyricLine>| {
        let Some(rl) = raw else { return };
        let Some(start_ms) = rl.start_ms else { return };
        if rl.text.trim().is_empty() {
            return;
        }
        let valid_words: Vec<(String, f64, Option<f64>)> = rl.words.into_iter().filter_map(|(t, s, e)| s.map(|sm| (t, sm, e))).collect();
        let mut words = Vec::with_capacity(valid_words.len());
        for (i, (w_text, w_start_ms, w_end_ms)) in valid_words.iter().enumerate() {
            let dur_ms = if let Some(end) = *w_end_ms {
                (end - *w_start_ms).max(0.0)
            } else if let Some((_, next_start, _)) = valid_words.get(i + 1) {
                (*next_start - *w_start_ms).max(0.0)
            } else if let Some(line_end) = rl.end_ms {
                (line_end - *w_start_ms).max(0.0)
            } else {
                250.0
            };
            words.push(LyricWord {
                time_s: (*w_start_ms / 1000.0).max(0.0),
                duration_s: dur_ms / 1000.0,
                text: w_text.clone(),
            });
        }
        out.push(LyricLine {
            time_s: (start_ms / 1000.0).max(0.0),
            text: rl.text,
            translation: None,
            words,
        });
    };

    let mut out: Vec<LyricLine> = Vec::new();
    let mut in_lines = false;
    let mut line_indent: Option<usize> = None;
    let mut in_words = false;
    let mut word_indent: Option<usize> = None;
    let mut cur: Option<RawLine> = None;

    for raw in src.lines() {
        let cleaned = raw.trim_start_matches('\u{feff}');
        let trimmed = cleaned.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = cleaned.bytes().take_while(|&b| b == b' ').count();

        if !in_lines {
            if indent == 0 && trimmed == "lines:" {
                in_lines = true;
            }
            continue;
        }

        // Gặp khóa top-level mới: kết thúc mục `lines:`.
        if indent == 0 && !trimmed.starts_with('-') {
            break;
        }

        let is_new_line_item = trimmed.starts_with("- ")
            && match line_indent {
                None => true,
                Some(li) => indent == li,
            };
        if is_new_line_item {
            if line_indent.is_none() {
                line_indent = Some(indent);
            }
            in_words = false;
            word_indent = None;
            flush_line(cur.take(), &mut out);
            let mut rl = RawLine {
                text: String::new(),
                start_ms: None,
                end_ms: None,
                words: Vec::new(),
            };
            let rest = trimmed[2..].trim();
            if let Some(v) = rest.strip_prefix("text:") {
                rl.text = unquote_yaml_scalar(v);
            } else if let Some(v) = rest.strip_prefix("start_ms:") {
                rl.start_ms = v.trim().parse::<f64>().ok();
            } else if let Some(v) = rest.strip_prefix("end_ms:") {
                rl.end_ms = v.trim().parse::<f64>().ok();
            }
            cur = Some(rl);
            continue;
        }

        let Some(rl) = cur.as_mut() else { continue };

        if in_words {
            let is_new_word = trimmed.starts_with("- ")
                && match word_indent {
                    None => true,
                    Some(wi) => indent == wi,
                };
            if is_new_word {
                if word_indent.is_none() {
                    word_indent = Some(indent);
                }
                let mut w = (String::new(), None, None);
                let rest = trimmed[2..].trim();
                if let Some(v) = rest.strip_prefix("text:") {
                    w.0 = unquote_yaml_scalar(v);
                } else if let Some(v) = rest.strip_prefix("start_ms:") {
                    w.1 = v.trim().parse::<f64>().ok();
                } else if let Some(v) = rest.strip_prefix("end_ms:") {
                    w.2 = v.trim().parse::<f64>().ok();
                }
                rl.words.push(w);
                continue;
            }
            if let Some(wi) = word_indent {
                if indent > wi {
                    if let Some(w) = rl.words.last_mut() {
                        if let Some(v) = trimmed.strip_prefix("text:") {
                            w.0 = unquote_yaml_scalar(v);
                        } else if let Some(v) = trimmed.strip_prefix("start_ms:") {
                            w.1 = v.trim().parse::<f64>().ok();
                        } else if let Some(v) = trimmed.strip_prefix("end_ms:") {
                            w.2 = v.trim().parse::<f64>().ok();
                        }
                    }
                    continue;
                }
            }
            in_words = false;
            word_indent = None;
        }

        if trimmed == "words:" {
            in_words = true;
            word_indent = None;
        } else if let Some(v) = trimmed.strip_prefix("text:") {
            rl.text = unquote_yaml_scalar(v);
        } else if let Some(v) = trimmed.strip_prefix("start_ms:") {
            rl.start_ms = v.trim().parse::<f64>().ok();
        } else if let Some(v) = trimmed.strip_prefix("end_ms:") {
            rl.end_ms = v.trim().parse::<f64>().ok();
        }
    }

    flush_line(cur.take(), &mut out);
    out.sort_by(|a, b| a.time_s.total_cmp(&b.time_s));
    let synced = !out.is_empty();
    Lyrics {
        lines: out,
        synced,
        mv_shifted: false,
    }
}

/// Phân tích định dạng NetEase YRC: `[line_start_ms,line_dur_ms](w_start_ms,w_dur_ms,0)word...`
pub fn parse_yrc(src: &str) -> Lyrics {
    let norm = normalize_lyric_spaces(src);
    let mut out: Vec<LyricLine> = Vec::new();
    for raw in norm.lines() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('{') {
            continue;
        }
        let Some(rest) = line.strip_prefix('[') else { continue };
        let Some(bracket_end) = rest.find(']') else { continue };
        let header = &rest[..bracket_end];
        let mut hparts = header.split(',');
        let Some(start_ms) = hparts.next().and_then(|s| s.trim().parse::<f64>().ok()) else {
            continue;
        };
        let Some(line_dur_ms) = hparts.next().and_then(|s| s.trim().parse::<f64>().ok()) else {
            continue;
        };
        let body = &rest[bracket_end + 1..];
        let mut words: Vec<LyricWord> = Vec::new();
        let mut text = String::new();
        let mut cursor = body;
        while let Some(open) = cursor.find('(') {
            let prefix = &cursor[..open];
            if !prefix.is_empty() {
                text.push_str(prefix);
            }
            let after_open = &cursor[open + 1..];
            let Some(close) = after_open.find(')') else {
                text.push_str(&cursor[open..]);
                cursor = "";
                break;
            };
            let meta = &after_open[..close];
            let mut mp = meta.split(',');
            let w_start = mp.next().and_then(|s| s.trim().parse::<f64>().ok());
            let w_dur = mp.next().and_then(|s| s.trim().parse::<f64>().ok());
            let after_close = &after_open[close + 1..];
            let next_open = after_close.find('(').unwrap_or(after_close.len());
            let token = &after_close[..next_open];
            if let (Some(ws), Some(wd)) = (w_start, w_dur) {
                if !token.is_empty() {
                    words.push(LyricWord {
                        time_s: (ws / 1000.0).max(0.0),
                        duration_s: (wd / 1000.0).max(0.0),
                        text: token.to_string(),
                    });
                }
            }
            text.push_str(token);
            cursor = &after_close[next_open..];
        }
        if !cursor.is_empty() {
            text.push_str(cursor);
        }
        let clean = text.trim().to_string();
        if clean.is_empty() || is_credit_line(&clean) {
            continue;
        }
        let time_s = (start_ms / 1000.0).max(0.0);
        if words.is_empty() && line_dur_ms > 0.0 {
            words.push(LyricWord {
                time_s,
                duration_s: line_dur_ms / 1000.0,
                text: clean.clone(),
            });
        }
        out.push(LyricLine {
            time_s,
            text: clean,
            translation: None,
            words,
        });
    }
    out.sort_by(|a, b| a.time_s.partial_cmp(&b.time_s).unwrap_or(std::cmp::Ordering::Equal));
    Lyrics {
        synced: !out.is_empty(),
        lines: out,
        mv_shifted: false,
    }
}

/// `mm:ss`, `mm:ss.xx`, `mm:ss.xxx`, `mm:ss:xx` → giây.
fn parse_stamp(s: &str) -> Option<f64> {
    let s = s.trim();
    let (min, rest) = s.split_once(':')?;
    let min: u32 = min.trim().parse().ok()?;
    let (sec, frac) = match rest.find(['.', ':']) {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    if sec.is_empty() || !sec.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sec: u32 = sec.parse().ok()?;
    let frac_s = match frac {
        Some(f) if !f.is_empty() => {
            if !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let v: f64 = f.parse().ok()?;
            v / 10f64.powi(f.len() as i32)
        }
        _ => 0.0,
    };
    Some(min as f64 * 60.0 + sec as f64 + frac_s)
}

/// Tách dấu thời gian theo từ của LRC nâng cao như `<00:12.34>`, trả về
/// `(văn bản sạch, danh sách từ có mốc thời gian)`.
fn parse_enhanced_words(s: &str, line_start_s: f64) -> (String, Vec<LyricWord>) {
    let mut out = String::with_capacity(s.len());
    let mut words: Vec<LyricWord> = Vec::new();
    let mut chars = s.chars().peekable();
    let mut current_t = line_start_s;
    let mut saw_stamp = false;
    let mut seg = String::new();

    while let Some(c) = chars.next() {
        if c == '<' {
            let mut buf = String::new();
            let mut closed = false;
            for d in chars.by_ref() {
                if d == '>' {
                    closed = true;
                    break;
                }
                buf.push(d);
            }
            if closed {
                if let Some(t) = parse_stamp(&buf) {
                    if !seg.is_empty() {
                        if saw_stamp || !out.is_empty() {
                            words.push(LyricWord {
                                time_s: current_t,
                                duration_s: (t - current_t).max(0.05),
                                text: seg.clone(),
                            });
                        } else {
                            words.push(LyricWord {
                                time_s: line_start_s,
                                duration_s: (t - line_start_s).max(0.05),
                                text: seg.clone(),
                            });
                        }
                        out.push_str(&seg);
                        seg.clear();
                    }
                    current_t = t;
                    saw_stamp = true;
                    continue;
                }
            }
            seg.push('<');
            seg.push_str(&buf);
            if closed {
                seg.push('>');
            }
        } else {
            seg.push(c);
        }
    }
    if !seg.is_empty() {
        out.push_str(&seg);
        if saw_stamp {
            words.push(LyricWord {
                time_s: current_t,
                duration_s: 0.4,
                text: seg,
            });
        }
    }
    if !saw_stamp {
        words.clear();
    }
    (out, words)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[ti:Test]\n[ar:Nobody]\n[00:01.00]first line\n[00:05.50][00:20.00]repeat line\n[00:10.250]third <00:10.50>word <00:11.00>timed\n[00:15:00]colon fraction\nno stamp here\n";

    #[test]
    fn parses_multiple_formats() {
        let l = parse_lrc(SAMPLE);
        assert!(l.synced);
        let times: Vec<f64> = l.lines.iter().map(|x| x.time_s).collect();
        assert_eq!(times, vec![1.0, 5.5, 10.25, 15.0, 20.0]);
        assert_eq!(l.lines[2].text, "third word timed");
        assert_eq!(l.lines[2].words.len(), 3);
        assert!((l.lines[2].words[1].time_s - 10.5).abs() < 1e-9);
        assert_eq!(l.lines[1].text, "repeat line");
        assert_eq!(l.lines[4].text, "repeat line");
    }

    #[test]
    fn splits_inline_lrc_without_newlines() {
        let src = "[00:01.00]first line[00:04.50]second line[00:08.00]third line";
        let l = parse_lrc(src);
        assert!(l.synced);
        assert_eq!(l.lines.len(), 3);
        assert_eq!(l.lines[0].text, "first line");
        assert_eq!(l.lines[1].text, "second line");
        assert_eq!(l.lines[2].text, "third line");
    }

    #[test]
    fn parses_yrc_and_merges_bilingual_translation() {
        let yrc = "{\"t\":0}\n[1000,2500](1000,500,0)你(1500,500,0)好(2000,1000,0)世界\n[4000,2000](4000,1000,0)再(5000,1000,0)见";
        let mut l = parse_yrc(yrc);
        assert!(l.synced);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].text, "你好世界");
        assert_eq!(l.lines[0].words.len(), 3);
        assert!((l.lines[0].words[1].time_s - 1.5).abs() < 1e-9);

        let tlyric = "[00:01.05]Hello world\n[00:04.00]Goodbye";
        l.merge_translation(tlyric);
        assert_eq!(l.lines[0].translation.as_deref(), Some("Hello world"));
        assert_eq!(l.lines[1].translation.as_deref(), Some("Goodbye"));
    }

    #[test]
    fn filters_credits_and_inserts_instrumental_breaks() {
        let src = "[00:00.00]作词: Somebody\n[00:01.00]Lyrics by Nobody\n[00:02.00]short\n[00:15.00]after solo\n[00:18.00]next";
        let mut l = parse_lrc(src);
        assert_eq!(l.lines.len(), 3);
        l.insert_instrumental_breaks();
        assert_eq!(l.lines.len(), 4);
        assert_eq!(l.lines[1].text, "");
        assert!(l.lines[1].time_s > 2.0 && l.lines[1].time_s < 10.0);
        assert_eq!(l.next_change_after(2.0), Some(l.lines[1].time_s));
    }

    #[test]
    fn scale_and_offtopic_shift_are_guarded() {
        let mut l = parse_lrc("[00:10.00]one\n[00:20.00]two");
        l.scale_timing(1.25);
        assert!((l.lines[0].time_s - 12.5).abs() < 1e-9);
        assert!((l.lines[1].time_s - 25.0).abs() < 1e-9);

        let segs = vec![(0.0, 10.0)];
        l.apply_offtopic_segments(&segs);
        l.apply_offtopic_segments(&segs); // không dịch chuyển kép
        assert!((l.lines[0].time_s - 22.5).abs() < 1e-9);
    }

    #[test]
    fn index_lookup() {
        let l = parse_lrc(SAMPLE);
        assert_eq!(l.line_index_at(0.5), None);
        assert_eq!(l.line_index_at(1.0), Some(0));
        assert_eq!(l.line_index_at(7.0), Some(1));
        assert_eq!(l.line_index_at(999.0), Some(4));
        let p = l.line_progress(0, 3.25);
        assert!((p - 0.5).abs() < 1e-6);
    }

    #[test]
    fn offset_applies() {
        let l = parse_lrc("[offset:+500]\n[00:02.00]a\n");
        assert!((l.lines[0].time_s - 1.5).abs() < 1e-9);
    }

    #[test]
    fn plain_text_fallback() {
        let l = parse_lrc("hello\nworld\n");
        assert!(!l.synced);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.line_index_at(5.0), None);
    }

    #[test]
    fn rejects_bad_stamps() {
        assert_eq!(parse_stamp("ab:cd"), None);
        assert_eq!(parse_stamp("01:2x"), None);
        assert_eq!(parse_stamp("01:02"), Some(62.0));
    }

    #[test]
    fn keeps_non_timing_angle_brackets() {
        assert_eq!(parse_enhanced_words("a <b> c", 0.0).0, "a <b> c");
    }

    #[test]
    fn parses_lrclib_lyricsfile_with_word_timings() {
        let yaml = "\
version: '1.0'
metadata:
  title: SUPERCAR
lines:
- text: 'Uh, it''s lit'
  start_ms: 1730
  end_ms: 3588
  words:
  - text: 'Uh, '
    start_ms: 1730
  - text: 'it''s '
    start_ms: 2243
    end_ms: 2600
  - text: lit
    start_ms: 3000
- text: \"Next line\"
  start_ms: 5000
  words:
  - text: \"Next \"
    start_ms: 5000
  - text: line
    start_ms: 5400
";
        let l = parse_lyricsfile(yaml);
        assert!(l.synced);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].text, "Uh, it's lit");
        assert!((l.lines[0].time_s - 1.73).abs() < 1e-9);
        assert_eq!(l.lines[0].words.len(), 3);
        assert_eq!(l.lines[0].words[0].text, "Uh, ");
        assert!((l.lines[0].words[0].duration_s - 0.513).abs() < 1e-6);
        assert_eq!(l.lines[0].words[1].text, "it's ");
        assert!((l.lines[0].words[1].duration_s - 0.357).abs() < 1e-6);
        assert_eq!(l.lines[0].words[2].text, "lit");
        assert!((l.lines[0].words[2].duration_s - 0.588).abs() < 1e-6);
        assert_eq!(l.lines[1].text, "Next line");
        assert!((l.lines[1].words[1].duration_s - 0.25).abs() < 1e-6);
    }
}
