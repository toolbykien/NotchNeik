//! Trình phát âm thanh nội bộ độ trễ thấp dùng `symphonia` (giải mã thuần Rust cho
//! DASH M4A/AAC của YouTube, MP3, FLAC, WAV, OGG/Vorbis) kết hợp trực tiếp với
//! Windows `WASAPI` (`IAudioClient` + `IAudioRenderClient`).
//!
//! Ưu điểm vượt trội so với `WinRT MediaPlayer`:
//! - Giải mã hoàn hảo định dạng `ftypdash` (`moof`/`mdat`) của YouTube `itag=140` mà MediaFoundation bỏ qua.
//! - Đồng hồ vị trí phát chính xác tới từng mili-giây (trừ đúng độ trễ đệm `GetCurrentPadding` của WASAPI) giúp lời bài hát Karaoke bám sát giọng hát.
//! - Tự động chuyển thiết bị đầu ra mượt mà khi người dùng cắm/rút tai nghe Bluetooth giữa bài hát.

use std::collections::VecDeque;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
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

#[derive(Debug)]
pub enum PlayerEvent {
    Opened { duration_s: f64 },
    Ended,
    Failed(String),
}

enum Cmd {
    Open {
        path: PathBuf,
        start_playing: bool,
    },
    OpenSource {
        source: Box<dyn MediaSource>,
        ext_hint: &'static str,
        known_duration_s: f64,
        start_playing: bool,
    },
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

    pub fn open_file(&self, path: PathBuf, start_playing: bool) {
        self.clock.ready.store(false, Ordering::Relaxed);
        self.clock.pos_ms.store(0, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Open { path, start_playing });
    }

    pub fn open_source(&self, source: Box<dyn MediaSource>, ext_hint: &'static str, known_duration_s: f64, start_playing: bool) {
        self.clock.ready.store(false, Ordering::Relaxed);
        self.clock.pos_ms.store(0, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::OpenSource {
            source,
            ext_hint,
            known_duration_s,
            start_playing,
        });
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

struct ActiveTrack {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    sample_rate: u32,
    time_base: Option<symphonia::core::units::TimeBase>,
    duration_s: f64,
    /// Hàng đợi các mẫu âm thanh Stereo xen kẽ `(L, R)`.
    pcm_queue: VecDeque<(f32, f32)>,
    /// Thời điểm bắt đầu (giây) của khung mẫu đầu tiên đang nằm trong `pcm_queue`.
    queue_head_time_s: f64,
    eof_reached: bool,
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

fn open_symphonia_track(path: &Path) -> Result<ActiveTrack, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut trk = open_symphonia_from_source(Box::new(file), ext, 0.0)?;
    if trk.duration_s <= 0.5 {
        trk.duration_s = probe_mvhd_or_lofty_duration(path, file_len);
    }
    Ok(trk)
}

fn open_symphonia_from_source(source: Box<dyn MediaSource>, ext_hint: &str, known_duration_s: f64) -> Result<ActiveTrack, String> {
    let mss = MediaSourceStream::new(source, Default::default());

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

    let format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .or_else(|| format.default_track())
        .ok_or_else(|| "no playable audio track found".to_string())?;

    let track_id = track.id;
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
        pcm_queue: VecDeque::with_capacity(16_384),
        queue_head_time_s: 0.0,
        eof_reached: false,
    })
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
            t.seconds as f64 + t.frac
        } else if track.sample_rate > 0 {
            packet.ts() as f64 / track.sample_rate as f64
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
    let mut sink: Option<WasapiSink> = None;
    let mut playing = false;
    let mut gain = 1.0f32;

    'main_loop: loop {
        let wait = if playing && active.is_some() {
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
                    &mut sink,
                    &mut playing,
                    &mut gain,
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
                        &mut sink,
                        &mut playing,
                        &mut gain,
                        &clock,
                        &on_event,
                    );
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        if !playing {
            continue;
        }
        let Some(track) = active.as_mut() else {
            playing = false;
            clock.playing.store(false, Ordering::Relaxed);
            continue;
        };

        if sink.as_ref().is_none_or(|s| s.sample_rate != track.sample_rate) {
            match WasapiSink::open_with_retry(enumerator.as_ref(), track.sample_rate) {
                Ok(s) => sink = Some(s),
                Err(e) => {
                    playing = false;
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
                // Thiết bị âm thanh vừa bị rút/ngắt kết nối: mở lại thiết bị mặc định mới không làm ngắt bài hát.
                crate::pinfo!("wasapi_player: active output invalidated, rebinding to default device");
                sink = None;
                continue;
            }
            Err(e) => {
                playing = false;
                clock.playing.store(false, Ordering::Relaxed);
                on_event(PlayerEvent::Failed(format!("WASAPI padding: {e}")));
                continue;
            }
        };

        let avail = ws.buffer_frames.saturating_sub(padding) as usize;
        if avail > 0 {
            if let Err(e) = decode_more_frames(track, avail.max(4096)) {
                crate::pwarn!("wasapi_player: decode warning ({e})");
                track.eof_reached = true;
            }

            let to_write = avail.min(track.pcm_queue.len());
            if to_write > 0 {
                match unsafe { ws.render.GetBuffer(to_write as u32) } {
                    Ok(ptr) => {
                        let out = unsafe { std::slice::from_raw_parts_mut(ptr as *mut f32, to_write * 2) };
                        let g = gain;
                        for i in 0..to_write {
                            if let Some((l, r)) = track.pcm_queue.pop_front() {
                                out[i * 2] = l * g;
                                out[i * 2 + 1] = r * g;
                            }
                        }
                        if let Err(e) = unsafe { ws.render.ReleaseBuffer(to_write as u32, 0) } {
                            if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
                                sink = None;
                                continue;
                            }
                        }
                        track.queue_head_time_s += to_write as f64 / track.sample_rate.max(1) as f64;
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

        // Tính vị trí phát thực tế tại màng loa = thời điểm đầu hàng đợi trừ đi phần đệm còn nằm trong WASAPI.
        let cur_padding = unsafe { ws.client.GetCurrentPadding() }.unwrap_or(0);
        let buffered_s = cur_padding as f64 / track.sample_rate.max(1) as f64;
        let heard_s = (track.queue_head_time_s - buffered_s).max(0.0);
        clock.pos_ms.store((heard_s * 1000.0).round() as u64, Ordering::Relaxed);

        if track.eof_reached && track.pcm_queue.is_empty() && cur_padding == 0 {
            ws.reset();
            playing = false;
            clock.playing.store(false, Ordering::Relaxed);
            on_event(PlayerEvent::Ended);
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
    sink: &mut Option<WasapiSink>,
    playing: &mut bool,
    gain: &mut f32,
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
        Cmd::Open { path, start_playing } => {
            drop_sink_if_default_changed(enumerator, sink);
            if let Some(ws) = sink.as_mut() {
                ws.reset();
            }
            *active = None;
            *playing = false;
            clock.playing.store(false, Ordering::Relaxed);
            clock.ready.store(false, Ordering::Relaxed);
            clock.pos_ms.store(0, Ordering::Relaxed);

            match open_symphonia_track(&path) {
                Ok(mut trk) => {
                    let _ = decode_more_frames(&mut trk, 4096);
                    let dur = trk.duration_s;
                    clock.dur_ms.store((dur.max(0.0) * 1000.0).round() as u64, Ordering::Relaxed);
                    clock.ready.store(true, Ordering::Relaxed);
                    *active = Some(trk);
                    *playing = start_playing;
                    clock.playing.store(start_playing, Ordering::Relaxed);
                    on_event(PlayerEvent::Opened { duration_s: dur });
                }
                Err(e) => {
                    on_event(PlayerEvent::Failed(e));
                }
            }
        }
        Cmd::OpenSource {
            source,
            ext_hint,
            known_duration_s,
            start_playing,
        } => {
            drop_sink_if_default_changed(enumerator, sink);
            if let Some(ws) = sink.as_mut() {
                ws.reset();
            }
            *active = None;
            *playing = false;
            clock.playing.store(false, Ordering::Relaxed);
            clock.ready.store(false, Ordering::Relaxed);
            clock.pos_ms.store(0, Ordering::Relaxed);

            match open_symphonia_from_source(source, ext_hint, known_duration_s) {
                Ok(mut trk) => {
                    let _ = decode_more_frames(&mut trk, 4096);
                    let dur = trk.duration_s;
                    clock.dur_ms.store((dur.max(0.0) * 1000.0).round() as u64, Ordering::Relaxed);
                    clock.ready.store(true, Ordering::Relaxed);
                    *active = Some(trk);
                    *playing = start_playing;
                    clock.playing.store(start_playing, Ordering::Relaxed);
                    on_event(PlayerEvent::Opened { duration_s: dur });
                }
                Err(e) => {
                    on_event(PlayerEvent::Failed(e));
                }
            }
        }
        Cmd::Play => {
            if active.is_some() {
                drop_sink_if_default_changed(enumerator, sink);
                *playing = true;
                clock.playing.store(true, Ordering::Relaxed);
                if let Some(ws) = sink.as_mut() {
                    ws.start();
                }
            }
        }
        Cmd::Pause => {
            *playing = false;
            clock.playing.store(false, Ordering::Relaxed);
            if let Some(ws) = sink.as_mut() {
                ws.pause();
            }
        }
        Cmd::Seek(target_s) => {
            if let Some(trk) = active.as_mut() {
                if let Some(ws) = sink.as_mut() {
                    ws.reset();
                }
                let max_t = if trk.duration_s > 0.5 {
                    (trk.duration_s - 0.1).max(0.0)
                } else {
                    target_s
                };
                let clamped = target_s.clamp(0.0, max_t);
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
                trk.pcm_queue.clear();
                trk.eof_reached = false;
                trk.queue_head_time_s = clamped;
                let _ = decode_more_frames(trk, 4096);
                clock.pos_ms.store((clamped * 1000.0).round() as u64, Ordering::Relaxed);
            }
        }
    }
}
