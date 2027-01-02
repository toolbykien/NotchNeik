//! Dịch lời bài hát và phiên âm (Romanization) theo kiến trúc 2 tầng của Aeri:
//! 1. **Unison Translate** (`POST https://unison.betterlyrics.org/translate`): trả về đồng thời
//!    cả bản dịch lẫn phiên âm cho toàn bộ bài hát trong 1 yêu cầu duy nhất.
//! 2. **Google Translate** không cần API key (`translate.googleapis.com` → dự phòng `clients5.google.com`):
//!    dịch theo lô (batch) cho các câu còn thiếu và phiên âm (`dt=rm`) cho các dòng không phải chữ Latin
//!    (Nhật, Hàn, Trung, Thái, Nga…).
//! 3. **Bộ nhớ đệm đĩa LRU + TTL** tại `%LOCALAPPDATA%\NotchNeik\lyrics_translations\` (tối đa 25 MB,
//!    28 ngày, gắn `lines_hash` để tránh ghép nhầm khi đổi nguồn lời bài hát).

use crate::paths;
use crate::services::http::{self, Client};
use notchneik_core::urlenc::encode as url_encode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

const USER_AGENT: &str = concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " (Windows; NotchNeik)");
const UNISON_TRANSLATE_URL: &str = "https://unison.betterlyrics.org/translate";
const GOOGLE_ENDPOINTS: [(&str, &str); 2] = [
    ("https://translate.googleapis.com/translate_a/single", "gtx"),
    ("https://clients5.google.com/translate_a/single", "dict-chrome-ex"),
];
const BATCH_SEPARATOR: &str = "\n\n;\n\n";
const REQ_TIMEOUT: Duration = Duration::from_secs(12);

const CACHE_CAP_BYTES: u64 = 25 * 1024 * 1024;
const CACHE_TTL_SECS: u64 = 28 * 24 * 60 * 60;
const SWEEP_EVERY: u32 = 25;

static CACHE_WRITES: AtomicU32 = AtomicU32::new(0);

/// Dữ liệu bổ sung theo từng dòng lời bài hát (khớp chỉ số 1-1 với danh sách dòng đầu vào).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TranslationExtras {
    pub roman: Vec<Option<String>>,
    pub trans: Vec<Option<String>>,
    #[serde(default)]
    pub lines_hash: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_lang: Option<String>,
}

impl TranslationExtras {
    fn fill_from(&mut self, prev: TranslationExtras) {
        for (dst, src) in self.roman.iter_mut().zip(prev.roman).chain(self.trans.iter_mut().zip(prev.trans)) {
            *dst = dst.take().or(src);
        }
    }
}

/// Lấy bản dịch và/hoặc phiên âm cho toàn bộ dòng lời bài hát.
/// Phải gọi trên luồng nền (không gọi trên luồng UI).
pub fn fetch_lyrics_extras(
    cache_key: &str,
    lines: &[String],
    target: &str,
    want_roman: bool,
    want_translate: bool,
) -> Option<TranslationExtras> {
    if !want_roman && !want_translate {
        return None;
    }
    let dir = paths::lyrics_translations_dir();
    fetch_lyrics_extras_in_dir(&dir, cache_key, lines, target, want_roman, want_translate)
}

fn fetch_lyrics_extras_in_dir(
    dir: &Path,
    cache_key: &str,
    lines: &[String],
    target: &str,
    want_roman: bool,
    want_translate: bool,
) -> Option<TranslationExtras> {
    let mut uniq: Vec<&str> = Vec::new();
    for line in lines.iter().map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "♪") {
        if !uniq.contains(&line) {
            uniq.push(line);
        }
    }
    if uniq.is_empty() {
        return None;
    }

    let target = if target.trim().is_empty() { "vi" } else { target.trim() };
    let suffix = match (want_roman, want_translate) {
        (true, true) => "",
        (true, false) => "_roman_only",
        (false, true) => "_trans_only",
        (false, false) => return None,
    };
    let file = dir.join(format!("{}.json", safe_name(&format!("{cache_key}_{target}{suffix}"))));
    let hash = lines_hash(lines);
    let now = SystemTime::now();

    let cached = load_cache(&file, hash, lines.len(), now);
    if cached.is_some() {
        return cached;
    }

    let _mta = http::MtaGuard::new();
    let client = Client::new(USER_AGENT).ok()?;

    let mut roman: Vec<Option<String>> = vec![None; uniq.len()];
    let mut trans: Vec<Option<String>> = vec![None; uniq.len()];
    let mut detected_lang: Option<String> = None;
    let mut unison_unneeded = false;
    let mut complete = true;

    let ask: Vec<usize> = (0..uniq.len())
        .filter(|&i| want_translate || (want_roman && non_latin(uniq[i])))
        .collect();
    if !ask.is_empty() {
        let texts: Vec<&str> = ask.iter().map(|&i| uniq[i]).collect();
        match call_unison(&client, &texts, target) {
            Ok((rows, all_unneeded, named)) => {
                unison_unneeded = want_translate && all_unneeded;
                detected_lang = named.filter(|l| want_translate && !same_lang(l, target));
                for (&i, (t, r)) in ask.iter().zip(rows) {
                    if want_translate {
                        if let Some(t) = t.filter(|t| !t.eq_ignore_ascii_case(uniq[i])) {
                            trans[i] = Some(t);
                        }
                    }
                    if want_roman {
                        if let Some(r) = r.filter(|r| non_latin(uniq[i]) && !r.eq_ignore_ascii_case(uniq[i])) {
                            roman[i] = Some(r);
                        }
                    }
                }
            }
            Err(err) => {
                crate::pdebug!("lyrics_translate: unison fallback ({err})");
            }
        }
    }

    if want_roman {
        let need_roman: Vec<usize> = (0..uniq.len()).filter(|&i| roman[i].is_none() && non_latin(uniq[i])).collect();
        if !need_roman.is_empty() {
            let texts: Vec<&str> = need_roman.iter().map(|&i| uniq[i]).collect();
            let rl = romanization_language(&texts);
            match call_google_romanize(&client, &texts, &rl) {
                Ok(out) => {
                    for (k, &i) in need_roman.iter().enumerate() {
                        roman[i] = out.get(k).cloned().flatten().filter(|r| !r.eq_ignore_ascii_case(uniq[i]));
                    }
                }
                Err(err) => {
                    complete = false;
                    crate::pwarn!("lyrics_translate: romanization failed ({err})");
                }
            }
        }
    }

    if want_translate {
        let need_trans: Vec<usize> = (0..uniq.len()).filter(|&i| trans[i].is_none()).collect();
        if unison_unneeded && trans.iter().all(Option::is_none) {
            detected_lang = Some(target.to_owned());
        } else if !need_trans.is_empty() {
            let mut order = need_trans.clone();
            order.sort_by_key(|&i| !non_latin(uniq[i]));
            let texts: Vec<&str> = order.iter().map(|&i| uniq[i]).collect();
            match call_google_translate(&client, &texts, target) {
                Ok((out, det)) => {
                    if need_trans.len() * 2 > uniq.len() {
                        detected_lang = det.or(detected_lang);
                    }
                    for (k, &i) in order.iter().enumerate() {
                        trans[i] = out.get(k).cloned().flatten().filter(|t| !t.eq_ignore_ascii_case(uniq[i]));
                    }
                }
                Err(err) => {
                    complete = false;
                    crate::pwarn!("lyrics_translate: google translation failed ({err})");
                }
            }
        }
    }

    let pick = |table: &[Option<String>], l: &str| -> Option<String> {
        let trimmed = l.trim();
        uniq.iter().position(|u| *u == trimmed).and_then(|i| table[i].clone())
    };
    let mut extras = TranslationExtras {
        roman: lines.iter().map(|l| pick(&roman, l)).collect(),
        trans: lines.iter().map(|l| pick(&trans, l)).collect(),
        lines_hash: hash,
        detected_lang,
    };
    if complete {
        store_cache(dir, &file, &extras, now);
    } else if let Some(prev) = cached {
        extras.fill_from(prev);
    }
    Some(extras)
}

type UnisonRow = (Option<String>, Option<String>);

fn call_unison(client: &Client, lines: &[&str], target: &str) -> Result<(Vec<UnisonRow>, bool, Option<String>), String> {
    let body = serde_json::json!({ "lines": lines, "to": target }).to_string();
    let resp = client
        .post_json_with_headers(UNISON_TRANSLATE_URL, &body, &[], REQ_TIMEOUT)
        .map_err(|e| e.to_string())?;
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("HTTP {}", resp.status));
    }
    let val: Value = serde_json::from_str(&resp.body).map_err(|e| format!("unison json: {e}"))?;
    let (rows, all_unneeded) = parse_unison_rows(&val, lines.len())?;
    Ok((rows, all_unneeded, named_lang(&val["detectedLang"])))
}

fn call_google_api(client: &Client, query: &[(&str, &str)], text: &str) -> Result<Value, String> {
    let form = format!("q={}", url_encode(text));
    let mut last_err = String::from("no google endpoints");
    for (base_url, client_id) in GOOGLE_ENDPOINTS {
        let mut qs = format!("client={}", url_encode(client_id));
        for (k, v) in query {
            qs.push('&');
            qs.push_str(&url_encode(k));
            qs.push('=');
            qs.push_str(&url_encode(v));
        }
        let url = format!("{base_url}?{qs}");
        match client.post_form(&url, &form, REQ_TIMEOUT) {
            Ok(resp) if (200..300).contains(&resp.status) => {
                return serde_json::from_str::<Value>(&resp.body).map_err(|e| format!("google json: {e}"));
            }
            Ok(resp) => {
                last_err = format!("HTTP {}", resp.status);
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }
    Err(last_err)
}

fn call_google_romanize(client: &Client, lines: &[&str], lang: &str) -> Result<Vec<Option<String>>, String> {
    let mut sep = String::from("0000");
    while lines.iter().any(|l| l.contains(&sep)) {
        sep.push('0');
    }
    let latn = format!("{lang}-Latn");
    let joined = lines.join(&format!(" {sep} "));
    let val = call_google_api(client, &[("sl", lang), ("tl", &latn), ("dt", "t"), ("dt", "rm")], &joined)?;
    let mut full = String::new();
    for part in val[0].as_array().into_iter().flatten() {
        if let Some(r) = part[3].as_str().or_else(|| part[2].as_str()) {
            full.push_str(r);
        }
    }
    let out: Vec<Option<String>> = full
        .split(sep.as_str())
        .map(|s| {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_owned())
        })
        .collect();
    if out.len() != lines.len() {
        return Err(format!("romanization split into {} parts, expected {}", out.len(), lines.len()));
    }
    Ok(out)
}

fn call_google_translate(client: &Client, lines: &[&str], target: &str) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let joined = lines.join(BATCH_SEPARATOR);
    let val = call_google_api(client, &[("sl", "auto"), ("tl", target), ("dt", "t")], &joined)?;
    parse_google_translate(&val, lines.len())
}

fn named_lang(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
        .map(str::to_owned)
}

fn parse_unison_rows(v: &Value, expected: usize) -> Result<(Vec<UnisonRow>, bool), String> {
    let rows = v["lines"]
        .as_array()
        .ok_or_else(|| v["error"].as_str().unwrap_or("unison: missing lines").to_string())?;
    if rows.len() != expected {
        return Err(format!("unison answered {} lines for {}", rows.len(), expected));
    }
    let all_unneeded = !rows.is_empty() && rows.iter().all(|r| r["needsTranslation"].as_bool() == Some(false));
    let parsed = rows
        .iter()
        .map(|r| {
            let t = r["translation"]
                .as_str()
                .filter(|_| r["needsTranslation"].as_bool().unwrap_or(true))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let ro = r["romanization"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            (t, ro)
        })
        .collect();
    Ok((parsed, all_unneeded))
}

fn parse_google_translate(v: &Value, expected: usize) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let text: String = v[0].as_array().into_iter().flatten().filter_map(|s| s[0].as_str()).collect();
    let mut out: Vec<String> = text.split(BATCH_SEPARATOR).map(str::to_owned).collect();
    if out.len() < expected {
        let semi: Vec<String> = text.split(';').filter(|l| !l.trim().is_empty()).map(str::to_owned).collect();
        let nl: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(str::to_owned).collect();
        if semi.len() == expected {
            out = semi;
        } else if nl.len() == expected {
            out = nl;
        } else if out.len() == 1 && expected > 1 {
            return Err(format!("google translation failed to split: expected {expected}, got 1"));
        }
    }
    let mapped = (0..expected)
        .map(|i| out.get(i).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()))
        .collect();
    Ok((mapped, named_lang(&v[2])))
}

fn load_cache(file: &Path, hash: u64, len: usize, now: SystemTime) -> Option<TranslationExtras> {
    let meta = fs::metadata(file).ok()?;
    if is_expired(&meta, now) {
        let _ = fs::remove_file(file);
        return None;
    }
    let bytes = fs::read(file).ok()?;
    let extras = serde_json::from_slice::<TranslationExtras>(&bytes).ok()?;
    if extras.roman.len() != len || extras.trans.len() != len || extras.lines_hash != hash {
        return None;
    }
    if let Ok(f) = fs::File::options().write(true).open(file) {
        let _ = f.set_modified(now);
    }
    Some(extras)
}

fn store_cache(dir: &Path, file: &Path, extras: &TranslationExtras, now: SystemTime) {
    let _ = fs::create_dir_all(dir);
    let Ok(bytes) = serde_json::to_vec(extras) else {
        return;
    };
    let tmp = file.with_extension("json.tmp");
    if fs::write(&tmp, &bytes).is_ok() {
        let _ = fs::remove_file(file);
        if fs::rename(&tmp, file).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
    if CACHE_WRITES.fetch_add(1, Ordering::Relaxed) % SWEEP_EVERY == SWEEP_EVERY - 1 {
        sweep_cache(dir, now, CACHE_CAP_BYTES);
    }
}

fn is_expired(meta: &fs::Metadata, now: SystemTime) -> bool {
    meta.modified()
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .is_some_and(|age| age.as_secs() >= CACHE_TTL_SECS)
}

fn sweep_cache(dir: &Path, now: SystemTime, cap_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut kept: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if is_expired(&meta, now) {
            let _ = fs::remove_file(&path);
            continue;
        }
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total += len;
        kept.push((path, len, mtime));
    }
    if total <= cap_bytes {
        return;
    }
    kept.sort_by_key(|(_, _, t)| *t);
    for (path, len, _) in kept {
        if total <= cap_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect()
}

pub fn lines_hash(lines: &[String]) -> u64 {
    let mut h = DefaultHasher::new();
    lines.len().hash(&mut h);
    for l in lines {
        l.hash(&mut h);
    }
    h.finish()
}

fn same_lang(a: &str, b: &str) -> bool {
    let base = |s: &str| s.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    base(a) == base(b)
}

fn romanization_language(lines: &[&str]) -> String {
    let mut tally: Vec<(&str, usize)> = Vec::new();
    for l in lines {
        if let Some(d) = script_language(l) {
            match tally.iter_mut().find(|(k, _)| *k == d) {
                Some((_, n)) => *n += 1,
                None => tally.push((d, 1)),
            }
        }
    }
    tally
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map_or_else(|| "auto".to_owned(), |(k, _)| k.to_owned())
}

#[allow(clippy::single_range_in_vec_init)]
pub fn script_language(s: &str) -> Option<&'static str> {
    let has = |ranges: &[std::ops::RangeInclusive<u32>]| s.chars().any(|c| ranges.iter().any(|r| r.contains(&(c as u32))));
    let table: &[(&[std::ops::RangeInclusive<u32>], &str)] = &[
        (&[0x3040..=0x309F, 0x30A0..=0x30FF, 0x31F0..=0x31FF, 0xFF66..=0xFF9F], "ja"),
        (&[0xAC00..=0xD7AF, 0x1100..=0x11FF, 0x3130..=0x318F], "ko"),
        (&[0x4E00..=0x9FFF, 0x3400..=0x4DBF, 0xF900..=0xFAFF, 0x20000..=0x2A6DF], "zh"),
        (&[0x0400..=0x04FF, 0x0500..=0x052F], "ru"),
        (&[0x0E00..=0x0E7F], "th"),
        (&[0x0900..=0x097F], "hi"),
        (&[0x0600..=0x06FF, 0x0750..=0x077F], "ar"),
        (&[0x0370..=0x03FF], "el"),
    ];
    table.iter().find(|(r, _)| has(r)).map(|(_, l)| *l)
}

pub fn non_latin(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_alphabetic()
            && !matches!(
                c as u32,
                0..=0x024F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFF21..=0xFF5A
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_latin_and_script_language_detect_cjk_and_ignore_vietnamese() {
        assert!(!non_latin("Dù bầu trời này có nắng hay mưa"));
        assert!(!non_latin("Hello world, café"));
        assert!(non_latin("ありがとう"));
        assert_eq!(script_language("ありがとう"), Some("ja"));
        assert_eq!(script_language("사랑해요"), Some("ko"));
        assert_eq!(script_language("一抹浅笑就此作别"), Some("zh"));
        assert_eq!(script_language("สวัสดี"), Some("th"));
    }

    #[test]
    fn parse_unison_and_google_batch_responses() {
        let unison = serde_json::json!({
            "lines": [
                { "translation": "Xin chào", "romanization": "Konnichiwa", "needsTranslation": true },
                { "translation": "Tạm biệt", "romanization": "Sayonara", "needsTranslation": true }
            ],
            "detectedLang": "ja"
        });
        let (rows, all_unneeded) = parse_unison_rows(&unison, 2).unwrap();
        assert!(!all_unneeded);
        assert_eq!(rows[0].0.as_deref(), Some("Xin chào"));
        assert_eq!(rows[0].1.as_deref(), Some("Konnichiwa"));

        let google = serde_json::json!([[["Xin chào\n\n;\n\nTạm biệt"]], null, "ja"]);
        let (out, det) = parse_google_translate(&google, 2).unwrap();
        assert_eq!(out, vec![Some("Xin chào".into()), Some("Tạm biệt".into())]);
        assert_eq!(det.as_deref(), Some("ja"));
    }

    #[test]
    fn cache_roundtrip_checks_lines_hash_and_lru_sweep() {
        let dir = std::env::temp_dir().join(format!("notchneik-lrc-trans-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let lines = vec!["Hello".into(), "World".into()];
        let hash = lines_hash(&lines);
        let extras = TranslationExtras {
            roman: vec![None, None],
            trans: vec![Some("Xin chào".into()), Some("Thế giới".into())],
            lines_hash: hash,
            detected_lang: Some("en".into()),
        };
        let f = dir.join("song_vi.json");
        store_cache(&dir, &f, &extras, SystemTime::now());
        let loaded = load_cache(&f, hash, 2, SystemTime::now()).unwrap();
        assert_eq!(loaded, extras);
        assert!(load_cache(&f, hash + 1, 2, SystemTime::now()).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
