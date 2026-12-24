//! Phép tính cho hiệu ứng kính (kiểu Kính mờ và Kính lỏng, D113), tách riêng
//! khỏi Windows để kiểm thử tại đây.
//!
//! Kính lỏng không chỉ làm mờ ánh sáng mà còn bẻ cong nó: viền lồi phóng đại
//! phần bên dưới như một thấu kính, vật liệu càng dày khi hình dạng càng lớn,
//! và lớp phủ màu chỉ làm tối vừa đủ để chữ vẫn đọc được. Kính mờ là cùng
//! chất liệu kính đó nhưng mờ hơn, không có hiệu ứng kính lúp hay tán sắc và
//! hơi tối hơn một chút. Bộ dựng hình (`app/src/glass.rs`) và shader của nó
//! (`app/res/glass.hlsl`) dùng các thông số và công thức từ đây; app truyền cho
//! chúng dữ liệu thu được từ ảnh chụp màn hình.
//!
//! NotchNeik không chuyển kính sang sáng theo nền phía sau: nó luôn tối với
//! chữ trắng.

use crate::geom::lerp;
use crate::settings::Style;

/// Số mũ của biên dạng viền: hiệu ứng kính lúp dịch một điểm cách viền `d`
/// một đoạn `mag * (1 - d / bevel)^RIM_POWER` vào phía tâm.
pub const RIM_POWER: f32 = 1.5;
/// `mag * RIM_POWER / bevel` luôn nhỏ hơn 1, nhờ vậy vị trí lấy mẫu
/// `d + offset(d)` tiếp tục đi vào trong khi `d` tăng: viền phóng đại phần
/// bên dưới và không bao giờ gập ngược lên chính nó.
pub const RIM_FOLD_GUARD: f32 = 0.85;

/// Chiều cao (DIPs) tại đó kính mỏng nhất (notch đóng) và dày nhất (một trang
/// đang mở).
const THIN_H: f32 = 30.0;
const THICK_H: f32 = 140.0;

/// Độ dày dặn của lớp kính ở một kích thước nhất định. Độ dài tính bằng DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thickness {
    /// 0 khi notch đóng, 1 khi mở một trang.
    pub t: f32,
    /// Bề rộng của dải viền cong.
    pub bevel: f32,
    /// Mức độ điểm ảnh ngoài cùng của viền nhìn vào phía trong.
    pub mag: f32,
    /// Độ vươn của bóng đổ dưới notch và mức độ rủ xuống. Cả hai nằm gọn
    /// trong vùng biên nhận nhấp chuột của notch (12 DIPs), phần cửa sổ được
    /// vẽ lại xung quanh sau mỗi khung hình.
    pub shadow_reach: f32,
    pub shadow_drop: f32,
}

/// Kính càng lớn thì càng dày: viền rộng hơn, độ cong lớn hơn, bóng đổ sâu hơn.
pub fn thickness(height: f32) -> Thickness {
    let t = ((height - THIN_H) / (THICK_H - THIN_H)).clamp(0.0, 1.0);
    let bevel = lerp(8.0, 20.0, t);
    Thickness {
        t,
        bevel,
        mag: RIM_FOLD_GUARD * bevel / RIM_POWER,
        shadow_reach: lerp(4.0, 6.5, t),
        shadow_drop: lerp(1.5, 2.5, t),
    }
}

/// Mức độ hiệu ứng kính lúp kéo một điểm cách viền `d` vào phía tâm.
pub fn rim_offset(d: f32, bevel: f32, mag: f32) -> f32 {
    if d >= bevel || bevel <= 0.0 {
        return 0.0;
    }
    mag * (1.0 - d.max(0.0) / bevel).powf(RIM_POWER)
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Độ chói tương đối theo WCAG của một màu sRGB (các thành phần từ 0 đến 1).
pub fn rel_luminance(c: [f32; 3]) -> f32 {
    0.2126 * to_linear(c[0]) + 0.7152 * to_linear(c[1]) + 0.0722 * to_linear(c[2])
}

/// Độ tương phản theo WCAG, từ 1 đến 21.
pub fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (la, lb) = (rel_luminance(a), rel_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}

/// Tỉ lệ pha màu nhỏ nhất, trong khoảng `min` đến `max`, của màu `toward`
/// trộn vào màu `material` của kính để màu chữ `ink` đạt độ tương phản ít nhất
/// là `target`: giữ hiển thị tối đa nền phía sau trong khi vẫn đọc được chữ.
/// Trả về `max` nếu ngay cả `max` cũng chưa đủ.
pub fn tint_for_contrast(material: [f32; 3], ink: [f32; 3], toward: [f32; 3], min: f32, max: f32, target: f32) -> f32 {
    let ok = |t: f32| contrast(mix3(material, toward, t), ink) >= target;
    if ok(min) {
        return min;
    }
    if !ok(max) {
        return max;
    }
    let (mut lo, mut hi) = (min, max);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if ok(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// Những gì lớp kính nhìn thấy bên dưới: màu trung bình (sRGB, từ 0 đến 1),
/// độ chói của nó, mức độ rối mắt (bước nhảy độ sáng trung bình giữa các điểm
/// lân cận) và màu trung vị (theo từng kênh), thứ mà một vài điểm sáng hoặc tối
/// không làm lệch như trung bình cộng.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Backdrop {
    pub mean: [f32; 3],
    pub lum: f32,
    pub busy: f32,
    pub median: [f32; 3],
    /// Màu sáng (phân vị thứ 85 theo kênh): khi nền phía sau nửa sáng nửa tối,
    /// chữ vẫn phải đọc được trên phần sáng.
    pub bright: [f32; 3],
    /// Màu tối (phân vị thứ 15 theo kênh): với kính sáng và chữ tối, chữ vẫn
    /// phải đọc được trên phần tối (D133).
    pub dark: [f32; 3],
}

/// Có cần tải bản sao lên GPU hay không: lần đầu tiên, mỗi lần có bản sao mới
/// (`generation` khác với bản đã tải) và sau khi GPU bị mất ngữ cảnh.
pub fn needs_upload(generation: u64, uploaded: Option<u64>, has_copy: bool) -> bool {
    !has_copy || uploaded != Some(generation)
}

/// Độ tương phản mục tiêu của lớp phủ màu: mức 4.5:1 tiêu chuẩn cho chữ cộng
/// thêm một khoảng dự phòng cho những gì kính mờ và viền làm biến đổi màu sau đó.
pub const TEXT_CONTRAST: f32 = 4.8;

/// Lấy mẫu ảnh BGRA (`stride` byte mỗi hàng) bên trong `rect` (tính theo điểm
/// ảnh; bao gồm cạnh trái và trên, không gồm phải và dưới), mỗi `step` điểm ảnh.
pub fn sample_backdrop(px: &[u8], stride: usize, rect: (i32, i32, i32, i32), step: usize) -> Option<Backdrop> {
    if stride < 4 {
        return None;
    }
    // Chỉ lấy phần nằm trong ảnh (hình chữ nhật có thể vượt ra ngoài nếu cửa sổ
    // vừa phóng to mà bản chụp kế tiếp chưa kịp tới).
    let (w, h) = ((stride / 4) as i32, (px.len() / stride) as i32);
    let (x0, y0, x1, y1) = (rect.0.max(0), rect.1.max(0), rect.2.min(w), rect.3.min(h));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let step = step.max(1);
    let at = |x: i32, y: i32| -> Option<[f32; 3]> {
        let o = y as usize * stride + x as usize * 4;
        px.get(o..o + 3)
            .map(|p| [p[2] as f32 / 255.0, p[1] as f32 / 255.0, p[0] as f32 / 255.0])
    };
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let (mut sum, mut n, mut steps, mut ns) = ([0.0f32; 3], 0u32, 0.0f32, 0u32);
    // Đếm số lần xuất hiện của mỗi giá trị 8-bit trên từng kênh để tính trung vị.
    let mut tally = [[0u32; 256]; 3];
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            if let Some(c) = at(x, y) {
                for i in 0..3 {
                    sum[i] += c[i];
                    tally[i][(c[i] * 255.0).round() as usize] += 1;
                }
                n += 1;
                if let Some(r) = at(x + step as i32, y).filter(|_| x + (step as i32) < x1) {
                    steps += (luma(r) - luma(c)).abs();
                    ns += 1;
                }
                if let Some(d) = at(x, y + step as i32).filter(|_| y + (step as i32) < y1) {
                    steps += (luma(d) - luma(c)).abs();
                    ns += 1;
                }
            }
            x += step as i32;
        }
        y += step as i32;
    }
    if n == 0 {
        return None;
    }
    let mean = sum.map(|v| v / n as f32);
    // Giá trị ở mỗi kênh mà phần tỉ lệ `q` nằm bên dưới nó.
    let percentile = |q: f32| {
        tally.map(|t| {
            let (want, mut seen) = (((n as f32 * q).ceil() as u32).max(1), 0u32);
            t.iter()
                .position(|&k| {
                    seen += k;
                    seen >= want
                })
                .unwrap_or(0) as f32
                / 255.0
        })
    };
    let median = percentile(0.5);
    let bright = percentile(0.85);
    let dark = percentile(0.15);
    Some(Backdrop {
        mean,
        lum: luma(mean),
        busy: if ns > 0 { steps / ns as f32 } else { 0.0 },
        median,
        bright,
        dark,
    })
}

/// Bóng đổ nhẹ hơn trên nền phẳng và sâu hơn trên nền rối mắt (chữ, ảnh),
/// giúp lớp kính luôn tách bạch khỏi phần phía sau.
pub fn shadow_alpha(busy: f32, thick: f32) -> f32 {
    (0.10 + 0.06 * thick + 1.0 * busy).clamp(0.10, 0.30)
}

// ---------------------------------------------------------------- hai chất liệu kính của NotchNeik

/// Đặc tính của từng loại kính (thông số riêng của NotchNeik, D113).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// Độ mờ nhẹ và mạnh (độ lệch chuẩn tính theo DIPs), trộn theo độ dày kính.
    pub frost: (f32, f32),
    /// Cường độ thấu kính ở viền (0: không phóng đại).
    pub lens: f32,
    /// Mức độ sắc nét của nền phía sau ngay sát viền (0: mờ đồng đều trên toàn
    /// bộ bề mặt kính).
    pub rim_sharp: f32,
    /// Độ tách kênh màu ở viền (hiệu ứng cầu vồng của thấu kính).
    pub dispersion: f32,
    /// Mức độ làm rực màu (1: giữ nguyên).
    pub saturation: f32,
    /// Phủ màu về phía đen: ngưỡng tối thiểu và tối đa được chọn theo độ tương phản.
    pub tint: (f32, f32),
    /// Độ sáng cạnh viền và quầng sáng ngay bên trong viền.
    pub rim: f32,
    pub glow: f32,
    /// Độ tương phản mục tiêu của lớp phủ màu với chữ trắng; không bao giờ
    /// thấp hơn mức 4.5:1 cho chữ.
    pub contrast: f32,
}

/// Kính mờ: nền phía sau rất mờ và tối, giống menu Start của Windows 11;
/// không có kính lúp, không tán sắc và đường viền tinh tế.
pub const FROST: Tuning = Tuning {
    frost: (12.0, 18.0),
    lens: 0.0,
    rim_sharp: 0.0,
    dispersion: 0.0,
    saturation: 1.25,
    tint: (0.36, 0.86),
    rim: 0.48,
    glow: 0.06,
    contrast: TEXT_CONTRAST,
};

/// Kính lỏng: mờ nhẹ, có thấu kính ở viền, cạnh sáng rõ và màu sắc rực hơn một chút.
pub const LIQUID: Tuning = Tuning {
    frost: (1.8, 5.5),
    lens: 1.0,
    rim_sharp: 1.0,
    dispersion: 0.032,
    saturation: 1.65,
    tint: (0.20, 0.85),
    rim: 0.95,
    glow: 0.16,
    // Vừa đủ biên độ trên mức 4.5:1: sáng hơn và rực màu hơn, đúng như bản phác thảo.
    contrast: 4.55,
};

// ---------------------------------------------------------------- kính sáng (D133)

/// Màu trắng mà kính sáng hướng tới khi pha màu.
pub const LIGHT_WHITE: f32 = 0.985;
/// Mức phủ trắng của kính sáng: giá trị tối thiểu và tối đa mặc định.
pub const LIGHT_TINT: (f32, f32) = (0.42, 0.88);
/// Chuyển sang sáng khi độ chói nền vượt ngưỡng này và quay lại tối khi xuống
/// dưới ngưỡng kia; nằm giữa hai ngưỡng thì giữ nguyên.
pub const FLIP_TO_LIGHT: f32 = 0.62;
pub const FLIP_TO_DARK: f32 = 0.45;
/// Thời gian giao cắt phải duy trì (giây).
pub const FLIP_HOLD: f64 = 0.25;

/// Kính chuyển đổi giữa sáng và tối theo nền phía sau, có vùng trễ (dead-band)
/// và khoảng chờ ngắn để một khung hình sáng thoáng qua không làm nhấp nháy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flip {
    pub light: bool,
    /// Thời điểm lần đầu vượt sang phía bên kia (giây), nếu có.
    pending_since: Option<f64>,
}

impl Flip {
    pub fn new(light: bool) -> Self {
        Self {
            light,
            pending_since: None,
        }
    }

    /// Cập nhật theo độ chói trung bình của nền tại `now`; trả về true nếu đã đổi.
    pub fn update(&mut self, lum: f32, now: f64) -> bool {
        let wants = if self.light { lum >= FLIP_TO_DARK } else { lum > FLIP_TO_LIGHT };
        if wants == self.light {
            self.pending_since = None;
            return false;
        }
        match self.pending_since {
            None => {
                self.pending_since = Some(now);
                false
            }
            Some(t0) if now - t0 >= FLIP_HOLD => {
                self.light = wants;
                self.pending_since = None;
                true
            }
            Some(_) => false,
        }
    }

    /// Thời điểm hết hạn chờ chuyển trạng thái, nếu đang chờ: cần thêm một
    /// khung hình vào lúc đó để hoàn tất.
    pub fn pending_until(&self) -> Option<f64> {
        self.pending_since.map(|t| t + FLIP_HOLD)
    }

    /// Nhảy thẳng sang trạng thái khớp với nền phía sau (khung hình đầu tiên,
    /// khi đổi chế độ, hoặc khi thoát trạng thái nghỉ).
    pub fn settle(&mut self, lum: f32) {
        self.light = lum > (FLIP_TO_LIGHT + FLIP_TO_DARK) / 2.0;
        self.pending_since = None;
    }
}

/// Hướng nguồn sáng phản chiếu trên cạnh viền (từ trên bên trái).
pub const LIGHT_DIR: (f32, f32) = (-0.5, -0.866);

/// Thông số kính của một kiểu hiển thị, nếu kiểu đó có dùng kính.
pub fn tuning_for(style: Style) -> Option<&'static Tuning> {
    match style {
        Style::Frost => Some(&FROST),
        Style::Liquid => Some(&LIQUID),
        Style::Classic | Style::Smoke | Style::Light => None,
    }
}

/// Kính (và theo đó là bản chụp màn hình) có cần chạy hay không: khi chọn
/// Kính mờ hoặc Kính lỏng, notch đang hiển thị (spec 7.4) và được ẩn khỏi ảnh
/// chụp màn hình (`hidden_in_capture`, tùy chọn của người dùng; nếu không bản
/// chụp sẽ nhìn thấy chính notch, D118). Thiếu bất kỳ điều kiện nào thì tắt:
/// kiểu hiển thị sẽ vẽ như Kính khói.
pub fn glass_wanted(style: Style, notch_visible: bool, hidden_in_capture: bool) -> bool {
    notch_visible && hidden_in_capture && tuning_for(style).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rim_magnifies_and_never_folds() {
        for h in [6.0, 30.0, 60.0, 100.0, 140.0, 400.0] {
            let th = thickness(h);
            let mut last = -1.0f32;
            let mut d = 0.0f32;
            while d <= th.bevel + 2.0 {
                let sample = d + rim_offset(d, th.bevel, th.mag);
                assert!(sample > last, "chiều cao {h}: mẫu tại {d} bị lùi lại ({sample} <= {last})");
                last = sample;
                d += 0.05;
            }
            // Điểm ảnh ngoài cùng nhìn vào sâu nhất; qua khỏi phần vát không còn dịch chuyển.
            assert!((rim_offset(0.0, th.bevel, th.mag) - th.mag).abs() < 1e-5);
            assert_eq!(rim_offset(th.bevel, th.bevel, th.mag), 0.0);
        }
    }

    #[test]
    fn bigger_glass_is_thicker() {
        let closed = thickness(30.0);
        let page = thickness(160.0);
        assert_eq!(closed.t, 0.0);
        assert_eq!(page.t, 1.0);
        assert!(page.bevel > closed.bevel && page.mag > closed.mag);
        assert!(page.shadow_reach > closed.shadow_reach && page.shadow_drop > closed.shadow_drop);
        let mid = thickness(85.0);
        assert!(mid.bevel > closed.bevel && mid.bevel < page.bevel);
        // Bóng đổ nằm gọn trong vùng biên nhận nhấp chuột (12 DIPs) được vẽ lại.
        assert!(page.shadow_reach + page.shadow_drop < 12.0);
    }

    #[test]
    fn contrast_matches_wcag() {
        assert!((contrast([1.0; 3], [0.0; 3]) - 21.0).abs() < 0.01);
        assert!((contrast([0.5; 3], [0.5; 3]) - 1.0).abs() < 1e-5);
        // #767676 trên nền trắng là tỉ lệ 4.54:1 kinh điển.
        let g = 0x76 as f32 / 255.0;
        assert!((contrast([g; 3], [1.0; 3]) - 4.54).abs() < 0.02);
    }

    #[test]
    fn tint_stops_where_text_becomes_readable() {
        let white = [1.0; 3];
        let black = [0.0; 3];
        // Chữ trắng trên nền cam nhạt đòi hỏi lớp phủ màu thực sự.
        let orange = [0.98, 0.70, 0.45];
        let t = tint_for_contrast(orange, white, black, 0.30, 0.9, 4.5);
        assert!(t > 0.30 && t < 0.9, "{t}");
        assert!(contrast(mix3(orange, black, t), white) >= 4.5);
        // ...và vừa khít mức đó: bớt một chút là không đạt.
        assert!(contrast(mix3(orange, black, t - 0.02), white) < 4.5);
        // Trên nền tối thì chỉ cần mức tối thiểu là đã đọc được.
        assert_eq!(tint_for_contrast([0.10, 0.10, 0.12], white, black, 0.30, 0.9, 4.5), 0.30);
        // Mục tiêu bất khả thi trả về mức tối đa.
        assert_eq!(tint_for_contrast([0.5; 3], [0.5; 3], black, 0.3, 0.6, 4.5), 0.6);
    }

    #[test]
    fn white_ink_reads_on_both_glasses_over_white() {
        // Trường hợp tệ nhất phía sau kính tối: màu trắng tinh.
        for tuning in [&FROST, &LIQUID] {
            let t = tint_for_contrast([1.0; 3], [1.0; 3], [0.0; 3], tuning.tint.0, tuning.tint.1, tuning.contrast);
            assert!(contrast(mix3([1.0; 3], [0.0; 3], t), [1.0; 3]) >= 4.5, "{tuning:?}");
        }
    }

    #[test]
    fn backdrop_sampling_sees_colour_and_busyness() {
        // BGRA 8x4: nửa trái màu đỏ, nửa phải màu trắng.
        let (w, h) = (8usize, 4usize);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                let c: [u8; 4] = if x < 4 { [0, 0, 255, 255] } else { [255, 255, 255, 255] };
                px[o..o + 4].copy_from_slice(&c);
            }
        }
        let left = sample_backdrop(&px, w * 4, (0, 0, 4, 4), 1).unwrap();
        assert_eq!(left.mean, [1.0, 0.0, 0.0]);
        assert_eq!(left.median, [1.0, 0.0, 0.0]);
        assert_eq!(left.busy, 0.0);
        let all = sample_backdrop(&px, w * 4, (0, 0, 8, 4), 1).unwrap();
        assert!((all.mean[0] - 1.0).abs() < 1e-6 && (all.mean[1] - 0.5).abs() < 1e-6);
        assert!(all.busy > 0.0);
        assert!(sample_backdrop(&px, w * 4, (2, 2, 2, 3), 1).is_none());
        // Hình chữ nhật vượt ra ngoài chỉ đọc phần có trong ảnh, không bao giờ tràn sang hàng kế.
        assert!(sample_backdrop(&px, w * 4, (-4, -4, 2, 2), 1).is_some());
        let right = sample_backdrop(&px, w * 4, (6, 0, 40, 1), 1).unwrap();
        assert_eq!(right.mean, [1.0, 1.0, 1.0]);
        assert!(sample_backdrop(&px, w * 4, (9, 0, 12, 4), 1).is_none());
    }

    #[test]
    fn every_new_copy_reaches_the_gpu() {
        assert!(needs_upload(1, None, false), "lần đầu tiên");
        assert!(!needs_upload(1, Some(1), true), "bản hiện tại đã có");
        assert!(needs_upload(2, Some(1), true), "có bản mới");
        assert!(needs_upload(1, Some(1), false), "mất kết nối GPU");
    }

    #[test]
    fn the_tint_looks_at_the_bright_part() {
        // Nửa trắng (thanh tab) và nửa tối (hình nền).
        let (w, h) = (20usize, 20usize);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h / 2 {
            for x in 0..w {
                px[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let b = sample_backdrop(&px, w * 4, (0, 0, w as i32, h as i32), 1).unwrap();
        assert!(b.bright[0] > 0.9, "{b:?}");
        let white = [1.0; 3];
        let t = tint_for_contrast(b.bright, white, [0.0; 3], LIQUID.tint.0, LIQUID.tint.1, LIQUID.contrast);
        assert!(
            contrast(mix3([1.0; 3], [0.0; 3], t), white) >= 4.5,
            "chữ đọc được trên phần nền trắng"
        );
    }

    #[test]
    fn a_few_dark_specks_dont_lighten_the_tint_choice() {
        // Trang trắng có biểu tượng và chữ tối: 85 điểm ảnh sáng, 15 điểm đen.
        let light = [0xF4u8, 0xF5, 0xF7];
        let mut px = Vec::new();
        for i in 0..100 {
            let c = if i % 7 == 0 || i % 13 == 0 { [0u8; 3] } else { light };
            px.extend_from_slice(&[c[2], c[1], c[0], 255]);
        }
        let b = sample_backdrop(&px, 40, (0, 0, 10, 10), 1).unwrap();
        let near = |a: f32, b: u8| (a - b as f32 / 255.0).abs() < 1e-6;
        assert!(
            near(b.median[0], light[0]) && near(b.median[1], light[1]) && near(b.median[2], light[2]),
            "{:?}",
            b.median
        );
        assert!(b.mean[0] < b.median[0] - 0.1);
        // Kính tối với chữ trắng, nếu phủ màu theo giá trị trung bình thì không đạt
        // 4.5:1 ở phần lớn mặt kính; phủ theo trung vị thì đạt.
        let (white, black) = ([1.0; 3], [0.0; 3]);
        let t_mean = tint_for_contrast(b.mean, white, black, 0.30, 0.88, 4.5);
        let t_median = tint_for_contrast(b.median, white, black, 0.30, 0.88, TEXT_CONTRAST);
        assert!(contrast(mix3(b.median, black, t_mean), white) < 4.5);
        assert!(contrast(mix3(b.median, black, t_median), white) >= 4.5);
    }

    #[test]
    fn the_dark_percentile_sees_the_dark_half() {
        // Nửa trắng và nửa đen, giống như trong `the_tint_looks_at_the_bright_part`.
        let (w, h) = (20usize, 20usize);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h / 2 {
            for x in 0..w {
                px[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let b = sample_backdrop(&px, w * 4, (0, 0, w as i32, h as i32), 1).unwrap();
        assert!(b.dark[0] < 0.1, "{b:?}");
        assert!(b.bright[0] > 0.9, "{b:?}");
    }

    #[test]
    fn flip_waits_out_the_hold() {
        let mut f = Flip::new(false);
        assert!(!f.update(0.9, 0.0));
        assert!(!f.update(0.9, 0.2));
        assert_eq!(f.pending_until(), Some(0.25));
        assert!(f.update(0.9, 0.26));
        assert!(f.light);
        assert_eq!(f.pending_until(), None);
    }

    #[test]
    fn flip_ignores_a_short_crossing() {
        let mut f = Flip::new(false);
        f.update(0.9, 0.0);
        f.update(0.3, 0.1);
        assert_eq!(f.pending_until(), None);
        assert!(!f.update(0.3, 1.1));
        assert!(!f.light);
    }

    #[test]
    fn flip_has_a_dead_band() {
        let mut light = Flip::new(true);
        let mut dark = Flip::new(false);
        for t in [0.0, 0.5, 1.0, 2.0] {
            light.update(0.5, t);
            dark.update(0.5, t);
        }
        assert!(light.light);
        assert!(!dark.light);
    }

    #[test]
    fn settle_takes_the_side_at_once() {
        let mut f = Flip::new(false);
        f.settle(0.8);
        assert!(f.light);
        assert_eq!(f.pending_until(), None);
        f.settle(0.2);
        assert!(!f.light);
    }

    #[test]
    fn dark_ink_reads_on_light_glass_over_black() {
        let ink = crate::look::LIGHT.ink;
        let ink = [ink.r, ink.g, ink.b];
        let white = [LIGHT_WHITE; 3];
        let t = tint_for_contrast([0.0; 3], ink, white, LIGHT_TINT.0, LIGHT_TINT.1, TEXT_CONTRAST);
        assert!(contrast(mix3([0.0; 3], white, t), ink) >= 4.5, "{t}");
    }

    #[test]
    fn busy_backdrops_get_deeper_shadows() {
        assert!(shadow_alpha(0.0, 0.0) < shadow_alpha(0.1, 0.0));
        assert!(shadow_alpha(0.0, 0.0) < shadow_alpha(0.0, 1.0));
        assert_eq!(shadow_alpha(5.0, 1.0), 0.30);
    }

    #[test]
    fn frost_has_no_lens_and_more_blur_than_liquid() {
        assert_eq!(FROST.lens, 0.0);
        assert_eq!(FROST.dispersion, 0.0);
        assert_eq!(FROST.rim_sharp, 0.0);
        assert!(FROST.frost.0 > LIQUID.frost.0 && FROST.frost.1 > LIQUID.frost.1);
        // Hơi tối hơn và ít rực màu hơn so với kính lỏng.
        assert!(FROST.tint.0 > LIQUID.tint.0);
        assert!(FROST.saturation < LIQUID.saturation);
        assert!(LIQUID.lens > 0.0 && LIQUID.dispersion > 0.0);
        // Kính lỏng sáng hơn và rực màu hơn kính mờ (theo bản phác thảo),
        // nhưng không hạ xuống dưới ngưỡng 4.5:1 cho chữ.
        assert!(LIQUID.contrast >= 4.5 && LIQUID.contrast < FROST.contrast);
        assert!(LIQUID.saturation >= 1.5);
    }

    #[test]
    fn glass_runs_only_for_frost_or_liquid_while_the_notch_shows() {
        assert!(glass_wanted(Style::Frost, true, true));
        assert!(glass_wanted(Style::Liquid, true, true));
        for s in [Style::Classic, Style::Smoke, Style::Light] {
            assert!(!glass_wanted(s, true, true), "{s:?}");
            assert!(tuning_for(s).is_none());
        }
        // Khi ẩn (toàn màn hình): không chạy, kể cả với kính lỏng.
        assert!(!glass_wanted(Style::Frost, false, true));
        assert!(!glass_wanted(Style::Liquid, false, true));
        // Khi notch xuất hiện trong ảnh chụp màn hình thì kính sẽ tự nhìn thấy chính mình:
        // tắt đi (vẽ như Kính khói; D118).
        assert!(!glass_wanted(Style::Liquid, true, false));
        assert!(!glass_wanted(Style::Frost, true, false));
        assert_eq!(tuning_for(Style::Frost), Some(&FROST));
        assert_eq!(tuning_for(Style::Liquid), Some(&LIQUID));
    }
}
