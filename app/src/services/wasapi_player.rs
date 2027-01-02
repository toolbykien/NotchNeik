//! Trình phát âm thanh nội bộ độ trễ thấp dùng `symphonia` (giải mã thuần Rust cho
//! DASH M4A/AAC của YouTube, MP3, FLAC, WAV, OGG/Vorbis) kết hợp trực tiếp với
//! Windows `WASAPI` (`IAudioClient` + `IAudioRenderClient`).
//!
//! Ưu điểm vượt trội so với `WinRT MediaPlayer`:
//! - Giải mã hoàn hảo định dạng `ftypdash` (`moof`/`mdat`) của YouTube `itag=140` mà MediaFoundation bỏ qua.
//! - Đồng hồ vị trí phát chính xác tới từng mili-giây (trừ đúng độ trễ đệm `GetCurrentPadding` của WASAPI) giúp lời bài hát Karaoke bám sát giọng hát.
//! - Tự động chuyển thiết bị đầu ra mượt mà khi người dùng cắm/rút tai nghe Bluetooth giữa bài hát.

use crate::services::sing::{FileSingOpener, SingStreamOpener};
use notchneik_core::audio_dsp::{DspConfig, DspProcessor, TempoResampler};
use serde::Serialize;
use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{
    CodecType, Decoder, DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP1, CODEC_TYPE_MP2, CODEC_TYPE_MP3,
    CODEC_TYPE_NULL, CODEC_TYPE_OPUS, CODEC_TYPE_PCM_F32BE, CODEC_TYPE_PCM_F32LE, CODEC_TYPE_PCM_F64BE, CODEC_TYPE_PCM_F64LE,
    CODEC_TYPE_PCM_S16BE, CODEC_TYPE_PCM_S16LE, CODEC_TYPE_PCM_S24BE, CODEC_TYPE_PCM_S24LE, CODEC_TYPE_PCM_S32BE, CODEC_TYPE_PCM_S32LE,
    CODEC_TYPE_PCM_U8, CODEC_TYPE_VORBIS,
};
use symphonia::core::errors::Error as SymphError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;
use windows::core::{implement, PCWSTR};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, EDataFlow, ERole, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, DEVICE_STATE, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// 80 ms bộ đệm WASAPI (đơn vị 100 ns).
const BUFFER_HNS: i64 = 800_000;

#[implement(IMMNotificationClient)]
struct DeviceSwitchClient {
    tx: Sender<Cmd>,
}

impl IMMNotificationClient_Impl for DeviceSwitchClient_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> windows::core::Result<()> {
        // Không gọi Core Audio trong callback: chỉ báo luồng phát kiểm tra & chuyển thiết bị mới.
        if flow == eRender && (role == eMultimedia || role == eConsole) {
            let _ = self.tx.send(Cmd::DefaultDeviceChanged);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Bộ lọc tách lời Karaoke thời gian thực gắn vào luồng `WasapiPlayer`.
/// Khi không bật Karaoke Sing (`None` hoặc Sing tắt), chi phí bằng 0.
pub trait VocalFrameFilter: Send {
    fn on_track_open(&mut self, sample_rate: u32, opener: Option<Arc<dyn SingStreamOpener>>, initial_skip_frames: u64);
    fn on_track_seek(&mut self, sample_rate: u32, seek_time_s: f64);
    fn filter_frames(&mut self, sample_rate: u32, head_time_s: f64, frames: &mut [(f32, f32)]);
}

/// Thông tin chất lượng âm thanh thực tế trích xuất trực tiếp từ bộ giải mã `symphonia`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AudioQualityInfo {
    pub label: String,
    pub codec: String,
    pub sample_rate_hz: u32,
    pub bitrate_kbps: Option<u32>,
    pub bits_per_sample: Option<u32>,
}

fn codec_display_name(codec: CodecType) -> (&'static str, bool) {
    if codec == CODEC_TYPE_FLAC {
        ("FLAC", true)
    } else if codec == CODEC_TYPE_ALAC {
        ("ALAC", true)
    } else if codec == CODEC_TYPE_PCM_S16LE
        || codec == CODEC_TYPE_PCM_S16BE
        || codec == CODEC_TYPE_PCM_S24LE
        || codec == CODEC_TYPE_PCM_S24BE
        || codec == CODEC_TYPE_PCM_S32LE
        || codec == CODEC_TYPE_PCM_S32BE
        || codec == CODEC_TYPE_PCM_F32LE
        || codec == CODEC_TYPE_PCM_F32BE
        || codec == CODEC_TYPE_PCM_F64LE
        || codec == CODEC_TYPE_PCM_F64BE
        || codec == CODEC_TYPE_PCM_U8
    {
        ("WAV", true)
    } else if codec == CODEC_TYPE_AAC {
        ("AAC", false)
    } else if codec == CODEC_TYPE_OPUS {
        ("Opus", false)
    } else if codec == CODEC_TYPE_MP3 || codec == CODEC_TYPE_MP2 || codec == CODEC_TYPE_MP1 {
        ("MP3", false)
    } else if codec == CODEC_TYPE_VORBIS {
        ("Vorbis", false)
    } else {
        ("Audio", false)
    }
}

fn build_audio_quality_info(
    codec: CodecType,
    sample_rate_hz: u32,
    bits_per_sample: Option<u32>,
    total_bytes: Option<u64>,
    duration_s: f64,
) -> AudioQualityInfo {
    let (codec_name, lossless) = codec_display_name(codec);
    let khz_str = if sample_rate_hz.is_multiple_of(1000) {
        format!("{} kHz", sample_rate_hz / 1000)
    } else {
        format!("{:.1} kHz", sample_rate_hz as f64 / 1000.0)
    };

    let bitrate_kbps = if !lossless && duration_s > 1.0 {
        total_bytes
            .filter(|&b| b > 1024)
            .map(|b| ((b as f64 * 8.0) / duration_s / 1000.0).round() as u32)
            .filter(|&kbps| (24..=1600).contains(&kbps))
    } else {
        None
    };

    let label = if lossless {
        match bits_per_sample.filter(|&b| b >= 8) {
            Some(bits) => format!("{codec_name} · {bits}-bit · {khz_str}"),
            None => format!("{codec_name} · {khz_str}"),
        }
    } else {
        match bitrate_kbps {
            Some(kbps) => format!("{codec_name} · {kbps} kbps · {khz_str}"),
            None => format!("{codec_name} · {khz_str}"),
        }
    };

    AudioQualityInfo {
        label,
        codec: codec_name.to_string(),
        sample_rate_hz,
        bitrate_kbps,
        bits_per_sample,
    }
}

#[derive(Debug)]
pub enum PlayerEvent {
    Opened {
        duration_s: f64,
        quality: AudioQualityInfo,
    },
    GaplessTransition {
        track_id: String,
        duration_s: f64,
        quality: AudioQualityInfo,
    },
    Ended,
    Failed(String),
}

enum Cmd {
    Open {
        path: PathBuf,
        start_playing: bool,
        loudness_db: Option<f32>,
    },
    OpenSource {
        source: Box<dyn MediaSource>,
        ext_hint: &'static str,
        known_duration_s: f64,
        start_playing: bool,
        loudness_db: Option<f32>,
        sing_opener: Option<Arc<dyn SingStreamOpener>>,
    },
    QueueGaplessFile {
        track_id: String,
        path: PathBuf,
        loudness_db: Option<f32>,
    },
    QueueGaplessSource {
        track_id: String,
        source: Box<dyn MediaSource>,
        ext_hint: &'static str,
        known_duration_s: f64,
        loudness_db: Option<f32>,
        sing_opener: Option<Arc<dyn SingStreamOpener>>,
    },
    ClearGapless,
    SetDspConfig(DspConfig),
    SetTrackLoudness(Option<f32>),
    SetAbLoop(Option<(f64, f64)>),
    SetVocalFilter(Option<Box<dyn VocalFrameFilter>>),
    Play,
    Pause,
    Seek(f64),
    SetGain(f32),
    DefaultDeviceChanged,
    Shutdown,
}

#[derive(Default)]
struct SharedClock {
    pos_ms: AtomicU64,
    dur_ms: AtomicU64,
    playing: AtomicBool,
    ready: AtomicBool,
    gain_bits: AtomicU64,
}

pub struct WasapiPlayer {
    tx: Sender<Cmd>,
    clock: Arc<SharedClock>,
}

impl WasapiPlayer {
    pub fn start<F>(on_event: F) -> Result<Self, String>
    where
        F: Fn(PlayerEvent) + Send + 'static,
    {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let clock = Arc::new(SharedClock {
            pos_ms: AtomicU64::new(0),
            dur_ms: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            gain_bits: AtomicU64::new(1.0f64.to_bits()),
        });
        let clock_bg = Arc::clone(&clock);
        let notify_tx = tx.clone();
        std::thread::Builder::new()
            .name("notchneik-wasapi".into())
            .spawn(move || {
                let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                audio_thread(rx, notify_tx, clock_bg, on_event);
                if hr.is_ok() {
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|e| format!("failed spawning audio thread: {e}"))?;

        Ok(Self { tx, clock })
    }

    #[allow(dead_code)]
    pub fn open_file(&self, path: PathBuf, start_playing: bool) {
        self.open_file_with_loudness(path, start_playing, None);
    }

    pub fn open_file_with_loudness(&self, path: PathBuf, start_playing: bool, loudness_db: Option<f32>) {
        self.clock.ready.store(false, Ordering::Relaxed);
        self.clock.pos_ms.store(0, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Open {
            path,
            start_playing,
            loudness_db,
        });
    }

    #[allow(dead_code)]
    pub fn open_source(&self, source: Box<dyn MediaSource>, ext_hint: &'static str, known_duration_s: f64, start_playing: bool) {
        self.open_source_with_loudness(source, ext_hint, known_duration_s, start_playing, None, None);
    }

    pub fn open_source_with_loudness(
        &self,
        source: Box<dyn MediaSource>,
        ext_hint: &'static str,
        known_duration_s: f64,
        start_playing: bool,
        loudness_db: Option<f32>,
        sing_opener: Option<Arc<dyn SingStreamOpener>>,
    ) {
        self.clock.ready.store(false, Ordering::Relaxed);
        self.clock.pos_ms.store(0, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::OpenSource {
            source,
            ext_hint,
            known_duration_s,
            start_playing,
            loudness_db,
            sing_opener,
        });
    }

    pub fn queue_gapless_file(&self, track_id: String, path: PathBuf, loudness_db: Option<f32>) {
        let _ = self.tx.send(Cmd::QueueGaplessFile {
            track_id,
            path,
            loudness_db,
        });
    }

    pub fn queue_gapless_source(
        &self,
        track_id: String,
        source: Box<dyn MediaSource>,
        ext_hint: &'static str,
        known_duration_s: f64,
        loudness_db: Option<f32>,
        sing_opener: Option<Arc<dyn SingStreamOpener>>,
    ) {
        let _ = self.tx.send(Cmd::QueueGaplessSource {
            track_id,
            source,
            ext_hint,
            known_duration_s,
            loudness_db,
            sing_opener,
        });
    }

    pub fn clear_gapless(&self) {
        let _ = self.tx.send(Cmd::ClearGapless);
    }

    pub fn set_dsp_config(&self, cfg: DspConfig) {
        let _ = self.tx.send(Cmd::SetDspConfig(cfg));
    }

    #[allow(dead_code)]
    pub fn set_track_loudness(&self, loudness_db: Option<f32>) {
        let _ = self.tx.send(Cmd::SetTrackLoudness(loudness_db));
    }

    pub fn set_ab_loop(&self, ab: Option<(f64, f64)>) {
        let _ = self.tx.send(Cmd::SetAbLoop(ab));
    }

    pub fn set_vocal_filter(&self, filter: Option<Box<dyn VocalFrameFilter>>) {
        let _ = self.tx.send(Cmd::SetVocalFilter(filter));
    }

    pub fn play(&self) {
        let _ = self.tx.send(Cmd::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Cmd::Pause);
    }

    pub fn seek(&self, secs: f64) {
        let ms = (secs.max(0.0) * 1000.0).round() as u64;
        self.clock.pos_ms.store(ms, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Seek(secs.max(0.0)));
    }

    #[allow(dead_code)]
    pub fn set_gain(&self, gain: f32) {
        let g = gain.clamp(0.0, 1.0) as f64;
        self.clock.gain_bits.store(g.to_bits(), Ordering::Relaxed);
        let _ = self.tx.send(Cmd::SetGain(gain));
    }

    pub fn position_s(&self) -> f64 {
        self.clock.pos_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn duration_s(&self) -> f64 {
        self.clock.dur_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn is_playing(&self) -> bool {
        self.clock.playing.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn is_ready(&self) -> bool {
        self.clock.ready.load(Ordering::Relaxed)
    }
}

impl Drop for WasapiPlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
    }
}

// ------------------------------------------------------------ Giải mã & Kết xuất WASAPI

struct SidxEntry {
    start_s: f64,
    byte_offset: u64,
}

struct SidxJumpState {
    source: Arc<Mutex<Box<dyn MediaSource>>>,
    init_bytes: Arc<Vec<u8>>,
    entries: Vec<SidxEntry>,
    total_len: Option<u64>,
}

struct ActiveTrack {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    sample_rate: u32,
    time_base: Option<symphonia::core::units::TimeBase>,
    duration_s: f64,
    codec_type: CodecType,
    bits_per_sample: Option<u32>,
    source_byte_len: Option<u64>,
    quality: AudioQualityInfo,
    /// Hàng đợi các mẫu âm thanh Stereo xen kẽ `(L, R)`.
    pcm_queue: VecDeque<(f32, f32)>,
    /// Thời điểm bắt đầu (giây) của khung mẫu đầu tiên đang nằm trong `pcm_queue`.
    queue_head_time_s: f64,
    /// Độ lệch thời gian gốc (giây) khi nhảy thẳng bằng bảng `sidx` (vì `symphonia-format-isomp4`
    /// đếm `packet.ts()` bắt đầu từ 0 tính từ `moof` đầu tiên nó gặp).
    ts_offset_s: f64,
    eof_reached: bool,
    /// Bảng chỉ mục `sidx` của fMP4 (YouTube DASH) giúp nhảy tức thì tới bất kỳ phút nào
    /// trên bài dài hàng chục/trăm MB mà không cần tải các đoạn ở giữa.
    sidx_jump: Option<SidxJumpState>,
}

struct FadingTrack {
    track: ActiveTrack,
    elapsed_frames: usize,
    total_frames: usize,
}

struct WasapiSink {
    client: IAudioClient,
    render: IAudioRenderClient,
    buffer_frames: u32,
    sample_rate: u32,
    device_id: String,
    started: bool,
}

fn device_id_of(device: &IMMDevice) -> String {
    match unsafe { device.GetId() } {
        Ok(p) if !p.is_null() => {
            let id = unsafe { p.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
            id
        }
        _ => String::new(),
    }
}

fn default_render_device(enumerator: &IMMDeviceEnumerator) -> Result<IMMDevice, String> {
    unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eConsole))
            .map_err(|e| format!("No audio output device: {e}"))
    }
}

fn current_default_device_id(enumerator: Option<&IMMDeviceEnumerator>) -> Option<String> {
    let en = enumerator?;
    let dev = default_render_device(en).ok()?;
    let id = device_id_of(&dev);
    (!id.is_empty()).then_some(id)
}

impl WasapiSink {
    fn open(enumerator: Option<&IMMDeviceEnumerator>, sample_rate: u32) -> Result<Self, String> {
        let rate = sample_rate.clamp(8_000, 192_000);
        unsafe {
            let owned_enum;
            let en = match enumerator {
                Some(e) => e,
                None => {
                    owned_enum = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
                    &owned_enum
                }
            };
            let device = default_render_device(en)?;
            let device_id = device_id_of(&device);
            let client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate IAudioClient: {e}"))?;

            let wfx = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
                nChannels: 2,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_HNS, 0, &wfx, None)
                .map_err(|e| format!("IAudioClient::Initialize({rate}Hz): {e}"))?;
            let buffer_frames = client.GetBufferSize().map_err(|e| format!("GetBufferSize: {e}"))?;
            let render: IAudioRenderClient = client.GetService().map_err(|e| format!("IAudioRenderClient: {e}"))?;

            Ok(Self {
                client,
                render,
                buffer_frames,
                sample_rate: rate,
                device_id,
                started: false,
            })
        }
    }

    /// Mở sink có thử lại ngắn khi tai nghe Bluetooth vừa chuyển đổi (chờ A2DP sẵn sàng).
    fn open_with_retry(enumerator: Option<&IMMDeviceEnumerator>, sample_rate: u32) -> Result<Self, String> {
        let mut last_err = String::new();
        for attempt in 0..4 {
            match Self::open(enumerator, sample_rate) {
                Ok(s) => return Ok(s),
                Err(e) => {
                    last_err = e;
                    if attempt < 3 {
                        std::thread::sleep(Duration::from_millis(150));
                    }
                }
            }
        }
        Err(last_err)
    }

    fn start(&mut self) {
        if !self.started && unsafe { self.client.Start() }.is_ok() {
            self.started = true;
        }
    }

    fn pause(&mut self) {
        if self.started {
            let _ = unsafe { self.client.Stop() };
            self.started = false;
        }
    }

    fn reset(&mut self) {
        self.pause();
        let _ = unsafe { self.client.Reset() };
    }
}

impl Drop for WasapiSink {
    fn drop(&mut self) {
        if self.started {
            let _ = unsafe { self.client.Stop() };
        }
    }
}

/// Nguồn ảo cho fMP4 (YouTube DASH):
/// - Khi `data_start == 0`: đọc trực tiếp từ `source` gốc (nhưng tạm trả `is_seekable() = false` lúc probe
///   để `symphonia` dừng ngay sau `ftyp + moov + sidx` ~3 KB thay vì quét hết cả bài).
/// - Khi `data_start > 0` (lúc tua nhảy xa theo bảng `sidx`): phần đầu `0..init_bytes.len()` phục vụ
///   trực tiếp `ftyp + moov` từ RAM, còn từ `init_bytes.len()` trở đi ánh xạ thẳng sang `data_start`
///   trong `source` gốc → nhảy tới phút 20 hay phút 90 chỉ cần tải đúng 1 chunk 256 KB (~150 ms)!
struct SidxVirtualSource {
    source: Arc<Mutex<Box<dyn MediaSource>>>,
    init_bytes: Arc<Vec<u8>>,
    data_start: u64,
    vpos: u64,
    total_len: Option<u64>,
    allow_seek: Arc<AtomicBool>,
}

impl std::io::Read for SidxVirtualSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.data_start == 0 {
            let mut guard = self.source.lock().map_err(|_| std::io::Error::other("source lock poisoned"))?;
            guard.seek(std::io::SeekFrom::Start(self.vpos))?;
            let n = guard.read(buf)?;
            self.vpos += n as u64;
            return Ok(n);
        }
        let init_len = self.init_bytes.len() as u64;
        if self.vpos < init_len {
            let start = self.vpos as usize;
            let avail = self.init_bytes.len() - start;
            let n = avail.min(buf.len());
            buf[..n].copy_from_slice(&self.init_bytes[start..start + n]);
            self.vpos += n as u64;
            return Ok(n);
        }
        let phys_pos = self.data_start + (self.vpos - init_len);
        let mut guard = self.source.lock().map_err(|_| std::io::Error::other("source lock poisoned"))?;
        guard.seek(std::io::SeekFrom::Start(phys_pos))?;
        let n = guard.read(buf)?;
        self.vpos += n as u64;
        Ok(n)
    }
}

impl std::io::Seek for SidxVirtualSource {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        let vlen = self.byte_len().unwrap_or(u64::MAX);
        let next = match pos {
            std::io::SeekFrom::Start(o) => o as i64,
            std::io::SeekFrom::Current(o) => self.vpos as i64 + o,
            std::io::SeekFrom::End(o) => vlen as i64 + o,
        };
        if next < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "negative seek"));
        }
        self.vpos = (next as u64).min(vlen);
        Ok(self.vpos)
    }
}

impl MediaSource for SidxVirtualSource {
    fn is_seekable(&self) -> bool {
        self.allow_seek.load(Ordering::Acquire)
    }
    fn byte_len(&self) -> Option<u64> {
        if !self.allow_seek.load(Ordering::Acquire) {
            return None;
        }
        let orig = self.total_len?;
        if self.data_start == 0 {
            Some(orig)
        } else {
            Some(self.init_bytes.len() as u64 + orig.saturating_sub(self.data_start))
        }
    }
}

/// Phân tích phần đầu tệp fMP4 (`ftyp + moov + sidx`) từ bộ đệm đầu tiên (đã nằm trong `chunk0`).
fn parse_fmp4_init_and_sidx(buf: &[u8]) -> Option<(Vec<u8>, Vec<SidxEntry>)> {
    let mut pos: usize = 0;
    let mut init_end: usize = 0;
    let mut has_ftyp = false;
    let mut has_moov = false;
    let mut entries = Vec::new();

    while pos + 8 <= buf.len() {
        let size32 = u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]) as usize;
        let box_type = &buf[pos + 4..pos + 8];
        if size32 < 8 || pos + size32 > buf.len() {
            break;
        }
        let box_end = pos + size32;
        match box_type {
            b"ftyp" => {
                has_ftyp = true;
                init_end = box_end;
            }
            b"moov" => {
                has_moov = true;
                init_end = box_end;
            }
            b"sidx" => {
                let body = &buf[pos + 8..box_end];
                if body.len() >= 12 {
                    let version = body[0];
                    let timescale = u32::from_be_bytes([body[8], body[9], body[10], body[11]]) as u64;
                    let (mut cur_time, first_offset, mut cursor) = if version == 0 && body.len() >= 24 {
                        let ept = u32::from_be_bytes([body[12], body[13], body[14], body[15]]) as u64;
                        let fo = u32::from_be_bytes([body[16], body[17], body[18], body[19]]) as u64;
                        (ept, fo, 20usize)
                    } else if version == 1 && body.len() >= 32 {
                        let ept = u64::from_be_bytes([body[12], body[13], body[14], body[15], body[16], body[17], body[18], body[19]]);
                        let fo = u64::from_be_bytes([body[20], body[21], body[22], body[23], body[24], body[25], body[26], body[27]]);
                        (ept, fo, 28usize)
                    } else {
                        (0, 0, body.len())
                    };
                    if timescale > 0 && cursor + 4 <= body.len() {
                        let ref_count = u16::from_be_bytes([body[cursor + 2], body[cursor + 3]]) as usize;
                        cursor += 4;
                        let mut cur_off = box_end as u64 + first_offset;
                        for _ in 0..ref_count {
                            if cursor + 12 > body.len() {
                                break;
                            }
                            let w0 = u32::from_be_bytes([body[cursor], body[cursor + 1], body[cursor + 2], body[cursor + 3]]);
                            let dur = u32::from_be_bytes([body[cursor + 4], body[cursor + 5], body[cursor + 6], body[cursor + 7]]) as u64;
                            let ref_size = (w0 & 0x7FFF_FFFF) as u64;
                            entries.push(SidxEntry {
                                start_s: cur_time as f64 / timescale as f64,
                                byte_offset: cur_off,
                            });
                            cur_off += ref_size;
                            cur_time += dur;
                            cursor += 12;
                        }
                    }
                }
                break;
            }
            b"moof" | b"mdat" => break,
            _ => {}
        }
        pos = box_end;
    }

    if has_ftyp && has_moov && init_end >= 16 && entries.len() >= 2 {
        Some((buf[..init_end].to_vec(), entries))
    } else {
        None
    }
}

/// Bọc `MediaSource` để tạm trả `is_seekable() = false` trong giai đoạn `symphonia` probe MP4/M4A.
struct ProbeGateSource {
    inner: Box<dyn MediaSource>,
    allow_seek: Arc<AtomicBool>,
}

impl std::io::Read for ProbeGateSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

impl std::io::Seek for ProbeGateSource {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl MediaSource for ProbeGateSource {
    fn is_seekable(&self) -> bool {
        self.allow_seek.load(Ordering::Acquire) && self.inner.is_seekable()
    }
    fn byte_len(&self) -> Option<u64> {
        if self.allow_seek.load(Ordering::Acquire) {
            self.inner.byte_len()
        } else {
            None
        }
    }
}

fn open_symphonia_track(path: &Path) -> Result<ActiveTrack, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut trk = open_symphonia_from_source(Box::new(file), ext, 0.0, false)?;
    if trk.duration_s <= 0.5 {
        trk.duration_s = probe_mvhd_or_lofty_duration(path, file_len);
        trk.quality = build_audio_quality_info(
            trk.codec_type,
            trk.sample_rate,
            trk.bits_per_sample,
            trk.source_byte_len.or((file_len > 0).then_some(file_len)),
            trk.duration_s,
        );
    }
    Ok(trk)
}

fn open_symphonia_from_source(
    mut source: Box<dyn MediaSource>,
    ext_hint: &str,
    known_duration_s: f64,
    fast_mp4_probe: bool,
) -> Result<ActiveTrack, String> {
    let source_byte_len = source.byte_len();
    let mut sidx_jump: Option<SidxJumpState> = None;
    let (wrapped_source, probe_gate): (Box<dyn MediaSource>, Option<Arc<AtomicBool>>) =
        if fast_mp4_probe && ext_hint.eq_ignore_ascii_case("m4a") && source.is_seekable() {
            let total_len = source.byte_len();
            // Đọc tối đa 128 KB đầu (đã nằm sẵn trong chunk0 256 KB, 0 ms) để lấy đủ bảng `sidx`
            // kể cả cho các video/mix cực dài tới ~28 tiếng.
            let mut head = vec![0u8; 128 * 1024];
            let mut read_total = 0usize;
            while read_total < head.len() {
                match source.read(&mut head[read_total..]) {
                    Ok(0) => break,
                    Ok(n) => read_total += n,
                    Err(_) => break,
                }
            }
            let _ = source.seek(std::io::SeekFrom::Start(0));
            let allow_seek = Arc::new(AtomicBool::new(false));
            if let Some((init_bytes, entries)) = parse_fmp4_init_and_sidx(&head[..read_total]) {
                let shared_src = Arc::new(Mutex::new(source));
                let init_arc = Arc::new(init_bytes);
                sidx_jump = Some(SidxJumpState {
                    source: Arc::clone(&shared_src),
                    init_bytes: Arc::clone(&init_arc),
                    entries,
                    total_len,
                });
                (
                    Box::new(SidxVirtualSource {
                        source: shared_src,
                        init_bytes: init_arc,
                        data_start: 0,
                        vpos: 0,
                        total_len,
                        allow_seek: Arc::clone(&allow_seek),
                    }),
                    Some(allow_seek),
                )
            } else {
                (
                    Box::new(ProbeGateSource {
                        inner: source,
                        allow_seek: Arc::clone(&allow_seek),
                    }),
                    Some(allow_seek),
                )
            }
        } else {
            (source, None)
        };
    let mss = MediaSourceStream::new(wrapped_source, Default::default());

    let mut hint = Hint::new();
    if !ext_hint.is_empty() {
        hint.with_extension(ext_hint);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("probe audio format: {e}"))?;

    if let Some(gate) = probe_gate {
        gate.store(true, Ordering::Release);
    }

    let format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .or_else(|| format.default_track())
        .ok_or_else(|| "no playable audio track found".to_string())?;

    let track_id = track.id;
    let codec_type = track.codec_params.codec;
    let bits_per_sample = track.codec_params.bits_per_sample;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let time_base = track.codec_params.time_base;
    let mut duration_s = match (track.codec_params.n_frames, time_base) {
        (Some(frames), Some(tb)) if frames > 0 => {
            let t = tb.calc_time(frames);
            t.seconds as f64 + t.frac
        }
        (Some(frames), None) if frames > 0 && sample_rate > 0 => frames as f64 / sample_rate as f64,
        _ => 0.0,
    };
    if duration_s <= 0.5 && known_duration_s > 0.5 {
        duration_s = known_duration_s;
    }

    let quality = build_audio_quality_info(codec_type, sample_rate, bits_per_sample, source_byte_len, duration_s);

    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("audio decoder init: {e}"))?;

    Ok(ActiveTrack {
        format,
        decoder,
        track_id,
        sample_rate,
        time_base,
        duration_s,
        codec_type,
        bits_per_sample,
        source_byte_len,
        quality,
        pcm_queue: VecDeque::with_capacity(16_384),
        queue_head_time_s: 0.0,
        ts_offset_s: 0.0,
        eof_reached: false,
        sidx_jump,
    })
}

/// Nhảy tức thì tới đúng `moof+mdat` chứa `target_s` dựa trên bảng `sidx` (không cần tải các đoạn ở giữa).
fn try_sidx_jump(trk: &mut ActiveTrack, target_s: f64) -> bool {
    let Some(ref sidx) = trk.sidx_jump else {
        return false;
    };
    let idx = sidx.entries.partition_point(|e| e.start_s <= target_s + 0.05).saturating_sub(1);
    let Some(entry) = sidx.entries.get(idx) else {
        return false;
    };
    let data_start = if idx == 0 { 0 } else { entry.byte_offset };
    let allow_seek = Arc::new(AtomicBool::new(false));
    let vsrc = SidxVirtualSource {
        source: Arc::clone(&sidx.source),
        init_bytes: Arc::clone(&sidx.init_bytes),
        data_start,
        vpos: 0,
        total_len: sidx.total_len,
        allow_seek: Arc::clone(&allow_seek),
    };
    let mss = MediaSourceStream::new(Box::new(vsrc), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("m4a");
    let Ok(probed) = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions {
            enable_gapless: true,
            ..Default::default()
        },
        &MetadataOptions::default(),
    ) else {
        return false;
    };
    allow_seek.store(true, Ordering::Release);

    let mut format = probed.format;
    let Some(track) = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .or_else(|| format.default_track())
    else {
        return false;
    };
    let track_id = track.id;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(trk.sample_rate);
    let time_base = track.codec_params.time_base;
    let Ok(decoder) = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()) else {
        return false;
    };

    // Tinh chỉnh vị trí chính xác tới từng giây ngay trong segment (~10 giây) vừa nhảy tới.
    // Vì `symphonia-format-isomp4` tính `packet.ts()` tương đối từ 0 kể từ `moof` đầu tiên nó đọc,
    // phải truyền độ lệch tương đối `rel_s = target_s - base_s` thay vì `target_s` tuyệt đối.
    let base_s = if idx == 0 { 0.0 } else { entry.start_s };
    let rel_s = (target_s - base_s).max(0.0);
    if rel_s > 0.15 {
        let whole = rel_s.floor() as u64;
        let frac = rel_s - whole as f64;
        let _ = format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: Time::new(whole, frac),
                track_id: Some(track_id),
            },
        );
    }

    trk.format = format;
    trk.decoder = decoder;
    trk.track_id = track_id;
    trk.sample_rate = sample_rate;
    trk.time_base = time_base;
    trk.ts_offset_s = base_s;
    true
}

fn probe_mvhd_or_lofty_duration(path: &Path, file_len: u64) -> f64 {
    if let Some(meta) = notchneik_core::musichub::probe_local_file(path) {
        if meta.duration_s > 0 {
            return meta.duration_s as f64;
        }
    }
    // Quét nhanh hộp `mvhd` trong 4 KB đầu tiên của tệp MP4/M4A.
    if let Ok(mut f) = File::open(path) {
        use std::io::Read;
        let mut head = vec![0u8; 4096.min(file_len as usize)];
        if f.read(&mut head).is_ok() {
            if let Some(d) = parse_mp4_mvhd_duration(&head) {
                if d > 0.5 {
                    return d;
                }
            }
        }
    }
    0.0
}

pub(crate) fn parse_mp4_mvhd_duration(buf: &[u8]) -> Option<f64> {
    let pos = buf.windows(4).position(|w| w == b"mvhd")?;
    let body = buf.get(pos + 4..)?;
    let version = *body.first()?;
    if version == 0 && body.len() >= 20 {
        let timescale = u32::from_be_bytes([body[12], body[13], body[14], body[15]]);
        let duration = u32::from_be_bytes([body[16], body[17], body[18], body[19]]);
        if timescale > 0 && duration > 0 {
            return Some(duration as f64 / timescale as f64);
        }
    } else if version == 1 && body.len() >= 28 {
        let timescale = u32::from_be_bytes([body[20], body[21], body[22], body[23]]);
        let duration = u64::from_be_bytes([body[24], body[25], body[26], body[27], body[28], body[29], body[30], body[31]]);
        if timescale > 0 && duration > 0 {
            return Some(duration as f64 / timescale as f64);
        }
    }
    None
}

fn decode_more_frames(track: &mut ActiveTrack, min_frames: usize) -> Result<(), String> {
    while track.pcm_queue.len() < min_frames && !track.eof_reached {
        let packet = match track.format.next_packet() {
            Ok(p) => p,
            Err(SymphError::IoError(ref io_err)) if io_err.kind() == std::io::ErrorKind::UnexpectedEof => {
                track.eof_reached = true;
                break;
            }
            Err(SymphError::ResetRequired) => {
                track.decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("read packet: {e}")),
        };

        if packet.track_id() != track.track_id {
            continue;
        }

        let pkt_time_s = if let Some(tb) = track.time_base {
            let t = tb.calc_time(packet.ts());
            track.ts_offset_s + t.seconds as f64 + t.frac
        } else if track.sample_rate > 0 {
            track.ts_offset_s + packet.ts() as f64 / track.sample_rate as f64
        } else {
            track.queue_head_time_s
        };

        let decoded = match track.decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphError::DecodeError(_)) => continue,
            Err(SymphError::IoError(ref io_err)) if io_err.kind() == std::io::ErrorKind::UnexpectedEof => {
                track.eof_reached = true;
                break;
            }
            Err(e) => return Err(format!("decode packet: {e}")),
        };

        let spec = *decoded.spec();
        let ch_count = spec.channels.count().max(1);
        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }

        if track.pcm_queue.is_empty() {
            track.queue_head_time_s = pkt_time_s;
        }

        let mut sample_buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        sample_buf.copy_interleaved_ref(decoded);
        let samples = sample_buf.samples();

        if ch_count == 1 {
            for &s in samples.iter().take(frames) {
                track.pcm_queue.push_back((s, s));
            }
        } else {
            for chunk in samples.chunks_exact(ch_count).take(frames) {
                track.pcm_queue.push_back((chunk[0], chunk[1]));
            }
        }
    }
    Ok(())
}

struct QueuedGaplessTrack {
    track_id: String,
    track: ActiveTrack,
    loudness_db: Option<f32>,
    sing_opener: Option<Arc<dyn SingStreamOpener>>,
}

/// Bộ đọc giải mã PCM dùng chung cho luồng tách giọng AI Karaoke (`sing.rs`),
/// kế thừa trọn vẹn `fast_mp4_probe` (0 ms trên fMP4 trực tuyến), nhảy tức thì qua bảng `sidx`
/// và đồng hồ `pkt_time_s` khớp tới từng mẫu với `WasapiPlayer`.
pub struct PcmDecodeReader {
    inner: ActiveTrack,
}

pub type DecodedFrameBatch = (f64, Vec<(f32, f32)>);

impl PcmDecodeReader {
    pub fn open_file(path: &Path) -> Result<Self, String> {
        open_symphonia_track(path).map(|inner| Self { inner })
    }

    pub fn open_source(source: Box<dyn MediaSource>, ext_hint: &str, known_duration_s: f64) -> Result<Self, String> {
        open_symphonia_from_source(source, ext_hint, known_duration_s, true).map(|inner| Self { inner })
    }

    pub fn sample_rate(&self) -> u32 {
        self.inner.sample_rate
    }

    pub fn seek(&mut self, target_s: f64) -> f64 {
        seek_track_in_place(&mut self.inner, target_s)
    }

    pub fn read_frames(&mut self, max_frames: usize) -> Result<Option<DecodedFrameBatch>, String> {
        let want = max_frames.max(1);
        decode_more_frames(&mut self.inner, want)?;
        if self.inner.pcm_queue.is_empty() {
            return Ok(None);
        }
        let head_s = self.inner.queue_head_time_s;
        let n = want.min(self.inner.pcm_queue.len());
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            if let Some(pair) = self.inner.pcm_queue.pop_front() {
                out.push(pair);
            }
        }
        self.inner.queue_head_time_s += out.len() as f64 / self.inner.sample_rate.max(1) as f64;
        Ok(Some((head_s, out)))
    }
}

fn seek_track_in_place(trk: &mut ActiveTrack, target_s: f64) -> f64 {
    let max_t = if trk.duration_s > 0.5 {
        (trk.duration_s - 0.1).max(0.0)
    } else {
        target_s
    };
    let clamped = target_s.clamp(0.0, max_t);
    if !try_sidx_jump(trk, clamped) {
        let whole = clamped.floor() as u64;
        let frac = clamped - whole as f64;
        let track_id = Some(trk.track_id);
        let _ = trk
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::new(whole, frac),
                    track_id,
                },
            )
            .or_else(|_| {
                trk.format.seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time: Time::new(whole, frac),
                        track_id,
                    },
                )
            });
        trk.decoder.reset();
    }
    trk.pcm_queue.clear();
    trk.eof_reached = false;
    trk.queue_head_time_s = clamped;
    let _ = decode_more_frames(trk, 4096);
    clamped
}

const LEADING_SILENCE_THRESH: f32 = 0.0012;
const TRAILING_SILENCE_THRESH: f32 = 0.0015;

/// Cắt khoảng lặng chết đầu bài (tối đa ~1.5 giây) để bài hát vang lên ngay lập tức,
/// trả về chính xác số khung mẫu đã bỏ qua để `SingProcessor` nhảy khớp 100% mẫu.
fn trim_leading_silence_frames(trk: &mut ActiveTrack, enabled: bool) -> u64 {
    if !enabled {
        let _ = decode_more_frames(trk, 4096);
        return 0;
    }
    let max_trim = (trk.sample_rate as usize * 3 / 2).max(4096);
    let _ = decode_more_frames(trk, max_trim + 2048);
    let mut trimmed = 0usize;
    while trimmed < max_trim {
        let Some(&(l, r)) = trk.pcm_queue.front() else {
            break;
        };
        if l.abs().max(r.abs()) >= LEADING_SILENCE_THRESH {
            break;
        }
        trk.pcm_queue.pop_front();
        trimmed += 1;
    }
    if trimmed > 0 {
        trk.queue_head_time_s += trimmed as f64 / trk.sample_rate.max(1) as f64;
    }
    let _ = decode_more_frames(trk, 4096);
    trimmed as u64
}

/// Kiểm tra đuôi bài còn toàn khoảng lặng chết (trong 7 giây cuối khi decoder đã chạm EOF) để chuyển bài sớm.
fn should_trim_trailing_silence(trk: &ActiveTrack, heard_s: f64) -> bool {
    if !trk.eof_reached || trk.duration_s < 15.0 || heard_s + 7.0 < trk.duration_s {
        return false;
    }
    if trk.pcm_queue.is_empty() {
        return false;
    }
    trk.pcm_queue.iter().all(|&(l, r)| l.abs().max(r.abs()) < TRAILING_SILENCE_THRESH)
}

/// Trộn mượt bài cũ đang tắt dần (`cos`) với bài mới đang sáng dần (`sin`) theo đường cong Equal-Power.
fn mix_fading_track(fading: &mut Option<FadingTrack>, dst_sr: u32, frames: &mut [(f32, f32)]) {
    let Some(ft) = fading.as_mut() else {
        return;
    };
    if ft.total_frames == 0 || frames.is_empty() {
        *fading = None;
        return;
    }
    let same_sr = ft.track.sample_rate == dst_sr;
    let ratio = ft.track.sample_rate.max(1) as f64 / dst_sr.max(1) as f64;
    let needed = ((frames.len() as f64 * ratio).ceil() as usize + 64).max(1024);
    let _ = decode_more_frames(&mut ft.track, needed);

    let mut finished = false;
    let mut frac_acc = 0.0f64;
    for (l, r) in frames.iter_mut() {
        if ft.elapsed_frames >= ft.total_frames {
            finished = true;
            break;
        }
        let progress = (ft.elapsed_frames as f32 / ft.total_frames.max(1) as f32).clamp(0.0, 1.0);
        let gain_in = (progress * FRAC_PI_2).sin();
        let gain_out = (progress * FRAC_PI_2).cos();

        let old_sample = if same_sr {
            ft.track.pcm_queue.pop_front()
        } else {
            let cur = ft.track.pcm_queue.front().copied();
            frac_acc += ratio;
            let step = frac_acc.floor() as usize;
            frac_acc -= step as f64;
            for _ in 0..step {
                if ft.track.pcm_queue.pop_front().is_none() {
                    break;
                }
            }
            cur
        };

        if let Some((ol, or)) = old_sample {
            *l = *l * gain_in + ol * gain_out;
            *r = *r * gain_in + or * gain_out;
        }
        ft.elapsed_frames += 1;
    }

    if finished || ft.elapsed_frames >= ft.total_frames || (ft.track.eof_reached && ft.track.pcm_queue.is_empty()) {
        *fading = None;
    }
}

fn audio_thread<F>(rx: Receiver<Cmd>, notify_tx: Sender<Cmd>, clock: Arc<SharedClock>, on_event: F)
where
    F: Fn(PlayerEvent),
{
    let enumerator: Option<IMMDeviceEnumerator> = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
    let notify_client: Option<IMMNotificationClient> = enumerator.as_ref().and_then(|en| {
        let client: IMMNotificationClient = DeviceSwitchClient { tx: notify_tx }.into();
        match unsafe { en.RegisterEndpointNotificationCallback(&client) } {
            Ok(()) => Some(client),
            Err(e) => {
                crate::pwarn!("wasapi_player: RegisterEndpointNotificationCallback failed ({e})");
                None
            }
        }
    });

    let mut active: Option<ActiveTrack> = None;
    let mut fading: Option<FadingTrack> = None;
    let mut queued_next: Option<QueuedGaplessTrack> = None;
    let mut sink: Option<WasapiSink> = None;
    let mut playing = false;
    let mut pausing_fade = false;
    let mut gain = 1.0f32;
    let mut dsp = DspProcessor::new(48_000);
    let mut tempo = TempoResampler::new(48_000);
    let mut tempo_ready: VecDeque<(f32, f32)> = VecDeque::with_capacity(8192);
    let mut tempo_out_scratch: Vec<(f32, f32)> = Vec::with_capacity(4096);
    let mut ab_loop: Option<(f64, f64)> = None;
    let mut vocal_filter: Option<Box<dyn VocalFrameFilter>> = None;
    let mut scratch_frames: Vec<(f32, f32)> = Vec::with_capacity(4096);

    'main_loop: loop {
        let wait = if (playing || pausing_fade) && active.is_some() {
            Duration::from_millis(12)
        } else {
            Duration::from_secs(30)
        };

        match rx.recv_timeout(wait) {
            Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break 'main_loop,
            Ok(cmd) => {
                handle_cmd(
                    cmd,
                    enumerator.as_ref(),
                    &mut active,
                    &mut fading,
                    &mut queued_next,
                    &mut sink,
                    &mut playing,
                    &mut pausing_fade,
                    &mut gain,
                    &mut dsp,
                    &mut tempo,
                    &mut tempo_ready,
                    &mut ab_loop,
                    &mut vocal_filter,
                    &clock,
                    &on_event,
                );
                while let Ok(more) = rx.try_recv() {
                    if matches!(more, Cmd::Shutdown) {
                        break 'main_loop;
                    }
                    handle_cmd(
                        more,
                        enumerator.as_ref(),
                        &mut active,
                        &mut fading,
                        &mut queued_next,
                        &mut sink,
                        &mut playing,
                        &mut pausing_fade,
                        &mut gain,
                        &mut dsp,
                        &mut tempo,
                        &mut tempo_ready,
                        &mut ab_loop,
                        &mut vocal_filter,
                        &clock,
                        &on_event,
                    );
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        if !playing && !pausing_fade {
            continue;
        }
        let Some(track) = active.as_mut() else {
            playing = false;
            pausing_fade = false;
            clock.playing.store(false, Ordering::Relaxed);
            continue;
        };

        let sr = track.sample_rate;
        dsp.set_sample_rate(sr);
        {
            let cfg = dsp.config();
            tempo.reconfigure(sr, cfg.playback_speed, cfg.pitch_semitones, cfg.keep_pitch);
        }

        if sink.as_ref().is_none_or(|s| s.sample_rate != sr) {
            match WasapiSink::open_with_retry(enumerator.as_ref(), sr) {
                Ok(s) => sink = Some(s),
                Err(e) => {
                    playing = false;
                    pausing_fade = false;
                    clock.playing.store(false, Ordering::Relaxed);
                    on_event(PlayerEvent::Failed(e));
                    continue;
                }
            }
        }
        let Some(ws) = sink.as_mut() else { continue };

        let padding = match unsafe { ws.client.GetCurrentPadding() } {
            Ok(p) => p,
            Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {
                crate::pinfo!("wasapi_player: active output invalidated, rebinding to default device");
                sink = None;
                continue;
            }
            Err(e) => {
                playing = false;
                pausing_fade = false;
                clock.playing.store(false, Ordering::Relaxed);
                on_event(PlayerEvent::Failed(format!("WASAPI padding: {e}")));
                continue;
            }
        };

        let avail = ws.buffer_frames.saturating_sub(padding) as usize;
        if avail > 0 {
            if tempo.is_neutral() && tempo_ready.is_empty() {
                if let Err(e) = decode_more_frames(track, avail.max(4096)) {
                    crate::pwarn!("wasapi_player: decode warning ({e})");
                    track.eof_reached = true;
                }

                let to_write = avail.min(track.pcm_queue.len());
                if to_write > 0 {
                    let block_head_s = track.queue_head_time_s;
                    scratch_frames.clear();
                    for _ in 0..to_write {
                        if let Some(pair) = track.pcm_queue.pop_front() {
                            scratch_frames.push(pair);
                        }
                    }
                    if let Some(vf) = vocal_filter.as_mut() {
                        vf.filter_frames(sr, block_head_s, &mut scratch_frames);
                    }
                    track.queue_head_time_s += scratch_frames.len() as f64 / sr.max(1) as f64;
                    mix_fading_track(&mut fading, sr, &mut scratch_frames);

                    match unsafe { ws.render.GetBuffer(scratch_frames.len() as u32) } {
                        Ok(ptr) => {
                            let written = scratch_frames.len();
                            let out = unsafe { std::slice::from_raw_parts_mut(ptr as *mut f32, written * 2) };
                            let g = gain;
                            for (i, &(l, r)) in scratch_frames.iter().enumerate() {
                                let (ol, or) = dsp.process_frame(l, r, g);
                                out[i * 2] = ol;
                                out[i * 2 + 1] = or;
                            }
                            if let Err(e) = unsafe { ws.render.ReleaseBuffer(written as u32, 0) } {
                                if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
                                    sink = None;
                                    continue;
                                }
                            }
                            ws.start();
                        }
                        Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {
                            sink = None;
                            continue;
                        }
                        Err(_) => {}
                    }
                }
            } else {
                // Đường ống Speed / Pitch (WSOLA + Hermite Resampler):
                // Sing tách lời chạy TRƯỚC trên mẫu gốc `1.0x` để luôn khớp mẫu 100%, sau đó mới biến tốc/đổi tông!
                let mut guard_iters = 0usize;
                while tempo_ready.len() < avail && guard_iters < 8 {
                    guard_iters += 1;
                    let want_in = tempo
                        .suggested_input_frames(avail.saturating_sub(tempo_ready.len()))
                        .clamp(512, 2048);
                    if let Err(e) = decode_more_frames(track, want_in.max(4096)) {
                        crate::pwarn!("wasapi_player: decode warning ({e})");
                        track.eof_reached = true;
                    }
                    if track.pcm_queue.is_empty() {
                        break;
                    }
                    let take_in = want_in.min(track.pcm_queue.len());
                    let block_head_s = track.queue_head_time_s;
                    scratch_frames.clear();
                    for _ in 0..take_in {
                        if let Some(pair) = track.pcm_queue.pop_front() {
                            scratch_frames.push(pair);
                        }
                    }
                    if let Some(vf) = vocal_filter.as_mut() {
                        vf.filter_frames(sr, block_head_s, &mut scratch_frames);
                    }
                    track.queue_head_time_s += scratch_frames.len() as f64 / sr.max(1) as f64;
                    tempo.process_frames(&scratch_frames, &mut tempo_out_scratch);
                    tempo_ready.extend(tempo_out_scratch.iter().copied());
                }

                let to_write = avail.min(tempo_ready.len());
                if to_write > 0 {
                    scratch_frames.clear();
                    for _ in 0..to_write {
                        if let Some(pair) = tempo_ready.pop_front() {
                            scratch_frames.push(pair);
                        }
                    }
                    mix_fading_track(&mut fading, sr, &mut scratch_frames);

                    match unsafe { ws.render.GetBuffer(scratch_frames.len() as u32) } {
                        Ok(ptr) => {
                            let written = scratch_frames.len();
                            let out = unsafe { std::slice::from_raw_parts_mut(ptr as *mut f32, written * 2) };
                            let g = gain;
                            for (i, &(l, r)) in scratch_frames.iter().enumerate() {
                                let (ol, or) = dsp.process_frame(l, r, g);
                                out[i * 2] = ol;
                                out[i * 2 + 1] = or;
                            }
                            if let Err(e) = unsafe { ws.render.ReleaseBuffer(written as u32, 0) } {
                                if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
                                    sink = None;
                                    continue;
                                }
                            }
                            ws.start();
                        }
                        Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {
                            sink = None;
                            continue;
                        }
                        Err(_) => {}
                    }
                }
            }
        }

        let track_exhausted = track.eof_reached && track.pcm_queue.is_empty() && tempo_ready.is_empty();

        // Hoàn tất Soft Pause Fade: dừng phần cứng WASAPI êm ái không tiếng "tách".
        if pausing_fade && (dsp.is_faded_out() || track_exhausted) {
            pausing_fade = false;
            playing = false;
            fading = None;
            ws.pause();
            continue;
        }

        // Tính vị trí phát thực tế tại màng loa = thời điểm đầu hàng đợi trừ đi phần đệm còn nằm trong Tempo + WASAPI
        // (nhân hệ số tốc độ `speed` để lời bài hát LRC bám chuẩn 100% ở mọi tốc độ 0.5x..1.5x!).
        let cur_padding = unsafe { ws.client.GetCurrentPadding() }.unwrap_or(0);
        let speed_scale = if tempo.is_neutral() { 1.0 } else { tempo.speed() as f64 };
        let buffered_out_frames = cur_padding as usize + tempo_ready.len();
        let buffered_s = (buffered_out_frames as f64 * speed_scale) / sr.max(1) as f64;
        let heard_s = (track.queue_head_time_s - buffered_s).max(0.0);
        clock.pos_ms.store((heard_s * 1000.0).round() as u64, Ordering::Relaxed);

        // Vòng lặp đoạn A-B (A-B Repeat) chính xác ngay trên luồng âm thanh.
        if let Some((a_s, b_s)) = ab_loop {
            if b_s > a_s + 0.25 && heard_s >= b_s {
                ws.reset();
                tempo.reset();
                tempo_ready.clear();
                fading = None;
                let jumped = seek_track_in_place(track, a_s);
                dsp.reset_filters();
                if let Some(vf) = vocal_filter.as_mut() {
                    vf.on_track_seek(track.sample_rate, jumped);
                }
                clock.pos_ms.store((jumped * 1000.0).round() as u64, Ordering::Relaxed);
                continue;
            }
        }

        // Cắt khoảng lặng chết cuối bài để không chờ những giây im lặng thừa.
        if dsp.config().trim_silence && ab_loop.is_none() && should_trim_trailing_silence(track, heard_s) {
            track.pcm_queue.clear();
            tempo_ready.clear();
        }

        // Crossfade tự động trước khi hết bài khi `crossfade_secs > 0` và đã có `queued_next`.
        let xfade_secs = dsp.config().crossfade_secs as f64;
        let should_trigger_xfade = xfade_secs >= 1.0
            && ab_loop.is_none()
            && queued_next.is_some()
            && fading.is_none()
            && track.duration_s > xfade_secs * 2.0 + 2.0
            && (track.duration_s - heard_s) <= xfade_secs;

        if should_trigger_xfade {
            if let Some(mut next_q) = queued_next.take() {
                let next_sr = next_q.track.sample_rate;
                let trimmed = trim_leading_silence_frames(&mut next_q.track, dsp.config().trim_silence);
                let next_dur = next_q.track.duration_s;
                let next_quality = next_q.track.quality.clone();
                let next_id = next_q.track_id;
                let next_start_ms = (next_q.track.queue_head_time_s * 1000.0).round() as u64;

                dsp.set_track_loudness(next_q.loudness_db, false);
                if let Some(vf) = vocal_filter.as_mut() {
                    vf.on_track_open(next_sr, next_q.sing_opener, trimmed);
                }
                tempo.reset();
                tempo_ready.clear();
                ab_loop = None;
                clock.dur_ms.store((next_dur.max(0.0) * 1000.0).round() as u64, Ordering::Relaxed);
                clock.pos_ms.store(next_start_ms, Ordering::Relaxed);

                let total_xfade_frames = (xfade_secs * next_sr as f64).round() as usize;
                let old_trk = active.replace(next_q.track);
                if let Some(old) = old_trk {
                    fading = Some(FadingTrack {
                        track: old,
                        elapsed_frames: 0,
                        total_frames: total_xfade_frames.max(1),
                    });
                }
                if sr != next_sr {
                    sink = None;
                }
                on_event(PlayerEvent::GaplessTransition {
                    track_id: next_id,
                    duration_s: next_dur,
                    quality: next_quality,
                });
                continue;
            }
        }

        // Chuyển bài Gapless không khoảng lặng ngay khi decoder bài cũ vừa giải mã hết mẫu cuối cùng!
        if track.eof_reached && track.pcm_queue.is_empty() && tempo_ready.is_empty() {
            if let Some(mut next_q) = queued_next.take() {
                let prev_sr = track.sample_rate;
                let next_sr = next_q.track.sample_rate;
                let trimmed = trim_leading_silence_frames(&mut next_q.track, dsp.config().trim_silence);
                let next_dur = next_q.track.duration_s;
                let next_quality = next_q.track.quality.clone();
                let next_id = next_q.track_id;
                let next_start_ms = (next_q.track.queue_head_time_s * 1000.0).round() as u64;
                dsp.set_track_loudness(next_q.loudness_db, false);
                if let Some(vf) = vocal_filter.as_mut() {
                    vf.on_track_open(next_sr, next_q.sing_opener, trimmed);
                }
                tempo.reset();
                tempo_ready.clear();
                ab_loop = None;
                clock.dur_ms.store((next_dur.max(0.0) * 1000.0).round() as u64, Ordering::Relaxed);
                clock.pos_ms.store(next_start_ms, Ordering::Relaxed);
                if prev_sr != next_sr {
                    sink = None;
                }
                active = Some(next_q.track);
                on_event(PlayerEvent::GaplessTransition {
                    track_id: next_id,
                    duration_s: next_dur,
                    quality: next_quality,
                });
                continue;
            } else if cur_padding == 0 {
                ws.reset();
                fading = None;
                playing = false;
                pausing_fade = false;
                clock.playing.store(false, Ordering::Relaxed);
                on_event(PlayerEvent::Ended);
            }
        }
    }

    drop(sink);
    if let (Some(en), Some(client)) = (enumerator.as_ref(), notify_client.as_ref()) {
        let _ = unsafe { en.UnregisterEndpointNotificationCallback(client) };
    }
}

fn drop_sink_if_default_changed(enumerator: Option<&IMMDeviceEnumerator>, sink: &mut Option<WasapiSink>) {
    let Some(ws) = sink.as_ref() else {
        return;
    };
    let should_drop = match current_default_device_id(enumerator) {
        Some(new_id) => ws.device_id != new_id,
        None => true,
    };
    if should_drop {
        crate::pinfo!("wasapi_player: default output device changed, switching seamlessly");
        *sink = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_cmd<F>(
    cmd: Cmd,
    enumerator: Option<&IMMDeviceEnumerator>,
    active: &mut Option<ActiveTrack>,
    fading: &mut Option<FadingTrack>,
    queued_next: &mut Option<QueuedGaplessTrack>,
    sink: &mut Option<WasapiSink>,
    playing: &mut bool,
    pausing_fade: &mut bool,
    gain: &mut f32,
    dsp: &mut DspProcessor,
    tempo: &mut TempoResampler,
    tempo_ready: &mut VecDeque<(f32, f32)>,
    ab_loop: &mut Option<(f64, f64)>,
    vocal_filter: &mut Option<Box<dyn VocalFrameFilter>>,
    clock: &Arc<SharedClock>,
    on_event: &F,
) where
    F: Fn(PlayerEvent),
{
    match cmd {
        Cmd::Shutdown => {}
        Cmd::DefaultDeviceChanged => {
            drop_sink_if_default_changed(enumerator, sink);
        }
        Cmd::SetGain(g) => {
            *gain = g.clamp(0.0, 1.0);
        }
        Cmd::SetDspConfig(cfg) => {
            let sr = active.as_ref().map(|t| t.sample_rate).unwrap_or(48_000);
            let was_neutral = tempo.is_neutral();
            tempo.reconfigure(sr, cfg.playback_speed, cfg.pitch_semitones, cfg.keep_pitch);
            if tempo.is_neutral() && !was_neutral {
                tempo_ready.clear();
            }
            if cfg.crossfade_secs == 0 {
                *fading = None;
            }
            dsp.set_config(cfg);
        }
        Cmd::SetTrackLoudness(db) => {
            dsp.set_track_loudness(db, false);
        }
        Cmd::SetAbLoop(ab) => {
            *ab_loop = ab.filter(|(a, b)| a.is_finite() && b.is_finite() && *a >= 0.0 && *b > *a + 0.25);
        }
        Cmd::SetVocalFilter(vf) => {
            *vocal_filter = vf;
        }
        Cmd::ClearGapless => {
            *queued_next = None;
        }
        Cmd::QueueGaplessFile {
            track_id,
            path,
            loudness_db,
        } => {
            if let Ok(mut trk) = open_symphonia_track(&path) {
                let _ = decode_more_frames(&mut trk, 4096);
                let sing_opener: Option<Arc<dyn SingStreamOpener>> = Some(Arc::new(FileSingOpener(path)));
                *queued_next = Some(QueuedGaplessTrack {
                    track_id,
                    track: trk,
                    loudness_db,
                    sing_opener,
                });
            }
        }
        Cmd::QueueGaplessSource {
            track_id,
            source,
            ext_hint,
            known_duration_s,
            loudness_db,
            sing_opener,
        } => {
            if let Ok(mut trk) = open_symphonia_from_source(source, ext_hint, known_duration_s, true) {
                let _ = decode_more_frames(&mut trk, 4096);
                *queued_next = Some(QueuedGaplessTrack {
                    track_id,
                    track: trk,
                    loudness_db,
                    sing_opener,
                });
            }
        }
        Cmd::Open {
            path,
            start_playing,
            loudness_db,
        } => {
            drop_sink_if_default_changed(enumerator, sink);
            let want_manual_xfade = start_playing && *playing && dsp.config().crossfade_secs >= 1;
            let prev_active = active.take();
            if !want_manual_xfade {
                if let Some(ws) = sink.as_mut() {
                    ws.reset();
                }
                *fading = None;
            }
            *queued_next = None;
            *ab_loop = None;
            *playing = false;
            *pausing_fade = false;
            tempo.reset();
            tempo_ready.clear();
            clock.playing.store(false, Ordering::Relaxed);
            clock.ready.store(false, Ordering::Relaxed);
            clock.pos_ms.store(0, Ordering::Relaxed);

            match open_symphonia_track(&path) {
                Ok(mut trk) => {
                    let trimmed = trim_leading_silence_frames(&mut trk, dsp.config().trim_silence);
                    if let Some(vf) = vocal_filter.as_mut() {
                        vf.on_track_open(trk.sample_rate, Some(Arc::new(FileSingOpener(path))), trimmed);
                    }
                    let dur = trk.duration_s;
                    let quality = trk.quality.clone();
                    let start_ms = (trk.queue_head_time_s * 1000.0).round() as u64;
                    if want_manual_xfade {
                        if let Some(old) = prev_active {
                            let xfade_s = (dsp.config().crossfade_secs as f64).min(2.5);
                            *fading = Some(FadingTrack {
                                track: old,
                                elapsed_frames: 0,
                                total_frames: ((xfade_s * trk.sample_rate as f64).round() as usize).max(1),
                            });
                        }
                    }
                    dsp.set_sample_rate(trk.sample_rate);
                    if fading.is_none() {
                        dsp.reset_filters();
                    }
                    dsp.set_track_loudness(loudness_db, fading.is_none());
                    if start_playing && fading.is_none() {
                        dsp.begin_fade_in();
                    }
                    clock.dur_ms.store((dur.max(0.0) * 1000.0).round() as u64, Ordering::Relaxed);
                    clock.pos_ms.store(start_ms, Ordering::Relaxed);
                    clock.ready.store(true, Ordering::Relaxed);
                    *active = Some(trk);
                    *playing = start_playing;
                    clock.playing.store(start_playing, Ordering::Relaxed);
                    on_event(PlayerEvent::Opened { duration_s: dur, quality });
                }
                Err(e) => {
                    *fading = None;
                    on_event(PlayerEvent::Failed(e));
                }
            }
        }
        Cmd::OpenSource {
            source,
            ext_hint,
            known_duration_s,
            start_playing,
            loudness_db,
            sing_opener,
        } => {
            drop_sink_if_default_changed(enumerator, sink);
            let want_manual_xfade = start_playing && *playing && dsp.config().crossfade_secs >= 1;
            let prev_active = active.take();
            if !want_manual_xfade {
                if let Some(ws) = sink.as_mut() {
                    ws.reset();
                }
                *fading = None;
            }
            *queued_next = None;
            *ab_loop = None;
            *playing = false;
            *pausing_fade = false;
            tempo.reset();
            tempo_ready.clear();
            clock.playing.store(false, Ordering::Relaxed);
            clock.ready.store(false, Ordering::Relaxed);
            clock.pos_ms.store(0, Ordering::Relaxed);

            match open_symphonia_from_source(source, ext_hint, known_duration_s, true) {
                Ok(mut trk) => {
                    let trimmed = trim_leading_silence_frames(&mut trk, dsp.config().trim_silence);
                    if let Some(vf) = vocal_filter.as_mut() {
                        vf.on_track_open(trk.sample_rate, sing_opener, trimmed);
                    }
                    let dur = trk.duration_s;
                    let quality = trk.quality.clone();
                    let start_ms = (trk.queue_head_time_s * 1000.0).round() as u64;
                    if want_manual_xfade {
                        if let Some(old) = prev_active {
                            let xfade_s = (dsp.config().crossfade_secs as f64).min(2.5);
                            *fading = Some(FadingTrack {
                                track: old,
                                elapsed_frames: 0,
                                total_frames: ((xfade_s * trk.sample_rate as f64).round() as usize).max(1),
                            });
                        }
                    }
                    dsp.set_sample_rate(trk.sample_rate);
                    if fading.is_none() {
                        dsp.reset_filters();
                    }
                    dsp.set_track_loudness(loudness_db, fading.is_none());
                    if start_playing && fading.is_none() {
                        dsp.begin_fade_in();
                    }
                    clock.dur_ms.store((dur.max(0.0) * 1000.0).round() as u64, Ordering::Relaxed);
                    clock.pos_ms.store(start_ms, Ordering::Relaxed);
                    clock.ready.store(true, Ordering::Relaxed);
                    *active = Some(trk);
                    *playing = start_playing;
                    clock.playing.store(start_playing, Ordering::Relaxed);
                    on_event(PlayerEvent::Opened { duration_s: dur, quality });
                }
                Err(e) => {
                    *fading = None;
                    on_event(PlayerEvent::Failed(e));
                }
            }
        }
        Cmd::Play => {
            if active.is_some() {
                drop_sink_if_default_changed(enumerator, sink);
                *pausing_fade = false;
                *playing = true;
                dsp.begin_fade_in();
                clock.playing.store(true, Ordering::Relaxed);
                if let Some(ws) = sink.as_mut() {
                    ws.start();
                }
            }
        }
        Cmd::Pause => {
            clock.playing.store(false, Ordering::Relaxed);
            *fading = None;
            if *playing && active.is_some() && dsp.soft_fade_enabled() {
                *pausing_fade = true;
                dsp.begin_fade_out();
            } else {
                *playing = false;
                *pausing_fade = false;
                if let Some(ws) = sink.as_mut() {
                    ws.pause();
                }
            }
        }
        Cmd::Seek(target_s) => {
            if let Some(trk) = active.as_mut() {
                if let Some(ws) = sink.as_mut() {
                    ws.reset();
                }
                *fading = None;
                tempo.reset();
                tempo_ready.clear();
                let clamped = seek_track_in_place(trk, target_s);
                dsp.reset_filters();
                if let Some(vf) = vocal_filter.as_mut() {
                    vf.on_track_seek(trk.sample_rate, clamped);
                }
                clock.pos_ms.store((clamped * 1000.0).round() as u64, Ordering::Relaxed);
            }
        }
    }
}
