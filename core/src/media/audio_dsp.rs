//! Chuỗi xử lý tín hiệu âm thanh số (DSP) thời gian thực thuần Rust cho `WasapiPlayer`:
//! - Chuẩn hóa âm lượng về chuẩn **`-14 LUFS`** dựa trên `loudness_db` (trượt mượt giữa hai bài nối tiếp).
//! - **Bộ cân bằng 10 băng tần (10-Band Parametric Biquad Equalizer)** với 7 preset chuẩn + tùy chỉnh.
//! - **Soft Pause / Resume Fade** (~65 ms) chống tiếng "tách" khi bấm Tạm dừng / Phát tiếp hoặc chuyển bài.
//! - **Soft-knee Brickwall Limiter** bảo vệ không bao giờ méo/vỡ tiếng (`clip`) khi tăng EQ hoặc nâng bài hát nhỏ.

use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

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

/// Cấu hình chuỗi DSP truyền xuống luồng kết xuất âm thanh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DspConfig {
    pub loudness_norm: bool,
    pub soft_fade: bool,
    pub eq_enabled: bool,
    pub eq_bands_db: [f32; 10],
}

impl Default for DspConfig {
    fn default() -> Self {
        Self {
            loudness_norm: true,
            soft_fade: true,
            eq_enabled: true,
            eq_bands_db: [0.0; 10],
        }
    }
}

/// Tính hệ số nhân biên độ từ `loudness_db` (dB cao hơn chuẩn `-14 LUFS`).
/// Kẹp trong khoảng `[-9 dB, +6 dB]` để không đẩy nhiễu nền quá lớn ở bản thu quá nhỏ.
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

    /// Bộ lọc Peaking / Low-shelf / High-shelf theo công thức Audio EQ Cookbook của Robert Bristow-Johnson.
    fn make_band(band_idx: usize, freq_hz: f32, gain_db: f32, sample_rate: f32) -> Self {
        if gain_db.abs() < 0.03 || sample_rate < 8_000.0 || freq_hz >= sample_rate * 0.48 {
            return Self::identity();
        }
        let a = 10.0_f32.powf(gain_db.clamp(-12.0, 12.0) / 40.0);
        let w0 = 2.0 * PI * freq_hz / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();

        let (b0, b1, b2, a0, a1, a2) = if band_idx == 0 {
            // Low-shelf (S = 1.0)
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
            // High-shelf (S = 1.0)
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
            // Peaking EQ (Q = sqrt(2) ≈ 1.414 cho băng thông 1 octave)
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
        // Direct Form II Transposed — ổn định số học cao với f32.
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

/// Bộ xử lý DSP giữ trạng thái bộ lọc, bộ giới hạn đỉnh (limiter) và đường bao fade mượt.
pub struct DspProcessor {
    cfg: DspConfig,
    sample_rate: u32,
    coeffs: [BiquadCoeffs; 10],
    states: [StereoBiquadState; 10],
    eq_active: bool,
    /// Hệ số chuẩn hóa hiện tại và mục tiêu (để trượt êm khi chuyển bài Gapless).
    cur_norm_gain: f32,
    target_norm_gain: f32,
    track_loudness_db: Option<f32>,
    /// Đường bao Soft Fade `0.0..=1.0` cho Play / Pause.
    fade_env: f32,
    fade_target: f32,
    /// Độ khuếch đại tức thời của Soft-knee Peak Limiter (`<= 1.0`).
    limiter_env: f32,
}

impl DspProcessor {
    pub fn new(sample_rate: u32) -> Self {
        let mut p = Self {
            cfg: DspConfig::default(),
            sample_rate: sample_rate.max(8_000),
            coeffs: [BiquadCoeffs::identity(); 10],
            states: [StereoBiquadState::default(); 10],
            eq_active: false,
            cur_norm_gain: 1.0,
            target_norm_gain: 1.0,
            track_loudness_db: None,
            fade_env: 1.0,
            fade_target: 1.0,
            limiter_env: 1.0,
        };
        p.rebuild_eq();
        p
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        if self.sample_rate != sr {
            self.sample_rate = sr;
            self.reset_filters();
            self.rebuild_eq();
        }
    }

    pub fn set_config(&mut self, cfg: DspConfig) {
        let eq_changed = self.cfg.eq_enabled != cfg.eq_enabled || self.cfg.eq_bands_db != cfg.eq_bands_db;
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

        // 1. Trượt mượt hệ số chuẩn hóa `-14 LUFS` (~80 ms hằng số thời gian).
        let norm_step = 1.0 / (0.08 * sr).max(1.0);
        if (self.cur_norm_gain - self.target_norm_gain).abs() <= norm_step {
            self.cur_norm_gain = self.target_norm_gain;
        } else if self.cur_norm_gain < self.target_norm_gain {
            self.cur_norm_gain += norm_step;
        } else {
            self.cur_norm_gain -= norm_step;
        }

        // 2. Đường bao Soft Fade (~65 ms tuyến tính mượt) khi bấm Play / Pause.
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

        // 4. Soft-knee Peak Limiter ở ngưỡng 0.98 (-0.17 dBFS) chống méo/vỡ tiếng tuyệt đối.
        let peak = l.abs().max(r.abs());
        let ceiling = 0.98_f32;
        let needed_gain = if peak > ceiling { ceiling / peak } else { 1.0 };
        if needed_gain < self.limiter_env {
            // Attack cực nhanh (~0.5 ms) để bắt đỉnh tức thì.
            let attack = 1.0 - (-1.0 / (0.0005 * sr).max(1.0)).exp();
            self.limiter_env += attack * (needed_gain - self.limiter_env);
        } else {
            // Release êm (~120 ms) để không bơm tiếng.
            let release = 1.0 - (-1.0 / (0.120 * sr).max(1.0)).exp();
            self.limiter_env += release * (needed_gain - self.limiter_env);
        }

        let out_l = (l * self.limiter_env).clamp(-1.0, 1.0);
        let out_r = (r * self.limiter_env).clamp(-1.0, 1.0);
        (out_l, out_r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_normalization_attenuates_loud_tracks_and_boosts_quiet_ones() {
        // Bài to hơn chuẩn +6 dB -> giảm biên độ một nửa (~0.501)
        let g_loud = loudness_norm_linear_gain(Some(6.0), true);
        assert!((g_loud - 0.501_187).abs() < 0.005);
        // Bài nhỏ hơn chuẩn -4 dB -> tăng lên ~1.585x
        let g_quiet = loudness_norm_linear_gain(Some(-4.0), true);
        assert!((g_quiet - 1.584_893).abs() < 0.005);
        // Khi tắt normalize -> luôn bằng 1.0
        assert_eq!(loudness_norm_linear_gain(Some(6.0), false), 1.0);
    }

    #[test]
    fn limiter_prevents_clipping_under_heavy_eq_boost() {
        let mut dsp = DspProcessor::new(48_000);
        dsp.set_config(DspConfig {
            loudness_norm: true,
            soft_fade: false,
            eq_enabled: true,
            eq_bands_db: [12.0; 10],
        });
        dsp.set_track_loudness(Some(-6.0), true);

        let mut max_seen = 0.0_f32;
        for n in 0..4_800 {
            let phase = 2.0 * PI * 440.0 * (n as f32) / 48_000.0;
            let s = phase.sin() * 0.9;
            let (ol, or) = dsp.process_frame(s, s, 1.0);
            assert!(ol.is_finite() && or.is_finite());
            max_seen = max_seen.max(ol.abs()).max(or.abs());
        }
        assert!(max_seen <= 1.0 && max_seen > 0.7);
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
}
