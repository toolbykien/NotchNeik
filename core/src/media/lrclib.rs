//! Dựng yêu cầu và phân tích phản hồi LRCLIB (https://lrclib.net).
//!
//! LRCLIB là cơ sở dữ liệu lời bài hát miễn phí, mở với API công khai (không
//! cần khóa; chỉ yêu cầu User-Agent mô tả rõ). Phần HTTP nằm ở crate Windows;
//! mô-đun này chỉ dựng URL, làm sạch siêu dữ liệu media lộn xộn và chọn bản ghi
//! khớp nhất.

use crate::lrc::parse_lrc;
use crate::urlenc::with_query;
use serde::{Deserialize, Serialize};

pub const API_BASE: &str = "https://lrclib.net/api";

/// Lời bài hát ít dòng chữ hơn ngưỡng này chỉ là bản cụt (một tiêu đề, một
/// ký tự "♪" đơn lẻ), không phải lời để hiển thị.
pub const MIN_LINES: usize = 4;

/// Lời đồng bộ chỉ khớp đúng khi bản ghi có thời lượng xấp xỉ bài đang phát;
/// MV có đoạn mở đầu hoặc bản radio edit nếu không sẽ sáng sai dòng.
pub const MAX_SYNC_DRIFT_S: f64 = 15.0;

/// Độ lệch thời lượng tối đa (giây) khi đối sánh ứng viên ở tốc độ thường.
pub const MAX_DURATION_DIFF_S: f64 = 25.0;

/// Ngưỡng trùng lặp từ trong tiêu đề tối thiểu để tránh khớp nhầm bài hát.
pub const MIN_TITLE_OVERLAP: f64 = 0.60;

/// Biến thể tốc độ phát lại được nhận diện từ tiêu đề gốc.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpeedVariant {
    #[default]
    Normal,
    Slowed,
    SpedUp,
}

/// Phát hiện phiên bản `Slowed` / `Daycore` hoặc `Sped Up` / `Nightcore` từ
/// tiêu đề gốc trước khi làm sạch tạp âm.
pub fn detect_speed_variant(raw_title: &str) -> SpeedVariant {
    let f = fold(raw_title);
    if f.contains("slowed") || f.contains("daycore") {
        SpeedVariant::Slowed
    } else if f.contains("sped up") || f.contains("speed up") || f.contains("nightcore") {
        SpeedVariant::SpedUp
    } else {
        SpeedVariant::Normal
    }
}

/// Tính tỷ lệ co giãn thời gian LRC cho bản `Slowed` / `SpedUp` khi biết thời
/// lượng bản studio gốc và thời lượng đang phát.
pub fn speed_scale_ratio(variant: SpeedVariant, studio_s: Option<f64>, playing_s: u32) -> Option<f64> {
    let studio = studio_s.filter(|d| d.is_finite() && *d > 10.0)?;
    if playing_s <= 10 || variant == SpeedVariant::Normal {
        return None;
    }
    let ratio = playing_s as f64 / studio;
    match variant {
        SpeedVariant::Slowed if (1.04..=1.50).contains(&ratio) => Some(ratio),
        SpeedVariant::SpedUp if (0.62..=0.96).contains(&ratio) => Some(ratio),
        _ => None,
    }
}

/// Tỷ lệ trùng lặp từ (0..=1) giữa hai tiêu đề đã chuẩn hóa (`fold`).
pub fn title_token_overlap(want: &str, cand: &str) -> f64 {
    if want.is_empty() || cand.is_empty() {
        return 0.0;
    }
    if want == cand {
        return 1.0;
    }
    let w: Vec<&str> = want.split_whitespace().collect();
    let c: Vec<&str> = cand.split_whitespace().collect();
    let denom = w.len().max(c.len());
    if denom == 0 {
        return 0.0;
    }
    let shared = w.iter().filter(|tok| c.contains(tok)).count();
    shared as f64 / denom as f64
}

/// Điểm [`match_score`] thấp nhất để được coi là cùng một bài hát.
pub const MIN_SCORE: i32 = 40;

/// Dấu phân cách giữa nghệ sĩ và tên bài trong tiêu đề video: gạch nối, en dash, em dash.
const SEPARATORS: [&str; 3] = [" - ", " \u{2013} ", " \u{2014} "];

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TrackQuery {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Số giây nguyên; 0 khi không rõ.
    pub duration_s: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LrclibRecord {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub track_name: String,
    #[serde(default)]
    pub artist_name: String,
    #[serde(default)]
    pub album_name: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub instrumental: bool,
    #[serde(default)]
    pub plain_lyrics: Option<String>,
    #[serde(default)]
    pub synced_lyrics: Option<String>,
    #[serde(default)]
    pub has_word_sync: bool,
    #[serde(default)]
    pub lyricsfile: Option<String>,
}

impl LrclibRecord {
    pub fn has_synced(&self) -> bool {
        self.synced_lyrics.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.lyricsfile.as_deref().is_some_and(|s| !s.trim().is_empty())
    }
    pub fn has_plain(&self) -> bool {
        self.plain_lyrics.as_deref().is_some_and(|s| !s.trim().is_empty())
    }
    /// Lời đồng bộ có ít nhất [`MIN_LINES`] dòng chữ gắn thời gian.
    pub fn has_full_synced(&self) -> bool {
        self.lyricsfile.as_deref().is_some_and(|s| {
            let l = crate::lrc::parse_lyricsfile(s);
            l.synced && l.text_lines() >= MIN_LINES
        }) || self.synced_lyrics.as_deref().is_some_and(|s| {
            let l = parse_lrc(s);
            l.synced && l.text_lines() >= MIN_LINES
        })
    }
    /// Bản ghi có dấu thời gian theo từng từ (`hasWordSync`, `lyricsfile`, hoặc enhanced LRC).
    pub fn is_word_synced(&self) -> bool {
        self.has_word_sync
            || self
                .lyricsfile
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty() && crate::lrc::parse_lyricsfile(s).lines.iter().any(|l| !l.words.is_empty()))
            || self
                .synced_lyrics
                .as_deref()
                .is_some_and(|s| parse_lrc(s).lines.iter().any(|l| !l.words.is_empty()))
    }
    /// Lời thuần có ít nhất [`MIN_LINES`] dòng chữ.
    pub fn has_full_plain(&self) -> bool {
        self.plain_lyrics
            .as_deref()
            .is_some_and(|s| s.lines().filter(|l| !l.trim().is_empty()).count() >= MIN_LINES)
    }
}

/// Kiểm tra lời đồng bộ cho bản ghi dài `record_s` giây có khớp với bài đang
/// phát dài `playing_s` giây không. Thời lượng không rõ sẽ cho qua.
pub fn timing_fits(record_s: Option<f64>, playing_s: u32) -> bool {
    match record_s {
        Some(d) if d > 0.0 && playing_s > 0 => (d - playing_s as f64).abs() <= MAX_SYNC_DRIFT_S,
        _ => true,
    }
}

/// `/api/get` — khớp chính xác theo chữ ký (tên bài, nghệ sĩ, album, thời lượng ±2 giây).
pub fn get_url(q: &TrackQuery) -> String {
    let dur = if q.duration_s > 0 {
        q.duration_s.to_string()
    } else {
        String::new()
    };
    with_query(
        &format!("{API_BASE}/get"),
        &[
            ("track_name", &q.title),
            ("artist_name", &q.artist),
            ("album_name", &q.album),
            ("duration", &dur),
        ],
    )
}

/// `/api/search` — dự phòng tìm mờ theo tên bài + nghệ sĩ.
pub fn search_url(q: &TrackQuery) -> String {
    with_query(
        &format!("{API_BASE}/search"),
        &[("track_name", &q.title), ("artist_name", &q.artist)],
    )
}

pub fn parse_get(json: &str) -> Result<LrclibRecord, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

pub fn parse_search(json: &str) -> Result<Vec<LrclibRecord>, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

/// Chọn kết quả tìm kiếm tốt nhất: ưu tiên lời đồng bộ, thời lượng sát và tên
/// bài/nghệ sĩ sau chuẩn hóa khớp nhau. Bản cụt (xem [`MIN_LINES`]) không bao giờ thắng.
pub fn best_match<'a>(records: &'a [LrclibRecord], q: &TrackQuery) -> Option<&'a LrclibRecord> {
    best_of(records.iter(), q, SpeedVariant::Normal)
}

/// Tương tự [`best_match`] nhưng hỗ trợ biến thể tốc độ `Slowed` / `SpedUp`.
pub fn best_match_variant<'a>(records: &'a [LrclibRecord], q: &TrackQuery, variant: SpeedVariant) -> Option<&'a LrclibRecord> {
    best_of(records.iter(), q, variant)
}

/// Giống [`best_match`] cho trường hợp tìm chỉ bằng tên bài: chỉ tính các kết
/// quả có ghi nhận một trong các nghệ sĩ của truy vấn, để bài trùng tên của
/// người khác không bao giờ thắng (D119).
pub fn best_title_match<'a>(records: &'a [LrclibRecord], q: &TrackQuery) -> Option<&'a LrclibRecord> {
    best_of(
        records.iter().filter(|r| shares_artist(&q.artist, &r.artist_name)),
        q,
        SpeedVariant::Normal,
    )
}

/// Tương tự [`best_title_match`] nhưng hỗ trợ biến thể tốc độ.
pub fn best_title_match_variant<'a>(records: &'a [LrclibRecord], q: &TrackQuery, variant: SpeedVariant) -> Option<&'a LrclibRecord> {
    best_of(records.iter().filter(|r| shares_artist(&q.artist, &r.artist_name)), q, variant)
}

fn best_of<'a>(records: impl Iterator<Item = &'a LrclibRecord>, q: &TrackQuery, variant: SpeedVariant) -> Option<&'a LrclibRecord> {
    // Truy vấn chỉ chuẩn hóa một lần; lời bài hát của mỗi ứng viên chỉ đọc
    // khi tên bài khớp, và chỉ đọc một lần (O44).
    let want = Wanted::new(q);
    records
        .filter_map(|r| {
            let base = want.score_with_variant(&r.track_name, &r.artist_name, r.duration, variant)?;
            let synced = r.has_full_synced();
            if !(synced || r.has_full_plain() || r.instrumental) {
                return None;
            }
            let word_synced = synced && r.is_word_synced();
            let score = base + if synced { SYNCED_BONUS } else { 0 } + if word_synced { WORD_SYNCED_BONUS } else { 0 };
            let neg_diff_ms = match (q.duration_s, r.duration) {
                (p, Some(d)) if p > 0 && d.is_finite() && d > 0.0 => -((d - p as f64).abs() * 1000.0).round() as i64,
                _ => i64::MIN,
            };
            let album_rank = want.album_rank(r.album_name.as_deref());
            Some(((score, neg_diff_ms, album_rank), r))
        })
        .max_by_key(|(k, _)| *k)
        .filter(|((s, _, _), _)| *s >= MIN_SCORE)
        .map(|(_, r)| r)
}

/// Mức độ khớp giữa ứng viên và truy vấn; trả về `None` khi tên bài không khớp
/// chút nào. Điểm gồm tên bài, nghệ sĩ, thời lượng và lời đồng bộ; đối chiếu
/// với [`MIN_SCORE`].
pub fn match_score(q: &TrackQuery, title: &str, artist: &str, duration_s: Option<f64>, synced: bool) -> Option<i32> {
    Wanted::new(q)
        .score_with_variant(title, artist, duration_s, SpeedVariant::Normal)
        .map(|s| s + if synced { SYNCED_BONUS } else { 0 })
}

/// Điểm cộng thêm khi có lời bài hát đồng bộ.
const SYNCED_BONUS: i32 = 20;
/// Điểm cộng thêm khi có đồng bộ từng từ (Word Synced / `lyricsfile`).
const WORD_SYNCED_BONUS: i32 = 15;

/// Truy vấn đã chuẩn hóa sẵn để chấm điểm nhiều ứng viên.
struct Wanted<'q> {
    q: &'q TrackQuery,
    title: String,
    bare_title: Option<String>,
    artist: String,
    album: String,
}

impl<'q> Wanted<'q> {
    fn new(q: &'q TrackQuery) -> Self {
        let title = fold(&q.title);
        let bare_title = title_before_translation(&q.title)
            .map(|s| fold(&s))
            .filter(|s| !s.is_empty() && *s != title);
        Self {
            q,
            title,
            bare_title,
            artist: fold(&q.artist),
            album: fold(&q.album),
        }
    }

    fn album_rank(&self, album: Option<&str>) -> u8 {
        if self.album.is_empty() {
            return 0;
        }
        let Some(raw) = album else { return 0 };
        let cand = fold(raw);
        if cand.is_empty() {
            0
        } else if cand == self.album {
            2
        } else if cand.contains(&self.album) || self.album.contains(&cand) {
            1
        } else {
            0
        }
    }

    /// [`match_score`] chưa cộng điểm lời bài hát đồng bộ.
    fn score_with_variant(&self, title: &str, artist: &str, duration_s: Option<f64>, variant: SpeedVariant) -> Option<i32> {
        let q = self.q;
        let (want_title, want_artist) = (self.title.as_str(), self.artist.as_str());
        let t = fold(title);
        let a = fold(artist);
        let mut score = 0i32;
        if t.is_empty() || want_title.is_empty() {
            return None;
        } else if t == want_title {
            score += 40;
        } else if self.bare_title.as_deref() == Some(t.as_str()) {
            score += 38;
        } else {
            let mut overlap = title_token_overlap(want_title, &t);
            if let Some(ref bare) = self.bare_title {
                overlap = overlap.max(title_token_overlap(bare, &t));
            }
            if overlap >= MIN_TITLE_OVERLAP {
                score += (overlap * 35.0).round() as i32;
            } else {
                return None;
            }
        }
        if !want_artist.is_empty() {
            if a == want_artist {
                score += 30;
            } else if shares_artist(&q.artist, artist) {
                // Một trong các nghệ sĩ được ghi nhận (D119).
                score += 25;
            } else if !a.is_empty() && (a.contains(want_artist) || want_artist.contains(&a)) {
                score += 15;
            }
        }
        if q.duration_s > 0 {
            if let Some(d) = duration_s {
                match variant {
                    SpeedVariant::Normal => {
                        let diff = (d - q.duration_s as f64).abs();
                        if diff > MAX_DURATION_DIFF_S {
                            return None;
                        }
                        if diff <= 2.0 {
                            score += 25;
                        } else if diff <= 6.0 {
                            score += 10;
                        } else if diff > 15.0 {
                            score -= 10;
                        }
                    }
                    _ => {
                        speed_scale_ratio(variant, Some(d), q.duration_s)?;
                        score += 15;
                    }
                }
            }
        }
        Some(score)
    }
}

/// Chuyển chữ thường, bỏ dấu câu và gộp khoảng trắng để so sánh.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_alphanumeric() {
            out.push(c);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim_end().to_string()
}

/// Làm sạch siêu dữ liệu media từ trình phát và trình duyệt để khớp cơ sở dữ
/// liệu: loại bỏ "(Official Video)", "[4K UPGRADE]", "M/V", "[Lyrics]",
/// "[Sub Thai]", "(Lirik dan Terjemahan)", "- Remastered 2011", các hậu tố kênh
/// "VEVO"/" - Topic", và tách tiêu đề "Artist - Title" (hoặc "Title – Artist")
/// khi trình duyệt báo tên kênh làm nghệ sĩ.
pub fn normalize_query(q: &TrackQuery) -> TrackQuery {
    let mut artist = q.artist.trim().to_string();
    let mut title = q.title.trim().to_string();

    for suffix in [" - Topic", "VEVO", "Vevo", " Official"] {
        if let Some(stripped) = artist.strip_suffix(suffix) {
            artist = stripped.trim().to_string();
        }
    }

    // "Artist - Title", "Title – Artist", hoặc "Artist | Title" (phiên YouTube/trình duyệt).
    if let Some((left, right, from_pipe)) = split_title(&title) {
        if artist.is_empty() || names_artist(left, &artist) {
            (artist, title) = (strip_decorations(left), right.to_string());
        } else if is_artist(right, &artist) || (from_pipe && names_artist(right, &artist) && !fold(right).contains("remix")) {
            (artist, title) = (strip_decorations(right), left.to_string());
        }
    }

    let title = clean_title(&title);
    let album = strip_decorations(&q.album);
    TrackQuery {
        title,
        artist,
        album,
        duration_s: q.duration_s,
    }
}

/// Tên bài hát đã bỏ tạp âm tải lên, phần "feat." và dấu ngoặc kép bao quanh.
fn clean_title(s: &str) -> String {
    let mut title = strip_decorations(s);
    // Bỏ phần "feat." khỏi tên bài; khóa LRCLIB thường không chứa nó.
    // Chỉ khớp không phân biệt hoa thường ASCII để chỉ số byte luôn hợp lệ trên
    // chuỗi gốc (`to_lowercase` làm đổi độ dài của vd. "İ" và ký hiệu Kelvin).
    for marker in ["(feat.", "(ft.", "[feat.", "[ft.", "feat.", "ft.", "(with "] {
        if let Some(i) = find_marker(&title, marker) {
            title = title[..i].trim().to_string();
        }
    }
    unquote(&title)
}

/// Nghệ sĩ được ghi nhận đầu tiên ("A, B & C" → "A", "A & B" → "A").
pub fn primary_artist(artist: &str) -> String {
    split_credits(artist)
        .into_iter()
        .next()
        .unwrap_or_else(|| artist.trim().to_string())
}

/// Các từ nối nghệ sĩ: tiếng Anh, từ nối `"y"` của YouTube Music tiếng Tây
/// Ban Nha (vd. `"A y B"`), và `"feat."` (D119).
const CREDIT_JOINERS: [&str; 6] = [" feat. ", " feat ", " ft. ", " y ", " and ", " x "];

/// Mọi nghệ sĩ được ghi nhận, giữ nguyên cách viết ("A, B y C" → ["A", "B", "C"]).
fn split_credits(artist: &str) -> Vec<String> {
    let mut parts: Vec<String> = artist.split([',', '&', ';', '/', '•', '·']).map(str::to_string).collect();
    for joiner in CREDIT_JOINERS {
        parts = parts
            .into_iter()
            .flat_map(|p| {
                let mut out = Vec::new();
                let mut rest = p.as_str();
                while let Some(i) = find_ascii_ci(rest, joiner) {
                    out.push(rest[..i].to_string());
                    rest = &rest[i + joiner.len()..];
                }
                out.push(rest.to_string());
                out
            })
            .collect();
    }
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// Mọi nghệ sĩ được ghi nhận, đã chuẩn hóa để so sánh (xem [`fold`]).
pub fn credited_artists(artist: &str) -> Vec<String> {
    split_credits(artist).iter().map(|a| fold(a)).filter(|a| !a.is_empty()).collect()
}

/// Kiểm tra hai chuỗi ghi nhận nghệ sĩ có ít nhất một nghệ sĩ chung không.
pub fn shares_artist(a: &str, b: &str) -> bool {
    let theirs = credited_artists(b);
    credited_artists(a).iter().any(|x| theirs.contains(x))
}

/// Tách phần tên bài hát gốc (chữ tượng hình CJK / Hàn / Nhật / Thái / Nga…) đứng trước phần
/// dịch hoặc phiên âm đặt trong ngoặc / sau dấu gạch ngang (theo thuật toán của Aeri):
/// - `"晴天 (Sunny Day)"` -> `Some("晴天")`
/// - `"孤勇者 - Warrior of the Darkness"` -> `Some("孤勇者")`
/// - `"孤勇者 (《英雄聯盟》主題曲) - Warrior of the Darkness"` -> `Some("孤勇者")`
///
/// Giữ nguyên các hậu tố phiên bản (`(Live)`, `- Slowed`, `(Remix)`) và nghệ sĩ khách mời (`(feat. X)`).
pub fn title_before_translation(title: &str) -> Option<String> {
    const VERSION_WORDS: &[&str] = &[
        "live",
        "remix",
        "mix",
        "edit",
        "slowed",
        "sped",
        "speed",
        "nightcore",
        "daycore",
        "reverb",
        "acoustic",
        "instrumental",
        "inst",
        "version",
        "ver",
        "cover",
        "demo",
        "karaoke",
        "remaster",
        "remastered",
        "piano",
        "tv",
        "short",
        "vocal",
        "from",
    ];
    const GUEST_WORDS: &[&str] = &["feat", "ft", "featuring", "with", "w", "prod"];
    const OPEN: [char; 5] = ['(', '[', '（', '［', '【'];
    const CLOSE: [char; 5] = [')', ']', '）', '］', '】'];

    fn fold_fullwidth(s: &str) -> String {
        s.chars()
            .map(|c| match c as u32 {
                0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
                0x3000 => ' ',
                _ => c,
            })
            .collect()
    }

    fn is_all_latin(s: &str) -> bool {
        !s.chars().any(|c| {
            c.is_alphabetic()
                && !matches!(
                    c as u32,
                    0..=0x024F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFF21..=0xFF5A
                )
        })
    }

    let t = title.trim_end();
    let (base, extra) = match t.rfind(OPEN) {
        Some(open) if t.ends_with(CLOSE) => t.split_at(open),
        _ => [" - ", " – ", " — ", " － "]
            .into_iter()
            .find_map(|dash| t.rsplit_once(dash))
            .filter(|(_, extra)| {
                let f = fold_fullwidth(extra);
                f.chars().any(char::is_alphabetic) && is_all_latin(&f)
            })?,
    };
    if extra.matches(CLOSE).count() > 1 || base.matches(OPEN).count() != base.matches(CLOSE).count() {
        return None;
    }
    let extra_norm = fold_fullwidth(extra).to_lowercase();
    let mut words = extra_norm.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let is_guest = words.clone().next().is_some_and(|w| GUEST_WORDS.contains(&w));
    let is_version =
        words.any(|w| VERSION_WORDS.contains(&w)) || ["版", "现场", "現場", "伴奏", "翻唱"].iter().any(|w| extra_norm.contains(w));
    let base_folded = fold_fullwidth(base);
    if is_guest || is_version || !base_folded.chars().any(char::is_alphabetic) || is_all_latin(&base_folded) {
        return None;
    }
    let clean_base = base.trim_end().to_owned();
    Some(title_before_translation(&clean_base).unwrap_or(clean_base))
}

/// Dành cho tab trình duyệt mà tên kênh không khớp vế nào của "A - B" (kênh lời
/// bài hát, hãng đĩa): đọc tiêu đề theo thứ tự thường gặp "Artist - Song", rồi
/// ngược lại "Song - Artist", để thử lần lượt khi truy vấn gốc không tìm thấy.
/// Chỉ dùng cho phiên trình duyệt (trừ ứng viên tách tên gốc trước phần dịch).
pub fn title_guesses(q: &TrackQuery) -> Vec<TrackQuery> {
    let mut out: Vec<TrackQuery> = Vec::new();
    if !q.artist.trim().is_empty() {
        if let Some(bare) = title_before_translation(&q.title) {
            let bare_clean = clean_title(&bare);
            if !bare_clean.is_empty() && bare_clean != q.title {
                out.push(TrackQuery {
                    title: bare_clean,
                    artist: q.artist.trim().to_string(),
                    album: String::new(),
                    duration_s: q.duration_s,
                });
            }
        }
    }
    let Some((left, right, _)) = split_title(&q.title) else {
        return out;
    };
    let mut pairs = vec![(left, right), (right, left)];
    if !q.artist.trim().is_empty() {
        pairs.push((q.artist.as_str(), left));
        pairs.push((q.artist.as_str(), right));
    }
    for (artist, song) in pairs {
        let artist = strip_decorations(artist);
        let title = clean_title(song);
        if artist.is_empty() || title.is_empty() {
            continue;
        }
        if out.iter().any(|g| g.artist == artist && g.title == title) {
            continue;
        }
        out.push(TrackQuery {
            title,
            artist,
            album: String::new(),
            duration_s: q.duration_s,
        });
    }
    out
}

/// Tiêu đề sau khi tách thành hai vế nghệ sĩ/tên bài. Trả về `(left, right, from_pipe)`.
fn split_title(title: &str) -> Option<(&str, &str, bool)> {
    if title.contains('|') {
        let segs: Vec<&str> = title
            .split('|')
            .map(str::trim)
            .filter(|s| !s.is_empty() && !is_pipe_noise(s))
            .collect();
        return match segs.as_slice() {
            [a, b, ..] => Some((a, b, true)),
            [only] => split_by_separator(only).map(|(l, r)| (l, r, false)),
            [] => None,
        };
    }
    split_by_separator(title).map(|(l, r)| (l, r, false))
}

fn split_by_separator(title: &str) -> Option<(&str, &str)> {
    SEPARATORS
        .iter()
        .filter_map(|sep| title.find(sep).map(|i| (i, sep.len())))
        .min_by_key(|(i, _)| *i)
        .map(|(i, n)| (title[..i].trim(), title[i + n..].trim()))
        .filter(|(l, r)| !l.is_empty() && !r.is_empty())
}

/// Đã chuẩn hóa và bỏ dấu cách: tên kênh thường viết liền như "TheLanterns".
fn squash(s: &str) -> String {
    fold(s).replace(' ', "")
}

/// Vế trái của "A - B" có nhắc tới `artist` không (thường là tên kênh:
/// "TheLanternsVEVO", "The Lanterns Music").
fn names_artist(side: &str, artist: &str) -> bool {
    let (side, artist) = (squash(&strip_decorations(side)), squash(artist));
    !side.is_empty() && !artist.is_empty() && (artist.contains(&side) || side.contains(&artist))
}

/// Vế phải của "A - B" có đúng là nghệ sĩ không, tức tiêu đề dạng
/// "Song – Artist". Nghiêm ngặt hơn [`names_artist`]: "Song - Band Remix" của
/// "Band" vẫn giữ nguyên một tiêu đề.
fn is_artist(side: &str, artist: &str) -> bool {
    let (side, artist) = (squash(&strip_decorations(side)), squash(artist));
    !side.is_empty() && (side == artist || artist.starts_with(&side))
}

/// Các từ đánh dấu phần trong ngoặc ("(Official Video)", "[4K UPGRADE]") là tạp
/// âm tải lên chứ không phải tên bài hát.
const NOISE_WORDS: &[&str] = &[
    "official",
    "oficial",
    "officiel",
    "video",
    "videoclip",
    "lyric",
    "lyrics",
    "lirik",
    "visualizer",
    "visualiser",
    "audio",
    "hd",
    "hq",
    "4k",
    "8k",
    "mv",
    "explicit",
    "slowed",
    "reverb",
    "nightcore",
    "daycore",
    "sped",
    "performance",
    "radio",
    "edit",
    // Lời bài hát, phụ đề và bản dịch trên video của fan và hãng đĩa: "[Sub Thai]",
    // "(Lirik dan Terjemahan)", "[Vietsub]", "(Legendado)", "(Letra)".
    "letra",
    "paroles",
    "testo",
    "romanized",
    "romaji",
    "sub",
    "subs",
    "subbed",
    "subtitle",
    "subtitles",
    "subtitled",
    "subtítulos",
    "engsub",
    "thaisub",
    "indosub",
    "subindo",
    "vietsub",
    "terjemahan",
    "translation",
    "translated",
    "legendado",
    "legendada",
    "subtitulado",
    "subtitulada",
    "traducida",
    "traducido",
    "traducción",
    "tradução",
    "traduction",
    "traduzione",
    "übersetzung",
];

/// Các thẻ tương tự ở ngôn ngữ không tách từ bằng khoảng trắng, tìm ở bất cứ
/// đâu trong ngoặc: tiếng Thái "ซับไทย" (phụ đề Thái), "แปลไทย" / "คำแปล" (bản dịch),
/// "เนื้อเพลง" (lời); tiếng Hàn "자막" (phụ đề), "가사" (lời), "해석" / "번역"
/// (bản dịch); tiếng Trung và Nhật "字幕" / "中字" (phụ đề), "歌詞" / "歌词" (lời),
/// "和訳" / "翻譯" / "翻译" (bản dịch). Tiếng Việt "lời bài hát" là một cụm từ.
const NOISE_PARTS: &[&str] = &[
    "ซับไทย",
    "แปลไทย",
    "คำแปล",
    "เนื้อเพลง",
    "자막",
    "가사",
    "해석",
    "번역",
    "字幕",
    "中字",
    "歌詞",
    "歌词",
    "和訳",
    "翻譯",
    "翻译",
    "lời bài hát",
];

/// Các thẻ không có ngoặc ở cuối tiêu đề ("GANGNAM STYLE M/V"). Từ đơn như
/// "Video" được giữ lại vì "Home Video" là một tên bài. Thẻ dài đặt trước thẻ
/// ngắn mà nó kết thúc bằng.
const NOISE_TAILS: &[&str] = &[
    " official music video",
    " official lyric video",
    " official video",
    " official audio",
    " official mv",
    " official performance",
    " radio edit",
    " slowed + reverb",
    " slowed & reverb",
    " slowed down",
    " sped up",
    " speed up",
    " nightcore",
    " daycore",
    " lyric video",
    " m/v",
    " mv",
    " lirik dan terjemahan",
    " lirik terjemahan",
    " lyrics + vietsub",
    " sub thai",
    " thai sub",
    " sub indo",
    " indo sub",
    " eng sub",
    " engsub",
    " thaisub",
    " indosub",
    " vietsub",
];

fn is_noise(inner: &str) -> bool {
    let f = fold(inner);
    if f == "sped up" || f == "speed up" || f == "radio edit" || f == "official performance" || f == "slowed reverb" {
        return true;
    }
    // Dấu thanh tiếng Thái không phải chữ-số nên `fold` sẽ tách vỡ "เนื้อเพลง":
    // khớp trực tiếp trên nội dung trong ngoặc nguyên bản.
    let lower = inner.to_lowercase();
    f.contains("remaster") || f == "m v" || f.split(' ').any(|w| NOISE_WORDS.contains(&w)) || NOISE_PARTS.iter().any(|p| lower.contains(p))
}

fn is_pipe_noise(seg: &str) -> bool {
    if is_noise(seg) {
        return true;
    }
    let f = fold(seg);
    let words: Vec<&str> = f.split(' ').filter(|w| !w.is_empty()).collect();
    if words.len() >= 2 {
        if matches!(words[0], "album" | "ep" | "track" | "prod" | "ost" | "mv" | "teaser" | "trailer") {
            return true;
        }
        if matches!(*words.last().unwrap(), "ost" | "mv") {
            return true;
        }
    }
    f.contains("nhạc phim") || f.contains("nhac phim")
}

fn strip_decorations(s: &str) -> String {
    let mut out = s.trim().to_string();
    // Tạp âm trong ngoặc ở bất kỳ đâu: (Official Video), [Lyrics], (4K Remaster), …
    'groups: loop {
        for (open, close) in [('(', ')'), ('[', ']'), ('\u{3010}', '\u{3011}')] {
            let mut end = out.len();
            while let Some(a) = out[..end].rfind(open) {
                let inner_start = a + open.len_utf8();
                if let Some(len) = out[inner_start..].find(close) {
                    if is_noise(&out[inner_start..inner_start + len]) {
                        let rest = &out[inner_start + len + close.len_utf8()..];
                        out = format!("{} {}", out[..a].trim_end(), rest.trim_start()).trim().to_string();
                        continue 'groups;
                    }
                }
                end = a;
            }
        }
        break;
    }
    // "Song | Album ... | Official Video".
    while let Some(i) = out.rfind('|') {
        if is_pipe_noise(&out[i + 1..]) && !out[..i].trim().is_empty() {
            out = out[..i].trim().to_string();
        } else {
            break;
        }
    }
    // Thẻ không ngoặc ở cuối; không bao giờ cắt đến mức rỗng.
    while let Some(rest) = NOISE_TAILS.iter().find_map(|t| strip_suffix_ascii_ci(&out, t)) {
        if rest.trim().is_empty() {
            break;
        }
        out = rest.trim().to_string();
    }
    // Hậu tố kiểu " - Remastered 2011". Tìm dấu phân cách ngay trên `out` để
    // chỉ số luôn hợp lệ khi cắt chuỗi.
    if let Some(i) = out.rfind(" - ") {
        let tail = out[i + 3..].to_lowercase();
        if tail.contains("remaster") || tail.contains("live") && tail.contains("version") || tail.starts_with("mono") {
            out = out[..i].trim().to_string();
        }
    }
    out
}

/// Bỏ hậu tố ASCII `suffix` ở cuối `s`, so sánh không phân biệt hoa thường.
fn strip_suffix_ascii_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let at = s.len().checked_sub(suffix.len())?;
    (s.is_char_boundary(at) && s.as_bytes()[at..].eq_ignore_ascii_case(suffix.as_bytes())).then(|| &s[..at])
}

/// Tên bài hát được bọc dấu ngoặc kép/đơn ("'Paper Boats'", video K-pop) sau khi bỏ ngoặc.
fn unquote(s: &str) -> String {
    for (open, close) in [
        ('\'', '\''),
        ('"', '"'),
        ('\u{2018}', '\u{2019}'),
        ('\u{201C}', '\u{201D}'),
        ('\u{300C}', '\u{300D}'),
    ] {
        if let Some(inner) = s.strip_prefix(open).and_then(|r| r.strip_suffix(close)) {
            if !inner.trim().is_empty() && !inner.contains(close) {
                return inner.trim().to_string();
            }
        }
    }
    s.to_string()
}

/// Chỉ số byte của lần xuất hiện đầu tiên không phân biệt hoa thường ASCII của
/// `needle` trong `hay`. Chỉ gấp chữ ASCII nên chỉ số luôn nằm trên ranh giới
/// ký tự của `hay` và cắt chuỗi an toàn.
pub fn find_ascii_ci(hay: &str, needle: &str) -> Option<usize> {
    find_ascii_ci_from(hay, needle, 0)
}

fn find_ascii_ci_from(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.is_empty() {
        return (from <= h.len()).then_some(from);
    }
    if n.len() > h.len() {
        return None;
    }
    (from..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// Vị trí bắt đầu của `marker` kiểu "feat." trong `title`, nếu đứng sau một
/// ít chữ và ngay đầu từ ("Defeat." và "Left." không phải marker).
fn find_marker(title: &str, marker: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = find_ascii_ci_from(title, marker, from) {
        let at_word_start = marker.starts_with(['(', '[']) || title[..i].chars().next_back().is_some_and(|c| !c.is_alphanumeric());
        if i > 0 && at_word_start {
            return Some(i);
        }
        from = i + 1;
        // Nhảy sang ranh giới ký tự tiếp theo (đầu chuỗi khớp là ASCII nên i + 1 là ranh giới).
        while from < title.len() && !title.is_char_boundary(from) {
            from += 1;
        }
    }
    None
}

/// Khóa bộ nhớ đệm ổn định, an toàn làm tên tệp cho một truy vấn.
pub fn cache_key(q: &TrackQuery) -> String {
    // FNV-1a 64-bit trên các trường đã chuẩn hóa.
    let mut h: u64 = 0xcbf29ce484222325;
    for part in [fold(&q.artist), fold(&q.title), q.duration_s.to_string()] {
        for b in part.bytes().chain(std::iter::once(0u8)) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

/// Khóa bộ nhớ đệm tách biệt giữa bản Studio, bản MV YouTube (theo `video_id`)
/// và bản biến đổi tốc độ (`Slowed` / `SpedUp`).
pub fn cache_key_scoped(q: &TrackQuery, variant: SpeedVariant, video_id: Option<&str>) -> String {
    if video_id.is_none() && variant == SpeedVariant::Normal {
        return cache_key(q);
    }
    let mut h: u64 = 0xcbf29ce484222325;
    let var_tag = match variant {
        SpeedVariant::Normal => "norm",
        SpeedVariant::Slowed => "slow",
        SpeedVariant::SpedUp => "fast",
    };
    let vid = video_id.unwrap_or("studio");
    let kind = if video_id.is_some() { "mv" } else { "st" };
    for part in [kind, vid, var_tag, &fold(&q.artist), &fold(&q.title), &q.duration_s.to_string()] {
        for b in part.bytes().chain(std::iter::once(0u8)) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(title: &str, artist: &str, album: &str, d: u32) -> TrackQuery {
        TrackQuery {
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration_s: d,
        }
    }

    #[test]
    fn builds_urls() {
        let u = get_url(&q("Paper Boats", "The Lanterns", "Harbor", 201));
        assert_eq!(
            u,
            "https://lrclib.net/api/get?track_name=Paper%20Boats&artist_name=The%20Lanterns&album_name=Harbor&duration=201"
        );
        let s = search_url(&q("Paper Boats", "", "", 0));
        assert_eq!(s, "https://lrclib.net/api/search?track_name=Paper%20Boats");
    }

    #[test]
    fn normalizes_browser_metadata() {
        let n = normalize_query(&q("The Lanterns - Paper Boats (Official Video)", "TheLanternsVEVO", "", 0));
        assert_eq!(n.artist, "The Lanterns");
        assert_eq!(n.title, "Paper Boats");
        let n = normalize_query(&q("Paper Boats - Remastered 2011", "The Lanterns", "", 0));
        assert_eq!(n.title, "Paper Boats");
        let n = normalize_query(&q("Paper Boats (feat. Someone)", "The Lanterns - Topic", "", 0));
        assert_eq!(n.title, "Paper Boats");
        assert_eq!(n.artist, "The Lanterns");
        // Dấu gạch nối trong tên bài thật khi nghệ sĩ không khớp phải được giữ nguyên.
        let n = normalize_query(&q("Up - Down", "Other Band", "", 0));
        assert_eq!(n.title, "Up - Down");
    }

    #[test]
    fn normalizes_video_titles() {
        let n = |title: &str, channel: &str| {
            let n = normalize_query(&q(title, channel, "", 0));
            (n.artist, n.title)
        };
        let pair = |a: &str, t: &str| (a.to_string(), t.to_string());
        // Tên bài đứng trước, dấu en dash, kèm thêm các thẻ.
        assert_eq!(
            n(
                "Paper Boats (Official Music Video) [4K UPGRADE] \u{2013} The Lanterns",
                "The Lanterns"
            ),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n(
                "The Lanterns \u{2013} Paper Boats (Official Video Remastered)",
                "The Lanterns Official"
            ),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("The Lanterns \u{2014} Paper Boats", "TheLanternsVEVO"),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("The Lanterns - Paper Boats (Official Video) (4K Remaster)", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n(
                "The Lanterns - Paper Boats ft. Someone [Official Video] Harbor Soundtrack",
                "The Lanterns Music"
            ),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("LANTERNS - PAPER BOATS(\u{c885}\u{c774}\u{bc30}) M/V", "officiallanterns"),
            pair("LANTERNS", "PAPER BOATS(\u{c885}\u{c774}\u{bc30})")
        );
        assert_eq!(
            n("The Lanterns - 'Paper Boats' M/V", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("Paper Boats | Official Video", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );
        // Tạp âm ở bất cứ đâu, không chỉ ngoặc cuối; phần tên thật vẫn giữ lại.
        assert_eq!(n("Paper Boats (Official Video) (Live)", "The Lanterns").1, "Paper Boats (Live)");
        assert_eq!(
            n(
                "Paper Boats (This Time for the Harbor) (The Official 2010 Harbor Song)",
                "The Lanterns"
            )
            .1,
            "Paper Boats (This Time for the Harbor)"
        );
        // Tiêu đề chỉ giống thẻ hoặc "Song - Artist" thì giữ nguyên.
        assert_eq!(n("Home Video", "Someone").1, "Home Video");
        assert_eq!(n("Official", "Someone").1, "Official");
        assert_eq!(n("Official Video", "Someone").1, "Official Video");
        assert_eq!(
            n("Paper Boats - Lanterns Remix", "Lanterns"),
            pair("Lanterns", "Paper Boats - Lanterns Remix")
        );
        assert_eq!(n("Paper Boats - Live", "The Lanterns"), pair("The Lanterns", "Paper Boats - Live"));
    }

    #[test]
    fn strips_subtitle_and_translation_tags() {
        let n = |title: &str, channel: &str| {
            let n = normalize_query(&q(title, channel, "", 0));
            (n.artist, n.title)
        };
        let pair = |a: &str, t: &str| (a.to_string(), t.to_string());
        assert_eq!(
            n("[Sub Thai] The Lanterns - Paper Boats", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("[THAISUB] Paper Boats - The Lanterns", "TheLanternsVEVO"),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("Paper Boats - The Lanterns (ซับไทย)", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("The Lanterns - Paper Boats (Lirik dan Terjemahan)", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );
        assert_eq!(
            n("The Lanterns - Paper Boats | Lirik Terjemahan Indonesia", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );
        // Kênh của hãng đĩa không nhắc vế nào: bỏ thẻ, giữ nguyên tiêu đề cho `title_guesses`.
        assert_eq!(
            n("[Sub Thai] Paper Boats - The Lanterns", "Harbor Music Thailand"),
            pair("Harbor Music Thailand", "Paper Boats - The Lanterns")
        );
        for title in [
            "Paper Boats (Lyrics + Vietsub)",
            "Paper Boats [Eng Sub]",
            "Paper Boats (Sub Español)",
            "Paper Boats (Legendado)",
            "Paper Boats (Letra)",
            "Paper Boats (แปลไทย)",
            "Paper Boats [เนื้อเพลง]",
            "Paper Boats [가사/해석]",
            "Paper Boats [한글자막]",
            "Paper Boats\u{3010}中字\u{3011}",
            "Paper Boats\u{3010}和訳\u{3011}",
            "Paper Boats (Lời bài hát)",
            // Không có ngoặc ở cuối.
            "Paper Boats Sub Indo",
            "Paper Boats Lyrics + Vietsub",
            "Paper Boats Lirik dan Terjemahan",
        ] {
            assert_eq!(n(title, "The Lanterns").1, "Paper Boats", "{title}");
        }
        // Từ chỉ có tiền tố giống thẻ, và thẻ ngoài ngoặc có thể là tên bài, được giữ lại.
        assert_eq!(n("Paper Boats (Submarine Mix)", "The Lanterns").1, "Paper Boats (Submarine Mix)");
        assert_eq!(n("Sub Rosa", "Someone").1, "Sub Rosa");
        assert_eq!(n("Vietsub", "Someone").1, "Vietsub");
    }

    #[test]
    fn reads_unknown_channel_titles_both_ways() {
        let read = |g: &TrackQuery| (g.artist.clone(), g.title.clone());
        let pair = |a: &str, t: &str| (a.to_string(), t.to_string());
        // Kênh lời bài hát không nhắc vế nào: thử "Artist - Song" trước.
        let n = normalize_query(&q("The Lanterns - Paper Boats (Lyrics)", "Lyric Channel", "", 180));
        assert_eq!(n.title, "The Lanterns - Paper Boats");
        let g = title_guesses(&n);
        assert_eq!(
            g.iter().map(read).collect::<Vec<_>>(),
            [
                pair("The Lanterns", "Paper Boats"),
                pair("Paper Boats", "The Lanterns"),
                pair("Lyric Channel", "The Lanterns"),
                pair("Lyric Channel", "Paper Boats"),
            ]
        );
        assert!(g.iter().all(|g| g.duration_s == 180 && g.album.is_empty()));
        // Video của hãng đĩa để tên bài trước: cách đọc thứ hai sẽ tìm ra.
        let n = normalize_query(&q("[Sub Thai] Paper Boats - The Lanterns", "Harbor Music Thailand", "", 236));
        assert_eq!(read(&title_guesses(&n)[1]), pair("The Lanterns", "Paper Boats"));
        // Không có dạng "A - B" để tách.
        assert!(title_guesses(&q("Paper Boats", "The Lanterns", "", 0)).is_empty());
        assert!(title_guesses(&q(" - Paper Boats", "", "", 0)).is_empty());
    }

    #[test]
    fn normalizes_pipe_separated_titles() {
        let n = |title: &str, channel: &str| {
            let n = normalize_query(&q(title, channel, "", 0));
            (n.artist, n.title)
        };
        let pair = |a: &str, t: &str| (a.to_string(), t.to_string());

        assert_eq!(
            n("JACK - J97 | NGƯỜI DƯNG | Album TAM THÁI TỬ - Track No.2", "J97"),
            pair("JACK - J97", "NGƯỜI DƯNG")
        );
        assert_eq!(
            n("NGƯỜI DƯNG | JACK - J97 | Album TAM THÁI TỬ", "J97"),
            pair("JACK - J97", "NGƯỜI DƯNG")
        );
        assert_eq!(
            n(
                "SƠN TÙNG M-TP | HÃY TRAO CHO ANH ft. Snoop Dogg | Official MV",
                "Sơn Tùng M-TP Official"
            ),
            pair("SƠN TÙNG M-TP", "HÃY TRAO CHO ANH")
        );
        let third_party = normalize_query(&q("JACK - J97 | LƯU NIÊN | Official MV", "DZT", "", 200));
        assert_eq!(third_party.artist, "DZT");
        assert_eq!(third_party.title, "JACK - J97 | LƯU NIÊN");
        assert_eq!(
            title_guesses(&third_party)
                .iter()
                .map(|g| (g.artist.clone(), g.title.clone()))
                .collect::<Vec<_>>(),
            [
                pair("JACK - J97", "LƯU NIÊN"),
                pair("LƯU NIÊN", "JACK - J97"),
                pair("DZT", "JACK - J97"),
                pair("DZT", "LƯU NIÊN"),
            ]
        );
        assert_eq!(
            n("Paper Boats | Album Demo | Official Video", "The Lanterns"),
            pair("The Lanterns", "Paper Boats")
        );

        let osad = normalize_query(&q(
            "Như Một Người Rưng - Chủ Tịch Mai x Giám Đốc Hà | Official M/V",
            "OSAD Official",
            "",
            179,
        ));
        assert_eq!(osad.artist, "OSAD");
        assert_eq!(osad.title, "Như Một Người Rưng - Chủ Tịch Mai x Giám Đốc Hà");
        assert!(title_guesses(&osad)
            .iter()
            .any(|g| g.artist == "OSAD" && g.title == "Như Một Người Rưng"));
    }

    #[test]
    fn stubs_never_win() {
        let rec = |id: i64, synced: Option<&str>, plain: Option<&str>| LrclibRecord {
            id,
            track_name: "Paper Boats".into(),
            artist_name: "The Lanterns".into(),
            duration: Some(201.0),
            synced_lyrics: synced.map(Into::into),
            plain_lyrics: plain.map(Into::into),
            ..Default::default()
        };
        let full = "[00:01.00]one\n[00:02.00]two\n[00:03.00]three\n[00:04.00]four\n";
        let stub = rec(1, Some("[00:00.00]Paper Boats"), None);
        assert!(!stub.has_full_synced());
        let records = vec![stub.clone(), rec(2, Some(full), None)];
        assert_eq!(best_match(&records, &q("Paper Boats", "The Lanterns", "", 201)).unwrap().id, 2);
        assert!(best_match(&[stub], &q("Paper Boats", "The Lanterns", "", 201)).is_none());
        // Dòng trống không tính là dòng chữ; bản chỉ có lời thuần cũng phải đủ chữ.
        assert!(!rec(3, Some("[00:01.00]one\n[00:02.00]\n[00:03.00]\n[00:04.00]two"), None).has_full_synced());
        assert!(rec(4, None, Some("one\ntwo\n\nthree\nfour")).has_full_plain());
        assert!(!rec(5, None, Some("one\n\ntwo")).has_full_plain());
    }

    #[test]
    fn timing_fits_close_lengths_only() {
        assert!(timing_fits(Some(201.0), 205));
        assert!(timing_fits(Some(201.0), 195));
        assert!(timing_fits(Some(201.0), 216));
        assert!(timing_fits(Some(201.0), 186));
        assert!(!timing_fits(Some(201.0), 217));
        assert!(!timing_fits(Some(201.0), 185));
        // Một bên không rõ thời lượng: không có gì để so sánh.
        assert!(timing_fits(None, 230));
        assert!(timing_fits(Some(201.0), 0));
        assert!(timing_fits(Some(0.0), 230));
    }

    #[test]
    fn best_match_breaks_ties_by_closest_duration() {
        let lrc = "[00:01.00] one\n[00:02.00] two\n[00:03.00] three\n[00:04.00] four";
        let q = TrackQuery {
            title: "My Song".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration_s: 200,
        };
        let far = LrclibRecord {
            id: 1,
            track_name: "My Song".into(),
            artist_name: "Artist".into(),
            duration: Some(184.0), // lệch 16 giây
            synced_lyrics: Some(lrc.into()),
            ..Default::default()
        };
        let closer = LrclibRecord {
            id: 2,
            track_name: "My Song".into(),
            artist_name: "Artist".into(),
            duration: Some(190.0), // lệch 10 giây
            synced_lyrics: Some(lrc.into()),
            ..Default::default()
        };
        assert_eq!(best_match(&[far, closer], &q).map(|r| r.id), Some(2));
    }

    #[test]
    fn non_ascii_case_folding_does_not_panic() {
        // Chữ "İ" viết thường nở thành 3 byte (từ 2) và ký hiệu Kelvin "K" co về 1 byte
        // (từ 3), nên chỉ số của chuỗi viết thường không khớp trên chuỗi gốc.
        let n = normalize_query(&q("İzmir - Çiçek", "Other", "", 0));
        assert_eq!(n.title, "İzmir - Çiçek");
        let n = normalize_query(&q("İİ - X", "", "", 0));
        assert_eq!((n.artist.as_str(), n.title.as_str()), ("İİ", "X"));
        let n = normalize_query(&q("İİ - X", "Someone", "", 0));
        assert_eq!(n.title, "İİ - X");
        let n = normalize_query(&q("Kelvin \u{212A} feat. Y", "Kelvin", "", 0));
        assert_eq!(n.title, "Kelvin \u{212A}");
        let n = normalize_query(&q("\u{212A}\u{212A}\u{212A} (Ft. Y)", "", "", 0));
        assert_eq!(n.title, "\u{212A}\u{212A}\u{212A}");
        let n = normalize_query(&q("GİTME (Official Video)", "Artist", "", 0));
        assert_eq!(n.title, "GİTME");
        let n = normalize_query(&q("GİTME - Remastered 2011", "Artist", "İİ (Official Audio)", 0));
        assert_eq!(n.title, "GİTME");
        assert_eq!(n.album, "İİ");
        assert_eq!(strip_decorations("İİ - X"), "İİ - X");
        assert_eq!(strip_decorations("İİ - Remastered"), "İİ");
        assert_eq!(strip_decorations("ÇİÇEK [Lyrics]"), "ÇİÇEK");
    }

    #[test]
    fn feat_markers_need_a_word_start() {
        assert_eq!(
            normalize_query(&q("Accept Defeat. Again", "A", "", 0)).title,
            "Accept Defeat. Again"
        );
        assert_eq!(normalize_query(&q("Turn Left. Now", "A", "", 0)).title, "Turn Left. Now");
        assert_eq!(normalize_query(&q("Defeat. Song ft. B", "A", "", 0)).title, "Defeat. Song");
        assert_eq!(normalize_query(&q("Song FEAT. B", "A", "", 0)).title, "Song");
        assert_eq!(normalize_query(&q("Song [ft. B]", "A", "", 0)).title, "Song");
        assert_eq!(normalize_query(&q("Song (with B)", "A", "", 0)).title, "Song");
        assert_eq!(normalize_query(&q("feat. Only", "A", "", 0)).title, "feat. Only");
    }

    #[test]
    fn ascii_ci_find() {
        assert_eq!(find_ascii_ci("Song FEAT. x", "feat."), Some(5));
        assert_eq!(find_ascii_ci("İİ feat. x", "feat."), Some(5));
        assert_eq!(find_ascii_ci("\u{212A} ft.", "ft."), Some(4));
        assert_eq!(find_ascii_ci("abc", "abcd"), None);
        assert_eq!(find_ascii_ci("abc", ""), Some(0));
        // Ký hiệu Kelvin không phải chữ "k" ASCII.
        assert_eq!(find_ascii_ci("\u{212A}", "k"), None);
    }

    #[test]
    fn primary_artist_split() {
        assert_eq!(primary_artist("A, B & C"), "A");
        assert_eq!(primary_artist("Solo"), "Solo");
        // YouTube Music tiếng Tây Ban Nha nối các nghệ sĩ bằng "y" (D119).
        assert_eq!(primary_artist("Israel B y LOWLIGHT"), "Israel B");
        assert_eq!(primary_artist("WE$T DUBAI y John Pollon"), "WE$T DUBAI");
        assert_eq!(primary_artist("Lucho RK • La Pantera"), "Lucho RK");
        assert_eq!(primary_artist("Choclock feat. Abhir Hathi"), "Choclock");
        assert_eq!(primary_artist("Simon and Garfunkel"), "Simon");
        // Chữ "y" nằm trong tên riêng thì không tách.
        assert_eq!(primary_artist("Yung Beef"), "Yung Beef");
        assert_eq!(primary_artist("Rayden"), "Rayden");
    }

    #[test]
    fn credited_artists_are_split_and_folded() {
        assert_eq!(credited_artists("Unidad 0 y Cruzzi"), vec!["unidad 0", "cruzzi"]);
        assert_eq!(credited_artists("Unidad 0, Cruz Cafuné"), vec!["unidad 0", "cruz cafuné"]);
        assert_eq!(
            credited_artists("Song, Lucho RK, La Pantera"),
            vec!["song", "lucho rk", "la pantera"]
        );
        assert!(credited_artists("").is_empty());
        assert!(shares_artist("Unidad 0 y Cruzzi", "Unidad 0, Cruz Cafuné"));
        assert!(shares_artist("Lucho RK y La Pantera", "Lucho RK • La Pantera"));
        assert!(!shares_artist("WE$T DUBAI y John Pollon", "Juan Luis Guerra"));
        assert!(!shares_artist("", "Juan Luis Guerra"));
    }

    #[test]
    fn a_shared_credit_counts_as_the_artist() {
        // "Black Card" của "Unidad 0 y Cruzzi": LRCLIB lưu là "Unidad 0".
        let want = q("Black Card", "Unidad 0 y Cruzzi", "", 211);
        let shared = match_score(&want, "Black Card", "Unidad 0", Some(211.0), true).unwrap();
        let other = match_score(&want, "Black Card", "Otro Grupo", Some(211.0), true).unwrap();
        assert!(shared > other, "{shared} > {other}");
    }

    #[test]
    fn title_only_hits_need_a_shared_artist() {
        let json = r#"[
            {"id":1,"trackName":"FRÍO","artistName":"Juan Luis Guerra","albumName":"","duration":136,"instrumental":false,"plainLyrics":"a\nb\nc\nd\ne\nf","syncedLyrics":null},
            {"id":2,"trackName":"Aguilera","artistName":"Choclock feat. Abhir Hathi","albumName":"","duration":232,"instrumental":false,"plainLyrics":null,"syncedLyrics":"[00:01.00]a\n[00:02.00]b\n[00:03.00]c\n[00:04.00]d\n[00:05.00]e\n[00:06.00]f"}
        ]"#;
        let recs = parse_search(json).unwrap();
        // Cùng tên bài và thời lượng nhưng khác nghệ sĩ: không tính.
        assert!(best_title_match(&recs, &q("FRÍO", "WE$T DUBAI y John Pollon", "", 136)).is_none());
        let hit = best_title_match(&recs, &q("Aguilera", "Choclock y Abhir Hathi", "", 232)).unwrap();
        assert_eq!(hit.id, 2);
    }

    #[test]
    fn parses_and_picks_best() {
        let json = r#"[
            {"id":1,"trackName":"Paper Boats","artistName":"The Lanterns","duration":240,"instrumental":false,"plainLyrics":"a\nb\nc\nd","syncedLyrics":null},
            {"id":2,"trackName":"Paper Boats","artistName":"The Lanterns","duration":201.5,"instrumental":false,"plainLyrics":"a\nb\nc\nd","syncedLyrics":"[00:01.00]a\n[00:02.00]b\n[00:03.00]c\n[00:04.00]d"},
            {"id":3,"trackName":"Something Else","artistName":"The Lanterns","duration":201,"instrumental":false,"plainLyrics":"a\nb\nc\nd","syncedLyrics":"[00:01.00]a\n[00:02.00]b\n[00:03.00]c\n[00:04.00]d"}
        ]"#;
        let recs = parse_search(json).unwrap();
        let best = best_match(&recs, &q("Paper Boats", "The Lanterns", "", 201)).unwrap();
        assert_eq!(best.id, 2);
        assert!(best_match(&recs, &q("Nope", "Nobody", "", 0)).is_none());
    }

    #[test]
    fn parse_get_tolerates_missing_fields() {
        let r = parse_get(r#"{"id":7,"trackName":"T","artistName":"A"}"#).unwrap();
        assert_eq!(r.id, 7);
        assert!(!r.has_synced());
    }

    #[test]
    fn cache_key_is_stable_and_safe() {
        let a = cache_key(&q("Paper Boats", "The Lanterns", "x", 201));
        let b = cache_key(&q("paper boats!", "the lanterns", "y", 201));
        assert_eq!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        let mv = cache_key_scoped(
            &q("Paper Boats", "The Lanterns", "", 228),
            SpeedVariant::Normal,
            Some("dQw4w9WgXcQ"),
        );
        assert_ne!(mv, a);
        let slow = cache_key_scoped(&q("Paper Boats", "The Lanterns", "", 240), SpeedVariant::Slowed, None);
        assert_ne!(slow, a);
        assert_eq!(
            cache_key_scoped(&q("Paper Boats", "The Lanterns", "", 201), SpeedVariant::Normal, None),
            a
        );
    }

    #[test]
    fn detects_speed_variants_and_strict_overlap() {
        assert_eq!(detect_speed_variant("Paper Boats (Slowed + Reverb)"), SpeedVariant::Slowed);
        assert_eq!(detect_speed_variant("Paper Boats - Daycore"), SpeedVariant::Slowed);
        assert_eq!(detect_speed_variant("Paper Boats (Sped Up)"), SpeedVariant::SpedUp);
        assert_eq!(detect_speed_variant("Paper Boats Nightcore"), SpeedVariant::SpedUp);
        assert_eq!(detect_speed_variant("Paper Boats"), SpeedVariant::Normal);

        assert!((title_token_overlap("paper boats", "paper boats") - 1.0).abs() < 1e-9);
        assert!(title_token_overlap("paper", "paper boats on the river") < MIN_TITLE_OVERLAP);
        assert!(title_token_overlap("paper boats", "paper boats live") >= MIN_TITLE_OVERLAP);

        let r = LrclibRecord {
            id: 10,
            track_name: "Paper Boats On The River".into(),
            artist_name: "The Lanterns".into(),
            duration: Some(200.0),
            synced_lyrics: Some("[00:01.00]a\n[00:02.00]b\n[00:03.00]c\n[00:04.00]d".into()),
            ..Default::default()
        };
        assert!(best_match(&[r.clone()], &q("Paper", "The Lanterns", "", 200)).is_none());
        assert!(best_match(&[r], &q("Paper Boats On The River", "The Lanterns", "", 230)).is_none());
        assert_eq!(
            normalize_query(&q("The Lanterns | Paper Boats | Official Performance", "The Lanterns", "", 200)).title,
            "Paper Boats"
        );
        assert_eq!(
            normalize_query(&q("Paper Boats (Radio Edit)", "The Lanterns", "", 200)).title,
            "Paper Boats"
        );
        assert!((speed_scale_ratio(SpeedVariant::Slowed, Some(200.0), 250).unwrap() - 1.25).abs() < 1e-9);
        assert!(speed_scale_ratio(SpeedVariant::Slowed, Some(200.0), 150).is_none());
        assert!((speed_scale_ratio(SpeedVariant::SpedUp, Some(200.0), 160).unwrap() - 0.8).abs() < 1e-9);
    }

    #[test]
    fn prefers_word_synced_and_matching_album_over_plain_synced() {
        let lrc = "[00:01.00]a\n[00:02.00]b\n[00:03.00]c\n[00:04.00]d";
        let records = vec![
            LrclibRecord {
                id: 42310466,
                track_name: "SUPERCAR".into(),
                artist_name: "Sơn Tùng M-TP".into(),
                album_name: Some("SUPERCAR".into()),
                duration: Some(154.0),
                synced_lyrics: Some(lrc.into()),
                ..Default::default()
            },
            LrclibRecord {
                id: 42091031,
                track_name: "SUPERCAR".into(),
                artist_name: "Sơn Tùng M-TP".into(),
                album_name: Some("Thiên Hạ Nghe Gì".into()),
                duration: Some(155.0),
                synced_lyrics: Some(lrc.into()),
                ..Default::default()
            },
            LrclibRecord {
                id: 42609218,
                track_name: "SUPERCAR".into(),
                artist_name: "Sơn Tùng M-TP".into(),
                album_name: Some("Nhạc".into()),
                duration: Some(155.0),
                synced_lyrics: Some(lrc.into()),
                has_word_sync: true,
                ..Default::default()
            },
            LrclibRecord {
                id: 42601824,
                track_name: "SUPERCAR".into(),
                artist_name: "Sơn Tùng M-TP".into(),
                album_name: Some("SUPERCAR - Single".into()),
                duration: Some(155.0),
                synced_lyrics: Some(lrc.into()),
                has_word_sync: true,
                ..Default::default()
            },
        ];
        let query = q("SUPERCAR", "Sơn Tùng M-TP", "SUPERCAR", 155);
        assert_eq!(best_match(&records, &query).map(|r| r.id), Some(42601824));
    }

    #[test]
    fn extracts_title_before_translation_keeping_versions_and_guests() {
        assert_eq!(title_before_translation("晴天 (Sunny Day)").as_deref(), Some("晴天"));
        assert_eq!(
            title_before_translation("孤勇者 - Warrior of the Darkness").as_deref(),
            Some("孤勇者")
        );
        assert_eq!(
            title_before_translation("孤勇者 (《英雄聯盟》主題曲) - Warrior of the Darkness").as_deref(),
            Some("孤勇者")
        );
        assert_eq!(
            title_before_translation("夜に駆ける (Yoru ni Kakeru)").as_deref(),
            Some("夜に駆ける")
        );
        assert_eq!(title_before_translation("夜に駆ける (Live)"), None);
        assert_eq!(title_before_translation("夜に駆ける (feat. Ikura)"), None);
        assert_eq!(title_before_translation("Song - Title"), None);
    }
}
