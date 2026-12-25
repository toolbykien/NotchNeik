//! Mã hóa âm thanh loopback (16 kHz mono WAV + base64) và phân tích phản hồi
//! nhận diện bài hát từ AudD (`https://api.audd.io/`).

use crate::urlenc;
use serde_json::Value;

pub const TARGET_SAMPLE_RATE: u32 = 16_000;
pub const SILENCE_RMS_THRESHOLD: f32 = 0.004;

/// Thông tin bài hát nhận diện được.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecognizedTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub song_link: String,
}

/// Trộn các kênh xen kẽ (`interleaved`) về mono và lấy mẫu lại tuyến tính
/// sang `16 000 Hz` PCM 16-bit.
pub fn downsample_to_mono_16k(interleaved: &[f32], channels: usize, src_rate: u32) -> Vec<i16> {
    if channels == 0 || src_rate == 0 || interleaved.len() < channels {
        return Vec::new();
    }
    let frames = interleaved.len() / channels;
    let mut mono = Vec::with_capacity(frames);
    let inv_ch = 1.0 / channels as f32;
    for f in 0..frames {
        let base = f * channels;
        let mut sum = 0.0f32;
        for c in 0..channels {
            let s = interleaved[base + c];
            sum += if s.is_finite() { s } else { 0.0 };
        }
        mono.push((sum * inv_ch).clamp(-1.0, 1.0));
    }

    if src_rate == TARGET_SAMPLE_RATE {
        return mono.into_iter().map(|s| (s * i16::MAX as f32).round() as i16).collect();
    }

    let ratio = src_rate as f64 / TARGET_SAMPLE_RATE as f64;
    let out_len = ((frames as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let s0 = mono[idx.min(frames - 1)];
        let s1 = mono[(idx + 1).min(frames - 1)];
        let sample = (s0 + (s1 - s0) * frac).clamp(-1.0, 1.0);
        out.push((sample * i16::MAX as f32).round() as i16);
    }
    out
}

/// Mức RMS chuẩn hóa `[0.0, 1.0]` của chuỗi mẫu PCM 16-bit.
pub fn rms_level(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let norm = i16::MAX as f64;
    let sum_sq: f64 = pcm
        .iter()
        .map(|&s| {
            let v = s as f64 / norm;
            v * v
        })
        .sum();
    (sum_sq / pcm.len() as f64).sqrt() as f32
}

/// Kiểm tra đoạn thu âm có im lặng hay không.
pub fn is_silent(pcm: &[i16]) -> bool {
    pcm.is_empty() || rms_level(pcm) < SILENCE_RMS_THRESHOLD
}

/// Đóng gói mẫu PCM 16-bit mono thành tệp RIFF/WAVE chuẩn (header 44 byte).
pub fn encode_wav_pcm16(pcm: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let byte_rate = sample_rate * 2;
    let mut buf = Vec::with_capacity(44 + data_len as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36u32.saturating_add(data_len)).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes()); // Subchunk1Size = PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // AudioFormat = 1 (PCM)
    buf.extend_from_slice(&1u16.to_le_bytes()); // NumChannels = 1
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes()); // BlockAlign = 2
    buf.extend_from_slice(&16u16.to_le_bytes()); // BitsPerSample = 16
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    for &s in pcm {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    buf
}

/// Mã hóa Base64 chuẩn (RFC 4648) có đệm `=`, thuần Rust.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, rem) = input.as_chunks::<3>();
    for &[a, b, c] in chunks {
        let n = ((a as u32) << 16) | ((b as u32) << 8) | (c as u32);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
    }
    match rem {
        [a] => {
            let n = (*a as u32) << 16;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = ((*a as u32) << 16) | ((*b as u32) << 8);
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

/// Tạo thân biểu mẫu `application/x-www-form-urlencoded` gửi lên `api.audd.io`.
pub fn build_audd_form_body(api_token: &str, wav_bytes: &[u8]) -> String {
    let tok = api_token.trim();
    let tok = if tok.is_empty() { "test" } else { tok };
    let b64 = base64_encode(wav_bytes);
    format!("api_token={}&audio={}", urlenc::encode(tok), urlenc::encode(&b64))
}

/// Phân tích JSON phản hồi từ AudD.
pub fn parse_audd_response(body: &str) -> Result<Option<RecognizedTrack>, String> {
    let val: Value = serde_json::from_str(body).map_err(|e| format!("Invalid AudD JSON: {e}"))?;
    if val.get("status").and_then(Value::as_str) == Some("error") {
        let msg = val
            .get("error")
            .and_then(|e| e.get("error_message"))
            .and_then(Value::as_str)
            .unwrap_or("AudD error");
        return Err(msg.to_string());
    }
    let Some(res) = val.get("result").filter(|v| v.is_object()) else {
        return Ok(None);
    };
    let field = |k: &str| res.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    let title = field("title");
    if title.is_empty() {
        return Ok(None);
    }
    Ok(Some(RecognizedTrack {
        title,
        artist: field("artist"),
        album: field("album"),
        song_link: field("song_link"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsamples_and_mixes_stereo() {
        assert!(downsample_to_mono_16k(&[], 2, 48_000).is_empty());
        assert!(downsample_to_mono_16k(&[0.5, 0.5], 0, 48_000).is_empty());
        assert!(downsample_to_mono_16k(&[0.5, 0.5], 2, 0).is_empty());

        // 48 kHz stereo -> 16 kHz mono (tỷ lệ 3:1)
        let mut stereo = Vec::new();
        for _ in 0..480 {
            stereo.push(0.5);
            stereo.push(-0.5);
        }
        let cancelled = downsample_to_mono_16k(&stereo, 2, 48_000);
        assert_eq!(cancelled.len(), 160);
        assert!(cancelled.iter().all(|&s| s == 0));

        // Giá trị không đổi 0.5 ở 48 kHz -> 16 kHz
        let constant = vec![0.5f32; 960];
        let out = downsample_to_mono_16k(&constant, 2, 48_000);
        assert_eq!(out.len(), 160);
        assert!((out[10] as i32 - (0.5 * i16::MAX as f32).round() as i32).abs() <= 1);
    }

    #[test]
    fn detects_silence_by_rms() {
        assert!(is_silent(&[]));
        assert!(is_silent(&[0; 100]));
        assert!(is_silent(&[50; 100]));
        assert!(!is_silent(&[1000; 100]));
    }

    #[test]
    fn encodes_valid_wav_header() {
        let pcm = [0i16, 1000, -1000, 32767];
        let wav = encode_wav_pcm16(&pcm, TARGET_SAMPLE_RATE);
        assert_eq!(wav.len(), 44 + pcm.len() * 2);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), TARGET_SAMPLE_RATE);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
    }

    #[test]
    fn base64_matches_rfc_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn builds_audd_form_body_with_default_test_token() {
        let body = build_audd_form_body("   ", b"foo");
        assert_eq!(body, "api_token=test&audio=Zm9v");
        let custom = build_audd_form_body("abc+123", b"f");
        assert_eq!(custom, "api_token=abc%2B123&audio=Zg%3D%3D");
    }

    #[test]
    fn parses_audd_responses() {
        let ok = r#"{"status":"success","result":{"artist":"Daft Punk","title":"One More Time","album":"Discovery","song_link":"https://lis.tn/x"}}"#;
        assert_eq!(
            parse_audd_response(ok),
            Ok(Some(RecognizedTrack {
                title: "One More Time".into(),
                artist: "Daft Punk".into(),
                album: "Discovery".into(),
                song_link: "https://lis.tn/x".into(),
            }))
        );
        assert_eq!(parse_audd_response(r#"{"status":"success","result":null}"#), Ok(None));
        assert_eq!(
            parse_audd_response(r#"{"status":"error","error":{"error_message":"Wrong api_token"}}"#),
            Err("Wrong api_token".into())
        );
        assert!(parse_audd_response("not json").is_err());
    }
}
