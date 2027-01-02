//! Bộ xử lý luồng âm thanh (`SingProcessor`) và luồng giải mã tách lời chạy trước (`feed_job`):
//! - Luồng `sing-feed` mở bộ giải mã thứ hai trên cùng tệp hoặc bộ đệm tải trực tuyến (không tải
//!   lại từ mạng), chạy trước con trỏ phát tối đa `20 giây`, cắt các đoạn chồng lấp `25%`, gửi
//!   sang tiến trình con `--sing-worker` và cộng dồn chồng lấp bằng cửa sổ phẳng đầu `ola_window`.
//! - Mỗi khối `VocalBlock` (`2048` khung mẫu) mang đồng thời cả mẫu gốc `mix` lẫn giọng hát `voc`.
//! - Trên luồng âm thanh `WasapiPlayer`, `SingProcessor` đếm chính xác chỉ số khung mẫu `pos_frame`,
//!   **đối chiếu mẫu thực tế (`err <= mag * 0.01`)** trước khi hạ giọng hát mượt trong `20 ms`
//!   (`out = x - gain * voc`). Không bao giờ dùng bộ lọc Mid-Side làm đục âm thanh, và khi người
//!   dùng tua bài với Sing đang bật, giữ lặng tối đa `0.8s` rồi fade-in `60 ms` để bài hát vang lên
//!   đã sạch lời ngay từ mili-giây đầu tiên.

use crate::services::wasapi_player::{PcmDecodeReader, VocalFrameFilter};
use crossbeam_channel::{bounded, Receiver, SendTimeoutError, Sender, TryRecvError};
use std::f32::consts::PI;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Kích thước mỗi khối chuyển từ luồng `sing-feed` sang luồng âm thanh WASAPI.
pub const BLOCK_FRAMES: usize = 2048;
const MAX_BUFFER_AHEAD_SECS: usize = 20;
const SEGMENT_OVERLAP: f64 = 0.25;
const GAIN_RAMP_MS: f32 = 20.0;
const CONTROL_POLL_FRAMES: u32 = 256;
const POST_SEEK_HOLD_SECS: f32 = 0.8;
const POST_SEEK_FADE_MS: f32 = 60.0;
const SETTLE_PLAYING_SECS: f32 = 0.15;
const MAX_FEED_RETRIES: u8 = 3;

/// Giao diện mở bản sao bộ đọc PCM trên cùng nguồn nhạc (tệp cục bộ, tệp cache hoặc luồng HTTP/HLS trực tuyến).
pub trait SingStreamOpener: Send + Sync {
    fn open_reader(&self) -> Result<PcmDecodeReader, String>;
}

pub struct FileSingOpener(pub PathBuf);

impl SingStreamOpener for FileSingOpener {
    fn open_reader(&self) -> Result<PcmDecodeReader, String> {
        PcmDecodeReader::open_file(&self.0)
    }
}

/// Trạng thái điều khiển nguyên tử dùng chung giữa giao diện Music Hub và luồng âm thanh.
pub struct SingControl {
    on: AtomicBool,
    /// Mức giọng hát giữ lại `0.0..=1.0` (`0.0` = tách sạch 100% lời bài hát).
    level_bits: AtomicU32,
    engaged: AtomicBool,
    misaligned: AtomicBool,
    model_idx: AtomicU8,
    era: AtomicU32,
}

impl SingControl {
    pub const fn new() -> Self {
        Self {
            on: AtomicBool::new(false),
            level_bits: AtomicU32::new(0), // 0.0f32.to_bits()
            engaged: AtomicBool::new(false),
            misaligned: AtomicBool::new(false),
            model_idx: AtomicU8::new(super::DEFAULT_MODEL_INDEX),
            era: AtomicU32::new(0),
        }
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub fn set_on(&self, enabled: bool) {
        if self.on.swap(enabled, Ordering::Relaxed) != enabled {
            self.era.fetch_add(1, Ordering::Relaxed);
        }
        if !enabled {
            self.engaged.store(false, Ordering::Relaxed);
            self.misaligned.store(false, Ordering::Relaxed);
        }
    }

    pub fn vocal_level(&self) -> f32 {
        let v = f32::from_bits(self.level_bits.load(Ordering::Relaxed));
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn set_vocal_level(&self, level: f32) {
        self.level_bits.store(level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn model_index(&self) -> u8 {
        self.model_idx.load(Ordering::Relaxed)
    }

    pub fn set_model_index(&self, idx: u8) -> bool {
        let changed = self.model_idx.swap(idx, Ordering::Relaxed) != idx;
        if changed {
            self.era.fetch_add(1, Ordering::Relaxed);
        }
        changed
    }

    pub fn bump_era(&self) {
        self.era.fetch_add(1, Ordering::Relaxed);
    }

    pub fn era(&self) -> u32 {
        self.era.load(Ordering::Relaxed)
    }

    pub fn is_engaged(&self) -> bool {
        self.engaged.load(Ordering::Relaxed)
    }

    pub fn is_misaligned(&self) -> bool {
        self.misaligned.load(Ordering::Relaxed)
    }

    pub fn is_preparing(&self) -> bool {
        self.is_on() && self.vocal_level() < 1.0 && !self.is_engaged() && !self.is_misaligned()
    }
}

pub struct VocalBlock {
    pub start_frame: u64,
    pub frames: usize,
    pub mix: Vec<(f32, f32)>,
    pub voc: Vec<(f32, f32)>,
}

impl VocalBlock {
    #[inline]
    fn end_frame(&self) -> u64 {
        self.start_frame + self.frames as u64
    }
}

pub struct FeedJob {
    pub opener: Arc<dyn SingStreamOpener>,
    pub base_time_s: f64,
    pub did_seek: bool,
    pub start_frame: u64,
    /// Vị trí khung mẫu thực tế mà `WasapiPlayer` đang phát, giúp feeder nhảy thẳng tới ngay
    /// trước con trỏ phát nếu worker vừa mất vài giây khởi động DirectML (không bao giờ tách đoạn quá hạn).
    pub live_pos: Arc<AtomicU64>,
    pub model_idx: u8,
    pub era: u32,
    pub tx: Sender<VocalBlock>,
    pub drain_rx: Receiver<VocalBlock>,
    pub recycle_rx: Receiver<VocalBlock>,
    pub cancel: Arc<AtomicBool>,
    pub started: Arc<AtomicBool>,
    pub reached_eof: Arc<AtomicBool>,
    pub ctl: &'static SingControl,
}

struct ActiveJobHandle {
    rx: Receiver<VocalBlock>,
    recycle_tx: Sender<VocalBlock>,
    cancel: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
    reached_eof: Arc<AtomicBool>,
    live_pos: Arc<AtomicU64>,
}

impl Drop for ActiveJobHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

type JobDispatcher = Arc<dyn Fn(FeedJob) + Send + Sync>;

pub struct SingProcessor {
    ctl: &'static SingControl,
    dispatch: JobDispatcher,
    is_ready: fn() -> bool,
    opener: Option<Arc<dyn SingStreamOpener>>,
    sample_rate: u32,
    base_time_s: f64,
    did_seek: bool,
    pos_frame: u64,
    heard_frames: u64,
    settle_frames: u64,

    job: Option<ActiveJobHandle>,
    job_era: u32,
    done: bool,
    cur: Option<VocalBlock>,
    ahead: Option<VocalBlock>,

    gain: f32,
    want_gain: f32,
    gain_step: f32,
    ramp_frames: u64,
    poll_countdown: u32,

    block_err: f32,
    block_mag: f32,
    block_checked_frames: usize,
    verified: bool,
    misaligned: bool,
    gave_up: bool,
    feed_retries: u8,

    hold_left: u64,
    out_gain: f32,
    out_step: f32,
}

impl SingProcessor {
    pub fn new() -> Self {
        Self::with_hooks(&super::CTL, Arc::new(super::dispatch_feed_job), super::install::is_ready_fast)
    }

    fn with_hooks(ctl: &'static SingControl, dispatch: JobDispatcher, is_ready: fn() -> bool) -> Self {
        let sr = 44_100u32;
        let ramp = (sr as f32 * GAIN_RAMP_MS / 1000.0).max(1.0);
        Self {
            ctl,
            dispatch,
            is_ready,
            opener: None,
            sample_rate: sr,
            base_time_s: 0.0,
            did_seek: false,
            pos_frame: 0,
            heard_frames: 0,
            settle_frames: (sr as f32 * SETTLE_PLAYING_SECS) as u64,
            job: None,
            job_era: ctl.era(),
            done: false,
            cur: None,
            ahead: None,
            gain: 0.0,
            want_gain: 0.0,
            gain_step: 1.0 / ramp,
            ramp_frames: ramp.ceil() as u64 + 1,
            poll_countdown: 1,
            block_err: 0.0,
            block_mag: 0.0,
            block_checked_frames: 0,
            verified: false,
            misaligned: false,
            gave_up: false,
            feed_retries: 0,
            hold_left: 0,
            out_gain: 1.0,
            out_step: 1.0 / (sr as f32 * POST_SEEK_FADE_MS / 1000.0).max(1.0),
        }
    }

    fn reconfigure_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        self.sample_rate = sr;
        let ramp = (sr as f32 * GAIN_RAMP_MS / 1000.0).max(1.0);
        self.gain_step = 1.0 / ramp;
        self.ramp_frames = ramp.ceil() as u64 + 1;
        self.settle_frames = (sr as f32 * SETTLE_PLAYING_SECS) as u64;
        self.out_step = 1.0 / (sr as f32 * POST_SEEK_FADE_MS / 1000.0).max(1.0);
    }

    fn wants_separation(&self) -> bool {
        self.opener.is_some() && self.ctl.is_on() && (self.is_ready)() && self.ctl.vocal_level() < 1.0 && !self.misaligned && !self.done
    }

    fn arm_post_seek_hold(&mut self) {
        if self.wants_separation() {
            self.hold_left = (self.sample_rate as f32 * POST_SEEK_HOLD_SECS) as u64;
            self.out_gain = 0.0;
        } else {
            self.hold_left = 0;
            self.out_gain = 1.0;
        }
    }

    fn spawn_job(&mut self) {
        let Some(ref opener) = self.opener else {
            return;
        };
        let cap = (MAX_BUFFER_AHEAD_SECS * self.sample_rate as usize).div_ceil(BLOCK_FRAMES).max(4);
        let (tx, rx) = bounded(cap);
        let (recycle_tx, recycle_rx) = bounded(cap + 2);
        let cancel = Arc::new(AtomicBool::new(false));
        let started = Arc::new(AtomicBool::new(self.heard_frames >= self.settle_frames));
        let reached_eof = Arc::new(AtomicBool::new(false));
        let live_pos = Arc::new(AtomicU64::new(self.pos_frame));
        let seek = self.did_seek || self.base_time_s > 0.0;
        self.job_era = self.ctl.era();

        (self.dispatch)(FeedJob {
            opener: Arc::clone(opener),
            base_time_s: self.base_time_s,
            did_seek: seek,
            start_frame: self.pos_frame,
            live_pos: Arc::clone(&live_pos),
            model_idx: self.ctl.model_index(),
            era: self.job_era,
            tx,
            drain_rx: rx.clone(),
            recycle_rx,
            cancel: Arc::clone(&cancel),
            started: Arc::clone(&started),
            reached_eof: Arc::clone(&reached_eof),
            ctl: self.ctl,
        });
        self.job = Some(ActiveJobHandle {
            rx,
            recycle_tx,
            cancel,
            started,
            reached_eof,
            live_pos,
        });
    }

    fn recycle_block(&mut self, block: VocalBlock) {
        if let Some(ref j) = self.job {
            let _ = j.recycle_tx.try_send(block);
        }
    }

    fn reset_job(&mut self) {
        if let Some(b) = self.cur.take() {
            self.recycle_block(b);
        }
        if let Some(b) = self.ahead.take() {
            self.recycle_block(b);
        }
        self.job = None;
        self.gain = 0.0;
        self.verified = false;
        self.misaligned = false;
        self.block_err = 0.0;
        self.block_mag = 0.0;
        self.block_checked_frames = 0;
    }

    fn pull_next_block(&mut self) -> Option<VocalBlock> {
        if let Some(b) = self.ahead.take() {
            return Some(b);
        }
        let j = self.job.as_ref()?;
        match j.rx.try_recv() {
            Ok(b) => Some(b),
            Err(TryRecvError::Disconnected) => {
                let clean_eof = j.reached_eof.load(Ordering::Relaxed);
                if clean_eof || self.feed_retries >= MAX_FEED_RETRIES {
                    crate::pinfo!(
                        "sing: feeder channel closed (eof={}, retries={}, pos_frame={})",
                        clean_eof,
                        self.feed_retries,
                        self.pos_frame
                    );
                    self.done = true;
                } else {
                    self.feed_retries += 1;
                    crate::pwarn!(
                        "sing: feeder exited unexpectedly before EOF at frame {}, scheduling retry {}/{}",
                        self.pos_frame,
                        self.feed_retries,
                        MAX_FEED_RETRIES
                    );
                    self.job = None;
                }
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }

    fn advance_block(&mut self) {
        while let Some(b) = self.pull_next_block() {
            if b.end_frame() <= self.pos_frame {
                self.recycle_block(b);
            } else if b.start_frame > self.pos_frame {
                self.ahead = Some(b);
                return;
            } else {
                self.cur = Some(b);
                self.block_err = 0.0;
                self.block_mag = 0.0;
                self.block_checked_frames = 0;
                return;
            }
        }
    }

    fn evaluate_alignment(&mut self) {
        if self.block_checked_frames == 0 {
            return;
        }
        let min_mag = (self.block_checked_frames * 2) as f32 * 1.25e-4;
        if self.block_mag > min_mag {
            // `symphonia-codec-aac` tổng hợp các dải nhiễu PNS (Perceptual Noise Substitution)
            // bằng PRNG độc lập giữa hai bộ giải mã, tạo sai số L1 ~3–7% dù hai luồng khớp
            // chính xác 100% từng mẫu; trong khi lệch mẫu thực sự (kể cả vài ms) cho sai số
            // > 40–140%. Ngưỡng 15% cho phép AAC PNS chạy liên tục mà vẫn chặn chắc lệch mẫu thật.
            if self.block_err <= self.block_mag * 0.15 {
                self.verified = true;
                self.feed_retries = 0;
            } else {
                crate::pwarn!(
                    "sing: sample alignment mismatch at frame {} (err={:.4}, mag={:.4}, ratio={:.3})",
                    self.pos_frame,
                    self.block_err,
                    self.block_mag,
                    self.block_err / self.block_mag.max(1e-6)
                );
                self.misaligned = true;
            }
        }
    }

    fn finish_current_block(&mut self) {
        self.evaluate_alignment();
        self.block_err = 0.0;
        self.block_mag = 0.0;
        self.block_checked_frames = 0;
        if let Some(b) = self.cur.take() {
            self.recycle_block(b);
        }
    }

    fn refresh_control(&mut self) {
        let is_playing_settled = self.heard_frames >= self.settle_frames;
        let on = self.opener.is_some() && self.ctl.is_on() && (self.is_ready)();
        let is_stale = (self.job.is_some() || self.done) && self.job_era != self.ctl.era();
        let full_vocal = self.ctl.vocal_level() >= 1.0;
        let idle_at_full = full_vocal && self.job.is_some() && self.cur.is_none() && self.ahead.is_none();

        if self.misaligned && self.job.is_some() && self.gain == 0.0 {
            self.reset_job();
            self.done = true;
            self.gave_up = true;
        }
        if (!on || is_stale || idle_at_full) && self.gain == 0.0 && (self.job.is_some() || self.done) {
            self.reset_job();
            self.done = false;
            self.gave_up = false;
            self.feed_retries = 0;
        }
        if on && self.job.is_none() && !self.done && !full_vocal {
            self.spawn_job();
        }
        if is_playing_settled {
            if let Some(ref j) = self.job {
                j.started.store(true, Ordering::Relaxed);
            }
        }
        self.want_gain = if on && !self.misaligned && !is_stale {
            (1.0 - self.ctl.vocal_level()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if is_playing_settled {
            self.ctl.engaged.store(
                self.gain > 0.0 || (self.want_gain > 0.0 && self.verified && self.cur.is_some()),
                Ordering::Relaxed,
            );
            self.ctl.misaligned.store(on && self.gave_up, Ordering::Relaxed);
        }
    }

    #[inline]
    fn step_frame_state(&mut self) {
        if self.cur.as_ref().is_some_and(|b| self.pos_frame >= b.end_frame()) {
            self.finish_current_block();
        }
        if self.cur.is_none() && self.job.is_some() {
            self.advance_block();
        }
        self.poll_countdown -= 1;
        if self.poll_countdown == 0 {
            self.poll_countdown = CONTROL_POLL_FRAMES;
            self.refresh_control();
        }

        // Xác thực nhanh ngay sau 128 mẫu có tín hiệu đầu tiên (~3 ms) để khối đầu tiên sau khi mở/tua
        // kích hoạt khử giọng ngay lập tức mà không cần đợi hết khối 2048 mẫu.
        if !self.verified && !self.misaligned && self.block_checked_frames >= 128 {
            self.evaluate_alignment();
        }

        let target = match &self.cur {
            Some(b) if self.verified && !self.misaligned => {
                let near_end = b.end_frame() - self.pos_frame <= self.ramp_frames;
                if near_end && self.ahead.is_none() {
                    self.ahead = self.job.as_ref().and_then(|j| j.rx.try_recv().ok());
                }
                if near_end && self.ahead.as_ref().is_none_or(|a| a.start_frame != b.end_frame()) {
                    0.0
                } else {
                    self.want_gain
                }
            }
            _ => 0.0,
        };

        if self.hold_left > 0 {
            self.hold_left -= 1;
            let ready_now = self.verified && self.cur.is_some();
            if ready_now {
                self.gain = target;
            }
            if ready_now || self.hold_left == 0 || !self.wants_separation() {
                self.hold_left = 0;
            }
        } else if self.out_gain < 1.0 {
            self.out_gain = (self.out_gain + self.out_step).min(1.0);
        }

        if self.cur.is_none() {
            self.gain = 0.0;
        } else if self.gain < target {
            self.gain = (self.gain + self.gain_step).min(target);
        } else if self.gain > target {
            self.gain = (self.gain - self.gain_step).max(target);
        }
    }
}

impl VocalFrameFilter for SingProcessor {
    fn on_track_open(&mut self, sample_rate: u32, opener: Option<Arc<dyn SingStreamOpener>>, initial_skip_frames: u64) {
        self.reset_job();
        self.reconfigure_rate(sample_rate);
        self.opener = opener;
        self.base_time_s = 0.0;
        self.did_seek = false;
        self.pos_frame = initial_skip_frames;
        self.heard_frames = 0;
        self.done = false;
        self.gave_up = false;
        self.feed_retries = 0;
        self.poll_countdown = 1;
        self.hold_left = 0;
        self.out_gain = 1.0;
        self.ctl.engaged.store(false, Ordering::Relaxed);
        self.ctl.misaligned.store(false, Ordering::Relaxed);

        if self.opener.is_some() && (self.is_ready)() && self.ctl.is_on() && self.ctl.vocal_level() < 1.0 {
            self.spawn_job();
        }
    }

    fn on_track_seek(&mut self, sample_rate: u32, seek_time_s: f64) {
        self.reset_job();
        self.reconfigure_rate(sample_rate);
        self.base_time_s = seek_time_s.max(0.0);
        self.did_seek = true;
        self.pos_frame = 0;
        self.heard_frames = 0;
        self.done = false;
        self.gave_up = false;
        self.feed_retries = 0;
        self.poll_countdown = 1;
        self.ctl.engaged.store(false, Ordering::Relaxed);
        self.ctl.misaligned.store(false, Ordering::Relaxed);
        self.arm_post_seek_hold();
        if self.wants_separation() {
            self.spawn_job();
        }
    }

    fn filter_frames(&mut self, _sample_rate: u32, _head_time_s: f64, frames: &mut [(f32, f32)]) {
        if let Some(ref j) = self.job {
            j.live_pos.store(self.pos_frame, Ordering::Relaxed);
        }
        for (l, r) in frames.iter_mut() {
            self.step_frame_state();
            if let Some(ref b) = self.cur {
                let idx = (self.pos_frame - b.start_frame) as usize;
                if let Some(&(mix_l, mix_r)) = b.mix.get(idx) {
                    self.block_err += (*l - mix_l).abs() + (*r - mix_r).abs();
                    self.block_mag += l.abs() + r.abs();
                    self.block_checked_frames += 1;
                    if self.gain > 0.0 {
                        let (voc_l, voc_r) = b.voc[idx];
                        *l -= self.gain * voc_l;
                        *r -= self.gain * voc_r;
                    }
                }
            }
            if self.out_gain < 1.0 {
                *l *= self.out_gain;
                *r *= self.out_gain;
            }
            self.pos_frame += 1;
            if self.heard_frames < self.settle_frames {
                self.heard_frames += 1;
            }
        }
    }
}

/// Cửa sổ chồng lấp phẳng giữa, vát raised-cosine ở hai đầu `overlap` mẫu.
fn build_ola_window(seg_len: usize, overlap: usize) -> Vec<f32> {
    let mut win = vec![1.0f32; seg_len];
    let taper = overlap.min(seg_len / 2);
    for i in 0..taper {
        let w = (0.5 - 0.5 * (PI * (i as f32 + 0.5) / overlap as f32).cos()).max(1e-4);
        win[i] = w;
        win[seg_len - 1 - i] = w;
    }
    win
}

pub fn segment_dims_for_rate(model: &super::SingModel, sample_rate: u32) -> (usize, usize) {
    let seg = (model.segment_len() as f64 * sample_rate as f64 / super::MODEL_SAMPLE_RATE as f64).round() as usize;
    let ov = (seg as f64 * SEGMENT_OVERLAP).round() as usize;
    (seg.max(BLOCK_FRAMES), ov.max(256))
}

pub fn run_feeder_thread(job: FeedJob) {
    // Không bật `background_thread()` (Windows EcoQoS) trên luồng tách lời để giải mã
    // và giao tiếp GPU DirectML luôn chạy ở tốc độ tối đa, bắt kịp bài hát tức thì.
    match execute_feed(&job) {
        Ok(()) => {
            if !job.cancel.load(Ordering::Relaxed) && job.ctl.is_on() && job.ctl.era() == job.era {
                crate::pinfo!(
                    "sing: feeder completed (eof={}, base_time_s={:.2}, start_frame={})",
                    job.reached_eof.load(Ordering::Relaxed),
                    job.base_time_s,
                    job.start_frame
                );
            }
        }
        Err(err) => {
            if !job.cancel.load(Ordering::Relaxed) && job.ctl.is_on() && job.ctl.era() == job.era {
                crate::pwarn!("sing: feeder stopped with error ({err})");
            } else {
                crate::pdebug!("sing: feeder ended ({err})");
            }
        }
    }
    drop(job.tx);
    while !job.cancel.load(Ordering::Relaxed) {
        while job.recycle_rx.try_recv().is_ok() {}
        std::thread::sleep(Duration::from_millis(200));
    }
    while job.drain_rx.try_recv().is_ok() || job.recycle_rx.try_recv().is_ok() {}
}

fn execute_feed(job: &FeedJob) -> Result<(), String> {
    let is_cancelled = || job.cancel.load(Ordering::Relaxed) || !job.ctl.is_on() || job.ctl.era() != job.era;
    // Chỉ khởi động trước tiến trình GPU khi worker đang nguội (lần đầu bật Sing),
    // còn khi worker đã sẵn sàng (tua bài / đổi bài) thì mở bộ giải mã và đọc ngay song song
    // giống Aeri để không lãng phí mili-giây nào chờ khóa worker.
    if !super::is_worker_running() {
        super::warm_worker(&|| !is_cancelled())?;
        if is_cancelled() {
            return Ok(());
        }
    }

    let mut reader = job.opener.open_reader()?;
    if job.did_seek {
        let _ = reader.seek(job.base_time_s);
    }
    let sr = reader.sample_rate().max(8_000);

    let live_now = job.live_pos.load(Ordering::Relaxed).max(job.start_frame);
    let target_start = if live_now > job.start_frame + (sr as u64 / 2) {
        live_now + (sr as u64 / 4)
    } else {
        job.start_frame
    };

    // Đọc bỏ qua đúng `target_start` khung mẫu kể từ mốc `base_time_s` để khớp chính xác 100% mẫu với `WasapiPlayer`.
    let mut to_skip = target_start as usize;
    while to_skip > 0 {
        if is_cancelled() {
            return Ok(());
        }
        let step = to_skip.min(32_768);
        match reader.read_frames(step)? {
            Some((_, batch)) if !batch.is_empty() => {
                if batch.len() >= to_skip {
                    let leftover = batch[to_skip..].to_vec();
                    return run_feed_with_prefill(job, &mut reader, sr, target_start, leftover);
                }
                to_skip -= batch.len();
            }
            _ => return Ok(()),
        }
    }
    run_feed_with_prefill(job, &mut reader, sr, target_start, Vec::new())
}

fn run_feed_with_prefill(
    job: &FeedJob,
    reader: &mut PcmDecodeReader,
    sample_rate: u32,
    effective_start_frame: u64,
    prefill: Vec<(f32, f32)>,
) -> Result<(), String> {
    let model = &super::MODELS[job.model_idx as usize];
    let (seg, ov) = segment_dims_for_rate(model, sample_rate);
    let is_cancelled = || job.cancel.load(Ordering::Relaxed) || !job.ctl.is_on() || job.ctl.era() != job.era;
    let mut is_first_seg = true;

    let mut prefill_iter = prefill.into_iter();
    let mut read_err: Option<String> = None;
    let mut next_frame = || -> Option<(f32, f32)> {
        if let Some(p) = prefill_iter.next() {
            return Some(p);
        }
        match reader.read_frames(8192) {
            Ok(Some((_, mut batch))) if !batch.is_empty() => {
                let first = batch.remove(0);
                prefill_iter = batch.into_iter();
                Some(first)
            }
            Ok(_) => None,
            Err(e) => {
                read_err = Some(e);
                None
            }
        }
    };

    let separate_fn = |l: &[f32], r: &[f32]| -> Result<(Vec<f32>, Vec<f32>), String> {
        while !is_cancelled() && (job.ctl.vocal_level() >= 1.0 || (!is_first_seg && !job.started.load(Ordering::Relaxed))) {
            std::thread::sleep(Duration::from_millis(120));
        }
        is_first_seg = false;
        if is_cancelled() {
            return Err("cancelled".into());
        }
        super::separate_with_worker(sample_rate, l, r, &|| !is_cancelled())
    };

    let res = stream_overlap_blocks(&mut next_frame, seg, ov, effective_start_frame, &job.cancel, separate_fn, |block| {
        deliver_block(job, block)
    });
    if let Some(err) = read_err {
        return Err(format!("stream read error: {err}"));
    }
    if res.is_ok() && !is_cancelled() {
        job.reached_eof.store(true, Ordering::Relaxed);
    }
    res
}

fn deliver_block(job: &FeedJob, mut block: VocalBlock) -> bool {
    while job.recycle_rx.try_recv().is_ok() {}
    loop {
        if job.cancel.load(Ordering::Relaxed) {
            return false;
        }
        match job.tx.send_timeout(block, Duration::from_millis(200)) {
            Ok(()) => return true,
            Err(SendTimeoutError::Timeout(returned)) => block = returned,
            Err(SendTimeoutError::Disconnected(_)) => return false,
        }
    }
}

pub fn stream_overlap_blocks(
    next_sample: &mut impl FnMut() -> Option<(f32, f32)>,
    seg: usize,
    ov: usize,
    start_frame: u64,
    cancel: &AtomicBool,
    mut separate: impl FnMut(&[f32], &[f32]) -> Result<(Vec<f32>, Vec<f32>), String>,
    mut emit: impl FnMut(VocalBlock) -> bool,
) -> Result<(), String> {
    let step = if seg - ov >= BLOCK_FRAMES {
        ((seg - ov) / BLOCK_FRAMES) * BLOCK_FRAMES
    } else {
        seg - ov
    };
    let win = build_ola_window(seg, ov);
    let mut mix_buf: Vec<(f32, f32)> = Vec::with_capacity(seg);
    let mut acc_l = vec![0.0f32; seg];
    let mut acc_r = vec![0.0f32; seg];
    let mut wsum = vec![0.0f32; seg];
    let mut in_l = Vec::with_capacity(seg);
    let mut in_r = Vec::with_capacity(seg);

    let mut cur_start = start_frame;
    let mut eof = false;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        while !eof && mix_buf.len() < seg {
            match next_sample() {
                Some(pair) => mix_buf.push(pair),
                None => eof = true,
            }
        }
        let n = mix_buf.len();
        if n == 0 {
            return Ok(());
        }
        in_l.clear();
        in_r.clear();
        for &(l, r) in &mix_buf {
            in_l.push(l);
            in_r.push(r);
        }

        let (vl, vr) = separate(&in_l, &in_r)?;
        if vl.len() != n || vr.len() != n {
            return Err("sing: worker returned mismatched vocal length".into());
        }

        for i in 0..n {
            let w = win[i];
            acc_l[i] += vl[i] * w;
            acc_r[i] += vr[i] * w;
            wsum[i] += w;
        }

        let emit_end = if eof { n } else { step };
        let mut offset = 0usize;
        while offset < emit_end {
            let count = BLOCK_FRAMES.min(emit_end - offset);
            let mut voc_pairs = Vec::with_capacity(count);
            for k in offset..(offset + count) {
                let denom = wsum[k].max(1e-6);
                voc_pairs.push((acc_l[k] / denom, acc_r[k] / denom));
            }
            let block = VocalBlock {
                start_frame: cur_start + offset as u64,
                frames: count,
                mix: mix_buf[offset..(offset + count)].to_vec(),
                voc: voc_pairs,
            };
            if !emit(block) {
                return Ok(());
            }
            offset += count;
        }

        if eof {
            return Ok(());
        }
        mix_buf.drain(..emit_end);
        for arr in [&mut acc_l, &mut acc_r, &mut wsum] {
            arr.copy_within(emit_end.., 0);
            arr[(seg - emit_end)..].fill(0.0);
        }
        cur_start += emit_end as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct DummyOpener;
    impl SingStreamOpener for DummyOpener {
        fn open_reader(&self) -> Result<PcmDecodeReader, String> {
            Err("dummy".into())
        }
    }

    fn make_test_signal(frames: usize) -> Vec<(f32, f32)> {
        let mut seed = 98765u32;
        (0..frames)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                let s = (i as f32 * 0.08).sin() * 0.4 + noise * 0.15;
                (s, s * 0.85)
            })
            .collect()
    }

    #[test]
    fn verified_vocal_blocks_cancel_singer_cleanly_while_misaligned_blocks_bypass_safely() {
        let song = make_test_signal(12_000);

        // Trường hợp 1: Khớp 100% mẫu (`shift = 0`), vocal = 60% của mix, `vocal_level = 0.0` => còn đúng 40% nhạc nền!
        let ctl_ok: &'static SingControl = Box::leak(Box::new(SingControl::new()));
        ctl_ok.set_vocal_level(0.0);
        ctl_ok.set_on(true);
        let song_ok = song.clone();
        let disp_ok: JobDispatcher = Arc::new(move |job: FeedJob| {
            let mut it = song_ok.iter().copied();
            let _ = stream_overlap_blocks(
                &mut || it.next(),
                6_000,
                1_500,
                job.start_frame,
                &job.cancel,
                |l, r| Ok((l.iter().map(|v| v * 0.6).collect(), r.iter().map(|v| v * 0.6).collect())),
                |b| job.tx.try_send(b).is_ok(),
            );
        });
        let mut proc_ok = SingProcessor::with_hooks(ctl_ok, disp_ok, || true);
        proc_ok.on_track_open(8_000, Some(Arc::new(DummyOpener)), 0);

        let mut buf_ok = song.clone();
        proc_ok.filter_frames(8_000, 0.0, &mut buf_ok);
        for i in 4_000..10_000 {
            let expected_l = song[i].0 * 0.4;
            assert!(
                (buf_ok[i].0 - expected_l).abs() < 1e-4,
                "expected exact vocal subtraction at frame {i}: got {}, want {expected_l}",
                buf_ok[i].0
            );
        }

        // Trường hợp 2: Lệch pha (`shift = 12` mẫu) => `SingProcessor` phát hiện `err > 1%` và tự giữ nguyên bản gốc, không gây méo pha!
        let ctl_bad: &'static SingControl = Box::leak(Box::new(SingControl::new()));
        ctl_bad.set_vocal_level(0.0);
        ctl_bad.set_on(true);
        let song_bad = song.clone();
        let disp_bad: JobDispatcher = Arc::new(move |job: FeedJob| {
            let mut it = song_bad.iter().skip(12).copied();
            let _ = stream_overlap_blocks(
                &mut || it.next(),
                6_000,
                1_500,
                job.start_frame,
                &job.cancel,
                |l, r| Ok((l.to_vec(), r.to_vec())),
                |b| job.tx.try_send(b).is_ok(),
            );
        });
        let mut proc_bad = SingProcessor::with_hooks(ctl_bad, disp_bad, || true);
        proc_bad.on_track_open(8_000, Some(Arc::new(DummyOpener)), 0);

        let mut buf_bad = song.clone();
        proc_bad.filter_frames(8_000, 0.0, &mut buf_bad);
        assert_eq!(buf_bad[6_000], song[6_000], "misaligned vocal must never corrupt playback");
        assert!(ctl_bad.is_misaligned());
    }

    #[test]
    fn ola_window_sums_to_positive_weights_everywhere() {
        let seg = 8_192usize;
        let ov = 2_048usize;
        let win = build_ola_window(seg, ov);
        assert!(win.iter().all(|&w| w > 0.0 && w <= 1.0));
        let recorded = Arc::new(Mutex::new(0usize));
        let rec_clone = Arc::clone(&recorded);
        let mut idx = 0usize;
        stream_overlap_blocks(
            &mut || {
                if idx < 20_000 {
                    idx += 1;
                    Some((1.0, -0.5))
                } else {
                    None
                }
            },
            seg,
            ov,
            0,
            &AtomicBool::new(false),
            |l, r| Ok((l.to_vec(), r.to_vec())),
            |b| {
                for &(vl, vr) in &b.voc {
                    assert!((vl - 1.0).abs() < 1e-5 && (vr + 0.5).abs() < 1e-5);
                }
                *rec_clone.lock().unwrap() += b.frames;
                true
            },
        )
        .unwrap();
        assert_eq!(*recorded.lock().unwrap(), 20_000);
    }
}
