//! Nguồn lời bài hát cộng đồng **Unison** (`unison.betterlyrics.org` — hỗ trợ
//! Apple-style TTML đồng bộ từng từ/âm tiết + bản dịch nội tuyến) và **YouTube
//! Music Timed Lyrics** (`ANDROID_MUSIC` `/browse` `MPLY...`), kèm bộ phát hiện
//! lời bài hát bị mất dấu tiếng Việt / tiếng Latin mở rộng.

use crate::lrc::{parse_lrc, LyricLine, LyricWord, Lyrics};
use crate::lrclib::{fold, shares_artist, title_token_overlap, SpeedVariant, TrackQuery, MIN_LINES};
use crate::urlenc::with_query;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const UNISON_API_URL: &str = "https://unison.betterlyrics.org/lyrics";
pub const SOURCE_UNISON: &str = "Unison";
pub const SOURCE_YTM_TIMED: &str = "YT Music";

pub const ANDROID_MUSIC_UA: &str = "com.google.android.apps.youtube.music/9.50.51 (Linux; U; Android 14) gzip";
pub const ANDROID_MUSIC_CLIENT_NAME: &str = "21";
pub const ANDROID_MUSIC_CLIENT_VERSION: &str = "9.50.51";
pub const YTM_TIMED_LYRICS_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false&fields=contents/elementRenderer/newElement/type/componentType/model/timedLyricsModel/lyricsData/timedLyricsData(lyricLine,cueRange)";

/// Tạo URL truy vấn GET tới Unison (`unison.betterlyrics.org/lyrics`).
pub fn unison_lookup_url(video_id: Option<&str>, q: &TrackQuery) -> String {
    let vid = video_id.unwrap_or("").trim();
    let dur = q.duration_s.to_string();
    let mut pairs = vec![
        ("v", vid),
        ("song", q.title.trim()),
        ("artist", q.artist.trim()),
        ("duration", dur.as_str()),
    ];
    if !q.album.trim().is_empty() {
        pairs.push(("album", q.album.trim()));
    }
    with_query(UNISON_API_URL, &pairs)
}

/// Phân tích phản hồi JSON của Unison, kiểm tra khớp bài hát (nếu không khớp trực tiếp `videoId`)
/// và giải mã nội dung TTML / LRC / văn bản thuần thành `(Lyrics, studio_duration_s)`.
pub fn parse_unison_response(
    json_text: &str,
    expected_video_id: Option<&str>,
    q: &TrackQuery,
    _variant: SpeedVariant,
) -> Option<(Lyrics, Option<f64>)> {
    let root: Value = serde_json::from_str(json_text).ok()?;
    if root.get("success").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let data = root.get("data").unwrap_or(&root);
    let raw_lyrics = data.get("lyrics").and_then(Value::as_str)?.trim();
    if raw_lyrics.is_empty() {
        return None;
    }

    let resp_vid = data.get("videoId").and_then(Value::as_str).unwrap_or("").trim();
    let exact_vid_match = expected_video_id
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .is_some_and(|v| v == resp_vid);

    if !exact_vid_match {
        let resp_song = data.get("song").and_then(Value::as_str).unwrap_or("");
        let resp_artist = data.get("artist").and_then(Value::as_str).unwrap_or("");
        let want_t = fold(&q.title);
        let got_t = fold(resp_song);
        if !want_t.is_empty() && !got_t.is_empty() && title_token_overlap(&want_t, &got_t) < 0.55 {
            return None;
        }
        if !q.artist.trim().is_empty() && !resp_artist.trim().is_empty() && !shares_artist(&q.artist, resp_artist) {
            return None;
        }
    }

    if raw_lyrics.contains("<tt") && raw_lyrics.contains("<p") {
        let (lyr, dur) = parse_ttml_lyrics(raw_lyrics)?;
        if lyr.text_lines() >= MIN_LINES {
            return Some((lyr, dur));
        }
    }

    let lrc = parse_lrc(raw_lyrics);
    if lrc.text_lines() >= MIN_LINES {
        return Some((lrc, None));
    }
    None
}

/// Phân tích định dạng Apple / BetterLyrics TTML (`<tt ...>`) thành `Lyrics` có dấu thời gian
/// từng từ (`LyricWord`) và bản dịch song ngữ (`ttm:role="x-translation"`).
pub fn parse_ttml_lyrics(ttml: &str) -> Option<(Lyrics, Option<f64>)> {
    let body_dur = find_tag_attr_in_doc(ttml, "body", "dur").and_then(|s| parse_ttml_time(&s));
    let mut lines: Vec<LyricLine> = Vec::new();
    let mut search_pos = 0usize;

    while let Some(p_rel) = ttml[search_pos..].find("<p") {
        let p_start = search_pos + p_rel;
        let after_p = &ttml[p_start + 2..];
        if !after_p.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/') {
            search_pos = p_start + 2;
            continue;
        }
        let Some(open_end_rel) = ttml[p_start..].find('>') else {
            break;
        };
        let open_tag = &ttml[p_start..p_start + open_end_rel + 1];
        if open_tag.ends_with("/>") {
            search_pos = p_start + open_end_rel + 1;
            continue;
        }
        let inner_start = p_start + open_end_rel + 1;
        let Some(close_rel) = ttml[inner_start..].find("</p>") else {
            break;
        };
        let inner = &ttml[inner_start..inner_start + close_rel];
        search_pos = inner_start + close_rel + 4;

        let line_begin = extract_xml_attr(open_tag, "begin").and_then(|s| parse_ttml_time(&s));
        if let Some(parsed_line) = parse_ttml_paragraph(inner, line_begin) {
            if !parsed_line.text.trim().is_empty() {
                lines.push(parsed_line);
            }
        }
    }

    if lines.is_empty() {
        return None;
    }
    let synced = lines.iter().any(|l| l.time_s > 0.0 || !l.words.is_empty());
    lines.sort_by(|a, b| a.time_s.partial_cmp(&b.time_s).unwrap_or(std::cmp::Ordering::Equal));
    Some((
        Lyrics {
            lines,
            synced,
            mv_shifted: false,
        },
        body_dur,
    ))
}

fn parse_ttml_paragraph(inner: &str, line_begin: Option<f64>) -> Option<LyricLine> {
    let mut words: Vec<LyricWord> = Vec::new();
    let mut line_text = String::new();
    let mut translation: Option<String> = None;
    let mut cursor = 0usize;

    while cursor < inner.len() {
        if let Some(tag_rel) = inner[cursor..].find('<') {
            let plain_before = &inner[cursor..cursor + tag_rel];
            if !plain_before.is_empty() {
                let unesc = unescape_xml(plain_before);
                append_preserving_single_space(&mut line_text, &unesc);
                if let Some(prev) = words.last_mut() {
                    append_preserving_single_space(&mut prev.text, &unesc);
                }
            }
            let tag_start = cursor + tag_rel;
            let Some(tag_end_rel) = inner[tag_start..].find('>') else {
                break;
            };
            let open_tag = &inner[tag_start..tag_start + tag_end_rel + 1];
            let after_open = tag_start + tag_end_rel + 1;

            if open_tag.starts_with("<span") && !open_tag.ends_with("/>") {
                if let Some((span_inner, after_span)) = extract_balanced_span(inner, after_open) {
                    let role = extract_xml_attr(open_tag, "ttm:role")
                        .or_else(|| extract_xml_attr(open_tag, "role"))
                        .unwrap_or_default();
                    if role == "x-translation" {
                        let clean_tr = strip_xml_tags_and_unescape(span_inner).trim().to_string();
                        if !clean_tr.is_empty() {
                            translation = Some(clean_tr);
                        }
                    } else if role == "x-roman" {
                        // Bỏ qua dòng phiên âm phụ để không ghép dính vào văn bản câu hát chính.
                    } else if role == "x-bg" {
                        // Lời bè phụ: trích văn bản gọn trong ngoặc nếu câu chính đã có chữ.
                        let bg_txt = strip_xml_tags_and_unescape(span_inner).trim().to_string();
                        if !bg_txt.is_empty() {
                            if !line_text.is_empty() && !line_text.ends_with(' ') {
                                line_text.push(' ');
                            }
                            if bg_txt.starts_with('(') {
                                line_text.push_str(&bg_txt);
                            } else {
                                line_text.push('(');
                                line_text.push_str(&bg_txt);
                                line_text.push(')');
                            }
                        }
                    } else {
                        let w_begin = extract_xml_attr(open_tag, "begin").and_then(|s| parse_ttml_time(&s));
                        let w_end = extract_xml_attr(open_tag, "end").and_then(|s| parse_ttml_time(&s));
                        let raw_word = strip_xml_tags_and_unescape(span_inner);
                        let trimmed_word = raw_word.trim();
                        if !trimmed_word.is_empty() {
                            let starts_ws = raw_word.chars().next().is_some_and(char::is_whitespace);
                            let ends_ws = raw_word.chars().last().is_some_and(char::is_whitespace);
                            // Nếu trước `<span ...>` có khoảng trắng (hoặc bản thân span có khoảng trắng), chèn dấu cách giữa 2 từ.
                            if !line_text.is_empty() && !line_text.ends_with(' ') && starts_ws {
                                line_text.push(' ');
                            }
                            if starts_ws {
                                if let Some(prev) = words.last_mut() {
                                    if !prev.text.is_empty() && !prev.text.ends_with(' ') {
                                        prev.text.push(' ');
                                    }
                                }
                            }
                            let word_for_box = if ends_ws {
                                format!("{trimmed_word} ")
                            } else {
                                trimmed_word.to_string()
                            };
                            line_text.push_str(trimmed_word);
                            if ends_ws {
                                line_text.push(' ');
                            }
                            if let Some(wb) = w_begin {
                                let dur = w_end.map(|we| (we - wb).max(0.02)).unwrap_or(0.25);
                                words.push(LyricWord {
                                    time_s: wb,
                                    duration_s: dur,
                                    text: word_for_box,
                                });
                            }
                        }
                    }
                    cursor = after_span;
                    continue;
                }
            }
            cursor = after_open;
        } else {
            let unesc = unescape_xml(&inner[cursor..]);
            append_preserving_single_space(&mut line_text, &unesc);
            if let Some(prev) = words.last_mut() {
                append_preserving_single_space(&mut prev.text, &unesc);
            }
            break;
        }
    }

    if let Some(last) = words.last_mut() {
        let trimmed_len = last.text.trim_end().len();
        last.text.truncate(trimmed_len);
    }

    let clean_text = collapse_horizontal_spaces(&line_text);
    if clean_text.is_empty() {
        return None;
    }
    let start_s = line_begin.or_else(|| words.first().map(|w| w.time_s)).unwrap_or(0.0);
    Some(LyricLine {
        time_s: start_s,
        text: clean_text,
        translation,
        words,
    })
}

fn extract_balanced_span(s: &str, start_inner: usize) -> Option<(&str, usize)> {
    let mut depth = 1i32;
    let mut pos = start_inner;
    while let Some(rel) = s[pos..].find('<') {
        let idx = pos + rel;
        let tail = &s[idx..];
        if tail.starts_with("</span") {
            let close_gt = tail.find('>')?;
            depth -= 1;
            if depth == 0 {
                return Some((&s[start_inner..idx], idx + close_gt + 1));
            }
            pos = idx + close_gt + 1;
        } else if tail.starts_with("<span") {
            let open_gt = tail.find('>')?;
            if !tail[..open_gt + 1].ends_with("/>") {
                depth += 1;
            }
            pos = idx + open_gt + 1;
        } else {
            pos = idx + 1;
        }
    }
    None
}

fn strip_xml_tags_and_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
    }
    unescape_xml(&out)
}

fn append_preserving_single_space(dst: &mut String, piece: &str) {
    for ch in piece.chars() {
        if ch.is_whitespace() {
            if !dst.is_empty() && !dst.ends_with(' ') {
                dst.push(' ');
            }
        } else {
            dst.push(ch);
        }
    }
}

fn collapse_horizontal_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

fn find_tag_attr_in_doc(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let pat = format!("<{tag}");
    let start = xml.find(&pat)?;
    let end_rel = xml[start..].find('>')?;
    extract_xml_attr(&xml[start..start + end_rel + 1], attr)
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let pat = format!("{attr}={quote}");
        if let Some(pos) = tag.find(&pat) {
            let prev_ok = pos == 0 || tag.as_bytes()[pos - 1].is_ascii_whitespace() || tag.as_bytes()[pos - 1] == b'<';
            if prev_ok {
                let val_start = pos + pat.len();
                let end_rel = tag[val_start..].find(quote)?;
                return Some(unescape_xml(&tag[val_start..val_start + end_rel]));
            }
        }
    }
    None
}

/// Giải mã biểu thức thời gian TTML (`"0:14.445"`, `"01:02:03.50"`, `"14.445s"`, `"14445ms"`).
pub fn parse_ttml_time(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(ms_str) = s.strip_suffix("ms") {
        let ms: f64 = ms_str.trim().parse().ok()?;
        return (ms.is_finite() && ms >= 0.0).then_some(ms / 1000.0);
    }
    if let Some(sec_str) = s.strip_suffix('s') {
        let sec: f64 = sec_str.trim().parse().ok()?;
        return (sec.is_finite() && sec >= 0.0).then_some(sec);
    }
    let parts: Vec<&str> = s.split(':').collect();
    let total = match parts.as_slice() {
        [sec] => sec.parse::<f64>().ok()?,
        [min, sec] => {
            let m: f64 = min.parse().ok()?;
            let sc: f64 = sec.parse().ok()?;
            m * 60.0 + sc
        }
        [hr, min, sec] => {
            let h: f64 = hr.parse().ok()?;
            let m: f64 = min.parse().ok()?;
            let sc: f64 = sec.parse().ok()?;
            h * 3600.0 + m * 60.0 + sc
        }
        _ => return None,
    };
    (total.is_finite() && total >= 0.0).then_some(total)
}

fn unescape_xml(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------ YouTube Music Official Timed Lyrics (ANDROID_MUSIC)

/// Trích xuất mã tab lời bài hát `MPLY...` từ phản hồi `/youtubei/v1/next` của YouTube Music.
pub fn extract_ytm_lyrics_browse_id(next_json: &str) -> Option<String> {
    for prefix in ["\"browseId\":\"MPLY", "\"browseId\": \"MPLY"] {
        if let Some(idx) = next_json.find(prefix) {
            let start = idx + prefix.len() - 4; // giữ chữ "MPLY"
            let rest = &next_json[start..];
            let end = rest.find('"')?;
            let id = rest[..end].trim();
            if id.len() >= 6 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// Tạo thân JSON gọi `ANDROID_MUSIC` `/browse` lấy lời có mốc thời gian cho `MPLY...`.
pub fn build_ytm_timed_lyrics_body(lyrics_browse_id: &str) -> String {
    json!({
        "context": {
            "client": {
                "clientName": "ANDROID_MUSIC",
                "clientVersion": ANDROID_MUSIC_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        },
        "browseId": lyrics_browse_id.trim()
    })
    .to_string()
}

/// Phân tích danh sách dòng lời có thời gian (`timedLyricsData`) từ `ANDROID_MUSIC` `/browse`.
pub fn parse_ytm_timed_lyrics(json_text: &str) -> Option<Lyrics> {
    let root: Value = serde_json::from_str(json_text).ok()?;
    let arr = find_timed_lyrics_array(&root)?;
    let mut lines = Vec::with_capacity(arr.len());
    for item in arr {
        let text = item.get("lyricLine").and_then(Value::as_str).unwrap_or("").trim();
        if text.is_empty() || text == "♪" {
            continue;
        }
        let start_ms = item
            .pointer("/cueRange/startTimeMilliseconds")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
            .unwrap_or(0.0);
        lines.push(LyricLine::new((start_ms / 1000.0).max(0.0), text));
    }
    if lines.len() < MIN_LINES {
        return None;
    }
    let synced = lines.iter().any(|l| l.time_s > 0.0);
    lines.sort_by(|a, b| a.time_s.partial_cmp(&b.time_s).unwrap_or(std::cmp::Ordering::Equal));
    Some(Lyrics {
        lines,
        synced,
        mv_shifted: false,
    })
}

fn find_timed_lyrics_array(node: &Value) -> Option<&Vec<Value>> {
    match node {
        Value::Object(map) => {
            if let Some(arr) = map.get("timedLyricsData").and_then(Value::as_array) {
                return Some(arr);
            }
            for v in map.values() {
                if let Some(found) = find_timed_lyrics_array(v) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_timed_lyrics_array),
        _ => None,
    }
}

// ------------------------------------------------------------ Phát hiện lời bài hát bị mất dấu (Garbled Diacritics)

/// Kiểm tra xem `candidate` có bị mất dấu tiếng Việt / chữ Latin mở rộng so với các nguồn khác không.
/// Ví dụ một bản lời từ nguồn ngoại chỉ còn chữ không dấu hoặc rụng ký tự có dấu trong khi nguồn khác có dấu đầy đủ.
pub fn is_garbled_against(candidate: &Lyrics, others: &[Lyrics]) -> bool {
    if others.is_empty() {
        return false;
    }
    let cand_words = collect_lyric_words(candidate);
    if cand_words.is_empty() {
        return false;
    }

    let mut checks = Vec::new();
    for other in others {
        let ref_words = collect_lyric_words(other);
        if ref_words.is_empty() {
            continue;
        }
        let accented: Vec<&String> = ref_words.keys().filter(|w| has_latin_diacritic(w)).collect();
        let plain: Vec<&String> = ref_words.keys().filter(|w| w.is_ascii()).collect();
        if accented.is_empty() || plain.is_empty() {
            continue;
        }
        let total_occurrences: usize = ref_words.values().sum();
        let accented_occurrences: usize = accented.iter().map(|w| ref_words[*w]).sum();
        if accented_occurrences * 10 < total_occurrences {
            continue;
        }
        let plain_overlap = plain.iter().filter(|w| cand_words.contains_key(**w)).count() as f32 / plain.len() as f32;
        if plain_overlap < 0.5 {
            continue;
        }
        let accented_overlap = accented.iter().filter(|w| cand_words.contains_key(**w)).count() as f32 / accented.len() as f32;
        checks.push(accented_overlap < plain_overlap * 0.5);
    }

    !checks.is_empty() && checks.into_iter().all(|lost| lost)
}

fn has_latin_diacritic(word: &str) -> bool {
    word.chars().any(|c| matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}'))
}

fn collect_lyric_words(l: &Lyrics) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for line in &l.lines {
        let lc = line.text.to_lowercase();
        for w in lc.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() > 2) {
            *map.entry(w.to_string()).or_default() += 1;
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unison_ttml_word_synced_and_translations() {
        let json_sample = r#"{
            "success": true,
            "data": {
                "videoId": "Xk_vH2uOb2c",
                "song": "hey boyyy",
                "artist": "Slayyyter",
                "lyrics": "<tt xmlns=\"http://www.w3.org/ns/ttml\"><body dur=\"3:38.500\"><div><p begin=\"0:01.640\" end=\"0:02.550\"><span begin=\"0:01.640\" end=\"0:02.100\">Hey,</span> <span begin=\"0:02.100\" end=\"0:02.550\">boy</span><span ttm:role=\"x-translation\">Này chàng trai</span></p><p begin=\"0:05.200\" end=\"0:06.100\"><span begin=\"0:05.200\" end=\"0:05.600\">Oh</span> <span begin=\"0:05.600\" end=\"0:06.100\">yeah</span></p><p begin=\"0:08.000\" end=\"0:10.000\"><span begin=\"0:08.000\" end=\"0:09.000\">I&apos;m</span> <span begin=\"0:09.000\" end=\"0:10.000\">falling</span></p><p begin=\"0:12.000\" end=\"0:14.000\"><span begin=\"0:12.000\" end=\"0:14.000\">Tonight</span></p></div></body></tt>"
            }
        }"#;
        let q = TrackQuery {
            title: "hey boyyy".into(),
            artist: "Slayyyter".into(),
            album: String::new(),
            duration_s: 218,
        };
        let (lyr, dur) = parse_unison_response(json_sample, Some("Xk_vH2uOb2c"), &q, SpeedVariant::Normal).expect("parsed unison");
        assert!(lyr.synced);
        assert_eq!(dur, Some(218.5));
        assert_eq!(lyr.lines.len(), 4);
        assert_eq!(lyr.lines[0].text, "Hey, boy");
        assert_eq!(lyr.lines[0].words.len(), 2);
        assert_eq!(lyr.lines[0].words[0].text, "Hey, ");
        assert_eq!(lyr.lines[0].words[1].text, "boy");
        assert!((lyr.lines[0].words[0].time_s - 1.640).abs() < 1e-6);
        assert_eq!(lyr.lines[0].translation.as_deref(), Some("Này chàng trai"));
        assert_eq!(lyr.lines[2].text, "I'm falling");
        assert_eq!(
            lyr.lines[2].words.iter().map(|w| w.text.as_str()).collect::<String>(),
            "I'm falling"
        );
    }

    #[test]
    fn ttml_preserves_spaces_between_spans_and_keeps_syllables_joined() {
        let ttml = r#"<tt><body><div>
            <p begin="0:01.0" end="0:04.0"><span begin="0:01.0" end="0:01.5">Nếu</span> <span begin="0:01.5" end="0:02.0">có</span> <span begin="0:02.0" end="0:02.5">thể</span></p>
            <p begin="0:05.0" end="0:08.0"><span begin="0:05.0" end="0:05.5">fall</span><span begin="0:05.5" end="0:06.0">ing</span> <span begin="0:06.0" end="0:07.0">down</span></p>
            <p begin="0:09.0" end="0:11.0"><span begin="0:09.0" end="0:09.5">nói</span>, <span begin="0:09.5" end="0:10.5">đâu</span></p>
        </div></body></tt>"#;
        let (lyr, _) = parse_ttml_lyrics(ttml).expect("ttml");
        let joined = |i: usize| lyr.lines[i].words.iter().map(|w| w.text.as_str()).collect::<String>();
        assert_eq!(joined(0), "Nếu có thể");
        assert_eq!(joined(1), "falling down");
        assert_eq!(joined(2), "nói, đâu");
    }

    #[test]
    fn parses_ytm_lyrics_browse_id_and_timed_lyrics() {
        let next_sample = r#"{"tabs":[{"tabRenderer":{"title":"Lyrics","endpoint":{"browseEndpoint":{"browseId":"MPLYt_abc123_XYZ"}}}}]}"#;
        assert_eq!(extract_ytm_lyrics_browse_id(next_sample).as_deref(), Some("MPLYt_abc123_XYZ"));

        let timed_sample = r#"{
            "contents": {
                "elementRenderer": {
                    "newElement": {
                        "type": {
                            "componentType": {
                                "model": {
                                    "timedLyricsModel": {
                                        "lyricsData": {
                                            "timedLyricsData": [
                                                {"lyricLine": "Câu hát đầu tiên", "cueRange": {"startTimeMilliseconds": "12500", "endTimeMilliseconds": "16000"}},
                                                {"lyricLine": "Câu hát thứ hai", "cueRange": {"startTimeMilliseconds": "16200", "endTimeMilliseconds": "20000"}},
                                                {"lyricLine": "Câu hát thứ ba", "cueRange": {"startTimeMilliseconds": "20500", "endTimeMilliseconds": "24000"}},
                                                {"lyricLine": "Câu hát thứ tư", "cueRange": {"startTimeMilliseconds": "24500", "endTimeMilliseconds": "28000"}}
                                            ]
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }"#;
        let lyr = parse_ytm_timed_lyrics(timed_sample).expect("timed lyrics");
        assert!(lyr.synced);
        assert_eq!(lyr.lines.len(), 4);
        assert!((lyr.lines[0].time_s - 12.5).abs() < 1e-6);
        assert_eq!(lyr.lines[0].text, "Câu hát đầu tiên");
    }

    #[test]
    fn detects_garbled_lost_diacritics_in_vietnamese_lyrics() {
        let good = Lyrics::plain("Chiều nay mưa rơi trên phố nhỏ\nEm đi về đâu giữa đêm buồn\nThank you baby tonight");
        let broken = Lyrics::plain("Chieu nay mua roi tren pho nho\nEm di ve dau giua dem buon\nThank you baby tonight");
        assert!(is_garbled_against(&broken, std::slice::from_ref(&good)));
        assert!(!is_garbled_against(&good, &[broken]));
    }
}
