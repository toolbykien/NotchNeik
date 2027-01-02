//! Chuỗi xử lý tín hiệu âm thanh số (DSP) thời gian thực thuần Rust cho `WasapiPlayer`:
//! - Chuẩn hóa âm lượng về chuẩn **`-14 LUFS`** dựa trên `loudness_db` (trượt mượt giữa hai bài nối tiếp).
//! - **Bộ cân bằng 10 băng tần (10-Band Parametric Biquad Equalizer)** với 7 preset chuẩn + tùy chỉnh.
//! - **WSOLA Time-Stretch & Pitch / Speed Resampler (`TempoResampler`)**: đổi tốc độ `0.5x–1.75x` giữ nguyên
//!   cao độ, đổi tông Karaoke (`-12..=+12` semitones), hoặc chế độ băng từ/đĩa than (*Nightcore* / *Slowed*).
//! - **Stereo Widener giữ trầm trung tâm (< 160 Hz)** tránh lệch pha dải sub-bass, hỗ trợ cả gộp Mono (`0%`).
//! - **Dattorro Plate Reverb** (J. Dattorro, 1997 — theo kiến trúc của Aeri) với 3 không gian `Room / Hall / Arena`,
//!   chỉ cấp phát bộ nhớ trễ khi bật (`0%` = 0 CPU, 0 RAM).
//! - **Soft Pause / Resume Fade** (~65 ms) và **Soft-knee Brickwall Limiter** chống méo/vỡ tiếng tuyệt đối.

use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// Tần số trung tâm (Hz) của 10 băng tần ISO chuẩn.
pub const EQ_FREQS_HZ: [f32; 10] = [31.25, 62.5, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0];

/// Nhãn hiển thị ngắn gọn cho 10 băng tần.
pub const EQ_BAND_LABELS: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

/// Trả về cấu hình 10 băng tần (dB, `-12..=+12`) cho một tên preset chuẩn.
pub fn eq_preset_bands(name: &str) -> Option<[f32; 10]> {
    match name.trim().to_ascii_lowercase().as_str() {
        "flat" => Some([0.0; 10]),
        "bass" | "bass_boost" => Some([6.5, 5.5, 4.0, 1.8, 0.0, -0.5, 0.0, 0.8, 1.2, 1.5]),
        "vocal" => Some([-2.5, -1.5, -0.5, 1.5, 3.8, 4.5, 3.5, 1.5, 0.0, -1.0]),
        "pop" => Some([-1.0, 1.5, 3.2, 3.8, 2.0, -0.5, -1.0, 1.5, 2.8, 3.0]),
        "rock" => Some([4.5, 3.5, 1.5, -1.5, -2.0, -0.5, 2.2, 3.8, 4.5, 4.5]),
        "acoustic" => Some([3.2, 2.8, 1.8, 0.8, 1.5, 1.8, 2.8, 3.2, 2.8, 1.8]),
        "night" | "late_night" => Some([3.5, 2.5, 0.5, 0.0, 1.2, 2.0, 1.2, -1.0, -2.5, -3.5]),
        _ => None,
    }
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_reverb_room() -> String {
    "hall".to_string()
}

/// Cấu hình chuỗi DSP truyền xuống luồng kết xuất âm thanh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DspConfig {
    pub loudness_norm: bool,
    pub soft_fade: bool,
    pub eq_enabled: bool,
    pub eq_bands_db: [f32; 10],
    #[serde(default)]
    pub reverb_amount: f32,
    #[serde(default = "default_reverb_room")]
    pub reverb_room: String,
    #[serde(default = "default_one_f32")]
    pub stereo_width: f32,
    #[serde(default = "default_one_f32")]
    pub playback_speed: f32,
    #[serde(default)]
    pub pitch_semitones: i8,
    #[serde(default = "default_true")]
    pub keep_pitch: bool,
    #[serde(default = "default_true")]
    pub trim_silence: bool,
    #[serde(default)]
    pub crossfade_secs: u8,
}

impl Default for DspConfig {
    fn default() -> Self {
        Self {
            loudness_norm: true,
            soft_fade: true,
            eq_enabled: true,
            eq_bands_db: [0.0; 10],
            reverb_amount: 0.0,
            reverb_room: default_reverb_room(),
            stereo_width: 1.0,
            playback_speed: 1.0,
            pitch_semitones: 0,
            keep_pitch: true,
            trim_silence: true,
            crossfade_secs: 0,
        }
    }
}

/// Tính hệ số nhân biên độ từ `loudness_db` (dB cao hơn chuẩn `-14 LUFS`).
pub fn loudness_norm_linear_gain(loudness_db: Option<f32>, enabled: bool) -> f32 {
    if !enabled {
        return 1.0;
    }
    let Some(db) = loudness_db.filter(|v| v.is_finite()) else {
        return 1.0;
    };
    let adj_db = (-db).clamp(-12.0, 6.0);
    10.0_f32.powf(adj_db / 20.0)
}

/// Tỉ số tần số cho độ dịch cao độ theo nửa cung (`-12..=+12`).
pub fn semitones_to_ratio(semitones: i8) -> f32 {
    if semitones == 0 {
        1.0
    } else {
        2.0_f32.powf(semitones.clamp(-12, 12) as f32 / 12.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    fn make_band(band_idx: usize, freq_hz: f32, gain_db: f32, sample_rate: f32) -> Self {
        if gain_db.abs() < 0.03 || sample_rate < 8_000.0 || freq_hz >= sample_rate * 0.48 {
            return Self::identity();
        }
        let a = 10.0_f32.powf(gain_db.clamp(-12.0, 12.0) / 40.0);
        let w0 = 2.0 * PI * freq_hz / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();

        let (b0, b1, b2, a0, a1, a2) = if band_idx == 0 {
            let alpha = sin_w0 * 0.5 * 2.0_f32.sqrt();
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        } else if band_idx == 9 {
            let alpha = sin_w0 * 0.5 * 2.0_f32.sqrt();
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        } else {
            let q = std::f32::consts::SQRT_2;
            let alpha = sin_w0 / (2.0 * q);
            (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            )
        };

        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct StereoBiquadState {
    z1_l: f32,
    z2_l: f32,
    z1_r: f32,
    z2_r: f32,
}

impl StereoBiquadState {
    #[inline]
    fn process(&mut self, c: &BiquadCoeffs, l: f32, r: f32) -> (f32, f32) {
        let out_l = c.b0 * l + self.z1_l;
        self.z1_l = c.b1 * l - c.a1 * out_l + self.z2_l;
        self.z2_l = c.b2 * l - c.a2 * out_l;

        let out_r = c.b0 * r + self.z1_r;
        self.z1_r = c.b1 * r - c.a1 * out_r + self.z2_r;
        self.z2_r = c.b2 * r - c.a2 * out_r;

        (out_l, out_r)
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

// ------------------------------------------------------------ Dattorro Plate Reverb (Aeri)

const PLATE_RATE: f64 = 29_761.0;
const DIFFUSERS: [(usize, f32); 4] = [(142, 0.75), (107, 0.75), (379, 0.625), (277, 0.625)];
const HALVES: [[usize; 4]; 2] = [[672, 4453, 1800, 3720], [908, 4217, 2656, 3163]];
const DRIFT: f32 = 12.0;
const DRIFT_HZ: [f32; 2] = [0.53, 0.71];
const TAPS: [[(usize, usize, usize, f32); 7]; 2] = [
    [
        (1, 1, 266, 1.0),
        (1, 1, 2974, 1.0),
        (1, 2, 1913, -1.0),
        (1, 3, 1996, 1.0),
        (0, 1, 1990, -1.0),
        (0, 2, 187, -1.0),
        (0, 3, 1066, -1.0),
    ],
    [
        (0, 1, 353, 1.0),
        (0, 1, 3627, 1.0),
        (0, 2, 1228, -1.0),
        (0, 3, 2673, 1.0),
        (1, 1, 2111, -1.0),
        (1, 2, 335, -1.0),
        (1, 3, 121, -1.0),
    ],
];
const BANDWIDTH: f32 = 0.72;
const WET_LOW_CUT_HZ: f32 = 180.0;
const MAX_PRE_MS: f32 = 38.0;
const NOT_DENORMAL: f32 = 1e-20;
const MAX_REVERB_WET: f32 = 0.58;
const REVERB_DRY_DIP: f32 = 0.22;

#[derive(Clone, Copy, PartialEq)]
struct RoomShape {
    decay: f32,
    damping: f32,
    pre: usize,
    gain: f32,
}

fn room_shape_for(name: &str, rate: f32) -> RoomShape {
    let (decay, damping, pre_ms, gain) = match name {
        "room" => (0.22, 0.45, 8.0, 0.56),
        "arena" | "big_hall" => (0.64, 0.26, MAX_PRE_MS, 0.62),
        _ => (0.45, 0.32, 22.0, 0.60),
    };
    RoomShape {
        decay,
        damping,
        pre: (pre_ms / 1000.0 * rate) as usize,
        gain,
    }
}

struct DelayLine {
    buf: Vec<f32>,
    at: usize,
    len: usize,
}

impl DelayLine {
    fn new(len: usize, spare: usize) -> Self {
        Self {
            buf: vec![0.0; (len + spare + 1).next_power_of_two()],
            at: 0,
            len: len.max(1),
        }
    }

    #[inline]
    fn push(&mut self, v: f32) {
        self.at = self.at.wrapping_sub(1) & (self.buf.len() - 1);
        self.buf[self.at] = v;
    }

    #[inline]
    fn get(&self, n: usize) -> f32 {
        self.buf[(self.at + n) & (self.buf.len() - 1)]
    }

    #[inline]
    fn get_frac(&self, n: f32) -> f32 {
        let i = n as usize;
        let a = self.get(i);
        let b = self.get(i + 1);
        a + (b - a) * (n - i as f32)
    }

    #[inline]
    fn last(&self) -> f32 {
        self.get(self.len - 1)
    }
}

struct AllpassDiffuser {
    line: DelayLine,
    g: f32,
}

impl AllpassDiffuser {
    fn new(len: usize, spare: usize, g: f32) -> Self {
        Self {
            line: DelayLine::new(len, spare),
            g,
        }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let delayed = self.line.last();
        let w = x - self.g * delayed;
        self.line.push(w);
        delayed + self.g * w
    }

    #[inline]
    fn run_drifting(&mut self, x: f32, swing: f32) -> f32 {
        let delayed = self.line.get_frac((self.line.len - 1) as f32 + swing);
        let w = x - self.g * delayed;
        self.line.push(w);
        delayed + self.g * w
    }
}

struct TankHalf {
    drift: AllpassDiffuser,
    first: DelayLine,
    second: AllpassDiffuser,
    last: DelayLine,
    damped: f32,
    phase: f32,
    phase_step: f32,
}

struct DattorroPlate {
    pre: DelayLine,
    band: f32,
    diffusers: [AllpassDiffuser; 4],
    halves: [TankHalf; 2],
    drift: f32,
    taps: [[usize; 7]; 2],
    cut: [(f32, f32); 2],
    cut_a: f32,
}

impl DattorroPlate {
    fn new(rate: f32) -> Self {
        let scale = rate as f64 / PLATE_RATE;
        let len = |n: usize| ((n as f64 * scale).round() as usize).max(1);
        let drift = DRIFT * scale as f32;
        let half = |i: usize| {
            let [a, b, c, d] = HALVES[i];
            TankHalf {
                drift: AllpassDiffuser::new(len(a), (drift * 2.0) as usize + 2, -0.7),
                first: DelayLine::new(len(b), 0),
                second: AllpassDiffuser::new(len(c), 0, 0.5),
                last: DelayLine::new(len(d), 0),
                damped: 0.0,
                phase: i as f32 * 0.25,
                phase_step: DRIFT_HZ[i] / rate,
            }
        };
        Self {
            pre: DelayLine::new((MAX_PRE_MS / 1000.0 * rate) as usize + 2, 0),
            band: 0.0,
            diffusers: DIFFUSERS.map(|(n, g)| AllpassDiffuser::new(len(n), 0, g)),
            halves: [half(0), half(1)],
            drift,
            taps: TAPS.map(|side| side.map(|(_, _, back, _)| (back as f64 * scale) as usize)),
            cut: [(0.0, 0.0); 2],
            cut_a: (-TAU * WET_LOW_CUT_HZ / rate).exp(),
        }
    }

    #[inline]
    fn run(&mut self, input: f32, shape: RoomShape) -> (f32, f32) {
        self.pre.push(input);
        let x = self.pre.get(shape.pre);
        self.band += BANDWIDTH * (x - self.band);
        let x = self.diffusers.iter_mut().fold(self.band, |acc, d| d.run(acc));

        let back = [self.halves[1].last.last() * shape.decay, self.halves[0].last.last() * shape.decay];
        for (h, from) in self.halves.iter_mut().zip(back) {
            h.phase += h.phase_step;
            if h.phase >= 1.0 {
                h.phase -= 1.0;
            }
            let swing = self.drift * (1.0 + (h.phase * TAU).sin());
            let delayed = h.first.last();
            h.first.push(h.drift.run_drifting(x + from, swing));
            h.damped += (1.0 - shape.damping) * (delayed - h.damped);
            h.last.push(h.second.run(h.damped * shape.decay));
        }

        let mut out = [0.0f32; 2];
        for (side, o) in out.iter_mut().enumerate() {
            for (&(half_idx, stage, _, sign), &back_n) in TAPS[side].iter().zip(&self.taps[side]) {
                let h = &self.halves[half_idx];
                let line = match stage {
                    1 => &h.first,
                    2 => &h.second.line,
                    _ => &h.last,
                };
                *o += sign * line.get(back_n);
            }
            let (last_in, last_out) = &mut self.cut[side];
            *last_out = self.cut_a * (*last_out + *o - *last_in) + NOT_DENORMAL;
            *last_in = *o;
            *o = *last_out * shape.gain;
        }
        (out[0], out[1])
    }
}

// ------------------------------------------------------------ Bộ xử lý DSP tổng hợp

pub struct DspProcessor {
    cfg: DspConfig,
    sample_rate: u32,
    coeffs: [BiquadCoeffs; 10],
    states: [StereoBiquadState; 10],
    eq_active: bool,
    cur_norm_gain: f32,
    target_norm_gain: f32,
    track_loudness_db: Option<f32>,
    fade_env: f32,
    fade_target: f32,
    limiter_env: f32,

    // Stereo Widener giữ trầm < 160 Hz ở trung tâm
    cur_width: f32,
    target_width: f32,
    side_lp: f32,
    side_lp_a: f32,

    // Dattorro Plate Reverb
    reverb_mix: f32,
    reverb_target: f32,
    reverb_shape: RoomShape,
    plate: Option<Box<DattorroPlate>>,
}

impl DspProcessor {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000);
        let cfg = DspConfig::default();
        let mut p = Self {
            reverb_shape: room_shape_for(&cfg.reverb_room, sr as f32),
            cfg,
            sample_rate: sr,
            coeffs: [BiquadCoeffs::identity(); 10],
            states: [StereoBiquadState::default(); 10],
            eq_active: false,
            cur_norm_gain: 1.0,
            target_norm_gain: 1.0,
            track_loudness_db: None,
            fade_env: 1.0,
            fade_target: 1.0,
            limiter_env: 1.0,
            cur_width: 1.0,
            target_width: 1.0,
            side_lp: 0.0,
            side_lp_a: 1.0 - (-TAU * 160.0 / sr as f32).exp(),
            reverb_mix: 0.0,
            reverb_target: 0.0,
            plate: None,
        };
        p.rebuild_eq();
        p
    }

    pub fn config(&self) -> &DspConfig {
        &self.cfg
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        if self.sample_rate != sr {
            self.sample_rate = sr;
            self.side_lp_a = 1.0 - (-TAU * 160.0 / sr as f32).exp();
            self.reverb_shape = room_shape_for(&self.cfg.reverb_room, sr as f32);
            if self.plate.is_some() {
                self.plate = Some(Box::new(DattorroPlate::new(sr as f32)));
            }
            self.reset_filters();
            self.rebuild_eq();
        }
    }

    pub fn set_config(&mut self, cfg: DspConfig) {
        let eq_changed = self.cfg.eq_enabled != cfg.eq_enabled || self.cfg.eq_bands_db != cfg.eq_bands_db;
        self.target_width = if cfg.stereo_width.is_finite() {
            cfg.stereo_width.clamp(0.0, 1.8)
        } else {
            1.0
        };
        let rev_amt = if cfg.reverb_amount.is_finite() {
            cfg.reverb_amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.reverb_target = rev_amt * MAX_REVERB_WET;
        if self.reverb_target > 0.0005 {
            self.reverb_shape = room_shape_for(&cfg.reverb_room, self.sample_rate as f32);
            if self.plate.is_none() {
                self.plate = Some(Box::new(DattorroPlate::new(self.sample_rate as f32)));
            }
        }
        self.cfg = cfg;
        self.target_norm_gain = loudness_norm_linear_gain(self.track_loudness_db, self.cfg.loudness_norm);
        if !self.cfg.soft_fade {
            self.fade_env = self.fade_target;
        }
        if eq_changed {
            self.rebuild_eq();
        }
    }

    pub fn set_track_loudness(&mut self, loudness_db: Option<f32>, immediate: bool) {
        self.track_loudness_db = loudness_db;
        self.target_norm_gain = loudness_norm_linear_gain(loudness_db, self.cfg.loudness_norm);
        if immediate {
            self.cur_norm_gain = self.target_norm_gain;
        }
    }

    pub fn begin_fade_in(&mut self) {
        self.fade_target = 1.0;
        if !self.cfg.soft_fade {
            self.fade_env = 1.0;
        }
    }

    pub fn begin_fade_out(&mut self) {
        self.fade_target = 0.0;
        if !self.cfg.soft_fade {
            self.fade_env = 0.0;
        }
    }

    pub fn is_faded_out(&self) -> bool {
        self.fade_target == 0.0 && self.fade_env <= 0.002
    }

    pub fn soft_fade_enabled(&self) -> bool {
        self.cfg.soft_fade
    }

    pub fn reset_filters(&mut self) {
        for s in &mut self.states {
            s.reset();
        }
        self.side_lp = 0.0;
        self.limiter_env = 1.0;
    }

    fn rebuild_eq(&mut self) {
        if !self.cfg.eq_enabled || self.cfg.eq_bands_db.iter().all(|g| g.abs() < 0.03) {
            self.eq_active = false;
            self.coeffs = [BiquadCoeffs::identity(); 10];
            return;
        }
        self.eq_active = true;
        let sr = self.sample_rate as f32;
        for (i, &freq) in EQ_FREQS_HZ.iter().enumerate() {
            self.coeffs[i] = BiquadCoeffs::make_band(i, freq, self.cfg.eq_bands_db[i], sr);
        }
    }

    /// Xử lý một khung mẫu Stereo `(L, R)` kèm mức âm lượng cơ bản `master_gain`.
    #[inline]
    pub fn process_frame(&mut self, mut l: f32, mut r: f32, master_gain: f32) -> (f32, f32) {
        let sr = self.sample_rate as f32;

        // 1. Trượt mượt hệ số chuẩn hóa `-14 LUFS` (~80 ms).
        let norm_step = 1.0 / (0.08 * sr).max(1.0);
        if (self.cur_norm_gain - self.target_norm_gain).abs() <= norm_step {
            self.cur_norm_gain = self.target_norm_gain;
        } else if self.cur_norm_gain < self.target_norm_gain {
            self.cur_norm_gain += norm_step;
        } else {
            self.cur_norm_gain -= norm_step;
        }

        // 2. Đường bao Soft Fade (~65 ms) khi bấm Play / Pause.
        if (self.fade_env - self.fade_target).abs() > 1e-5 {
            let fade_step = 1.0 / (0.065 * sr).max(1.0);
            if self.fade_env < self.fade_target {
                self.fade_env = (self.fade_env + fade_step).min(self.fade_target);
            } else {
                self.fade_env = (self.fade_env - fade_step).max(self.fade_target);
            }
        }

        let pre_gain = self.cur_norm_gain * master_gain * self.fade_env;
        l *= pre_gain;
        r *= pre_gain;

        // 3. Bộ cân bằng 10 băng tần (10-Band Biquad EQ).
        if self.eq_active {
            for i in 0..10 {
                let (nl, nr) = self.states[i].process(&self.coeffs[i], l, r);
                l = nl;
                r = nr;
            }
        }

        // 4. Stereo Widener / Mono Fold giữ nguyên dải trầm < 160 Hz ở giữa.
        let width_step = 1.0 / (0.04 * sr).max(1.0);
        if (self.cur_width - self.target_width).abs() <= width_step {
            self.cur_width = self.target_width;
        } else if self.cur_width < self.target_width {
            self.cur_width += width_step;
        } else {
            self.cur_width -= width_step;
        }
        if (self.cur_width - 1.0).abs() > 0.005 {
            let mid = 0.5 * (l + r);
            let side = 0.5 * (l - r);
            self.side_lp += self.side_lp_a * (side - self.side_lp);
            let side_hi = side - self.side_lp;
            let new_side = if self.cur_width < 1.0 {
                side * self.cur_width
            } else {
                self.side_lp + side_hi * self.cur_width
            };
            l = mid + new_side;
            r = mid - new_side;
        }

        // 5. Dattorro Plate Reverb (`Room / Hall / Arena`) — tự giải phóng khi giảm về 0.
        let rev_step = MAX_REVERB_WET / (0.05 * sr).max(1.0);
        if (self.reverb_mix - self.reverb_target).abs() <= rev_step {
            self.reverb_mix = self.reverb_target;
        } else if self.reverb_mix < self.reverb_target {
            self.reverb_mix += rev_step;
        } else {
            self.reverb_mix -= rev_step;
        }
        if self.reverb_mix > 0.0002 {
            if let Some(ref mut plate) = self.plate {
                let (wl, wr) = plate.run(0.5 * (l + r), self.reverb_shape);
                let dry = 1.0 - (self.reverb_mix / MAX_REVERB_WET) * REVERB_DRY_DIP;
                l = l * dry + wl * self.reverb_mix;
                r = r * dry + wr * self.reverb_mix;
            }
        } else if self.reverb_target == 0.0 && self.plate.is_some() {
            self.plate = None;
        }

        // 6. Soft-knee Peak Limiter ở ngưỡng 0.98 (-0.17 dBFS) chống méo/vỡ tiếng tuyệt đối.
        let peak = l.abs().max(r.abs());
        let ceiling = 0.98_f32;
        let needed_gain = if peak > ceiling { ceiling / peak } else { 1.0 };
        if needed_gain < self.limiter_env {
            let attack = 1.0 - (-1.0 / (0.0005 * sr).max(1.0)).exp();
            self.limiter_env += attack * (needed_gain - self.limiter_env);
        } else {
            let release = 1.0 - (-1.0 / (0.120 * sr).max(1.0)).exp();
            self.limiter_env += release * (needed_gain - self.limiter_env);
        }

        let out_l = (l * self.limiter_env).clamp(-1.0, 1.0);
        let out_r = (r * self.limiter_env).clamp(-1.0, 1.0);
        (out_l, out_r)
    }
}

// ------------------------------------------------------------ WSOLA Speed & Pitch Resampler

/// Bộ co giãn thời gian WSOLA + nội suy Hermite 4 điểm cho phép đổi tốc độ (`0.5x–1.75x`) và
/// đổi tông Karaoke (`-12..=+12` nửa cung) độc lập hoặc gắn liền kiểu băng từ (*Nightcore* / *Slowed*).
pub struct TempoResampler {
    sample_rate: u32,
    speed: f32,
    pitch_semitones: i8,
    keep_pitch: bool,
    stretch_ratio: f64,
    resample_ratio: f64,

    // Bộ đệm đầu vào cho WSOLA
    in_buf: Vec<(f32, f32)>,
    in_cursor: f64,
    win_len: usize,
    hop_len: usize,
    search_radius: usize,
    hann: Vec<f32>,
    ola_tail: Vec<(f32, f32)>,
    natural_next: Option<usize>,

    // Bộ đệm trung gian cho bước Resample
    mid_buf: Vec<(f32, f32)>,
    mid_cursor: f64,
}

impl TempoResampler {
    pub fn new(sample_rate: u32) -> Self {
        let mut t = Self {
            sample_rate: 0,
            speed: 1.0,
            pitch_semitones: 0,
            keep_pitch: true,
            stretch_ratio: 1.0,
            resample_ratio: 1.0,
            in_buf: Vec::with_capacity(16_384),
            in_cursor: 0.0,
            win_len: 960,
            hop_len: 480,
            search_radius: 480,
            hann: Vec::new(),
            ola_tail: Vec::new(),
            natural_next: None,
            mid_buf: Vec::with_capacity(16_384),
            mid_cursor: 0.0,
        };
        t.reconfigure(sample_rate, 1.0, 0, true);
        t
    }

    pub fn reconfigure(&mut self, sample_rate: u32, speed: f32, pitch_semitones: i8, keep_pitch: bool) {
        let sr = sample_rate.max(8_000);
        let sp = if speed.is_finite() { speed.clamp(0.5, 1.75) } else { 1.0 };
        let st = pitch_semitones.clamp(-12, 12);

        if self.sample_rate != sr {
            self.sample_rate = sr;
            let n = ((sr as f64 * 0.020) as usize).max(64) & !1;
            self.win_len = n;
            self.hop_len = n / 2;
            self.search_radius = ((sr as f64 * 0.012) as usize).max(16);
            self.hann = (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect();
            self.reset();
        }

        let was_neutral = self.is_neutral();
        self.speed = sp;
        self.pitch_semitones = st;
        self.keep_pitch = keep_pitch;

        let pitch_r = semitones_to_ratio(st) as f64;
        let res_r = (if keep_pitch { 1.0 } else { sp as f64 }) * pitch_r;
        let res_r = res_r.clamp(0.35, 3.0);
        let str_r = (sp as f64 / res_r).clamp(0.35, 2.5);
        self.resample_ratio = res_r;
        self.stretch_ratio = str_r;

        if self.is_neutral() && !was_neutral {
            self.reset();
        }
    }

    #[inline]
    pub fn is_neutral(&self) -> bool {
        (self.speed - 1.0).abs() < 0.002 && self.pitch_semitones == 0
    }

    #[inline]
    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn reset(&mut self) {
        self.in_buf.clear();
        self.in_cursor = 0.0;
        self.ola_tail.clear();
        self.ola_tail.resize(self.hop_len, (0.0, 0.0));
        self.natural_next = None;
        self.mid_buf.clear();
        self.mid_cursor = 0.0;
    }

    /// Số khung mẫu đầu vào đề xuất cần bơm thêm để tạo ra khoảng `want_out` khung mẫu đầu ra.
    pub fn suggested_input_frames(&self, want_out: usize) -> usize {
        if self.is_neutral() {
            return want_out;
        }
        let eff_in = (want_out as f64 * self.speed as f64).ceil() as usize;
        let min_window = self.win_len + self.search_radius * 2 + 64;
        if self.in_buf.len() < min_window {
            eff_in + (min_window - self.in_buf.len())
        } else {
            eff_in + self.hop_len
        }
    }

    /// Đưa mẫu gốc đã lọc Karaoke Sing vào và sinh mẫu đầu ra ở tốc độ / cao độ đã chọn.
    pub fn process_frames(&mut self, input: &[(f32, f32)], out: &mut Vec<(f32, f32)>) {
        out.clear();
        if self.is_neutral() {
            out.extend_from_slice(input);
            return;
        }

        // Bước 1: WSOLA Time-Stretch (nếu `stretch_ratio != 1.0`).
        if (self.stretch_ratio - 1.0).abs() < 0.002 {
            self.mid_buf.extend_from_slice(input);
        } else {
            self.in_buf.extend_from_slice(input);
            if self.ola_tail.len() != self.hop_len {
                self.ola_tail.resize(self.hop_len, (0.0, 0.0));
            }
            let n = self.win_len;
            let h = self.hop_len;
            let s = self.search_radius;
            let step_in = h as f64 * self.stretch_ratio;

            while (self.in_cursor.round() as usize) + s + n <= self.in_buf.len() {
                let target = self.in_cursor.round() as usize;
                let chosen = match self.natural_next {
                    Some(nat) if nat + h <= self.in_buf.len() => {
                        let lo = target.saturating_sub(s);
                        let hi = (target + s).min(self.in_buf.len() - n);
                        best_wsola_offset(&self.in_buf, nat, lo, hi, h)
                    }
                    _ => target.min(self.in_buf.len() - n),
                };

                for i in 0..h {
                    let w = self.hann[i];
                    let (sl, sr) = self.in_buf[chosen + i];
                    let (tl, tr) = self.ola_tail[i];
                    self.mid_buf.push((tl + sl * w, tr + sr * w));
                }
                for i in 0..h {
                    let w = self.hann[h + i];
                    let (sl, sr) = self.in_buf[chosen + h + i];
                    self.ola_tail[i] = (sl * w, sr * w);
                }

                self.natural_next = Some(chosen + h);
                self.in_cursor += step_in;
            }

            let keep_from = (self.in_cursor.floor() as usize).saturating_sub(s + 8);
            if keep_from >= 4096 && keep_from < self.in_buf.len() {
                self.in_buf.drain(..keep_from);
                self.in_cursor -= keep_from as f64;
                self.natural_next = self.natural_next.and_then(|nat| nat.checked_sub(keep_from));
            }
        }

        // Bước 2: Nội suy Hermite 4 điểm (nếu `resample_ratio != 1.0`).
        if (self.resample_ratio - 1.0).abs() < 0.002 {
            out.append(&mut self.mid_buf);
            self.mid_cursor = 0.0;
            return;
        }

        if self.mid_buf.len() < 4 {
            return;
        }
        if self.mid_cursor < 1.0 {
            self.mid_cursor = 1.0;
        }
        while (self.mid_cursor as usize) + 2 < self.mid_buf.len() {
            let idx = self.mid_cursor as usize;
            let frac = (self.mid_cursor - idx as f64) as f32;
            let p0 = self.mid_buf[idx - 1];
            let p1 = self.mid_buf[idx];
            let p2 = self.mid_buf[idx + 1];
            let p3 = self.mid_buf[idx + 2];
            out.push((hermite4(frac, p0.0, p1.0, p2.0, p3.0), hermite4(frac, p0.1, p1.1, p2.1, p3.1)));
            self.mid_cursor += self.resample_ratio;
        }

        let drain_n = (self.mid_cursor as usize).saturating_sub(1);
        if drain_n >= 2048 && drain_n < self.mid_buf.len() {
            self.mid_buf.drain(..drain_n);
            self.mid_cursor -= drain_n as f64;
        }
    }
}

#[inline]
fn hermite4(frac: f32, y0: f32, y1: f32, y2: f32, y3: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * frac + c2) * frac + c1) * frac + c0
}

/// Tìm độ dịch `lo..=hi` khớp pha nhất với đoạn nối tự nhiên `nat` theo bước thô 4 -> tinh 1.
fn best_wsola_offset(buf: &[(f32, f32)], nat: usize, lo: usize, hi: usize, hop: usize) -> usize {
    if lo >= hi {
        return lo;
    }
    let check_len = hop.min(buf.len().saturating_sub(nat)).min(buf.len().saturating_sub(hi));
    if check_len < 16 {
        return (lo + hi) / 2;
    }

    let corr = |cand: usize, stride: usize| -> f32 {
        let mut dot = 0.0f32;
        let mut i = 0;
        while i < check_len {
            let (al, ar) = buf[nat + i];
            let (bl, br) = buf[cand + i];
            dot += al * bl + ar * br;
            i += stride;
        }
        dot
    };

    let mut best_pos = lo;
    let mut best_score = f32::NEG_INFINITY;
    let mut cand = lo;
    while cand <= hi {
        let sc = corr(cand, 4);
        if sc > best_score {
            best_score = sc;
            best_pos = cand;
        }
        cand += 4;
    }

    let fine_lo = best_pos.saturating_sub(3).max(lo);
    let fine_hi = (best_pos + 3).min(hi);
    for pos in fine_lo..=fine_hi {
        let sc = corr(pos, 2);
        if sc > best_score {
            best_score = sc;
            best_pos = pos;
        }
    }
    best_pos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_normalization_attenuates_loud_tracks_and_boosts_quiet_ones() {
        let g_loud = loudness_norm_linear_gain(Some(6.0), true);
        assert!((g_loud - 0.501_187).abs() < 0.005);
        let g_quiet = loudness_norm_linear_gain(Some(-4.0), true);
        assert!((g_quiet - 1.584_893).abs() < 0.005);
        assert_eq!(loudness_norm_linear_gain(Some(6.0), false), 1.0);
    }

    #[test]
    fn limiter_prevents_clipping_under_heavy_eq_reverb_and_widener() {
        let mut dsp = DspProcessor::new(48_000);
        dsp.set_config(DspConfig {
            loudness_norm: true,
            soft_fade: false,
            eq_enabled: true,
            eq_bands_db: [12.0; 10],
            reverb_amount: 0.65,
            reverb_room: "hall".into(),
            stereo_width: 1.6,
            ..Default::default()
        });
        dsp.set_track_loudness(Some(-6.0), true);

        let mut max_seen = 0.0_f32;
        for n in 0..6_000 {
            let phase = 2.0 * PI * 440.0 * (n as f32) / 48_000.0;
            let s = phase.sin() * 0.9;
            let (ol, or) = dsp.process_frame(s, -s * 0.7, 1.0);
            assert!(ol.is_finite() && or.is_finite());
            max_seen = max_seen.max(ol.abs()).max(or.abs());
        }
        assert!(max_seen <= 1.0 && max_seen > 0.6);
    }

    #[test]
    fn soft_fade_ramps_smoothly_to_silence_and_back() {
        let mut dsp = DspProcessor::new(48_000);
        dsp.begin_fade_out();
        let (first_l, _) = dsp.process_frame(0.8, 0.8, 1.0);
        assert!(first_l > 0.75);
        for _ in 0..4_000 {
            let _ = dsp.process_frame(0.8, 0.8, 1.0);
        }
        assert!(dsp.is_faded_out());
        let (muted_l, _) = dsp.process_frame(0.8, 0.8, 1.0);
        assert!(muted_l.abs() < 0.01);

        dsp.begin_fade_in();
        for _ in 0..4_000 {
            let _ = dsp.process_frame(0.8, 0.8, 1.0);
        }
        let (restored_l, _) = dsp.process_frame(0.8, 0.8, 1.0);
        assert!(restored_l > 0.78);
    }

    #[test]
    fn tempo_resampler_changes_duration_proportionally_for_slowed_and_nightcore() {
        let sr = 48_000u32;
        let input: Vec<(f32, f32)> = (0..48_000)
            .map(|n| {
                let v = (TAU * 440.0 * n as f32 / sr as f32).sin() * 0.5;
                (v, v)
            })
            .collect();

        let mut slowed = TempoResampler::new(sr);
        slowed.reconfigure(sr, 0.80, 0, true);
        let mut out_slow = Vec::new();
        slowed.process_frames(&input, &mut out_slow);
        // 1.0s ở 0.80x -> khoảng ~1.20s mẫu đầu ra (trừ phần cửa sổ giữ lại ở cuối).
        assert!(out_slow.len() > 52_000, "got {}", out_slow.len());

        let mut fast = TempoResampler::new(sr);
        fast.reconfigure(sr, 1.25, 2, false);
        let mut out_fast = Vec::new();
        fast.process_frames(&input, &mut out_fast);
        assert!(out_fast.len() > 34_000 && out_fast.len() < 41_000, "got {}", out_fast.len());
    }
}
