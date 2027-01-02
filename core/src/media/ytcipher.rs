//! Giải mã `signatureCipher` (`base.js`) thuần Rust và bóc tách luồng HLS AAC
//! của YouTube (Safari / visionOS `.m3u8` + MPEG-TS / Packed Audio ADTS).
//!
//! Thiết kế hoàn toàn thuần Rust (MIT), không phụ thuộc `node.exe` hay trình
//! thông dịch JS ngoài cho chữ ký `sig`, đồng thời tự động bóc khung ADTS AAC
//! từ phân đoạn MPEG-TS (`.ts`) để `symphonia` giải mã trực tiếp.

/// Một phép biến đổi mảng ký tự trong hàm giải mã chữ ký `base.js` của YouTube.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CipherOp {
    /// `a.reverse()`
    Reverse,
    /// `a.splice(0, n)` — cắt bỏ `n` phần tử đầu.
    Splice(usize),
    /// Hoán đổi `a[0]` với `a[n % a.len()]`.
    Swap(usize),
}

/// Kế hoạch giải mã chữ ký đã trích xuất từ một phiên bản `base.js`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CipherPlan {
    pub player_id: String,
    pub sts: Option<u32>,
    pub ops: Vec<CipherOp>,
}

impl CipherPlan {
    /// Áp dụng chuỗi phép biến đổi lên chữ ký bị xáo trộn `sig`.
    pub fn decipher(&self, sig: &str) -> String {
        let mut chars: Vec<char> = sig.chars().collect();
        if chars.is_empty() {
            return String::new();
        }
        for &op in &self.ops {
            match op {
                CipherOp::Reverse => chars.reverse(),
                CipherOp::Splice(n) => {
                    let drop_n = n.min(chars.len());
                    chars.drain(..drop_n);
                }
                CipherOp::Swap(n) => {
                    let len = chars.len();
                    if len > 1 {
                        let idx = n % len;
                        chars.swap(0, idx);
                    }
                }
            }
        }
        chars.into_iter().collect()
    }
}

/// Dữ liệu tách từ chuỗi `signatureCipher` (`s=...&sp=sig&url=...`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSignatureCipher {
    pub url: String,
    pub s: String,
    pub sp: String,
}

/// Phân tích chuỗi query `signatureCipher` từ `adaptiveFormats`.
pub fn parse_signature_cipher(raw: &str) -> Option<ParsedSignatureCipher> {
    let mut url = None;
    let mut s = None;
    let mut sp = "sig".to_string();

    for part in raw.split('&') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let decoded = percent_decode_str(v);
        match k.trim() {
            "url" => url = Some(decoded),
            "s" => s = Some(decoded),
            "sp" if !decoded.is_empty() => sp = decoded,
            _ => {}
        }
    }

    let url = url.filter(|u| u.starts_with("https://"))?;
    let s = s.filter(|v| !v.is_empty())?;
    Some(ParsedSignatureCipher { url, s, sp })
}

/// Ghép chữ ký đã giải mã vào URL luồng phát.
pub fn apply_deciphered_signature(cipher: &ParsedSignatureCipher, plan: &CipherPlan) -> String {
    let unlocked = plan.decipher(&cipher.s);
    let sep = if cipher.url.contains('?') { '&' } else { '?' };
    let encoded_sig = crate::urlenc::encode(&unlocked);
    format!("{}{}{}={}", cipher.url, sep, cipher.sp, encoded_sig)
}

/// Trích xuất mã phiên bản player (`player_id`, ví dụ `3bb1f723`) từ `iframe_api` hoặc HTML trang watch.
pub fn extract_player_id(text: &str) -> Option<String> {
    for marker in ["/s/player/", "\\/s\\/player\\/"] {
        let mut search_from = 0usize;
        while let Some(rel) = text[search_from..].find(marker) {
            let start = search_from + rel + marker.len();
            let rest = &text[start..];
            let end = rest.find(['/', '\\', '"', '\'']).unwrap_or(rest.len());
            let candidate = &rest[..end];
            if (6..=16).contains(&candidate.len()) && candidate.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                return Some(candidate.to_string());
            }
            search_from = start + 1;
        }
    }
    None
}

/// Xây dựng URL tải `base.js` từ `player_id`.
pub fn player_base_js_url(player_id: &str) -> String {
    format!("https://www.youtube.com/s/player/{player_id}/player_ias.vflset/en_US/base.js")
}

/// Trích xuất `signatureTimestamp` (`sts`) từ mã nguồn `base.js`.
pub fn extract_sts(js: &str) -> Option<u32> {
    for marker in ["signatureTimestamp:", "\"signatureTimestamp\":", "sts:"] {
        if let Some(pos) = js.find(marker) {
            let rest = js[pos + marker.len()..].trim_start();
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 4 {
                if let Ok(v) = digits.parse::<u32>() {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Trích xuất `CipherPlan` (`sts` + danh sách phép biến đổi mảng chữ ký) từ `base.js`.
pub fn extract_cipher_plan(player_id: &str, js: &str) -> Option<CipherPlan> {
    let sts = extract_sts(js);
    let body = find_cipher_function_body(js)?;
    let helper_name = extract_helper_object_name(body)?;
    let helper_body = find_helper_object_body(js, helper_name)?;
    let method_kinds = parse_helper_methods(helper_body);
    if method_kinds.is_empty() {
        return None;
    }

    let mut ops = Vec::new();
    for stmt in body.split(';') {
        let s = stmt.trim();
        // Dạng `XY.ab(a,12)` hoặc `XY["ab"](a,12)`
        let Some(after_obj) = s.strip_prefix(helper_name) else {
            continue;
        };
        let (method_name, args_part) = if let Some(dot) = after_obj.strip_prefix('.') {
            let Some((m, rest)) = dot.split_once('(') else { continue };
            (m.trim(), rest)
        } else if let Some(brk) = after_obj.strip_prefix('[') {
            let Some((m_quoted, rest)) = brk.split_once("](") else { continue };
            (m_quoted.trim().trim_matches(['"', '\'']), rest)
        } else {
            continue;
        };

        let arg_num = args_part
            .split(',')
            .nth(1)
            .map(|p| p.trim_end_matches(')').trim())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0);

        if let Some(&kind) = method_kinds.iter().find(|(k, _)| *k == method_name).map(|(_, v)| v) {
            match kind {
                MethodKind::Reverse => ops.push(CipherOp::Reverse),
                MethodKind::Splice => ops.push(CipherOp::Splice(arg_num)),
                MethodKind::Swap => ops.push(CipherOp::Swap(arg_num)),
            }
        }
    }

    if ops.is_empty() {
        return None;
    }
    Some(CipherPlan {
        player_id: player_id.to_string(),
        sts,
        ops,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MethodKind {
    Reverse,
    Splice,
    Swap,
}

fn find_cipher_function_body(js: &str) -> Option<&str> {
    // Mẫu chuẩn trong base.js: `function(a){a=a.split("");XY.ab(a,3);...;return a.join("")}`
    for split_pat in ["=a.split(\"\");", "=a.split('');"] {
        let mut cursor = 0usize;
        while let Some(rel) = js[cursor..].find(split_pat) {
            let body_start = cursor + rel + split_pat.len();
            let tail = &js[body_start..body_start.saturating_add(1200).min(js.len())];
            for ret_pat in ["return a.join(\"\")}", "return a.join('')}"] {
                if let Some(end_rel) = tail.find(ret_pat) {
                    let candidate = tail[..end_rel].trim();
                    if !candidate.is_empty() && candidate.len() <= 800 {
                        return Some(candidate);
                    }
                }
            }
            cursor = body_start;
        }
    }
    None
}

fn extract_helper_object_name(body: &str) -> Option<&str> {
    for stmt in body.split(';') {
        let s = stmt.trim();
        if s.is_empty() {
            continue;
        }
        let end = s.find(['.', '['])?;
        let name = s[..end].trim();
        if !name.is_empty() && name.len() <= 8 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'$' || b == b'_') {
            return Some(name);
        }
    }
    None
}

fn find_helper_object_body<'a>(js: &'a str, helper_name: &str) -> Option<&'a str> {
    for prefix in [
        format!("var {helper_name}={{"),
        format!("let {helper_name}={{"),
        format!("const {helper_name}={{"),
        format!(",{helper_name}={{"),
        format!("\n{helper_name}={{"),
    ] {
        if let Some(pos) = js.find(&prefix) {
            let brace_open = pos + prefix.len() - 1;
            let slice = &js[brace_open..brace_open.saturating_add(1600).min(js.len())];
            let mut depth = 0i32;
            for (idx, b) in slice.bytes().enumerate() {
                if b == b'{' {
                    depth += 1;
                } else if b == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&slice[1..idx]);
                    }
                }
            }
        }
    }
    None
}

fn parse_helper_methods(helper_body: &str) -> Vec<(&str, MethodKind)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let bytes = helper_body.as_bytes();
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && bytes[i] != b':' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let raw_name = helper_body[name_start..i].trim().trim_matches(['"', '\'']);
        i += 1; // skip ':'
        let fn_start = i;
        let mut depth = 0i32;
        let mut seen_open = false;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                depth += 1;
                seen_open = true;
            } else if bytes[i] == b'}' {
                depth -= 1;
                if seen_open && depth == 0 {
                    i += 1;
                    break;
                }
            }
            i += 1;
        }
        let fn_src = &helper_body[fn_start..i];
        let kind = if fn_src.contains("reverse") {
            Some(MethodKind::Reverse)
        } else if fn_src.contains("splice") {
            Some(MethodKind::Splice)
        } else if fn_src.contains('%') && fn_src.contains("[0]") {
            Some(MethodKind::Swap)
        } else {
            None
        };
        if let Some(k) = kind {
            out.push((raw_name, k));
        }
    }
    out
}

fn percent_decode_str(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ------------------------------------------------------------ Phân tích HLS YouTube & Bóc tách MPEG-TS ADTS AAC

/// Chọn URL media playlist âm thanh có bitrate cao nhất từ master `.m3u8` của YouTube (`hlsManifestUrl`).
pub fn pick_best_hls_audio_playlist(master_m3u8: &str, base_url: &str) -> Option<String> {
    let mut best_audio_rendition: Option<(i32, String)> = None;
    let mut best_stream_variant: Option<(u64, String)> = None;
    let mut pending_bw: Option<u64> = None;

    for raw_line in master_m3u8.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-MEDIA:") {
            if attrs.contains("TYPE=AUDIO") {
                if let Some(uri) = extract_m3u8_quoted_attr(attrs, "URI") {
                    let is_default = attrs.contains("DEFAULT=YES");
                    let is_orig = attrs.contains("original") || is_default;
                    let group = extract_m3u8_quoted_attr(attrs, "GROUP-ID").unwrap_or_default();
                    let itag_bonus: i32 = if group.contains("234") || uri.contains("/itag/234/") {
                        200
                    } else if group.contains("140") || uri.contains("/itag/140/") {
                        180
                    } else if group.contains("233") || uri.contains("/itag/233/") {
                        100
                    } else {
                        50
                    };
                    let score = itag_bonus + if is_orig { 500 } else { 0 };
                    let resolved = resolve_relative_url(base_url, &uri);
                    if best_audio_rendition.as_ref().is_none_or(|(s, _)| score > *s) {
                        best_audio_rendition = Some((score, resolved));
                    }
                }
            }
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bw = extract_m3u8_raw_attr(attrs, "BANDWIDTH")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let codecs = extract_m3u8_quoted_attr(attrs, "CODECS").unwrap_or_default();
            // Chỉ nhận stream có AAC (`mp4a`), ưu tiên luồng thuần audio hoặc băng thông vừa phải.
            if codecs.is_empty() || codecs.contains("mp4a") {
                let score = if !codecs.contains("avc1") && !codecs.contains("vp09") && !codecs.contains("av01") {
                    10_000_000 + bw
                } else {
                    bw
                };
                pending_bw = Some(score);
            } else {
                pending_bw = None;
            }
            continue;
        }
        if !line.starts_with('#') {
            if let Some(score) = pending_bw.take() {
                let resolved = resolve_relative_url(base_url, line);
                if best_stream_variant.as_ref().is_none_or(|(s, _)| score > *s) {
                    best_stream_variant = Some((score, resolved));
                }
            }
        }
    }

    best_audio_rendition.map(|(_, u)| u).or_else(|| best_stream_variant.map(|(_, u)| u))
}

/// Phân tích danh sách phân đoạn `(duration_s, url)` và tổng thời lượng từ media `.m3u8`.
pub fn parse_hls_media_segments(media_m3u8: &str, base_url: &str) -> Option<(Vec<String>, f64)> {
    let mut urls = Vec::new();
    let mut total_dur = 0.0f64;
    let mut last_dur = 0.0f64;

    for raw_line in media_m3u8.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let num = rest.split(',').next().unwrap_or("").trim();
            if let Ok(d) = num.parse::<f64>() {
                if d.is_finite() && d >= 0.0 {
                    last_dur = d;
                }
            }
            continue;
        }
        if !line.starts_with('#') {
            urls.push(resolve_relative_url(base_url, line));
            total_dur += last_dur;
            last_dur = 0.0;
        }
    }

    (!urls.is_empty()).then_some((urls, total_dur))
}

/// Bóc tách luồng khung âm thanh ADTS AAC thô từ một phân đoạn HLS của YouTube:
/// - Nếu phân đoạn là Apple Packed Audio (`ID3` header + chuỗi ADTS), cắt bỏ nhãn `ID3` đầu.
/// - Nếu phân đoạn là MPEG-TS (188 byte/gói bắt đầu bằng `0x47`), gom tải PES của PID âm thanh
///   ADTS (`stream_type = 0x0F` hoặc quét syncword ADTS `0xFFFx`) thành luồng ADTS liên tục.
pub fn extract_adts_from_hls_segment(seg: &[u8]) -> Vec<u8> {
    if seg.len() < 7 {
        return Vec::new();
    }

    // 1. Apple Packed Audio: thẻ ID3v2 ở đầu (`"ID3"` + ver(2) + flags(1) + synchsafe_len(4))
    let mut slice = seg;
    while slice.len() >= 10 && &slice[0..3] == b"ID3" {
        let sz = ((slice[6] as usize & 0x7F) << 21)
            | ((slice[7] as usize & 0x7F) << 14)
            | ((slice[8] as usize & 0x7F) << 7)
            | (slice[9] as usize & 0x7F);
        let skip = 10 + sz;
        if skip >= slice.len() {
            return Vec::new();
        }
        slice = &slice[skip..];
    }

    // Nếu đã là luồng ADTS trực tiếp (`0xFF` + `0xF0..0xF9` ở đầu)
    if is_adts_sync(slice) {
        return slice.to_vec();
    }

    // 2. MPEG-TS (188-byte transport packets, sync byte `0x47`)
    if slice.len() >= 188 && slice[0] == 0x47 && (slice.len() < 376 || slice[188] == 0x47) {
        return demux_mpegts_adts(slice);
    }

    // Dự phòng: giữ nguyên nếu là định dạng khác.
    seg.to_vec()
}

fn is_adts_sync(b: &[u8]) -> bool {
    b.len() >= 7 && b[0] == 0xFF && (b[1] & 0xF6) == 0xF0
}

fn demux_mpegts_adts(ts: &[u8]) -> Vec<u8> {
    let mut pmt_pid: Option<u16> = None;
    let mut audio_pid: Option<u16> = None;
    let mut pes_stream: Vec<u8> = Vec::with_capacity(ts.len() / 2);

    // Vòng 1: tìm PAT -> PMT -> Audio PID (`stream_type == 0x0F` ADTS AAC) nếu có bảng PSI.
    for pkt in ts.as_chunks::<188>().0 {
        if pkt[0] != 0x47 {
            continue;
        }
        let pusi = (pkt[1] & 0x40) != 0;
        let pid = (((pkt[1] & 0x1F) as u16) << 8) | (pkt[2] as u16);
        let adapt = (pkt[3] >> 4) & 0x03;
        if (adapt & 0x01) == 0 {
            continue;
        }
        let mut off = 4usize;
        if (adapt & 0x02) != 0 {
            if off >= 188 {
                continue;
            }
            off += 1 + (pkt[off] as usize);
        }
        if off >= 188 {
            continue;
        }
        let payload = &pkt[off..];

        if pid == 0 && pusi && !payload.is_empty() {
            let ptr = payload[0] as usize;
            let sec = payload.get(1 + ptr..).unwrap_or(&[]);
            if sec.len() >= 12 && sec[0] == 0x00 {
                let sec_len = (((sec[1] & 0x0F) as usize) << 8) | (sec[2] as usize);
                let end = (3 + sec_len).saturating_sub(4).min(sec.len());
                let mut p = 8usize;
                while p + 4 <= end {
                    let prog_num = ((sec[p] as u16) << 8) | (sec[p + 1] as u16);
                    let map_pid = (((sec[p + 2] & 0x1F) as u16) << 8) | (sec[p + 3] as u16);
                    if prog_num != 0 {
                        pmt_pid = Some(map_pid);
                        break;
                    }
                    p += 4;
                }
            }
        } else if Some(pid) == pmt_pid && pusi && !payload.is_empty() {
            let ptr = payload[0] as usize;
            let sec = payload.get(1 + ptr..).unwrap_or(&[]);
            if sec.len() >= 12 && sec[0] == 0x02 {
                let sec_len = (((sec[1] & 0x0F) as usize) << 8) | (sec[2] as usize);
                let prog_info_len = (((sec[10] & 0x0F) as usize) << 8) | (sec[11] as usize);
                let end = (3 + sec_len).saturating_sub(4).min(sec.len());
                let mut p = 12 + prog_info_len;
                while p + 5 <= end {
                    let stype = sec[p];
                    let epid = (((sec[p + 1] & 0x1F) as u16) << 8) | (sec[p + 2] as u16);
                    let es_len = (((sec[p + 3] & 0x0F) as usize) << 8) | (sec[p + 4] as usize);
                    if stype == 0x0F {
                        audio_pid = Some(epid);
                        break;
                    }
                    p += 5 + es_len;
                }
            }
        }
        if audio_pid.is_some() {
            break;
        }
    }

    // Vòng 2: rút PES payload của PID âm thanh (hoặc tự nhận diện PES stream_id `0xC0..=0xDF`).
    for pkt in ts.as_chunks::<188>().0 {
        if pkt[0] != 0x47 {
            continue;
        }
        let pusi = (pkt[1] & 0x40) != 0;
        let pid = (((pkt[1] & 0x1F) as u16) << 8) | (pkt[2] as u16);
        if pid == 0 || Some(pid) == pmt_pid || pid == 0x1FFF {
            continue;
        }
        if let Some(target) = audio_pid {
            if pid != target {
                continue;
            }
        }
        let adapt = (pkt[3] >> 4) & 0x03;
        if (adapt & 0x01) == 0 {
            continue;
        }
        let mut off = 4usize;
        if (adapt & 0x02) != 0 {
            if off >= 188 {
                continue;
            }
            off += 1 + (pkt[off] as usize);
        }
        if off >= 188 {
            continue;
        }
        let payload = &pkt[off..];
        if pusi {
            // PES header: `00 00 01 <stream_id>`
            if payload.len() >= 9 && payload[0] == 0x00 && payload[1] == 0x00 && payload[2] == 0x01 {
                let sid = payload[3];
                if audio_pid.is_none() {
                    if (0xC0..=0xDF).contains(&sid) {
                        audio_pid = Some(pid);
                    } else {
                        continue;
                    }
                }
                let hdr_data_len = payload[8] as usize;
                let es_start = 9 + hdr_data_len;
                if es_start < payload.len() {
                    pes_stream.extend_from_slice(&payload[es_start..]);
                }
            }
        } else if audio_pid == Some(pid) {
            pes_stream.extend_from_slice(payload);
        }
    }

    pes_stream
}

fn extract_m3u8_quoted_attr(attrs: &str, key: &str) -> Option<String> {
    let pat = format!("{key}=\"");
    let start = attrs.find(&pat)? + pat.len();
    let rest = &attrs[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn extract_m3u8_raw_attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=");
    let start = attrs.find(&pat)? + pat.len();
    let rest = &attrs[start..];
    let end = rest.find(',').unwrap_or(rest.len());
    Some(rest[..end].trim())
}

fn resolve_relative_url(base_url: &str, target: &str) -> String {
    let t = target.trim();
    if t.starts_with("https://") || t.starts_with("http://") {
        return t.to_string();
    }
    if let Some(after_scheme) = base_url.find("://").map(|i| i + 3) {
        if t.starts_with('/') {
            let origin_end = base_url[after_scheme..]
                .find('/')
                .map(|rel| after_scheme + rel)
                .unwrap_or(base_url.len());
            return format!("{}{}", &base_url[..origin_end], t);
        }
    }
    let base_no_q = base_url.split('?').next().unwrap_or(base_url);
    match base_no_q.rfind('/') {
        Some(slash) => format!("{}/{}", &base_no_q[..slash], t),
        None => t.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_executes_base_js_signature_cipher() {
        let sample_js = r#"
            var signatureTimestamp:20145;
            var Zq={
                kA:function(a){a.reverse()},
                pL:function(a,b){a.splice(0,b)},
                mX:function(a,b){var c=a[0];a[0]=a[b%a.length];a[b%a.length]=c}
            };
            var decipher=function(a){a=a.split("");Zq.pL(a,2);Zq.kA(a,9);Zq.mX(a,1);return a.join("")};
        "#;
        let plan = extract_cipher_plan("3bb1f723", sample_js).expect("cipher plan");
        assert_eq!(plan.sts, Some(20145));
        assert_eq!(plan.ops, vec![CipherOp::Splice(2), CipherOp::Reverse, CipherOp::Swap(1)]);
        // "xxABCD" -> splice(2) => "ABCD" -> reverse => "DCBA" -> swap(0,1) => "CDBA"
        assert_eq!(plan.decipher("xxABCD"), "CDBA");

        let sc = parse_signature_cipher("s=xxABCD&sp=sig&url=https%3A%2F%2Frr1.googlevideo.com%2Fvideoplayback%3Fitag%3D141")
            .expect("parsed sc");
        assert_eq!(
            apply_deciphered_signature(&sc, &plan),
            "https://rr1.googlevideo.com/videoplayback?itag=141&sig=CDBA"
        );
    }

    #[test]
    fn parses_player_id_from_iframe_api() {
        let iframe = r#"window.ytPlayerUrl = "https:\/\/www.youtube.com\/s\/player\/8f492a1c\/www-widgetapi.vflset\/www-widgetapi.js";"#;
        assert_eq!(extract_player_id(iframe).as_deref(), Some("8f492a1c"));
    }

    #[test]
    fn picks_original_audio_hls_playlist_and_parses_segments() {
        let master = r#"#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="233",NAME="English (dubbed)",DEFAULT=NO,URI="https://manifest.googlevideo.com/dub.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="234",NAME="Vietnamese (original)",DEFAULT=YES,URI="/api/manifest/hls_playlist/orig_234.m3u8"
#EXT-X-STREAM-INF:BANDWIDTH=290000,CODECS="mp4a.40.2"
https://manifest.googlevideo.com/fallback_var.m3u8
"#;
        let picked = pick_best_hls_audio_playlist(master, "https://manifest.googlevideo.com/api/manifest/master.m3u8").unwrap();
        assert_eq!(picked, "https://manifest.googlevideo.com/api/manifest/hls_playlist/orig_234.m3u8");

        let media = "#EXTM3U\n#EXTINF:5.005,\nseg0.ts\n#EXTINF:4.995,\nhttps://cdn.googlevideo.com/seg1.ts\n#EXT-X-ENDLIST\n";
        let (segs, dur) = parse_hls_media_segments(media, &picked).unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0], "https://manifest.googlevideo.com/api/manifest/hls_playlist/seg0.ts");
        assert_eq!(segs[1], "https://cdn.googlevideo.com/seg1.ts");
        assert!((dur - 10.0).abs() < 1e-6);
    }

    #[test]
    fn extracts_adts_from_id3_packed_and_mpegts_packets() {
        // 1. Apple Packed Audio: ID3 (10 bytes header + 4 bytes body) + 7 bytes ADTS
        let mut packed = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 4, 1, 2, 3, 4];
        let adts_frame = [0xFF, 0xF1, 0x50, 0x80, 0x01, 0x1F, 0xFC, 0xAA];
        packed.extend_from_slice(&adts_frame);
        assert_eq!(extract_adts_from_hls_segment(&packed), adts_frame);

        // 2. MPEG-TS 188-byte packet carrying PES audio stream 0xC0 with ADTS payload
        let mut ts = vec![0u8; 188];
        ts[0] = 0x47;
        ts[1] = 0x41; // PUSI = 1, PID = 0x0100
        ts[2] = 0x00;
        ts[3] = 0x10; // payload only
                      // PES header at offset 4: 00 00 01 C0 00 00 80 80 05 <5 pts bytes>
        let pes_hdr = [0x00, 0x00, 0x01, 0xC0, 0x00, 0x00, 0x80, 0x80, 0x05, 0x21, 0, 1, 0, 1];
        ts[4..4 + pes_hdr.len()].copy_from_slice(&pes_hdr);
        let es_off = 4 + pes_hdr.len();
        ts[es_off..es_off + adts_frame.len()].copy_from_slice(&adts_frame);
        let out = extract_adts_from_hls_segment(&ts);
        assert_eq!(&out[..adts_frame.len()], &adts_frame);
    }
}
