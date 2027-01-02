//! Dự phòng lời bài hát từ NetEase Cloud Music (hỗ trợ tốt CJK, bản dịch
//! song ngữ `tlyric` và dấu thời gian cấp từ YRC).
//!
//! Mô-đun này chỉ xây dựng URL, phân tích JSON và chấm điểm kết quả khớp.
//! Việc gọi HTTP và circuit breaker nằm trong `app/src/services/lyrics.rs`.

use crate::lrc::{parse_lrc, parse_yrc, Lyrics};
use crate::lrclib::{
    fold, shares_artist, speed_scale_ratio, title_before_translation, title_token_overlap, SpeedVariant, TrackQuery, MAX_DURATION_DIFF_S,
    MIN_LINES,
};
use crate::urlenc::with_query;
use serde::{Deserialize, Serialize};

pub const SEARCH_BASE: &str = "https://music.163.com/api/search/get";
pub const LYRIC_BASE: &str = "https://music.163.com/api/song/lyric";

#[derive(Clone, Debug, PartialEq)]
pub struct NeteaseSong {
    pub id: u64,
    pub name: String,
    pub artists: String,
    pub duration_s: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NeteaseLyricPayload {
    #[serde(default)]
    pub yrc: Option<String>,
    #[serde(default)]
    pub lrc: Option<String>,
    #[serde(default)]
    pub tlyric: Option<String>,
}

pub fn search_url(q: &TrackQuery) -> String {
    let bare = title_before_translation(&q.title);
    let eff_title = bare.as_deref().unwrap_or_else(|| q.title.trim());
    let query = if q.artist.trim().is_empty() {
        eff_title.to_string()
    } else {
        format!("{} {}", q.artist.trim(), eff_title)
    };
    with_query(SEARCH_BASE, &[("type", "1"), ("limit", "8"), ("s", &query)])
}

pub fn lyric_url(song_id: u64) -> String {
    format!("{LYRIC_BASE}?id={song_id}&lv=1&tv=1&yv=1")
}

#[derive(Deserialize)]
struct SearchResp {
    #[serde(default)]
    result: Option<SearchResult>,
}

#[derive(Deserialize)]
struct SearchResult {
    #[serde(default)]
    songs: Vec<RawSong>,
}

#[derive(Deserialize)]
struct RawSong {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    artists: Vec<RawArtist>,
    #[serde(default)]
    duration: f64,
}

#[derive(Deserialize)]
struct RawArtist {
    #[serde(default)]
    name: String,
}

pub fn parse_search(json: &str) -> Result<Vec<NeteaseSong>, String> {
    let resp: SearchResp = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let songs = resp
        .result
        .map(|r| {
            r.songs
                .into_iter()
                .map(|s| NeteaseSong {
                    id: s.id,
                    name: s.name,
                    artists: s.artists.into_iter().map(|a| a.name).collect::<Vec<_>>().join(", "),
                    duration_s: (s.duration / 1000.0).max(0.0),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(songs)
}

/// Chọn bài hát khớp chặt trên NetEase: trùng lặp từ tiêu đề >= 60%, kiểm tra
/// thời lượng <= 25s (hoặc tỷ lệ tốc độ hợp lệ với Slowed / SpedUp).
pub fn best_match<'a>(songs: &'a [NeteaseSong], q: &TrackQuery, variant: SpeedVariant) -> Option<&'a NeteaseSong> {
    let want_title = fold(&q.title);
    let want_bare = title_before_translation(&q.title)
        .map(|s| fold(&s))
        .filter(|s| !s.is_empty() && *s != want_title);
    let want_artist = fold(&q.artist);
    if want_title.is_empty() {
        return None;
    }
    songs
        .iter()
        .filter_map(|s| {
            let cand_title = fold(&s.name);
            let mut overlap = title_token_overlap(&want_title, &cand_title);
            if let Some(ref bare) = want_bare {
                overlap = overlap.max(title_token_overlap(bare, &cand_title));
            }
            if overlap < 0.60 {
                return None;
            }
            let mut score = if cand_title == want_title {
                45
            } else if want_bare.as_deref() == Some(cand_title.as_str()) {
                43
            } else {
                (overlap * 35.0).round() as i32
            };
            if !want_artist.is_empty() {
                let cand_artist = fold(&s.artists);
                if cand_artist == want_artist {
                    score += 30;
                } else if shares_artist(&q.artist, &s.artists) {
                    score += 25;
                } else if !cand_artist.is_empty() && (cand_artist.contains(&want_artist) || want_artist.contains(&cand_artist)) {
                    score += 15;
                }
            }
            if q.duration_s > 0 && s.duration_s > 0.0 {
                match variant {
                    SpeedVariant::Normal => {
                        let diff = (s.duration_s - q.duration_s as f64).abs();
                        if diff > MAX_DURATION_DIFF_S {
                            return None;
                        }
                        if diff <= 2.0 {
                            score += 25;
                        } else if diff <= 8.0 {
                            score += 12;
                        }
                    }
                    _ => {
                        speed_scale_ratio(variant, Some(s.duration_s), q.duration_s)?;
                        score += 15;
                    }
                }
            }
            let neg_diff = if q.duration_s > 0 && s.duration_s > 0.0 {
                -((s.duration_s - q.duration_s as f64).abs() * 1000.0).round() as i64
            } else {
                i64::MIN
            };
            (score >= 45).then_some(((score, neg_diff), s))
        })
        .max_by_key(|(k, _)| *k)
        .map(|(_, s)| s)
}

#[derive(Deserialize)]
struct LyricResp {
    #[serde(default)]
    yrc: Option<LyricField>,
    #[serde(default)]
    lrc: Option<LyricField>,
    #[serde(default)]
    tlyric: Option<LyricField>,
}

#[derive(Deserialize)]
struct LyricField {
    #[serde(default)]
    lyric: Option<String>,
}

pub fn parse_lyric_payload(json: &str) -> Result<NeteaseLyricPayload, String> {
    let resp: LyricResp = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let clean = |f: Option<LyricField>| f.and_then(|x| x.lyric).filter(|s| !s.trim().is_empty());
    Ok(NeteaseLyricPayload {
        yrc: clean(resp.yrc),
        lrc: clean(resp.lrc),
        tlyric: clean(resp.tlyric),
    })
}

/// Dựng `Lyrics` từ payload NetEase: ưu tiên YRC cấp từ, rơi về LRC thường,
/// sau đó ghép bản dịch `tlyric` nếu có.
pub fn build_lyrics(payload: &NeteaseLyricPayload) -> Option<Lyrics> {
    let mut best = payload
        .yrc
        .as_deref()
        .map(parse_yrc)
        .filter(|l| l.synced && l.text_lines() >= MIN_LINES);
    if best.is_none() {
        best = payload.lrc.as_deref().map(parse_lrc).filter(|l| l.text_lines() >= MIN_LINES);
    }
    let mut lyrics = best?;
    if let Some(tlyric) = payload.tlyric.as_deref() {
        lyrics.merge_translation(tlyric);
    }
    Some(lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_and_picks_strict_match() {
        let json = r#"{"result":{"songs":[
            {"id":1,"name":"Completely Different","artists":[{"name":"Someone"}],"duration":200000},
            {"id":2,"name":"Paper Boats","artists":[{"name":"The Lanterns"}],"duration":240000},
            {"id":3,"name":"Paper Boats","artists":[{"name":"The Lanterns"}],"duration":201000}
        ]}}"#;
        let songs = parse_search(json).unwrap();
        let q = TrackQuery {
            title: "Paper Boats".into(),
            artist: "The Lanterns".into(),
            album: String::new(),
            duration_s: 200,
        };
        assert_eq!(best_match(&songs, &q, SpeedVariant::Normal).map(|s| s.id), Some(3));
        assert_eq!(
            best_match(
                &songs,
                &TrackQuery {
                    duration_s: 165,
                    ..q.clone()
                },
                SpeedVariant::SpedUp
            )
            .map(|s| s.id),
            Some(3)
        );
    }

    #[test]
    fn builds_yrc_with_bilingual_translation_and_lrc_fallback() {
        let json = r#"{
            "yrc":{"lyric":"[1000,1500](1000,700,0)你(1700,800,0)好\n[3000,1000](3000,1000,0)世界\n[5000,1000](5000,1000,0)再见\n[7000,1000](7000,1000,0)朋友"},
            "lrc":{"lyric":"[00:01.00]你好"},
            "tlyric":{"lyric":"[00:01.00]Hello\n[00:03.00]World\n[00:05.00]Bye\n[00:07.00]Friend"}
        }"#;
        let payload = parse_lyric_payload(json).unwrap();
        let l = build_lyrics(&payload).unwrap();
        assert!(l.synced);
        assert_eq!(l.lines[0].words.len(), 2);
        assert_eq!(l.lines[0].translation.as_deref(), Some("Hello"));
        assert_eq!(l.lines[3].translation.as_deref(), Some("Friend"));
    }

    #[test]
    fn search_url_avoids_web_endpoint_and_rejects_encrypted_hex() {
        let q = TrackQuery {
            title: "Gurenge".into(),
            artist: "LiSA".into(),
            album: String::new(),
            duration_s: 236,
        };
        let url = search_url(&q);
        assert!(url.starts_with("https://music.163.com/api/search/get?"));
        assert!(!url.contains("/api/search/get/web"));
        assert!(parse_search(r#"{"result":"35b1748964af","code":200,"abroad":true}"#).is_err());
    }
}
