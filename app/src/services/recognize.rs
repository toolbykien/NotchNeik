//! Dịch vụ nhận diện bài hát một lần: thu 6 giây âm thanh hệ thống qua
//! WASAPI Loopback, trộn về 16 kHz mono, ưu tiên tạo chữ ký và truy vấn
//! Shazam (miễn phí, không cần khóa API), tự động dự phòng sang AudD khi cần.

use crate::events::{AppEvent, EventSink};
use crate::services::http::{self, MtaGuard};
use notchneik_core::recognize::{
    build_audd_form_body, downsample_to_mono_16k, encode_wav_pcm16, is_silent, parse_audd_response, RecognizedTrack, TARGET_SAMPLE_RATE,
};
use notchneik_core::shazam::{build_shazam_body, build_shazam_url, generate_signature, parse_shazam_response};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::GUID;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

const CAPTURE_DURATION: Duration = Duration::from_secs(6);
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const SHAZAM_USER_AGENTS: &[&str] = &[
    "Dalvik/2.1.0 (Linux; U; Android 6.0.1; SM-G925T Build/MMB29K)",
    "Dalvik/2.1.0 (Linux; U; Android 6.0.1; SM-G920F Build/MMB29K)",
    "Dalvik/2.1.0 (Linux; U; Android 6.0.1; SM-G930F Build/MMB29K)",
    "Dalvik/2.1.0 (Linux; U; Android 5.1.1; SM-J500FN Build/LMY48B)",
    "Dalvik/2.1.0 (Linux; U; Android 5.0.2; VS980 4G Build/LRX22G)",
];
static UUID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Chạy một luồng nền thu 6 giây âm thanh đang phát và gửi kết quả về UI.
pub fn start_once(api_key: String, sink: EventSink) {
    let bg_sink = sink.clone();
    let spawned = std::thread::Builder::new().name("notchneik-recognize".into()).spawn(move || {
        super::background_thread();
        let res = run_recognize(&api_key);
        bg_sink.send(AppEvent::SongRecognized(res));
    });
    if let Err(e) = spawned {
        sink.send(AppEvent::SongRecognized(Err(format!("Thread error: {e}"))));
    }
}

fn splitmix64(x: &mut u64) -> u64 {
    *x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn entropy_seed() -> u64 {
    let unix_ns = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mono_ns = Instant::now().elapsed().as_nanos() as u64;
    let pid = std::process::id() as u64;
    let ctr = UUID_COUNTER.fetch_add(1, Ordering::Relaxed);
    unix_ns ^ mono_ns.rotate_left(17) ^ pid.rotate_left(33) ^ ctr.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn new_uuid_v4_upper() -> String {
    let mut state = entropy_seed();
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&splitmix64(&mut state).to_be_bytes());
    bytes[8..].copy_from_slice(&splitmix64(&mut state).to_be_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn run_recognize(api_key: &str) -> Result<Option<RecognizedTrack>, String> {
    let _mta = MtaGuard::new();
    let (samples, channels, sample_rate) = capture_loopback(CAPTURE_DURATION)?;
    let pcm = downsample_to_mono_16k(&samples, channels, sample_rate);
    if is_silent(&pcm) {
        return Err("No audio detected".into());
    }

    match recognize_shazam(&pcm) {
        Ok(Some(track)) => Ok(Some(track)),
        Ok(None) => {
            crate::pdebug!("recognize: shazam no match, trying AudD fallback");
            match recognize_audd(api_key, &pcm) {
                Ok(Some(t)) => Ok(Some(t)),
                _ => Ok(None),
            }
        }
        Err(shazam_err) => {
            crate::pwarn!("recognize: shazam failed ({shazam_err}), falling back to AudD");
            match recognize_audd(api_key, &pcm) {
                Ok(res) => Ok(res),
                Err(audd_err) => Err(if !api_key.trim().is_empty() { audd_err } else { shazam_err }),
            }
        }
    }
}

fn recognize_shazam(pcm: &[i16]) -> Result<Option<RecognizedTrack>, String> {
    let sig = generate_signature(pcm);
    if sig.peak_count == 0 {
        return Ok(None);
    }
    let u1 = new_uuid_v4_upper();
    let u2 = new_uuid_v4_upper();
    let url = build_shazam_url(&u1, &u2);
    let ts_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let body = build_shazam_body(&sig.uri, sig.sample_ms, ts_ms);
    let ua_idx = (entropy_seed() as usize) % SHAZAM_USER_AGENTS.len();
    let client = http::Client::new(SHAZAM_USER_AGENTS[ua_idx]).map_err(|e| e.to_string())?;
    let resp = client
        .post_json_with_headers(
            &url,
            &body,
            &[
                ("X-Shazam-Platform", "IPHONE"),
                ("X-Shazam-AppVersion", "14.1.0"),
                ("Accept", "*/*"),
                ("Accept-Language", "en-US"),
            ],
            HTTP_TIMEOUT,
        )
        .map_err(|e| e.to_string())?;
    if resp.status == 429 {
        return Err("Shazam rate-limited".into());
    }
    if resp.status >= 400 {
        return Err(format!("Shazam HTTP {}", resp.status));
    }
    parse_shazam_response(&resp.body)
}

fn recognize_audd(api_key: &str, pcm: &[i16]) -> Result<Option<RecognizedTrack>, String> {
    let wav = encode_wav_pcm16(pcm, TARGET_SAMPLE_RATE);
    let body = build_audd_form_body(api_key, &wav);
    let client = http::Client::new("NotchNeik/0.1").map_err(|e| e.to_string())?;
    let resp = client
        .post_form("https://api.audd.io/", &body, HTTP_TIMEOUT)
        .map_err(|e| e.to_string())?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    parse_audd_response(&resp.body)
}

#[repr(C)]
struct WaveFormatExtensible {
    format: WAVEFORMATEX,
    valid_bits_per_sample: u16,
    channel_mask: u32,
    sub_format: GUID,
}

fn capture_loopback(duration: Duration) -> Result<(Vec<f32>, usize, u32), String> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|e| format!("Audio enumerator: {e}"))?;
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.map_err(|e| format!("No audio output device: {e}"))?;
    let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|e| format!("IAudioClient: {e}"))?;

    let pwfx = unsafe { audio_client.GetMixFormat() }.map_err(|e| format!("GetMixFormat: {e}"))?;
    if pwfx.is_null() {
        return Err("Null mix format".into());
    }

    let (channels, sample_rate, bits_per_sample, is_float) = unsafe {
        let wf = &*pwfx;
        let is_float = match wf.wFormatTag {
            WAVE_FORMAT_IEEE_FLOAT => true,
            WAVE_FORMAT_EXTENSIBLE if wf.cbSize >= 22 => {
                let ext = &*(pwfx as *const WaveFormatExtensible);
                ext.sub_format == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
            }
            _ => false,
        };
        (wf.nChannels as usize, wf.nSamplesPerSec, wf.wBitsPerSample, is_float)
    };

    if channels == 0 || sample_rate == 0 || (!is_float && bits_per_sample != 16) || (is_float && bits_per_sample != 32) {
        unsafe { CoTaskMemFree(Some(pwfx as *const _)) };
        return Err(format!("Unsupported audio format ({bits_per_sample}-bit)"));
    }

    let init_res = unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            10_000_000, // 1s buffer
            0,
            pwfx,
            None,
        )
    };
    unsafe { CoTaskMemFree(Some(pwfx as *const _)) };
    init_res.map_err(|e| format!("Loopback init: {e}"))?;

    let capture: IAudioCaptureClient = unsafe { audio_client.GetService() }.map_err(|e| format!("Capture client: {e}"))?;
    unsafe { audio_client.Start() }.map_err(|e| format!("Loopback start: {e}"))?;

    let expected = (sample_rate as usize) * channels * duration.as_secs() as usize;
    let mut out = Vec::with_capacity(expected);
    let deadline = Instant::now() + duration;

    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        loop {
            let packet_len = match unsafe { capture.GetNextPacketSize() } {
                Ok(n) => n,
                Err(_) => break,
            };
            if packet_len == 0 {
                break;
            }
            let mut data_ptr = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if unsafe { capture.GetBuffer(&mut data_ptr, &mut frames, &mut flags, None, None) }.is_err() {
                break;
            }
            let count = (frames as usize) * channels;
            if (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null() {
                out.resize(out.len() + count, 0.0);
            } else if is_float {
                let slice = unsafe { std::slice::from_raw_parts(data_ptr as *const f32, count) };
                out.extend_from_slice(slice);
            } else {
                let slice = unsafe { std::slice::from_raw_parts(data_ptr as *const i16, count) };
                out.extend(slice.iter().map(|&s| s as f32 / i16::MAX as f32));
            }
            let _ = unsafe { capture.ReleaseBuffer(frames) };
        }
    }

    let _ = unsafe { audio_client.Stop() };
    Ok((out, channels, sample_rate))
}
