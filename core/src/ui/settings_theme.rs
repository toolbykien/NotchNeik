//! Bảng màu của cửa sổ Cài đặt ở chế độ sáng và tối: giống Cài đặt của
//! Rusty Files (`theme.rs`, classic, D145), tức bộ màu Fluent trên Windows 11.
//! Màu nhấn mặc định khi không có màu Windows (`#60CDFF` ở chế độ tối,
//! `#005FB8` ở chế độ sáng).

use crate::geom::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsColors {
    /// Nền cửa sổ (cột điều hướng và bảng nội dung).
    pub window: Color,
    /// Nền cột bên trái (giống nền cửa sổ).
    pub sidebar: Color,
    /// Nền các thẻ.
    pub card: Color,
    /// Viền của các thẻ, nút và danh sách.
    pub border: Color,
    pub text: Color,
    /// Chữ phụ: giải thích, ghi chú, "Đang bật".
    pub text2: Color,
    pub separator: Color,
    /// Nền nổi bật khi di chuột qua (hàng, nút) và nền các nút.
    pub hover: Color,
    /// Màu nhấn: mục đang chọn, công tắc khi bật.
    pub selected: Color,
    /// Thành phần nằm trên màu nhấn (nút tròn của công tắc khi bật).
    pub accent_text: Color,
    /// Công tắc đang bật.
    pub on: Color,
    /// Viền và nút tròn của công tắc khi tắt; rãnh thanh trượt.
    pub off: Color,
    /// Nền của danh sách thả xuống.
    pub segment: Color,
}

pub const LIGHT: SettingsColors = SettingsColors {
    window: Color::hex(0xF4F7FB),
    sidebar: Color::hex(0xEBF0F7),
    card: Color::hex(0xFFFFFF),
    border: Color::rgba(0.06, 0.09, 0.16, 0.09),
    text: Color::hex(0x0F172A),
    text2: Color::hex(0x475569),
    separator: Color::rgba(0.06, 0.09, 0.16, 0.08),
    hover: Color::rgba(0.06, 0.09, 0.16, 0.05),
    selected: Color::hex(0x2563EB),
    accent_text: Color::hex(0xFFFFFF),
    on: Color::hex(0x2563EB),
    off: Color::hex(0x64748B),
    segment: Color::hex(0xFFFFFF),
};

pub const DARK: SettingsColors = SettingsColors {
    window: Color::hex(0x0D111A),
    sidebar: Color::hex(0x090D14),
    card: Color::hex(0x141B29),
    border: Color::rgba(0.58, 0.64, 0.72, 0.16),
    text: Color::hex(0xF1F5F9),
    text2: Color::hex(0x94A3B8),
    separator: Color::rgba(0.58, 0.64, 0.72, 0.14),
    hover: Color::rgba(0.58, 0.64, 0.72, 0.10),
    selected: Color::hex(0x38BDF8),
    accent_text: Color::hex(0x06101C),
    on: Color::hex(0x38BDF8),
    off: Color::hex(0x64748B),
    segment: Color::hex(0x182132),
};

pub fn colors(dark: bool) -> &'static SettingsColors {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// Tỉ lệ tương phản WCAG giữa `fg` (với alpha của nó trên `bg`) và `bg`.
pub fn contrast(fg: Color, bg: Color) -> f32 {
    let mix = |f: f32, b: f32| f * fg.a + b * (1.0 - fg.a);
    let lin = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = |r: f32, g: f32, b: f32| 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    let lf = lum(mix(fg.r, bg.r), mix(fg.g, bg.g), mix(fg.b, bg.b));
    let lb = lum(bg.r, bg.g, bg.b);
    (lf.max(lb) + 0.05) / (lf.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_text_reads_in_both_modes() {
        for c in [LIGHT, DARK] {
            assert!(contrast(c.text2, c.card) >= 4.5, "{:?} trên nền thẻ", c.text2);
            assert!(contrast(c.text2, c.window) >= 4.5, "{:?} trên nền cửa sổ", c.text2);
            assert!(contrast(c.text, c.card) >= 7.0);
            assert!(contrast(c.accent_text, c.on) >= 4.5, "nút tròn trên nền nhấn");
        }
    }

    #[test]
    fn contrast_of_black_on_white_is_21() {
        assert!((contrast(Color::hex(0x000000), Color::hex(0xFFFFFF)) - 21.0).abs() < 0.01);
        assert!((contrast(Color::hex(0x777777), Color::hex(0x777777)) - 1.0).abs() < 0.01);
    }
}
