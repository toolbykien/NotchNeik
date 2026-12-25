//! Hỗ trợ SponsorBlock (`music_offtopic`) thuần Rust để căn chỉnh đoạn mở đầu
//! và hội thoại không phải nhạc trong MV YouTube:
//! - SHA-256 chuẩn FIPS 180-4 không phụ thuộc crate ngoài (tiền tố 4-hex k-anonymity).
//! - Trích xuất Video ID YouTube 11 ký tự từ URL.
//! - Phân tích JSON `skipSegments`, gộp đoạn chồng lấn và dịch chuyển mốc LRC studio.

use serde::Deserialize;

pub const API_BASE: &str = "https://sponsor.ajay.app/api/skipSegments";
/// Ngưỡng tối thiểu (giây) để coi một đoạn `music_offtopic` là đáng kể sau khi gộp.
pub const MIN_SEGMENT_S: f64 = 1.0;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
    0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
    0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
    0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
    0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
    0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Tính SHA-256 (FIPS 180-4) thuần Rust, trả về 32 byte digest.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 9 + (64 - (data.len() + 9) % 64) % 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in msg.as_chunks::<64>().0 {
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let j = i * 4;
            *word = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// 4 ký tự hex chữ thường đầu tiên của SHA-256(`video_id`) cho k-anonymity SponsorBlock.
pub fn sha256_prefix4(video_id: &str) -> String {
    let digest = sha256_bytes(video_id.as_bytes());
    format!("{:02x}{:02x}", digest[0], digest[1])
}

/// Kiểm tra chuỗi đúng là YouTube Video ID 11 ký tự hợp lệ (`[A-Za-z0-9_-]`).
pub fn is_valid_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Trích xuất YouTube Video ID từ URL (`youtube.com`, `m.youtube.com`,
/// `music.youtube.com`, `youtu.be`, `/shorts/`, `/embed/`). Hỗ trợ cả URL
/// thiếu scheme từ thanh địa chỉ trình duyệt.
pub fn extract_youtube_id(url: &str) -> Option<String> {
    let raw = url.trim();
    if raw.is_empty() {
        return None;
    }
    let without_scheme = raw.strip_prefix("https://").or_else(|| raw.strip_prefix("http://")).unwrap_or(raw);
    let without_www = without_scheme.strip_prefix("www.").unwrap_or(without_scheme);
    let (host, rest) = without_www.split_once('/')?;
    let host_lc = host.to_ascii_lowercase();

    if host_lc == "youtu.be" {
        let id = rest.split(['?', '#', '/']).next()?;
        return is_valid_video_id(id).then(|| id.to_string());
    }

    let is_yt = matches!(host_lc.as_str(), "youtube.com" | "m.youtube.com" | "music.youtube.com");
    if !is_yt {
        return None;
    }

    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, q.split('#').next().unwrap_or(q)),
        None => (rest.split('#').next().unwrap_or(rest), ""),
    };

    if path == "watch" {
        for pair in query.split('&') {
            if let Some(v) = pair.strip_prefix("v=") {
                if is_valid_video_id(v) {
                    return Some(v.to_string());
                }
            }
        }
        return None;
    }

    for prefix in ["shorts/", "embed/", "live/"] {
        if let Some(tail) = path.strip_prefix(prefix) {
            let id = tail.split(['/', '?']).next()?;
            return is_valid_video_id(id).then(|| id.to_string());
        }
    }
    None
}

/// URL truy vấn k-anonymity SponsorBlock chỉ lấy phân đoạn `music_offtopic`.
pub fn api_url(video_id: &str) -> String {
    format!("{API_BASE}/{}?category=music_offtopic", sha256_prefix4(video_id))
}

#[derive(Deserialize)]
struct SbVideoEntry {
    #[serde(rename = "videoID")]
    video_id: String,
    #[serde(default)]
    segments: Vec<SbSegment>,
}

#[derive(Deserialize)]
struct SbSegment {
    #[serde(default)]
    category: String,
    #[serde(default)]
    segment: Vec<f64>,
    #[serde(default)]
    votes: i32,
    #[serde(default, rename = "actionType")]
    action_type: String,
}

/// Phân tích phản hồi JSON của SponsorBlock cho đúng `video_id`, lọc
/// `music_offtopic`, bỏ phiếu âm / action khác `"skip"`, sắp xếp theo thời gian
/// bắt đầu, gộp đoạn chồng lấn và bỏ các đoạn nhiễu `< MIN_SEGMENT_S`.
pub fn parse_segments(json: &str, video_id: &str) -> Vec<(f64, f64)> {
    let Ok(entries) = serde_json::from_str::<Vec<SbVideoEntry>>(json) else {
        return Vec::new();
    };
    let mut raw: Vec<(f64, f64)> = Vec::new();
    for entry in entries {
        if entry.video_id != video_id {
            continue;
        }
        for seg in entry.segments {
            if seg.category != "music_offtopic" || seg.segment.len() < 2 {
                continue;
            }
            if seg.votes < 0 {
                continue;
            }
            if !seg.action_type.is_empty() && seg.action_type != "skip" {
                continue;
            }
            let (s, e) = (seg.segment[0], seg.segment[1]);
            if s.is_finite() && e.is_finite() && s >= 0.0 && e > s {
                raw.push((s, e));
            }
        }
    }
    let mut merged = merge_segments(raw);
    merged.retain(|(s, e)| e - s >= MIN_SEGMENT_S);
    merged
}

/// Sắp xếp tăng dần và gộp các đoạn thời gian chồng lấn hoặc kề sát.
pub fn merge_segments(mut segs: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    segs.retain(|(s, e)| s.is_finite() && e.is_finite() && *s >= 0.0 && *e > *s);
    segs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(segs.len());
    for (s, e) in segs {
        if let Some(last) = out.last_mut() {
            if s <= last.1 + 0.05 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        out.push((s, e));
    }
    out
}

/// Tổng thời lượng (giây) của các đoạn không phải nhạc.
pub fn total_offtopic_s(segments: &[(f64, f64)]) -> f64 {
    segments.iter().map(|(s, e)| (e - s).max(0.0)).sum()
}

/// Thời điểm kết thúc đoạn intro không phải nhạc ở đầu MV (nếu bắt đầu ≤ 3s và dài ≥ 1.5s).
pub fn intro_end_s(segments: &[(f64, f64)]) -> Option<f64> {
    let &(start, end) = segments.first()?;
    if start <= 3.0 && end - start >= 1.5 {
        Some(end)
    } else {
        None
    }
}

/// Mốc thời gian của dòng lời đầu tiên không rỗng.
pub fn first_lyric_time_s(lyrics: &crate::lrc::Lyrics) -> Option<f64> {
    lyrics.lines.iter().find(|l| !l.text.trim().is_empty()).map(|l| l.time_s)
}

/// Kiểm tra lời đồng bộ đã được canh sẵn theo mốc MV (thay vì bản studio gốc).
pub fn lyrics_look_mv_timed(lyrics: &crate::lrc::Lyrics, record_dur: Option<f64>, playing_s: u32, segments: &[(f64, f64)]) -> bool {
    if !lyrics.synced || segments.is_empty() || playing_s == 0 {
        return false;
    }
    let Some(d) = record_dur.filter(|d| d.is_finite() && *d > 0.0) else {
        return false;
    };
    if (d - playing_s as f64).abs() > 4.0 {
        return false;
    }
    if let (Some(intro_end), Some(first_t)) = (intro_end_s(segments), first_lyric_time_s(lyrics)) {
        if first_t < intro_end - 1.5 {
            return false;
        }
    }
    let end_limit = playing_s as f64 - 5.0;
    for &(s, e) in segments {
        if s > 3.0 && e < end_limit && e - s >= 4.0 {
            let inside = lyrics
                .lines
                .iter()
                .filter(|l| !l.text.trim().is_empty() && l.time_s > s + 1.5 && l.time_s < e - 1.5)
                .count();
            if inside >= 2 {
                return false;
            }
        }
    }
    true
}

/// Dịch chuyển một mốc thời gian LRC studio sang thời gian MV dựa trên các
/// đoạn `music_offtopic` đã sắp xếp & gộp.
pub fn shift_studio_time(studio_t: f64, segments: &[(f64, f64)]) -> f64 {
    let mut t = studio_t.max(0.0);
    for &(start, end) in segments {
        if t >= start - 0.05 {
            t += (end - start).max(0.0);
        } else {
            break;
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(
            hex(&sha256_bytes(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256_bytes(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(sha256_prefix4("abc"), "ba78");
        assert!(api_url("dQw4w9WgXcQ").starts_with("https://sponsor.ajay.app/api/skipSegments/"));
        assert!(api_url("dQw4w9WgXcQ").ends_with("?category=music_offtopic"));
    }

    #[test]
    fn extracts_youtube_ids_from_all_variants() {
        assert_eq!(
            extract_youtube_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            extract_youtube_id("https://music.youtube.com/watch?list=RDAM&v=dQw4w9WgXcQ&t=12"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(extract_youtube_id("m.youtube.com/watch?v=abc_DEF-123"), Some("abc_DEF-123".into()));
        assert_eq!(extract_youtube_id("https://youtu.be/dQw4w9WgXcQ?t=30"), Some("dQw4w9WgXcQ".into()));
        assert_eq!(
            extract_youtube_id("https://www.youtube.com/shorts/dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            extract_youtube_id("https://www.youtube.com/embed/dQw4w9WgXcQ?rel=0"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(extract_youtube_id("https://www.youtube.com/watch?v=short"), None);
        assert_eq!(extract_youtube_id("https://open.spotify.com/track/dQw4w9WgXcQ"), None);
    }

    #[test]
    fn parses_filters_and_merges_segments() {
        let json = r#"[
            {"videoID":"other123456","segments":[{"category":"music_offtopic","segment":[0,99]}]},
            {"videoID":"dQw4w9WgXcQ","segments":[
                {"category":"sponsor","segment":[10,20]},
                {"category":"music_offtopic","segment":[120,140]},
                {"category":"music_offtopic","segment":[0,15.5]},
                {"category":"music_offtopic","segment":[15.52,28.0]}
            ]}
        ]"#;
        let segs = parse_segments(json, "dQw4w9WgXcQ");
        assert_eq!(segs, vec![(0.0, 28.0), (120.0, 140.0)]);
        assert!((total_offtopic_s(&segs) - 48.0).abs() < 1e-9);
    }

    #[test]
    fn shifts_intro_and_mid_song_dialogue() {
        let segs = vec![(0.0, 28.0), (120.0, 145.0)];
        // Trước đoạn hội thoại: chỉ cộng intro 28s.
        assert!((shift_studio_time(0.0, &segs) - 28.0).abs() < 1e-9);
        assert!((shift_studio_time(50.0, &segs) - 78.0).abs() < 1e-9);
        // Sau đoạn hội thoại (sau khi đã cộng intro, 92+28=120): cộng thêm 25s.
        assert!((shift_studio_time(95.0, &segs) - 148.0).abs() < 1e-9);
    }

    #[test]
    fn filters_negative_votes_non_skip_and_tiny_segments() {
        let json = r#"[
            {"videoID":"IcrbM1l_BoI","segments":[
                {"category":"music_offtopic","actionType":"skip","segment":[0,0.296],"votes":2},
                {"category":"music_offtopic","actionType":"skip","segment":[10,20],"votes":-1},
                {"category":"music_offtopic","actionType":"mute","segment":[30,45],"votes":5},
                {"category":"music_offtopic","actionType":"skip","segment":[197.363,209.247],"votes":4},
                {"category":"music_offtopic","actionType":"skip","segment":[246.353,272.461],"votes":0}
            ]}
        ]"#;
        let segs = parse_segments(json, "IcrbM1l_BoI");
        assert_eq!(segs, vec![(197.363, 209.247), (246.353, 272.461)]);
        assert_eq!(intro_end_s(&segs), None);
        assert_eq!(intro_end_s(&[(0.0, 26.44), (266.5, 301.4)]), Some(26.44));
        assert_eq!(intro_end_s(&[(0.0, 1.2)]), None);
    }

    #[test]
    fn detects_mv_timed_vs_mislabeled_studio_lyrics() {
        use crate::lrc::{LyricLine, Lyrics};
        let mk = |times: &[f64]| Lyrics {
            lines: times.iter().map(|&t| LyricLine::new(t, "line")).collect(),
            synced: true,
            mv_shifted: false,
        };
        // Wake Me Up (IcrbM1l_BoI): MV 272s, vocals end ~194s, offtopic after vocals.
        let wake_segs = vec![(197.363, 209.247), (246.353, 272.461)];
        assert!(lyrics_look_mv_timed(&mk(&[8.12, 12.14, 190.15]), Some(272.0), 272, &wake_segs));
        // Blinding Lights MV: 263s, intro [0..23.1], first line at 35.99s.
        let bl_segs = vec![(0.0, 23.09), (241.65, 262.52)];
        assert!(lyrics_look_mv_timed(&mk(&[35.99, 45.0, 180.0]), Some(263.0), 263, &bl_segs));
        // Mislabeled MV-duration Sugar / Lạc Trôi: first line falls inside intro.
        let sugar_segs = vec![(0.0, 26.44), (266.52, 301.38)];
        assert!(!lyrics_look_mv_timed(&mk(&[7.74, 12.0, 45.0]), Some(301.0), 301, &sugar_segs));
        let lt_segs = vec![(0.0, 33.9)];
        assert!(!lyrics_look_mv_timed(&mk(&[27.5, 30.53]), Some(272.0), 272, &lt_segs));
        // Studio duration mismatch -> not MV-timed.
        assert!(!lyrics_look_mv_timed(&mk(&[35.99, 45.0]), Some(203.0), 263, &bl_segs));
        // Mid-song dialogue skit with >=2 lyrics singing straight through -> studio-timed.
        let mid_segs = vec![(100.0, 125.0)];
        assert!(!lyrics_look_mv_timed(
            &mk(&[10.0, 105.0, 112.0, 140.0]),
            Some(240.0),
            240,
            &mid_segs
        ));
    }
}
