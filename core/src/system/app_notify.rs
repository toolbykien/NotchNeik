//! Chuẩn hóa và khử trùng lặp thông báo ứng dụng Windows (toast banner).

/// Thông báo ứng dụng đã được làm sạch để hiển thị trên Notch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppNotice {
    pub app: String,
    pub title: String,
    pub body: String,
}

const MAX_APP_CHARS: usize = 40;
const MAX_TITLE_CHARS: usize = 80;
const MAX_BODY_CHARS: usize = 120;

fn clean_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    let trimmed = out.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    cut = cut.trim_end().to_string();
    cut.push('…');
    cut
}

/// Giải mã payload thông báo Windows (hỗ trợ cả UTF-16LE và UTF-8).
pub fn decode_payload_bytes(bytes: &[u8]) -> String {
    let is_utf16le = bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 4 && bytes[0] == b'<' && bytes[1] == 0);
    if is_utf16le {
        let body = if bytes.starts_with(&[0xFF, 0xFE]) { &bytes[2..] } else { bytes };
        let words: Vec<u16> = body.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&words);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn unescape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    let bytes = raw.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(rel) = raw[i + 1..].find(';') {
                let ent = &raw[i + 1..i + 1 + rel];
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
                    i += rel + 2;
                    continue;
                }
            }
        }
        let ch = raw[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn extract_xml_attr(tag: &str, name: &str) -> Option<String> {
    let lc = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let mut from = 0;
    while let Some(pos) = lc[from..].find(&needle) {
        let idx = from + pos;
        let boundary_ok = idx == 0 || matches!(lc.as_bytes()[idx - 1], b' ' | b'\t' | b'\r' | b'\n');
        let rest = &tag[idx + needle.len()..];
        if boundary_ok {
            let quote = rest.as_bytes().first().copied()?;
            if quote == b'"' || quote == b'\'' {
                let val_end = rest[1..].find(quote as char)?;
                return Some(unescape_xml(&rest[1..1 + val_end]));
            }
        }
        from = idx + needle.len();
    }
    None
}

fn extract_inner_xml_text(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find("<![CDATA[") {
        out.push_str(&unescape_xml(&rest[..start]));
        let after = &rest[start + 9..];
        if let Some(end) = after.find("]]>") {
            out.push_str(&after[..end]);
            rest = &after[end + 3..];
        } else {
            out.push_str(after);
            return out;
        }
    }
    out.push_str(&unescape_xml(rest));
    out
}

fn find_tag_icase(haystack: &str, tag_prefix: &str, from: usize) -> Option<usize> {
    let h = haystack.as_bytes();
    let p = tag_prefix.as_bytes();
    if p.is_empty() || from + p.len() > h.len() {
        return None;
    }
    let mut i = from;
    while i + p.len() <= h.len() {
        if h[i..i + p.len()].eq_ignore_ascii_case(p) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Phân tích XML Toast Windows thành `(title, body, attribution)`.
pub fn parse_toast_xml(xml: &str) -> Option<(String, String, Option<String>)> {
    let mut texts: Vec<String> = Vec::new();
    let mut attribution: Option<String> = None;
    let mut header_title: Option<String> = None;

    let mut pos = 0usize;
    while let Some(lt) = find_tag_icase(xml, "<text", pos) {
        let after_name = lt + 5;
        let next_b = xml.as_bytes().get(after_name).copied();
        if !matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            pos = after_name;
            continue;
        }
        let Some(gt_rel) = xml[after_name..].find('>') else {
            break;
        };
        let gt = after_name + gt_rel;
        let attrs = &xml[after_name..gt];
        if attrs.trim_end().ends_with('/') {
            pos = gt + 1;
            continue;
        }
        let Some(close_rel) = find_tag_icase(xml, "</text>", gt + 1) else {
            break;
        };
        let inner = extract_inner_xml_text(&xml[gt + 1..close_rel]);
        let trimmed = inner.trim();
        let placement = extract_xml_attr(attrs, "placement");
        let is_attr = placement.is_some_and(|p| p.eq_ignore_ascii_case("attribution"));
        if !trimmed.is_empty() {
            if is_attr {
                if attribution.is_none() {
                    attribution = Some(trimmed.to_string());
                }
            } else {
                texts.push(trimmed.to_string());
            }
        }
        pos = close_rel + 7;
    }

    if attribution.is_none() {
        let mut hpos = 0usize;
        while let Some(lt) = find_tag_icase(xml, "<header", hpos) {
            let after_name = lt + 7;
            let next_b = xml.as_bytes().get(after_name).copied();
            if !matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
                hpos = after_name;
                continue;
            }
            let Some(gt_rel) = xml[after_name..].find('>') else {
                break;
            };
            let gt = after_name + gt_rel;
            let attrs = &xml[after_name..gt];
            if let Some(t) = extract_xml_attr(attrs, "title") {
                let tt = t.trim();
                if !tt.is_empty() {
                    header_title = Some(tt.to_string());
                    break;
                }
            }
            hpos = gt + 1;
        }
    }

    if texts.is_empty() {
        return None;
    }
    let title = texts.remove(0);
    let body = texts.join(" ");
    Some((title, body, attribution.or(header_title)))
}

/// Suy luận tên ứng dụng thân thiện từ AUMID (`PrimaryId`) và `DisplayName` trong `HandlerAssets`.
pub fn friendly_app_name_from_aumid(primary_id: &str, display_name: Option<&str>) -> String {
    if let Some(dn) = display_name.map(str::trim).filter(|s| !s.is_empty()) {
        if !dn.starts_with("ms-resource:") && !dn.starts_with("@{") {
            return dn.to_string();
        }
    }
    let raw = primary_id.trim();
    if raw.is_empty() {
        return "Windows".to_string();
    }
    let lc = raw.to_ascii_lowercase();
    const KNOWN: &[(&str, &str)] = &[
        ("discord", "Discord"),
        ("telegram", "Telegram"),
        ("whatsapp", "WhatsApp"),
        ("zalo", "Zalo"),
        ("slack", "Slack"),
        ("msteams", "Teams"),
        ("teams", "Teams"),
        ("outlook", "Outlook"),
        ("spotify", "Spotify"),
        ("msedge", "Edge"),
        ("microsoftedge", "Edge"),
        ("chrome", "Chrome"),
        ("firefox", "Firefox"),
        ("windows.defender", "Windows Security"),
        ("sechealthui", "Windows Security"),
    ];
    for &(needle, label) in KNOWN {
        if lc.contains(needle) {
            return label.to_string();
        }
    }
    if lc.starts_with("notifyicongeneratedaumid_")
        || lc.starts_with("windows.systemtoast.")
        || lc.starts_with("microsoft.windows.")
        || lc.starts_with("windows.system.")
    {
        return "Windows".to_string();
    }

    let mut s = raw.rsplit(['\\', '/']).next().unwrap_or(raw);
    if let Some(p) = s.find('!') {
        s = &s[..p];
    }
    if let Some((name, publisher)) = s.rsplit_once('_') {
        if publisher.len() == 13 && publisher.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
            s = name;
        }
    }
    if s.len() >= 4 && s.get(s.len() - 4..).is_some_and(|ext| ext.eq_ignore_ascii_case(".exe")) {
        s = &s[..s.len() - 4];
    }
    const SKIP: &[&str] = &[
        "com",
        "org",
        "net",
        "io",
        "me",
        "app",
        "desktop",
        "squirrel",
        "windows",
        "microsoft",
    ];
    let chosen = s
        .split('.')
        .map(str::trim)
        .rfind(|tok| !tok.is_empty() && !SKIP.contains(&tok.to_ascii_lowercase().as_str()))
        .or_else(|| s.split('.').next_back().filter(|tok| !tok.trim().is_empty()))
        .unwrap_or("Windows");
    let mut chars = chosen.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::with_capacity(chosen.len());
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
            out
        }
        None => "Windows".to_string(),
    }
}

/// Chuẩn hóa chuỗi thô từ toast Windows. Bỏ qua thông báo trống hoặc từ chính
/// NotchNeik để tránh vòng lặp tự hiển thị.
pub fn normalize_notice(app: &str, title: &str, body: &str) -> Option<AppNotice> {
    let app = clean_text(app, MAX_APP_CHARS);
    if app.eq_ignore_ascii_case("notchneik") {
        return None;
    }
    let title = clean_text(title, MAX_TITLE_CHARS);
    let body = clean_text(body, MAX_BODY_CHARS);
    if title.is_empty() && body.is_empty() {
        return None;
    }
    Some(AppNotice { app, title, body })
}

/// Bộ lọc khử trùng lặp trong cửa sổ thời gian `window_s` giây.
#[derive(Clone, Debug)]
pub struct NoticeDeduper {
    recent: Vec<(String, f64)>,
    window_s: f64,
}

impl NoticeDeduper {
    pub fn new(window_s: f64) -> Self {
        Self {
            recent: Vec::new(),
            window_s: window_s.max(0.5),
        }
    }

    pub fn accept(&mut self, notice: &AppNotice, now: f64) -> bool {
        self.recent.retain(|(_, ts)| now - *ts < self.window_s);
        let key = format!("{}\u{1}{}\u{1}{}", notice.app, notice.title, notice.body);
        if self.recent.iter().any(|(k, _)| k == &key) {
            return false;
        }
        if self.recent.len() >= 32 {
            self.recent.remove(0);
        }
        self.recent.push((key, now));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_whitespace_and_filters_self() {
        assert_eq!(normalize_notice("NotchNeik", "Hi", "There"), None);
        assert_eq!(normalize_notice("notchneik", "Hi", ""), None);
        assert_eq!(normalize_notice("Mail", "   \n\t ", ""), None);

        let n = normalize_notice("  Discord\n", "  Alice\t\nBob  ", "line1\n  line2").unwrap();
        assert_eq!(n.app, "Discord");
        assert_eq!(n.title, "Alice Bob");
        assert_eq!(n.body, "line1 line2");
    }

    #[test]
    fn truncates_long_fields() {
        let long_app = "A".repeat(60);
        let long_title = "T".repeat(120);
        let long_body = "B".repeat(200);
        let n = normalize_notice(&long_app, &long_title, &long_body).unwrap();
        assert_eq!(n.app.chars().count(), MAX_APP_CHARS);
        assert!(n.app.ends_with('…'));
        assert_eq!(n.title.chars().count(), MAX_TITLE_CHARS);
        assert!(n.title.ends_with('…'));
        assert_eq!(n.body.chars().count(), MAX_BODY_CHARS);
        assert!(n.body.ends_with('…'));
    }

    #[test]
    fn deduplicates_within_window() {
        let mut d = NoticeDeduper::new(12.0);
        let a = normalize_notice("Slack", "Ping", "Check PR").unwrap();
        let b = normalize_notice("Slack", "Ping", "Different").unwrap();

        assert!(d.accept(&a, 10.0));
        assert!(!d.accept(&a, 15.0));
        assert!(d.accept(&b, 15.0));
        assert!(!d.accept(&a, 21.9));
        assert!(d.accept(&a, 22.0));
    }

    #[test]
    fn decodes_and_parses_windows_toast_xml() {
        let sample = r#"<toast duration="short"><visual><binding template="ToastGeneric"><text id="1">Kien Premium</text><text id="2"></text><text id="3">Hahsh</text></binding></visual><audio silent="true"/></toast>"#;
        assert_eq!(parse_toast_xml(sample), Some(("Kien Premium".into(), "Hahsh".into(), None)));

        let rich = r#"<toast><visual><binding template="ToastGeneric"><text>A &amp; B</text><text><![CDATA[Line <1>]]></text><text placement="attribution">Mail App</text><text/></binding></visual></toast>"#;
        assert_eq!(
            parse_toast_xml(rich),
            Some(("A & B".into(), "Line <1>".into(), Some("Mail App".into())))
        );

        let with_hdr = r#"<toast><header id="h1" title="Workspace"/><visual><binding template="ToastGeneric"><text>Alert</text></binding></visual></toast>"#;
        assert_eq!(
            parse_toast_xml(with_hdr),
            Some(("Alert".into(), String::new(), Some("Workspace".into())))
        );

        assert_eq!(
            parse_toast_xml("<toast><visual><binding><text>   </text></binding></visual></toast>"),
            None
        );

        let mut utf16 = vec![0xFF, 0xFE];
        for u in sample.encode_utf16() {
            utf16.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_payload_bytes(&utf16), sample);
        assert_eq!(decode_payload_bytes(sample.as_bytes()), sample);
    }

    #[test]
    fn resolves_friendly_app_names() {
        assert_eq!(friendly_app_name_from_aumid("me.zaneik.desktop", None), "Zaneik");
        assert_eq!(friendly_app_name_from_aumid("app.ohmyshot", None), "Ohmyshot");
        assert_eq!(friendly_app_name_from_aumid("com.squirrel.Discord.Discord", None), "Discord");
        assert_eq!(
            friendly_app_name_from_aumid(
                "Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!chrome-extension://abc/",
                Some("Ddict")
            ),
            "Ddict"
        );
        assert_eq!(
            friendly_app_name_from_aumid(
                "Microsoft.Windows.ShellExperienceHost_cw5n1h2txyewy!App",
                Some("ms-resource:DisplayName")
            ),
            "Windows"
        );
        assert_eq!(friendly_app_name_from_aumid("NotifyIconGeneratedAumid_12345", None), "Windows");
        assert_eq!(friendly_app_name_from_aumid("Windows.Defender", None), "Windows Security");
    }
}
