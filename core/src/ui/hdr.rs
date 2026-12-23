//! Màn hình HDR cho bản chụp màn hình của hiệu ứng kính (D113).
//!
//! Khi bật HDR, Windows tổng hợp màn hình ở không gian scRGB: ánh sáng tuyến
//! tính, màu gốc sRGB, số thực nửa chính xác (half-float), 1.0 = 80 nits. Các
//! cửa sổ thông thường (SDR) nằm ở mức "độ sáng nội dung SDR" của Windows, nên
//! màu trắng của chúng cao hơn 1.0 khá nhiều. Hiệu ứng kính lấy mẫu sRGB 8-bit,
//! vì vậy mỗi bản chụp đều được hạ xuống: chia cho mức trắng đó, cắt ngưỡng
//! (vùng sáng hơn mức trắng thành màu trắng) và mã hóa gamma. Nhờ vậy các cửa
//! sổ SDR hiển thị đúng như mắt thường thấy.

/// Màu trắng SDR khi Windows không cung cấp (200 nits, theo đơn vị scRGB).
pub const DEFAULT_WHITE: f32 = 2.5;

/// Màu trắng SDR theo đơn vị scRGB cho giá trị `SDRWhiteLevel` của Windows
/// (1000 = 80 nits), nằm trong khoảng 80 đến 600 nits.
pub fn white_from_level(level: u32) -> f32 {
    (level as f32 / 1000.0).clamp(1.0, 7.5)
}

/// Một số thực nửa chính xác IEEE 754 chuyển thành f32.
pub fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((h >> 10) & 0x1f) as i32;
    let man = (h & 0x3ff) as f32;
    let mag = match exp {
        0 => man * 2f32.powi(-24),
        31 if man == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + man / 1024.0) * 2f32.powi(e - 15),
    };
    sign * mag
}

/// Mã hóa sRGB cho một giá trị tuyến tính trong khoảng 0 đến 1.
pub fn srgb_encode(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Bảng tra cứu từ mỗi mẫu bit của half-float sang giá trị sRGB 8-bit tương ứng
/// cho một mức trắng SDR: chỉ cần ba lần tra bảng cho mỗi điểm ảnh.
pub struct HalfToSrgb {
    white: f32,
    table: Vec<u8>,
}

impl HalfToSrgb {
    pub fn new(white: f32) -> Self {
        let white = if white.is_finite() && white > 0.0 { white } else { DEFAULT_WHITE };
        let table = (0..=u16::MAX)
            .map(|h| {
                let v = half_to_f32(h) / white;
                // Giá trị âm (ngoài dải màu) và NaN thành màu đen; vượt mức trắng thành màu trắng.
                let v = if v > 0.0 { v.min(1.0) } else { 0.0 };
                (srgb_encode(v) * 255.0).round() as u8
            })
            .collect();
        Self { white, table }
    }

    pub fn white(&self) -> f32 {
        self.white
    }

    /// Một hàng half-float RGBA (8 byte mỗi điểm ảnh, little-endian) sang BGRA
    /// 8-bit (4 byte mỗi điểm ảnh), kênh alpha đục hoàn toàn.
    pub fn convert_row(&self, src: &[u8], dst: &mut [u8]) {
        let half = |p: &[u8; 8], i: usize| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]) as usize;
        for (s, d) in src.as_chunks::<8>().0.iter().zip(dst.as_chunks_mut::<4>().0) {
            d[0] = self.table[half(s, 2)];
            d[1] = self.table[half(s, 1)];
            d[2] = self.table[half(s, 0)];
            d[3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_read_right() {
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0x4000), 2.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert_eq!(half_to_f32(0xBC00), -1.0);
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
        assert!(half_to_f32(0x7C00).is_infinite());
        assert!(half_to_f32(0x7E00).is_nan());
        // 2.5 = 1.25 * 2^1
        assert_eq!(half_to_f32(0x4100), 2.5);
    }

    #[test]
    fn sdr_white_lands_on_white_and_mid_grey_on_mid_grey() {
        let t = HalfToSrgb::new(2.5);
        let px = |h: u16| {
            let mut d = [0u8; 4];
            let s = [h.to_le_bytes(), h.to_le_bytes(), h.to_le_bytes(), 0x3C00u16.to_le_bytes()].concat();
            t.convert_row(&s, &mut d);
            d
        };
        assert_eq!(px(0x4100), [255, 255, 255, 255], "trắng SDR (2.5) là màu trắng");
        assert_eq!(px(0x4500), [255, 255, 255, 255], "độ sáng vượt mức trắng bị cắt ngưỡng");
        assert_eq!(px(0x0000), [0, 0, 0, 255]);
        assert_eq!(px(0xBC00), [0, 0, 0, 255], "ngoài dải màu là màu đen");
        assert_eq!(px(0x7E00), [0, 0, 0, 255], "NaN là màu đen");
        // Xám 50% của sRGB là 0.214 tuyến tính: 0.214 * 2.5 = 0.535 scRGB (half-float 0x3848).
        let g = px(0x3848)[0];
        assert!((126..=130).contains(&g), "xám trung bình ra {g}");
    }

    #[test]
    fn rows_turn_rgba_into_bgra() {
        let t = HalfToSrgb::new(1.0);
        let s = [0x3C00u16, 0x0000, 0x0000, 0x3C00]
            .iter()
            .flat_map(|h| h.to_le_bytes())
            .collect::<Vec<u8>>();
        let mut d = [0u8; 4];
        t.convert_row(&s, &mut d);
        assert_eq!(d, [0, 0, 255, 255], "màu đỏ đi vào byte R của BGRA");
    }

    #[test]
    fn windows_levels_map_to_scrgb() {
        assert_eq!(white_from_level(1000), 1.0);
        assert_eq!(white_from_level(2500), 2.5);
        assert_eq!(white_from_level(0), 1.0);
        assert_eq!(white_from_level(100_000), 7.5);
        assert_eq!(HalfToSrgb::new(f32::NAN).white(), DEFAULT_WHITE);
    }
}
