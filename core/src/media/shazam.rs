//! Thuật toán tạo chữ ký âm thanh Shazam thuần Rust (không cần khóa API)
//! và hàm đóng gói yêu cầu / phân tích phản hồi từ `amp.shazam.com`.

use crate::media::recognize::{base64_encode, RecognizedTrack, TARGET_SAMPLE_RATE};
use serde_json::Value;
use std::f64::consts::PI;

const DATA_URI_PREFIX: &str = "data:audio/vnd.shazam.sig;base64,";
const HEADER_MAGIC_1: u32 = 0xCAFE_2580;
const HEADER_MAGIC_2: u32 = 0x9411_9C00;
const HEADER_SIZE: usize = 48;
const FIRST_CHUNK_TAG: u32 = 0x4000_0000;
const BAND_TAG_BASE: u32 = 0x6003_0040;
const FIXED_VALUE: u32 = (15 << 19) + 0x40000;
const SAMPLE_RATE_ID_16K: u32 = 3;
const FFT_SIZE: usize = 2048;
const FFT_BINS: usize = 1025;
const HOP_SIZE: usize = 128;
const RING_SLOTS: usize = 256;

/// Một đỉnh tần số trong chữ ký Shazam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrequencyPeak {
    pub fft_pass_number: u32,
    pub peak_magnitude: u16,
    pub corrected_peak_frequency_bin: u16,
}

/// Chữ ký Shazam sẵn sàng gửi lên endpoint nhận diện.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShazamSignature {
    pub uri: String,
    pub sample_ms: u32,
    pub peak_count: usize,
}

/// Tính mã kiểm tra IEEE 802.3 CRC-32 (đa thức đảo `0xEDB88320`).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Cửa sổ Hanning 2048 điểm (lược bỏ hai điểm 0 ở biên).
pub fn hanning_window_2048() -> [f32; FFT_SIZE] {
    let mut w = [0.0f32; FFT_SIZE];
    for (i, slot) in w.iter_mut().enumerate() {
        *slot = (0.5 * (1.0 - (2.0 * PI * (i + 1) as f64 / 2049.0).cos())) as f32;
    }
    w
}

/// Biến đổi FFT thuận radix-2 Cooley-Tukey tại chỗ cho mảng 2048 điểm (không chuẩn hóa).
pub fn fft_2048(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE]) {
    let n = FFT_SIZE;
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let angle = -2.0 * PI / len as f64;
        let wlen_re = angle.cos();
        let wlen_im = angle.sin();
        let mut start = 0usize;
        while start < n {
            let mut w_re = 1.0f64;
            let mut w_im = 0.0f64;
            for k in 0..half {
                let u_idx = start + k;
                let v_idx = u_idx + half;
                let vr = re[v_idx] as f64;
                let vi = im[v_idx] as f64;
                let t_re = vr * w_re - vi * w_im;
                let t_im = vr * w_im + vi * w_re;
                let ur = re[u_idx] as f64;
                let ui = im[u_idx] as f64;
                re[u_idx] = (ur + t_re) as f32;
                im[u_idx] = (ui + t_im) as f32;
                re[v_idx] = (ur - t_re) as f32;
                im[v_idx] = (ui - t_im) as f32;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            start += len;
        }
        len <<= 1;
    }
}

/// Tạo chữ ký Shazam từ mẫu PCM 16-bit mono ở tần số lấy mẫu 16 kHz.
pub fn generate_signature(pcm_16k: &[i16]) -> ShazamSignature {
    let hanning = hanning_window_2048();
    let mut ring_samples = [0i16; FFT_SIZE];
    let mut ring_idx = 0usize;
    let mut re = [0.0f32; FFT_SIZE];
    let mut im = [0.0f32; FFT_SIZE];

    // Cấp phát trên heap để tránh tràn stack 1 MB mặc định của Windows (~2 MB cho 2 bảng).
    let mut fft_outputs = vec![[0.0f32; FFT_BINS]; RING_SLOTS];
    let mut fft_idx = 0u8;
    let mut spread_outputs = vec![[0.0f32; FFT_BINS]; RING_SLOTS];
    let mut spread_idx = 0u8;
    let mut num_spread_ffts_done = 0u32;

    let mut bands: [Vec<FrequencyPeak>; 4] = Default::default();
    let power_scale = (1u32 << 17) as f32;

    for chunk in pcm_16k.as_chunks::<HOP_SIZE>().0 {
        ring_samples[ring_idx..ring_idx + HOP_SIZE].copy_from_slice(chunk);
        ring_idx = (ring_idx + HOP_SIZE) & (FFT_SIZE - 1);

        for i in 0..FFT_SIZE {
            re[i] = ring_samples[(i + ring_idx) & (FFT_SIZE - 1)] as f32 * hanning[i];
            im[i] = 0.0;
        }
        fft_2048(&mut re, &mut im);

        let out = &mut fft_outputs[fft_idx as usize];
        for k in 0..FFT_BINS {
            out[k] = ((re[k] * re[k] + im[k] * im[k]) / power_scale).max(1e-10);
        }
        fft_idx = fft_idx.wrapping_add(1);

        // Lan truyền cực đại theo tần số (3 bin liên tiếp).
        let src_idx = fft_idx.wrapping_sub(1) as usize;
        let cur_idx = spread_idx as usize;
        spread_outputs[cur_idx] = fft_outputs[src_idx];
        {
            let cur = &mut spread_outputs[cur_idx];
            for pos in 0..=(FFT_BINS - 3) {
                cur[pos] = cur[pos].max(cur[pos + 1]).max(cur[pos + 2]);
            }
        }
        // Lan truyền cực đại theo thời gian về các khung trước.
        let spread_copy = spread_outputs[cur_idx];
        for offset in [1u8, 3, 6] {
            let former = &mut spread_outputs[spread_idx.wrapping_sub(offset) as usize];
            for pos in 0..FFT_BINS {
                former[pos] = former[pos].max(spread_copy[pos]);
            }
        }
        spread_idx = spread_idx.wrapping_add(1);
        num_spread_ffts_done += 1;

        if num_spread_ffts_done >= 46 {
            let fft_m46 = &fft_outputs[fft_idx.wrapping_sub(46) as usize];
            let spread_m49 = &spread_outputs[spread_idx.wrapping_sub(49) as usize];
            let pass_num = num_spread_ffts_done - 46;

            for bin in 10..=1014usize {
                let val = fft_m46[bin];
                if val < 1.0 / 64.0 || val < spread_m49[bin - 1] {
                    continue;
                }

                let mut max_neighbor = 0.0f32;
                for d in [-10i32, -7, -4, -3, 1, 2, 5, 8] {
                    max_neighbor = max_neighbor.max(spread_m49[(bin as i32 + d) as usize]);
                }
                if val <= max_neighbor {
                    continue;
                }

                for off in [-53i32, -45, 165, 172, 179, 186, 193, 200, 214, 221, 228, 235, 242, 249] {
                    let other_idx = ((spread_idx as i32 + off) & 255) as usize;
                    max_neighbor = max_neighbor.max(spread_outputs[other_idx][bin - 1]);
                }
                if val <= max_neighbor {
                    continue;
                }

                let peak_mag = val.ln().max(1.0 / 64.0) * 1477.3 + 6144.0;
                let peak_before = fft_m46[bin - 1].ln().max(1.0 / 64.0) * 1477.3 + 6144.0;
                let peak_after = fft_m46[bin + 1].ln().max(1.0 / 64.0) * 1477.3 + 6144.0;
                let v1 = peak_mag * 2.0 - peak_before - peak_after;
                if v1 <= 0.0 || !v1.is_finite() {
                    continue;
                }
                let v2 = (peak_after - peak_before) * 32.0 / v1;
                let corrected_bin = ((bin as i32 * 64) + (v2 as i32)).clamp(0, u16::MAX as i32) as u16;
                let freq_hz = corrected_bin as f32 * (TARGET_SAMPLE_RATE as f32 / 2.0 / 1024.0 / 64.0);
                let band_idx = match freq_hz as i32 {
                    250..=519 => 0,
                    520..=1449 => 1,
                    1450..=3499 => 2,
                    3500..=5500 => 3,
                    _ => continue,
                };
                bands[band_idx].push(FrequencyPeak {
                    fft_pass_number: pass_num,
                    peak_magnitude: peak_mag.clamp(0.0, u16::MAX as f32) as u16,
                    corrected_peak_frequency_bin: corrected_bin,
                });
            }
        }
    }

    let peak_count: usize = bands.iter().map(Vec::len).sum();
    let sample_count = pcm_16k.len() as u32;
    let bin = encode_signature_binary(sample_count, &bands);
    let uri = format!("{DATA_URI_PREFIX}{}", base64_encode(&bin));
    let sample_ms = ((pcm_16k.len() as f32 / TARGET_SAMPLE_RATE as f32) * 1000.0) as u32;
    ShazamSignature {
        uri,
        sample_ms,
        peak_count,
    }
}

/// Đóng gói header 48 byte, chunk gốc và 4 dải tần số thành định dạng nhị phân `.sig`.
pub fn encode_signature_binary(number_samples: u32, bands: &[Vec<FrequencyPeak>; 4]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(1024);
    buf.extend_from_slice(&HEADER_MAGIC_1.to_le_bytes()); // 0..4
    buf.extend_from_slice(&0u32.to_le_bytes()); // 4..8: crc32
    buf.extend_from_slice(&0u32.to_le_bytes()); // 8..12: size_minus_header
    buf.extend_from_slice(&HEADER_MAGIC_2.to_le_bytes()); // 12..16
    buf.extend_from_slice(&[0u8; 12]); // 16..28: void1
    buf.extend_from_slice(&(SAMPLE_RATE_ID_16K << 27).to_le_bytes()); // 28..32
    buf.extend_from_slice(&[0u8; 8]); // 32..40: void2
    let adjusted_samples = number_samples.saturating_add((TARGET_SAMPLE_RATE as f32 * 0.24) as u32);
    buf.extend_from_slice(&adjusted_samples.to_le_bytes()); // 40..44
    buf.extend_from_slice(&FIXED_VALUE.to_le_bytes()); // 44..48
    buf.extend_from_slice(&FIRST_CHUNK_TAG.to_le_bytes()); // 48..52
    buf.extend_from_slice(&0u32.to_le_bytes()); // 52..56: size_minus_header

    for (band_idx, peaks) in bands.iter().enumerate() {
        if peaks.is_empty() {
            continue;
        }
        let mut peaks_buf = Vec::with_capacity(peaks.len() * 5);
        let mut prev_pass = 0u32;
        for peak in peaks {
            if peak.fft_pass_number.saturating_sub(prev_pass) >= 255 {
                peaks_buf.push(0xFF);
                peaks_buf.extend_from_slice(&peak.fft_pass_number.to_le_bytes());
                prev_pass = peak.fft_pass_number;
            }
            let delta = peak.fft_pass_number.saturating_sub(prev_pass) as u8;
            peaks_buf.push(delta);
            peaks_buf.extend_from_slice(&peak.peak_magnitude.to_le_bytes());
            peaks_buf.extend_from_slice(&peak.corrected_peak_frequency_bin.to_le_bytes());
            prev_pass = peak.fft_pass_number;
        }
        buf.extend_from_slice(&(BAND_TAG_BASE + band_idx as u32).to_le_bytes());
        buf.extend_from_slice(&(peaks_buf.len() as u32).to_le_bytes());
        buf.extend_from_slice(&peaks_buf);
        let pad = (4 - (peaks_buf.len() % 4)) % 4;
        buf.resize(buf.len() + pad, 0);
    }

    let size_minus_header = (buf.len() - HEADER_SIZE) as u32;
    buf[8..12].copy_from_slice(&size_minus_header.to_le_bytes());
    buf[52..56].copy_from_slice(&size_minus_header.to_le_bytes());
    let checksum = crc32(&buf[8..]);
    buf[4..8].copy_from_slice(&checksum.to_le_bytes());
    buf
}

/// URL endpoint nhận diện `discovery/v5` của Shazam.
pub fn build_shazam_url(uuid1: &str, uuid2: &str) -> String {
    format!(
        "https://amp.shazam.com/discovery/v5/en-US/GB/iphone/-/tag/{uuid1}/{uuid2}\
?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&hubv5minorversion=v5.1&hidelb=true&video=v3"
    )
}

/// Thân JSON POST gửi kèm chữ ký Shazam.
pub fn build_shazam_body(uri: &str, sample_ms: u32, timestamp_ms: u64) -> String {
    serde_json::json!({
        "timezone": "Europe/Paris",
        "signature": {
            "uri": uri,
            "samplems": sample_ms,
        },
        "timestamp": timestamp_ms,
        "context": {},
        "geolocation": {},
    })
    .to_string()
}

/// Phân tích JSON phản hồi từ Shazam thành [`RecognizedTrack`].
pub fn parse_shazam_response(body: &str) -> Result<Option<RecognizedTrack>, String> {
    let val: Value = serde_json::from_str(body).map_err(|e| format!("Invalid Shazam JSON: {e}"))?;
    let Some(track) = val.get("track").filter(|v| v.is_object()) else {
        return Ok(None);
    };
    let str_field = |v: Option<&Value>| v.and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    let title = str_field(track.get("title"));
    if title.is_empty() {
        return Ok(None);
    }
    let artist = str_field(track.get("subtitle"));
    let album = track
        .get("sections")
        .and_then(Value::as_array)
        .and_then(|sections| {
            sections
                .iter()
                .find(|s| s.get("type").and_then(Value::as_str) == Some("SONG"))
                .and_then(|s| s.get("metadata"))
                .and_then(Value::as_array)
                .and_then(|meta| {
                    meta.iter()
                        .find(|m| m.get("title").and_then(Value::as_str) == Some("Album"))
                        .and_then(|m| m.get("text"))
                        .and_then(Value::as_str)
                        .map(|t| t.trim().to_string())
                })
        })
        .unwrap_or_default();
    let share_href = str_field(track.get("share").and_then(|s| s.get("href")));
    let song_link = if share_href.is_empty() {
        str_field(track.get("url"))
    } else {
        share_href
    };
    Ok(Some(RecognizedTrack {
        title,
        artist,
        album,
        song_link,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base64_decode(input: &str) -> Vec<u8> {
        let val = |b: u8| -> Option<u8> {
            match b {
                b'A'..=b'Z' => Some(b - b'A'),
                b'a'..=b'z' => Some(b - b'a' + 26),
                b'0'..=b'9' => Some(b - b'0' + 52),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        };
        let bytes = input.as_bytes();
        let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
        for chunk in bytes.chunks_exact(4) {
            let a = val(chunk[0]).unwrap();
            let b = val(chunk[1]).unwrap();
            out.push((a << 2) | (b >> 4));
            if chunk[2] != b'=' {
                let c = val(chunk[2]).unwrap();
                out.push((b << 4) | (c >> 2));
                if chunk[3] != b'=' {
                    let d = val(chunk[3]).unwrap();
                    out.push((c << 6) | d);
                }
            }
        }
        out
    }

    #[test]
    fn crc32_matches_ieee_standard() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn hanning_window_matches_reference() {
        let w = hanning_window_2048();
        assert!((w[0] - 0.0000023508).abs() < 1e-8);
        assert!((w[0] - w[FFT_SIZE - 1]).abs() < 1e-7);
        assert!((w[FFT_SIZE / 2] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn fft_2048_recovers_pure_sine_bin() {
        let mut re = [0.0f32; FFT_SIZE];
        let mut im = [0.0f32; FFT_SIZE];
        let freq = 1000.0f64;
        for (i, slot) in re.iter_mut().enumerate() {
            *slot = (2.0 * PI * freq * i as f64 / TARGET_SAMPLE_RATE as f64).sin() as f32;
        }
        fft_2048(&mut re, &mut im);
        let (max_bin, _) = (0..FFT_BINS)
            .map(|k| (k, re[k] * re[k] + im[k] * im[k]))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert_eq!(max_bin, 128);
    }

    #[test]
    fn generate_signature_produces_valid_binary_and_uri() {
        // Tổng hợp tín hiệu có các thành phần tần số biến thiên nằm trong cả 4 dải của Shazam.
        let sample_count = TARGET_SAMPLE_RATE as usize * 3;
        let mut pcm = Vec::with_capacity(sample_count);
        for i in 0..sample_count {
            let t = i as f64 / TARGET_SAMPLE_RATE as f64;
            let env = (t * 7.0).sin().abs();
            let s = (2.0 * PI * 380.0 * t).sin() * 0.25 * env
                + (2.0 * PI * 900.0 * t).sin() * 0.25 * ((t * 5.0).cos().abs())
                + (2.0 * PI * 2200.0 * t).sin() * 0.25 * ((t * 9.0).sin().abs())
                + (2.0 * PI * 4300.0 * t).sin() * 0.25 * ((t * 11.0).cos().abs());
            pcm.push((s * i16::MAX as f64) as i16);
        }
        let sig = generate_signature(&pcm);
        assert!(sig.uri.starts_with(DATA_URI_PREFIX));
        assert_eq!(sig.sample_ms, 3000);
        assert!(sig.peak_count > 0);

        let b64 = sig.uri.strip_prefix(DATA_URI_PREFIX).unwrap();
        let raw = base64_decode(b64);
        assert!(raw.len() >= 56);
        assert_eq!(u32::from_le_bytes(raw[0..4].try_into().unwrap()), HEADER_MAGIC_1);
        assert_eq!(u32::from_le_bytes(raw[4..8].try_into().unwrap()), crc32(&raw[8..]));
        let sz = (raw.len() - HEADER_SIZE) as u32;
        assert_eq!(u32::from_le_bytes(raw[8..12].try_into().unwrap()), sz);
        assert_eq!(u32::from_le_bytes(raw[12..16].try_into().unwrap()), HEADER_MAGIC_2);
        assert_eq!(u32::from_le_bytes(raw[28..32].try_into().unwrap()), SAMPLE_RATE_ID_16K << 27);
        assert_eq!(u32::from_le_bytes(raw[48..52].try_into().unwrap()), FIRST_CHUNK_TAG);
        assert_eq!(u32::from_le_bytes(raw[52..56].try_into().unwrap()), sz);

        // Kiểm tra thêm mã hóa jump 0xFF khi khoảng cách fft_pass_number >= 255.
        let bands = [
            vec![
                FrequencyPeak {
                    fft_pass_number: 1,
                    peak_magnitude: 1000,
                    corrected_peak_frequency_bin: 2000,
                },
                FrequencyPeak {
                    fft_pass_number: 300,
                    peak_magnitude: 1100,
                    corrected_peak_frequency_bin: 2100,
                },
            ],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ];
        let encoded = encode_signature_binary(48_000, &bands);
        assert_eq!(u32::from_le_bytes(encoded[56..60].try_into().unwrap()), BAND_TAG_BASE);
        let payload_len = u32::from_le_bytes(encoded[60..64].try_into().unwrap()) as usize;
        assert_eq!(payload_len, 5 + 1 + 4 + 5);
        assert_eq!(encoded[64 + 5], 0xFF);
        assert_eq!(u32::from_le_bytes(encoded[64 + 6..64 + 10].try_into().unwrap()), 300);
    }

    #[test]
    fn parse_shazam_response_extracts_track_and_handles_no_match() {
        let full = r#"{
            "matches":[{"id":"1"}],
            "track":{
                "title":"I Will Survive",
                "subtitle":"Gloria Gaynor",
                "share":{"href":"https://www.shazam.com/track/53982678/i-will-survive"},
                "url":"https://fallback.example/track",
                "sections":[
                    {"type":"SONG","metadata":[{"title":"Album","text":"Love Tracks"}]}
                ]
            }
        }"#;
        assert_eq!(
            parse_shazam_response(full),
            Ok(Some(RecognizedTrack {
                title: "I Will Survive".into(),
                artist: "Gloria Gaynor".into(),
                album: "Love Tracks".into(),
                song_link: "https://www.shazam.com/track/53982678/i-will-survive".into(),
            }))
        );

        let fallback_url = r#"{"track":{"title":"Song","subtitle":"Artist","url":"https://www.shazam.com/track/1"}}"#;
        assert_eq!(
            parse_shazam_response(fallback_url),
            Ok(Some(RecognizedTrack {
                title: "Song".into(),
                artist: "Artist".into(),
                album: String::new(),
                song_link: "https://www.shazam.com/track/1".into(),
            }))
        );

        assert_eq!(parse_shazam_response(r#"{"matches":[]}"#), Ok(None));
        assert!(parse_shazam_response("not json").is_err());
    }
}
