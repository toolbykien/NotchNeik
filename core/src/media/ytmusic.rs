//! Bộ tạo yêu cầu và phân tích JSON thuần cho YouTube Music (InnerTube API).
//!
//! Hỗ trợ:
//! - Tìm kiếm Bài hát, Album, Nghệ sĩ, Playlist (`music.youtube.com/youtubei/v1/search`)
//! - Duyệt danh sách bài của Album / Nghệ sĩ / Playlist (`music.youtube.com/youtubei/v1/browse`)
//! - Lấy danh sách Gợi ý tiếp theo / Radio (`music.youtube.com/youtubei/v1/next`)
//! - Trích xuất luồng âm thanh chất lượng cao trực tiếp (`www.youtube.com/youtubei/v1/player`).

use crate::i18n::Lang;
use crate::musichub::{CollectionKind, HubCollection, HubTrack, TrackSource};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const YTM_SEARCH_URL: &str = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";
pub const YTM_BROWSE_URL: &str = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
pub const YTM_NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?prettyPrint=false";
pub const YTM_ACCOUNT_MENU_URL: &str = "https://music.youtube.com/youtubei/v1/account/account_menu?prettyPrint=false";
pub const YTM_SW_DATA_URL: &str = "https://music.youtube.com/sw.js_data";
pub const YTM_ORIGIN: &str = "https://music.youtube.com";
pub const YT_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";

pub const WEB_REMIX_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const WEB_REMIX_VERSION: &str = "1.20250101.01.00";

/// Bộ lọc tìm kiếm trên YouTube Music (tương ứng 4 chip trên giao diện Tìm kiếm).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum YtSearchFilter {
    #[default]
    Songs,
    Albums,
    Artists,
    Playlists,
}

impl YtSearchFilter {
    pub fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "album" | "albums" => YtSearchFilter::Albums,
            "artist" | "artists" => YtSearchFilter::Artists,
            "playlist" | "playlists" => YtSearchFilter::Playlists,
            _ => YtSearchFilter::Songs,
        }
    }

    /// Tham số protobuf InnerTube đã kiểm chứng trực tiếp trên `WEB_REMIX`.
    pub fn params(self) -> &'static str {
        match self {
            YtSearchFilter::Songs => "EgWKAQIIAWoSEAMQBBAFEBUQChAJEBAQDhAR",
            YtSearchFilter::Albums => "EgWKAQIYAWoSEAMQBBAFEBUQChAJEBAQDhAR",
            YtSearchFilter::Artists => "EgWKAQIgAWoSEAMQBBAFEBUQChAJEBAQDhAR",
            YtSearchFilter::Playlists => "EgeKAQQoAEABahIQAxAEEAUQFRAKEAkQEBAOEBE=",
        }
    }
}

fn hl_gl(lang: Lang) -> (&'static str, &'static str) {
    match lang {
        Lang::Vi => ("vi", "VN"),
        Lang::En => ("en", "VN"),
    }
}

fn web_remix_context(lang: Lang) -> Value {
    let (hl, gl) = hl_gl(lang);
    json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": WEB_REMIX_VERSION,
            "hl": hl,
            "gl": gl
        }
    })
}

pub fn build_search_body(query: &str, filter: YtSearchFilter, lang: Lang) -> String {
    json!({
        "context": web_remix_context(lang),
        "query": query.trim(),
        "params": filter.params()
    })
    .to_string()
}

/// Truy vấn tìm kiếm tổng hợp (bao gồm cả Bài hát + Video trên YouTube Music) dùng khi bài hát không có trong mục Songs.
pub fn build_general_search_body(query: &str, lang: Lang) -> String {
    json!({
        "context": web_remix_context(lang),
        "query": query.trim()
    })
    .to_string()
}

pub fn build_browse_body(browse_id: &str, lang: Lang) -> String {
    json!({
        "context": web_remix_context(lang),
        "browseId": browse_id.trim()
    })
    .to_string()
}

pub fn build_next_body(video_id: &str, lang: Lang) -> String {
    let vid = video_id.trim();
    json!({
        "context": web_remix_context(lang),
        "videoId": vid,
        "playlistId": format!("RDAMVM{vid}"),
        "isAudioOnly": true
    })
    .to_string()
}

pub fn build_account_menu_body(lang: Lang) -> String {
    json!({
        "context": web_remix_context(lang),
        "deviceTheme": "DEVICE_THEME_SUPPORTED"
    })
    .to_string()
}

// ------------------------------------------------------------ Xác thực SAPISIDHASH & Liên kết Playlist

/// Thông tin tài khoản YouTube Music đã đăng nhập.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct YtAccountInfo {
    pub name: String,
    pub handle: String,
    pub avatar_url: String,
}

/// Tạo tiêu đề `Authorization: SAPISIDHASH <ts>_<sha1>` dùng cho các yêu cầu InnerTube có cookie đăng nhập.
pub fn build_sapisidhash(sapisid: &str, origin: &str, unix_secs: u64) -> String {
    let payload = format!("{unix_secs} {} {}", sapisid.trim(), origin.trim());
    let digest = sha1_hex(payload.as_bytes());
    format!("SAPISIDHASH {unix_secs}_{digest}")
}

/// SHA-1 thuần Rust (RFC 3174) — không cần thêm crate ngoài.
fn sha1_hex(data: &[u8]) -> String {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}")
}

/// Trích xuất `browseId` (`VL...` hoặc `MPREb_...`) từ đường dẫn playlist YouTube / YouTube Music
/// hoặc mã playlist thô người dùng dán vào.
pub fn extract_playlist_browse_id(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }

    // 1. Dạng URL có tham số `?list=...` hoặc `&list=...`
    if let Some(q_idx) = raw.find('?') {
        let query = &raw[q_idx + 1..];
        let query = query.split('#').next().unwrap_or(query);
        for pair in query.split('&') {
            if let Some(val) = pair.strip_prefix("list=") {
                let id = val.trim();
                if is_valid_yt_id(id) {
                    return Some(normalize_playlist_browse_id(id));
                }
            }
        }
    }

    // 2. Dạng URL `/browse/VL...` hoặc `/browse/MPREb_...`
    if let Some(b_idx) = raw.find("/browse/") {
        let rest = &raw[b_idx + 8..];
        let seg = rest.split(['?', '#', '/']).next().unwrap_or("").trim();
        if is_valid_yt_id(seg) {
            return Some(normalize_playlist_browse_id(seg));
        }
    }

    // 3. Người dùng dán trực tiếp mã playlist (`PL...`, `OLAK5uy_...`, `RDCLAK5uy_...`, `VL...`, `MPREb_...`)
    if !raw.contains("://")
        && !raw.contains(' ')
        && is_valid_yt_id(raw)
        && (raw.starts_with("PL")
            || raw.starts_with("OLAK5uy_")
            || raw.starts_with("RDCLAK5uy_")
            || raw.starts_with("VL")
            || raw.starts_with("MPREb_")
            || raw.starts_with("LM"))
    {
        return Some(normalize_playlist_browse_id(raw));
    }

    None
}

fn is_valid_yt_id(s: &str) -> bool {
    s.len() >= 2 && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn normalize_playlist_browse_id(id: &str) -> String {
    if id.starts_with("VL") || id.starts_with("MPRE") {
        id.to_string()
    } else {
        format!("VL{id}")
    }
}

/// Phân tích tên tài khoản, handle và ảnh đại diện từ `/youtubei/v1/account/account_menu`.
pub fn parse_account_info(json_text: &str) -> Option<YtAccountInfo> {
    let root: Value = serde_json::from_str(json_text).ok()?;
    let header = find_key_recursive(&root, "activeAccountHeaderRenderer")?;
    let name = header.get("accountName").map(runs_text).unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return None;
    }
    let handle = header
        .get("channelHandle")
        .or_else(|| header.get("email"))
        .map(runs_text)
        .unwrap_or_default()
        .trim()
        .to_string();
    let avatar_url = header.get("accountPhoto").and_then(extract_best_thumbnail).unwrap_or_default();
    Some(YtAccountInfo { name, handle, avatar_url })
}

/// Phân tích danh sách Playlist cá nhân từ phản hồi `browseId = "FEmusic_liked_playlists"`.
pub fn parse_library_playlists(json_text: &str) -> Vec<HubCollection> {
    let Ok(root) = serde_json::from_str::<Value>(json_text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    collect_two_row_playlists(&root, &mut seen, &mut out);
    // Fallback nếu YouTube trả về dạng danh sách responsive
    if out.is_empty() {
        collect_responsive_collections(&root, CollectionKind::Playlist, &mut seen, &mut out);
    }
    out
}

fn collect_two_row_playlists(node: &Value, seen: &mut HashSet<String>, out: &mut Vec<HubCollection>) {
    match node {
        Value::Object(map) => {
            if let Some(item) = map.get("musicTwoRowItemRenderer") {
                if let Some(col) = parse_two_row_playlist(item) {
                    if seen.insert(col.browse_id.clone()) {
                        out.push(col);
                    }
                }
                return;
            }
            for v in map.values() {
                collect_two_row_playlists(v, seen, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_two_row_playlists(v, seen, out);
            }
        }
        _ => {}
    }
}

fn parse_two_row_playlist(item: &Value) -> Option<HubCollection> {
    let browse_id = item
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .or_else(|| item.pointer("/title/runs/0/navigationEndpoint/browseEndpoint/browseId"))
        .and_then(Value::as_str)?
        .trim();
    if browse_id.is_empty() || browse_id == "FEmusic_new_playlist" {
        return None;
    }
    if !browse_id.starts_with("VL") && !browse_id.starts_with("MPRE") {
        return None;
    }
    let title = item.get("title").map(runs_text).unwrap_or_default().trim().to_string();
    if title.is_empty() {
        return None;
    }
    let subtitle = item.get("subtitle").map(runs_text).unwrap_or_default().trim().to_string();
    let thumb = extract_best_thumbnail(item).map(|u| upgrade_thumbnail_url(&u)).unwrap_or_default();
    Some(HubCollection {
        browse_id: browse_id.to_string(),
        source: TrackSource::YtMusic,
        kind: CollectionKind::Playlist,
        title,
        subtitle,
        thumbnail_url: thumb,
    })
}

fn find_key_recursive<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
    match node {
        Value::Object(map) => {
            if let Some(v) = map.get(key) {
                return Some(v);
            }
            for v in map.values() {
                if let Some(found) = find_key_recursive(v, key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_key_recursive(v, key) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

// ------------------------------------------------------------ Hồ sơ Player lấy stream

/// Trích xuất chuỗi `visitorData` từ phản hồi `sw.js_data` hoặc HTML trang YouTube.
pub fn extract_visitor_data(raw: &str) -> Option<String> {
    if let Some(idx) = raw.find("\"VISITOR_DATA\":\"") {
        let rest = &raw[idx + 16..];
        if let Some(end) = rest.find('"') {
            let tok = rest[..end].trim();
            if tok.len() >= 20 {
                return Some(tok.to_string());
            }
        }
    }
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i + 42 <= bytes.len() {
        if bytes[i] == b'C' && bytes[i + 1] == b'g' {
            let prev_ok = i == 0 || matches!(bytes[i - 1], b'"' | b'\'' | b',' | b'[' | b' ');
            if prev_ok {
                let mut end = i + 2;
                while end < bytes.len() {
                    let c = bytes[end];
                    if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'%' | b'=') {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if end - i >= 40 {
                    return Some(raw[i..end].to_string());
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerProfile {
    VisionOs,
    Ios,
    Android,
}

impl PlayerProfile {
    pub const ALL: [PlayerProfile; 3] = [PlayerProfile::VisionOs, PlayerProfile::Ios, PlayerProfile::Android];

    pub fn user_agent(self) -> &'static str {
        match self {
            PlayerProfile::VisionOs => {
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Safari/605.1.15"
            }
            PlayerProfile::Android => "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip",
            PlayerProfile::Ios => "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
        }
    }

    pub fn client_name_header(self) -> &'static str {
        match self {
            PlayerProfile::VisionOs => "101",
            PlayerProfile::Android => "3",
            PlayerProfile::Ios => "5",
        }
    }

    pub fn build_player_body(self, video_id: &str, visitor_data: Option<&str>) -> String {
        let mut client = match self {
            PlayerProfile::VisionOs => json!({
                "clientName": "VISIONOS",
                "clientVersion": "0.1",
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice14,1",
                "osName": "visionOS",
                "osVersion": "1.3.21O771",
                "hl": "vi",
                "gl": "VN"
            }),
            PlayerProfile::Android => json!({
                "clientName": "ANDROID",
                "clientVersion": "20.10.38",
                "androidSdkVersion": 34,
                "hl": "vi",
                "gl": "VN"
            }),
            PlayerProfile::Ios => json!({
                "clientName": "IOS",
                "clientVersion": "20.10.4",
                "deviceMake": "Apple",
                "deviceModel": "iPhone16,2",
                "osName": "iPhone",
                "osVersion": "18.3.2.22D82",
                "hl": "vi",
                "gl": "VN"
            }),
        };
        if let (Some(vd), Some(obj)) = (visitor_data.filter(|s| !s.trim().is_empty()), client.as_object_mut()) {
            obj.insert("visitorData".to_string(), Value::String(vd.trim().to_string()));
        }
        json!({
            "context": { "client": client },
            "videoId": video_id.trim(),
            "contentCheckOk": true,
            "racyCheckOk": true
        })
        .to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioStream {
    pub url: String,
    pub mime_type: String,
    pub clean_mime: String,
    pub content_length: u64,
    pub bitrate: u64,
    pub duration_s: u32,
    pub itag: u32,
}

/// Chọn luồng âm thanh tốt nhất từ phản hồi `/youtubei/v1/player`.
/// Ưu tiên `itag == 140` (`audio/mp4` AAC-LC ~131 kbps) để MediaFoundation trên Windows
/// phát và tua mượt tuyệt đối, sau đó tới `audio/mp4` khác hoặc `itag == 251` (Opus 160 kbps).
pub fn parse_player_audio_stream(json_text: &str) -> Result<AudioStream, String> {
    let root: Value = serde_json::from_str(json_text).map_err(|e| format!("invalid player JSON: {e}"))?;
    let status = root
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN");
    if status != "OK" {
        let reason = root
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .unwrap_or("unplayable");
        return Err(format!("{status}: {reason}"));
    }

    let duration_from_details = root
        .pointer("/videoDetails/lengthSeconds")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);

    let Some(formats) = root.pointer("/streamingData/adaptiveFormats").and_then(Value::as_array) else {
        return Err("missing adaptiveFormats".into());
    };

    let mut best: Option<(i64, AudioStream)> = None;
    for fmt in formats {
        let Some(url) = fmt.get("url").and_then(Value::as_str).filter(|u| u.starts_with("https://")) else {
            continue;
        };
        let mime = fmt.get("mimeType").and_then(Value::as_str).unwrap_or("");
        if !mime.starts_with("audio/") {
            continue;
        }
        let itag = fmt.get("itag").and_then(Value::as_u64).unwrap_or(0) as u32;
        let bitrate = fmt.get("bitrate").and_then(Value::as_u64).unwrap_or(0);
        let content_length = fmt
            .get("contentLength")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok())
            .or_else(|| extract_clen_from_url(url))
            .unwrap_or(0);
        let clean_mime = mime.split(';').next().unwrap_or("audio/mp4").trim().to_string();
        let approx_ms = fmt
            .get("approxDurationMs")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let duration_s = if duration_from_details > 0 {
            duration_from_details
        } else {
            (approx_ms / 1000) as u32
        };

        // Chấm điểm: ưu tiên AAC-LC (itag 140) tương thích hoàn hảo với mọi máy Windows 10/11,
        // tiếp theo là MP4 AAC >= 96kbps, tiếp theo là Opus 251.
        let tier: i64 = if itag == 140 {
            1_000_000
        } else if mime.starts_with("audio/mp4") && bitrate >= 96_000 {
            800_000
        } else if itag == 251 {
            700_000
        } else if mime.starts_with("audio/mp4") {
            500_000
        } else {
            300_000
        };
        let score = tier + (bitrate.min(500_000) as i64);
        let candidate = AudioStream {
            url: url.to_string(),
            mime_type: mime.to_string(),
            clean_mime,
            content_length,
            bitrate,
            duration_s,
            itag,
        };
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, candidate));
        }
    }

    best.map(|(_, s)| s).ok_or_else(|| "no direct audio stream found".into())
}

fn extract_clen_from_url(url: &str) -> Option<u64> {
    let (_, query) = url.split_once('?')?;
    for kv in query.split('&') {
        if let Some(val) = kv.strip_prefix("clen=") {
            if let Ok(n) = val.parse::<u64>() {
                return Some(n);
            }
        }
    }
    None
}

// ------------------------------------------------------------ Phân tích kết quả Tìm kiếm / Duyệt / Gợi ý

/// Phân tích danh sách bài hát từ phản hồi `search`.
pub fn parse_search_songs(json_text: &str) -> Vec<HubTrack> {
    let Ok(root) = serde_json::from_str::<Value>(json_text) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    collect_responsive_tracks(&root, None, &mut seen, &mut items);
    items
}

/// Phân tích danh sách Album / Nghệ sĩ / Playlist từ phản hồi `search`.
pub fn parse_search_collections(json_text: &str, kind: CollectionKind) -> Vec<HubCollection> {
    let Ok(root) = serde_json::from_str::<Value>(json_text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    collect_responsive_collections(&root, kind, &mut seen, &mut out);
    out
}

#[derive(Clone, Debug, Default)]
pub struct BrowseResult {
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: String,
    pub tracks: Vec<HubTrack>,
}

/// Phân tích thông tin tiêu đề + danh sách bài hát khi mở một Album, Nghệ sĩ hoặc Playlist.
pub fn parse_browse_result(json_text: &str) -> BrowseResult {
    let Ok(root) = serde_json::from_str::<Value>(json_text) else {
        return BrowseResult::default();
    };
    let (title, subtitle, thumb) = extract_browse_header(&root);
    let fallback_artist = if !subtitle.is_empty() {
        Some(subtitle.as_str())
    } else if !title.is_empty() {
        Some(title.as_str())
    } else {
        None
    };
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    collect_responsive_tracks(&root, fallback_artist, &mut seen, &mut tracks);
    for t in &mut tracks {
        if t.thumbnail_url.is_empty() && !thumb.is_empty() {
            t.thumbnail_url = thumb.clone();
        }
    }
    BrowseResult {
        title,
        subtitle,
        thumbnail_url: thumb,
        tracks,
    }
}

/// Phân tích danh sách bài gợi ý tiếp theo từ `/youtubei/v1/next`.
pub fn parse_next_tracks(json_text: &str, current_video_id: &str) -> Vec<HubTrack> {
    let Ok(root) = serde_json::from_str::<Value>(json_text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if !current_video_id.is_empty() {
        seen.insert(current_video_id.to_string());
    }
    collect_panel_tracks(&root, &mut seen, &mut out);
    out
}

// ------------------------------------------------------------ Các hàm đệ quy trích xuất node InnerTube

fn collect_responsive_tracks(node: &Value, fallback_artist: Option<&str>, seen: &mut HashSet<String>, out: &mut Vec<HubTrack>) {
    match node {
        Value::Object(map) => {
            if let Some(renderer) = map.get("musicResponsiveListItemRenderer") {
                if let Some(track) = parse_responsive_track_item(renderer, fallback_artist) {
                    if seen.insert(track.video_id.clone()) {
                        out.push(track);
                    }
                }
                return;
            }
            for v in map.values() {
                collect_responsive_tracks(v, fallback_artist, seen, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_responsive_tracks(v, fallback_artist, seen, out);
            }
        }
        _ => {}
    }
}

fn parse_responsive_track_item(item: &Value, fallback_artist: Option<&str>) -> Option<HubTrack> {
    let video_id = item
        .pointer("/playlistItemData/videoId")
        .and_then(Value::as_str)
        .or_else(|| {
            item.pointer(
                "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
            )
            .and_then(Value::as_str)
        })
        .or_else(|| find_first_watch_video_id(item))?
        .trim();
    if video_id.is_empty() {
        return None;
    }

    let cols = item.get("flexColumns").and_then(Value::as_array)?;
    let title = cols
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .map(runs_text)
        .unwrap_or_default();
    if title.trim().is_empty() {
        return None;
    }

    let mut artist = String::new();
    let mut album = String::new();
    let mut duration_s = 0u32;

    // Cột 2 thường có dạng: "Nghệ sĩ • Album • 3:49"
    if let Some(col1_runs) = cols
        .get(1)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(Value::as_array)
    {
        let mut parts: Vec<(String, Option<&str>)> = Vec::new();
        let mut cur_txt = String::new();
        let mut cur_browse: Option<&str> = None;
        for run in col1_runs {
            let txt = run.get("text").and_then(Value::as_str).unwrap_or("");
            if txt.trim() == "•" || txt.trim() == "·" {
                if !cur_txt.trim().is_empty() {
                    parts.push((cur_txt.trim().to_string(), cur_browse));
                }
                cur_txt.clear();
                cur_browse = None;
            } else {
                cur_txt.push_str(txt);
                if cur_browse.is_none() {
                    cur_browse = run.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str);
                }
            }
        }
        if !cur_txt.trim().is_empty() {
            parts.push((cur_txt.trim().to_string(), cur_browse));
        }

        for (seg, bid) in parts {
            if let Some(secs) = parse_mmss(&seg) {
                duration_s = secs;
                continue;
            }
            if let Some(b) = bid {
                if b.starts_with("MPRE") && album.is_empty() {
                    album = seg;
                    continue;
                }
                if b.starts_with("UC") {
                    if artist.is_empty() {
                        artist = seg;
                    } else {
                        artist.push_str(", ");
                        artist.push_str(&seg);
                    }
                    continue;
                }
            }
            if is_type_badge(&seg) {
                continue;
            }
            if artist.is_empty() {
                artist = seg;
            } else if album.is_empty() && !looks_like_play_count(&seg) {
                album = seg;
            }
        }
    }

    // Trong trang Album, thời lượng thường nằm ở `fixedColumns[0]`.
    if duration_s == 0 {
        if let Some(fixed_txt) = item
            .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
            .map(runs_text)
        {
            if let Some(secs) = parse_mmss(&fixed_txt) {
                duration_s = secs;
            }
        }
    }

    if artist.is_empty() {
        if let Some(fb) = fallback_artist {
            artist = fb.trim().to_string();
        }
    }

    let thumb = extract_best_thumbnail(item).unwrap_or_else(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));

    Some(HubTrack {
        id: format!("yt:{video_id}"),
        source: TrackSource::YtMusic,
        video_id: video_id.to_string(),
        file_path: String::new(),
        title: title.trim().to_string(),
        artist,
        album,
        duration_s,
        thumbnail_url: upgrade_thumbnail_url(&thumb),
        has_local_art: false,
    })
}

fn collect_responsive_collections(node: &Value, kind: CollectionKind, seen: &mut HashSet<String>, out: &mut Vec<HubCollection>) {
    match node {
        Value::Object(map) => {
            if let Some(item) = map.get("musicResponsiveListItemRenderer") {
                if let Some(col) = parse_responsive_collection_item(item, kind) {
                    if seen.insert(col.browse_id.clone()) {
                        out.push(col);
                    }
                }
                return;
            }
            for v in map.values() {
                collect_responsive_collections(v, kind, seen, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_responsive_collections(v, kind, seen, out);
            }
        }
        _ => {}
    }
}

fn parse_responsive_collection_item(item: &Value, kind: CollectionKind) -> Option<HubCollection> {
    let browse_id = item
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)?
        .trim();
    if browse_id.is_empty() {
        return None;
    }
    let cols = item.get("flexColumns").and_then(Value::as_array)?;
    let title = cols
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .map(runs_text)
        .unwrap_or_default();
    if title.trim().is_empty() {
        return None;
    }
    let subtitle = cols
        .get(1)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .map(runs_text)
        .unwrap_or_default();
    let thumb = extract_best_thumbnail(item).map(|u| upgrade_thumbnail_url(&u)).unwrap_or_default();

    Some(HubCollection {
        browse_id: browse_id.to_string(),
        source: TrackSource::YtMusic,
        kind,
        title: title.trim().to_string(),
        subtitle: subtitle.trim().to_string(),
        thumbnail_url: thumb,
    })
}

fn collect_panel_tracks(node: &Value, seen: &mut HashSet<String>, out: &mut Vec<HubTrack>) {
    match node {
        Value::Object(map) => {
            if let Some(panel) = map.get("playlistPanelVideoRenderer") {
                if let Some(track) = parse_panel_video(panel) {
                    if seen.insert(track.video_id.clone()) {
                        out.push(track);
                    }
                }
                return;
            }
            for v in map.values() {
                collect_panel_tracks(v, seen, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_panel_tracks(v, seen, out);
            }
        }
        _ => {}
    }
}

fn parse_panel_video(panel: &Value) -> Option<HubTrack> {
    let video_id = panel.get("videoId").and_then(Value::as_str)?.trim();
    if video_id.is_empty() {
        return None;
    }
    let title = panel.get("title").map(runs_text).unwrap_or_default();
    if title.trim().is_empty() {
        return None;
    }
    let mut artist = String::new();
    let mut album = String::new();
    if let Some(runs) = panel.pointer("/longBylineText/runs").and_then(Value::as_array) {
        let mut segments = Vec::new();
        let mut cur = String::new();
        for r in runs {
            let t = r.get("text").and_then(Value::as_str).unwrap_or("");
            if t.trim() == "•" || t.trim() == "·" {
                if !cur.trim().is_empty() {
                    segments.push(cur.trim().to_string());
                }
                cur.clear();
            } else {
                cur.push_str(t);
            }
        }
        if !cur.trim().is_empty() {
            segments.push(cur.trim().to_string());
        }
        if let Some(first) = segments.first() {
            artist = first.clone();
        }
        if let Some(second) = segments.get(1) {
            if parse_mmss(second).is_none() && !looks_like_year(second) {
                album = second.clone();
            }
        }
    }
    if artist.is_empty() {
        artist = panel.get("shortBylineText").map(runs_text).unwrap_or_default();
    }
    let duration_s = panel.get("lengthText").map(runs_text).and_then(|s| parse_mmss(&s)).unwrap_or(0);
    let thumb = extract_best_thumbnail(panel).unwrap_or_else(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));

    Some(HubTrack {
        id: format!("yt:{video_id}"),
        source: TrackSource::YtMusic,
        video_id: video_id.to_string(),
        file_path: String::new(),
        title: title.trim().to_string(),
        artist: artist.trim().to_string(),
        album: album.trim().to_string(),
        duration_s,
        thumbnail_url: upgrade_thumbnail_url(&thumb),
        has_local_art: false,
    })
}

fn extract_browse_header(root: &Value) -> (String, String, String) {
    for ptr in [
        "/header/musicImmersiveHeaderRenderer",
        "/header/musicDetailHeaderRenderer",
        "/header/musicVisualHeaderRenderer",
        "/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicResponsiveHeaderRenderer",
    ] {
        if let Some(h) = root.pointer(ptr) {
            let title = h.get("title").map(runs_text).unwrap_or_default();
            let subtitle = h
                .get("subtitle")
                .or_else(|| h.get("straplineTextOne"))
                .map(runs_text)
                .unwrap_or_default();
            let thumb = extract_best_thumbnail(h).map(|u| upgrade_thumbnail_url(&u)).unwrap_or_default();
            if !title.is_empty() {
                return (title, subtitle, thumb);
            }
        }
    }
    (String::new(), String::new(), String::new())
}

fn find_first_watch_video_id(node: &Value) -> Option<&str> {
    match node {
        Value::Object(map) => {
            if let Some(vid) = map.get("watchEndpoint").and_then(|w| w.get("videoId")).and_then(Value::as_str) {
                return Some(vid);
            }
            for v in map.values() {
                if let Some(found) = find_first_watch_video_id(v) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(find_first_watch_video_id),
        _ => None,
    }
}

fn extract_best_thumbnail(node: &Value) -> Option<String> {
    let thumbs = node
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .or_else(|| node.pointer("/thumbnail/thumbnails"))
        .or_else(|| node.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"))
        .or_else(|| node.get("thumbnails"))
        .and_then(Value::as_array)?;
    thumbs
        .iter()
        .max_by_key(|t| t.get("width").and_then(Value::as_u64).unwrap_or(0))
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

/// Nâng độ phân giải ảnh bìa Google/YouTube từ 60×60 hoặc 120×120 lên 544×544 sắc nét.
pub fn upgrade_thumbnail_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.contains("googleusercontent.com/") {
        if let Some((base, suffix)) = trimmed.rsplit_once('=') {
            if suffix.starts_with('w') || suffix.starts_with('s') {
                return format!("{base}=w544-h544-l90-rj");
            }
        }
    }
    trimmed.to_string()
}

fn runs_text(v: &Value) -> String {
    if let Some(s) = v.get("simpleText").and_then(Value::as_str) {
        return s.to_string();
    }
    let Some(runs) = v.get("runs").and_then(Value::as_array) else {
        return String::new();
    };
    let mut out = String::new();
    for r in runs {
        if let Some(t) = r.get("text").and_then(Value::as_str) {
            out.push_str(t);
        }
    }
    out
}

pub fn parse_mmss(s: &str) -> Option<u32> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    match parts.as_slice() {
        [m, sec] => {
            let m: u32 = m.parse().ok()?;
            let sec: u32 = sec.parse().ok()?;
            (sec < 60).then_some(m * 60 + sec)
        }
        [h, m, sec] => {
            let h: u32 = h.parse().ok()?;
            let m: u32 = m.parse().ok()?;
            let sec: u32 = sec.parse().ok()?;
            (m < 60 && sec < 60).then_some(h * 3600 + m * 60 + sec)
        }
        _ => None,
    }
}

fn is_type_badge(s: &str) -> bool {
    matches!(
        s.trim().to_lowercase().as_str(),
        "song" | "bài hát" | "video" | "album" | "đĩa đơn" | "single" | "ep" | "playlist" | "danh sách phát"
    )
}

fn looks_like_play_count(s: &str) -> bool {
    let lc = s.to_lowercase();
    lc.contains("plays") || lc.contains("views") || lc.contains("lượt phát") || lc.contains("lượt xem")
}

fn looks_like_year(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_lh3_thumbnails_to_544() {
        let low = "https://lh3.googleusercontent.com/abc123=w120-h120-l90-rj";
        assert_eq!(
            upgrade_thumbnail_url(low),
            "https://lh3.googleusercontent.com/abc123=w544-h544-l90-rj"
        );
    }

    #[test]
    fn prefers_itag_140_m4a_stream() {
        let sample = r#"{
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "lengthSeconds": "229" },
            "streamingData": {
                "adaptiveFormats": [
                    { "itag": 139, "mimeType": "audio/mp4; codecs=\"mp4a.40.5\"", "bitrate": 50510, "url": "https://rr1.googlevideo.com/low" },
                    { "itag": 251, "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 168000, "url": "https://rr1.googlevideo.com/opus" },
                    { "itag": 140, "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 131000, "url": "https://rr1.googlevideo.com/m4a" }
                ]
            }
        }"#;
        let stream = parse_player_audio_stream(sample).unwrap();
        assert_eq!(stream.itag, 140);
        assert_eq!(stream.duration_s, 229);
        assert_eq!(stream.url, "https://rr1.googlevideo.com/m4a");
    }

    #[test]
    fn parses_mmss_and_hhmmss() {
        assert_eq!(parse_mmss("3:49"), Some(229));
        assert_eq!(parse_mmss("1:02:05"), Some(3725));
        assert_eq!(parse_mmss("Orange"), None);
    }

    #[test]
    fn extracts_visitor_data_token() {
        let raw = r#")]}'\n[["yt",["CgsyYmRkMDdTV1FQNCi-v8fZBjIKCgJWThIEGgAgVkgBYqoCCqcCQ3RvQkNBVVNqQUVC%3D%3D",1]]]"#;
        assert_eq!(
            extract_visitor_data(raw).as_deref(),
            Some("CgsyYmRkMDdTV1FQNCi-v8fZBjIKCgJWThIEGgAgVkgBYqoCCqcCQ3RvQkNBVVNqQUVC%3D%3D")
        );
    }

    #[test]
    fn builds_rfc3174_sapisidhash() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        let auth = build_sapisidhash("TEST_SAPISID", YTM_ORIGIN, 1_700_000_000);
        assert!(auth.starts_with("SAPISIDHASH 1700000000_"));
        assert_eq!(auth.len(), "SAPISIDHASH 1700000000_".len() + 40);
    }

    #[test]
    fn extracts_playlist_browse_id_from_urls_and_ids() {
        assert_eq!(
            extract_playlist_browse_id("https://music.youtube.com/playlist?list=PL12345abc_de&si=xyz").as_deref(),
            Some("VLPL12345abc_de")
        );
        assert_eq!(
            extract_playlist_browse_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=OLAK5uy_abcd123").as_deref(),
            Some("VLOLAK5uy_abcd123")
        );
        assert_eq!(
            extract_playlist_browse_id("https://music.youtube.com/browse/VLPL9999").as_deref(),
            Some("VLPL9999")
        );
        assert_eq!(
            extract_playlist_browse_id("PL1234567890abcdef").as_deref(),
            Some("VLPL1234567890abcdef")
        );
        assert_eq!(extract_playlist_browse_id("not a playlist"), None);
    }

    #[test]
    fn parses_account_and_library_playlists() {
        let acct_json = r#"{
            "actions": [{
                "openPopupAction": {
                    "popup": {
                        "multiPageMenuRenderer": {
                            "header": {
                                "activeAccountHeaderRenderer": {
                                    "accountName": { "runs": [{ "text": "Mahpneik" }] },
                                    "channelHandle": { "runs": [{ "text": "@mahpneik" }] },
                                    "accountPhoto": { "thumbnails": [{ "url": "https://yt3.ggpht.com/a=s88" }] }
                                }
                            }
                        }
                    }
                }
            }]
        }"#;
        let acct = parse_account_info(acct_json).unwrap();
        assert_eq!(acct.name, "Mahpneik");
        assert_eq!(acct.handle, "@mahpneik");
        assert_eq!(acct.avatar_url, "https://yt3.ggpht.com/a=s88");

        let lib_json = r#"{
            "contents": {
                "gridRenderer": {
                    "items": [
                        {
                            "musicTwoRowItemRenderer": {
                                "title": { "runs": [{ "text": "Nhạc đêm khuya" }] },
                                "subtitle": { "runs": [{ "text": "Playlist • 24 bài hát" }] },
                                "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPL_night_01" } },
                                "thumbnailRenderer": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://lh3.googleusercontent.com/x=w120-h120" }] } } }
                            }
                        }
                    ]
                }
            }
        }"#;
        let pls = parse_library_playlists(lib_json);
        assert_eq!(pls.len(), 1);
        assert_eq!(pls[0].browse_id, "VLPL_night_01");
        assert_eq!(pls[0].title, "Nhạc đêm khuya");
    }
}
