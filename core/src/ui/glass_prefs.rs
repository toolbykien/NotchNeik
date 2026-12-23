//! Các tùy chỉnh của hiệu ứng kính (D133): những gì người dùng có thể thay đổi
//! cho Kính mờ và Kính lỏng trong Cài đặt > Giao diện, phạm vi giá trị, bước
//! chuyển sang `Tuning` để shader vẽ và nhịp độ chụp màn hình (D134). Mỗi loại
//! kính lưu bộ tùy chỉnh riêng; giá trị mặc định vẽ ra đúng hệt như trước khi
//! có phần tùy chỉnh này.

use crate::glass::{Tuning, FROST, LIGHT_TINT, LIQUID};
use crate::settings::Style;
use serde::{Deserialize, Serialize};

/// Sáng hoặc tối: tự động theo nền phía sau, hoặc luôn cố định một kiểu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GlassMode {
    Auto,
    Dark,
    Light,
}

/// Tần suất kính bám theo nội dung phía sau (D134).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fluency {
    Saver,
    Normal,
    High,
    Max,
}

/// Mức tối ưu hóa của bộ làm mờ Gauss trong Direct2D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlurQuality {
    Fast,
    Balanced,
    Best,
}

/// Các tùy chỉnh của một loại kính. Các con số là hệ số hoặc giá trị của
/// `Tuning` (xem [`GlassPrefs::tuning`]), được giới hạn trong [`Range`] tương ứng.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlassPrefs {
    pub mode: GlassMode,
    /// Hệ số nhân lên cả hai độ mờ.
    pub blur: f32,
    /// Mức độ nhìn xuyên qua nền sau: 1 trừ đi mức phủ màu tối thiểu của kính tối.
    pub see_through: f32,
    /// Cường độ thấu kính ở viền; độ nét sát viền tự động theo giá trị này.
    pub lens: f32,
    /// Hệ số cho độ sáng cạnh viền và quầng sáng.
    pub rim: f32,
    /// Độ tách kênh màu ở viền.
    pub dispersion: f32,
    pub saturation: f32,
    /// Hệ số cho bóng đổ.
    pub shadow: f32,
    pub fluency: Fluency,
    pub blur_quality: BlurQuality,
    /// Khi linh vật ngủ, hiệu ứng kính đóng băng (O23).
    pub freeze_in_rest: bool,
}

/// Giá trị hợp lệ của một tùy chỉnh và bước nhảy trên thanh trượt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

impl Range {
    pub fn clamp(self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
    }
}

pub const BLUR: Range = Range {
    min: 0.25,
    max: 3.0,
    step: 0.05,
};
pub const SEE_THROUGH: Range = Range {
    min: 0.40,
    max: 1.0,
    step: 0.02,
};
/// Tối đa 1.15: với `RIM_FOLD_GUARD` bằng 0.85, kính lúp vẫn không làm gập viền.
pub const LENS: Range = Range {
    min: 0.0,
    max: 1.15,
    step: 0.05,
};
pub const RIM: Range = Range {
    min: 0.0,
    max: 2.0,
    step: 0.05,
};
pub const DISPERSION: Range = Range {
    min: 0.0,
    max: 0.08,
    step: 0.005,
};
pub const SATURATION: Range = Range {
    min: 0.5,
    max: 2.2,
    step: 0.05,
};
pub const SHADOW: Range = Range {
    min: 0.0,
    max: 2.0,
    step: 0.05,
};

/// Mức phủ màu tối thiểu của kính sáng cao hơn kính tối bao nhiêu: với Kính
/// lỏng mặc định sẽ cho ra 0.42.
const LIGHT_TINT_EXTRA: f32 = 0.22;

impl GlassPrefs {
    /// Cấu hình mặc định của một loại kính: vẽ ra đúng như trước khi có tùy
    /// chỉnh. Kính lỏng tự động đổi bên (theo yêu cầu của chủ sở hữu); Kính mờ
    /// luôn giữ tối. Kiểu không dùng kính trả về mặc định của Kính lỏng.
    pub fn defaults(style: Style) -> GlassPrefs {
        let (t, mode) = match style {
            Style::Frost => (&FROST, GlassMode::Dark),
            _ => (&LIQUID, GlassMode::Auto),
        };
        GlassPrefs {
            mode,
            blur: 1.0,
            see_through: 1.0 - t.tint.0,
            lens: t.lens,
            rim: 1.0,
            dispersion: t.dispersion,
            saturation: t.saturation,
            shadow: 1.0,
            fluency: Fluency::Normal,
            blur_quality: BlurQuality::Balanced,
            freeze_in_rest: true,
        }
    }

    /// Bộ `Tuning` mà các tùy chỉnh này tạo ra dựa trên cấu hình gốc `base`.
    pub fn tuning(&self, base: &Tuning) -> Tuning {
        Tuning {
            frost: (base.frost.0 * self.blur, base.frost.1 * self.blur),
            lens: self.lens,
            rim_sharp: self.lens.min(1.0),
            dispersion: self.dispersion,
            saturation: self.saturation,
            tint: (1.0 - self.see_through, base.tint.1),
            rim: base.rim * self.rim,
            glow: base.glow * self.rim,
            contrast: base.contrast,
        }
    }

    /// Mức phủ màu tối thiểu hướng về trắng của kính sáng.
    pub fn light_tint_min(&self) -> f32 {
        (1.0 - self.see_through + LIGHT_TINT_EXTRA).clamp(0.0, LIGHT_TINT.1)
    }

    /// Giới hạn từng số trong phạm vi hợp lệ; giá trị không hữu hạn sẽ quay về
    /// mặc định của `style`.
    pub fn clamped(self, style: Style) -> Self {
        let d = Self::defaults(style);
        let fit = |v: f32, r: Range, serie: f32| if v.is_finite() { r.clamp(v) } else { serie };
        Self {
            blur: fit(self.blur, BLUR, d.blur),
            see_through: fit(self.see_through, SEE_THROUGH, d.see_through),
            lens: fit(self.lens, LENS, d.lens),
            rim: fit(self.rim, RIM, d.rim),
            dispersion: fit(self.dispersion, DISPERSION, d.dispersion),
            saturation: fit(self.saturation, SATURATION, d.saturation),
            shadow: fit(self.shadow, SHADOW, d.shadow),
            ..self
        }
    }

    /// Đọc từng trường tùy chỉnh đè lên cấu hình mặc định của `style`: trường
    /// nào không đọc được sẽ giữ mặc định, các trường hợp lệ còn lại được bảo toàn.
    pub fn from_value(v: &serde_json::Value, style: Style) -> Self {
        let mut p = Self::defaults(style);
        let Some(o) = v.as_object() else { return p };
        fn take<T: serde::de::DeserializeOwned>(o: &serde_json::Map<String, serde_json::Value>, key: &str, into: &mut T) {
            if let Some(v) = o.get(key).and_then(|v| serde_json::from_value(v.clone()).ok()) {
                *into = v;
            }
        }
        take(o, "mode", &mut p.mode);
        take(o, "blur", &mut p.blur);
        take(o, "see_through", &mut p.see_through);
        take(o, "lens", &mut p.lens);
        take(o, "rim", &mut p.rim);
        take(o, "dispersion", &mut p.dispersion);
        take(o, "saturation", &mut p.saturation);
        take(o, "shadow", &mut p.shadow);
        take(o, "fluency", &mut p.fluency);
        take(o, "blur_quality", &mut p.blur_quality);
        take(o, "freeze_in_rest", &mut p.freeze_in_rest);
        p
    }
}

/// Giá trị hiển thị trên thanh trượt: phần trăm so với mặc định, hoặc so với
/// giá trị tối đa nếu mặc định bằng 0.
pub fn shown_percent(value: f32, serie: f32, range: Range) -> u32 {
    let of = if serie > 0.0 { serie } else { range.max };
    if of <= 0.0 {
        return 0;
    }
    (value / of * 100.0).round().max(0.0) as u32
}

/// Khoảng thời gian tối thiểu giữa hai lần chụp màn hình, tính bằng ms (D134),
/// tùy theo độ mượt, việc notch đang mở hay di chuyển và tần số quét màn hình
/// (0 nếu không rõ).
pub fn pace_ms(f: Fluency, open_or_moving: bool, refresh_hz: u32) -> u32 {
    match (f, open_or_moving) {
        (Fluency::Saver, false) => 100,
        (Fluency::Saver, true) => 33,
        (Fluency::Normal, false) => 50,
        (Fluency::High, false) => 33,
        (Fluency::Normal | Fluency::High, true) => 16,
        (Fluency::Max, _) => {
            let hz = if refresh_hz == 0 { 60 } else { refresh_hz.clamp(30, 240) };
            1000 / hz
        }
    }
}

/// Bóng đổ nhân với hệ số, có giới hạn trần để không làm bẩn nền phía sau.
pub fn shadow_scaled(alpha: f32, factor: f32) -> f32 {
    (alpha * factor).clamp(0.0, 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::{contrast, rim_offset, thickness, tint_for_contrast, LIGHT_WHITE};

    const GLASSES: [Style; 2] = [Style::Frost, Style::Liquid];

    fn base(style: Style) -> &'static Tuning {
        if style == Style::Frost {
            &FROST
        } else {
            &LIQUID
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn defaults_draw_what_ships_today() {
        for style in GLASSES {
            let b = base(style);
            let t = GlassPrefs::defaults(style).tuning(b);
            let ok = close(t.frost.0, b.frost.0)
                && close(t.frost.1, b.frost.1)
                && close(t.lens, b.lens)
                && close(t.rim_sharp, b.rim_sharp)
                && close(t.dispersion, b.dispersion)
                && close(t.saturation, b.saturation)
                && close(t.tint.0, b.tint.0)
                && close(t.tint.1, b.tint.1)
                && close(t.rim, b.rim)
                && close(t.glow, b.glow)
                && close(t.contrast, b.contrast);
            assert!(ok, "{style:?}: {t:?} so với {b:?}");
        }
    }

    #[test]
    fn default_modes() {
        assert_eq!(GlassPrefs::defaults(Style::Liquid).mode, GlassMode::Auto);
        assert_eq!(GlassPrefs::defaults(Style::Frost).mode, GlassMode::Dark);
        let d = GlassPrefs::defaults(Style::Liquid);
        assert_eq!(d.fluency, Fluency::Normal);
        assert_eq!(d.blur_quality, BlurQuality::Balanced);
        assert!(d.freeze_in_rest);
    }

    #[test]
    fn every_default_sits_inside_its_range() {
        let inside = |v: f32, r: Range| v > r.min && v < r.max;
        for style in GLASSES {
            let d = GlassPrefs::defaults(style);
            assert!(inside(d.blur, BLUR), "{style:?}");
            assert!(inside(d.see_through, SEE_THROUGH), "{style:?}");
            assert!(inside(d.rim, RIM), "{style:?}");
            assert!(inside(d.saturation, SATURATION), "{style:?}");
            assert!(inside(d.shadow, SHADOW), "{style:?}");
        }
        let l = GlassPrefs::defaults(Style::Liquid);
        assert!(inside(l.lens, LENS) && inside(l.dispersion, DISPERSION));
        // Kính mờ không có thấu kính hay cầu vồng: cả hai bắt đầu ở phía trái.
        let f = GlassPrefs::defaults(Style::Frost);
        assert_eq!((f.lens, f.dispersion), (LENS.min, DISPERSION.min));
    }

    #[test]
    fn the_rim_never_folds_at_max_lens() {
        for h in [6.0, 30.0, 140.0, 400.0] {
            let th = thickness(h);
            let mag = th.mag * LENS.max;
            let (mut last, mut d) = (-1.0f32, 0.0f32);
            while d <= th.bevel + 2.0 {
                let sample = d + rim_offset(d, th.bevel, mag);
                assert!(sample > last, "chiều cao {h}: mẫu tại {d} bị lùi lại");
                last = sample;
                d += 0.05;
            }
        }
    }

    /// Mỗi tùy chỉnh số được đặt ở giá trị nhỏ nhất và lớn nhất, từng cái một.
    fn extremes(style: Style) -> Vec<GlassPrefs> {
        let d = GlassPrefs::defaults(style);
        let mut out = Vec::new();
        for r in [BLUR, SEE_THROUGH, LENS, RIM, DISPERSION, SATURATION, SHADOW] {
            for v in [r.min, r.max] {
                let mut p = d;
                match r {
                    _ if r == BLUR => p.blur = v,
                    _ if r == SEE_THROUGH => p.see_through = v,
                    _ if r == LENS => p.lens = v,
                    _ if r == RIM => p.rim = v,
                    _ if r == DISPERSION => p.dispersion = v,
                    _ if r == SATURATION => p.saturation = v,
                    _ => p.shadow = v,
                }
                out.push(p);
            }
        }
        out
    }

    /// Vật liệu đúng như cách shader xử lý: làm rực màu theo độ bão hòa.
    fn material(c: [f32; 3], saturation: f32) -> [f32; 3] {
        let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        c.map(|v| (l + (v - l) * saturation).clamp(0.0, 1.0))
    }

    fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }

    const BACKDROPS: [[f32; 3]; 3] = [[1.0; 3], [0.0; 3], [0.5; 3]];

    #[test]
    fn white_ink_reads_at_every_extreme() {
        let (white, black) = ([1.0; 3], [0.0; 3]);
        for style in GLASSES {
            for p in extremes(style) {
                let t = p.tuning(base(style));
                for c in BACKDROPS {
                    let m = material(c, t.saturation);
                    let k = tint_for_contrast(m, white, black, t.tint.0, t.tint.1, t.contrast);
                    assert!(contrast(mix(m, black, k), white) >= 4.5, "{style:?} {p:?} trên {c:?}");
                }
            }
        }
    }

    #[test]
    fn dark_ink_reads_at_every_extreme() {
        let ink = crate::look::LIGHT.ink;
        let ink = [ink.r, ink.g, ink.b];
        let pale = [LIGHT_WHITE; 3];
        for style in GLASSES {
            for p in extremes(style) {
                let t = p.tuning(base(style));
                for c in BACKDROPS {
                    let m = material(c, t.saturation);
                    let k = tint_for_contrast(m, ink, pale, p.light_tint_min(), LIGHT_TINT.1, t.contrast);
                    assert!(contrast(mix(m, pale, k), ink) >= 4.5, "{style:?} {p:?} trên {c:?}");
                }
            }
        }
    }

    #[test]
    fn pace_table() {
        assert_eq!(pace_ms(Fluency::Saver, false, 60), 100);
        assert_eq!(pace_ms(Fluency::Saver, true, 60), 33);
        assert_eq!(pace_ms(Fluency::Normal, false, 60), 50);
        assert_eq!(pace_ms(Fluency::Normal, true, 60), 16);
        assert_eq!(pace_ms(Fluency::High, false, 60), 33);
        assert_eq!(pace_ms(Fluency::High, true, 60), 16);
        assert_eq!(pace_ms(Fluency::Max, false, 144), 6);
        assert_eq!(pace_ms(Fluency::Max, true, 144), 6);
        assert_eq!(pace_ms(Fluency::Max, false, 0), 16, "không rõ tần số quét, mặc định 60 Hz");
        assert_eq!(pace_ms(Fluency::Max, false, 500), 4, "giới hạn tối đa 240 Hz");
    }

    #[test]
    fn percent_shown() {
        assert_eq!(shown_percent(1.0, 1.0, BLUR), 100);
        assert_eq!(shown_percent(0.5, 1.0, BLUR), 50);
        assert_eq!(shown_percent(0.0, 0.0, LENS), 0);
        assert_eq!(shown_percent(LENS.max, 0.0, LENS), 100);
    }

    #[test]
    fn the_light_tint_starts_at_042() {
        let l = GlassPrefs::defaults(Style::Liquid);
        assert!((l.light_tint_min() - LIGHT_TINT.0).abs() < 1e-6);
        let mut opaque = l;
        opaque.see_through = SEE_THROUGH.min;
        assert!(opaque.light_tint_min() <= LIGHT_TINT.1);
    }

    #[test]
    fn shadows_scale_with_a_cap() {
        assert_eq!(shadow_scaled(0.2, 1.0), 0.2);
        assert_eq!(shadow_scaled(0.2, 0.0), 0.0);
        assert_eq!(shadow_scaled(0.3, 2.0), 0.6);
        assert_eq!(shadow_scaled(0.5, 2.0), 0.6);
    }

    #[test]
    fn clamping_cuts_and_heals() {
        let mut p = GlassPrefs::defaults(Style::Liquid);
        p.blur = 99.0;
        p.rim = f32::NAN;
        p.lens = -3.0;
        let c = p.clamped(Style::Liquid);
        assert_eq!(c.blur, BLUR.max);
        assert_eq!(c.rim, 1.0, "giá trị không phải số sẽ quay về mặc định");
        assert_eq!(c.lens, LENS.min);
    }

    #[test]
    fn reading_keeps_what_it_understands() {
        let v = serde_json::json!({"blur": "mucho", "rim": 1.5, "mode": "Nope", "fluency": "High"});
        let p = GlassPrefs::from_value(&v, Style::Liquid);
        let d = GlassPrefs::defaults(Style::Liquid);
        assert_eq!(p.rim, 1.5);
        assert_eq!(p.blur, d.blur);
        assert_eq!(p.mode, d.mode);
        assert_eq!(p.fluency, Fluency::High);
        // Dữ liệu đầu vào thậm chí không phải object: dùng mặc định.
        assert_eq!(
            GlassPrefs::from_value(&serde_json::json!(7), Style::Frost),
            GlassPrefs::defaults(Style::Frost)
        );
    }
}
