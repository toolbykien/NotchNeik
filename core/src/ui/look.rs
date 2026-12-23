//! Cách notch tô màu: nền, nét mực và đường viền của nó.
//!
//! Các trang vẽ bằng một bảng từ vựng thống nhất, chính là kiểu notch cổ điển:
//! nền đen, nội dung trắng với độ mờ đục nhất định và một vài màu nhấn
//! (`geom::palette`). Một [`Look`] dịch bảng từ vựng đó sang bảng màu riêng
//! của mình khi vẽ. [`CLASSIC`] vẽ đúng nguyên bản những gì được yêu cầu;
//! [`SMOKE`] và [`LIGHT`] là các kiểu kính khói và sáng (D112).

use crate::geom::{palette, Color};

#[derive(Debug, PartialEq)]
pub struct Look {
    /// Màu nền của notch: thứ mà kiểu cổ điển vẽ bằng màu đen.
    pub ground: Color,
    /// Nội dung: thứ mà kiểu cổ điển vẽ bằng màu trắng.
    pub ink: Color,
    /// Đường nét mảnh xung quanh notch.
    pub border: Color,
    /// Nền sáng với nội dung tối.
    pub light: bool,
}

pub const CLASSIC: Look = Look {
    ground: Color::black(1.0),
    ink: Color::white(1.0),
    border: palette::BORDER,
    light: false,
};

/// Kính khói (D112): đen bán trong suốt với một đường viền sáng mảnh; có thể
/// lờ mờ thấy nền phía sau mà không làm mờ nó. Đường viền dùng bảng từ vựng
/// của kiểu cổ điển (trắng ở một độ mờ đục nhất định).
pub const SMOKE: Look = Look {
    ground: Color::rgba(0.04, 0.06, 0.11, 0.76),
    ink: Color::white(1.0),
    border: Color::white(0.24),
    light: false,
};

/// Sáng (D112): trắng gần như đục với nét mực tối.
pub const LIGHT: Look = Look {
    ground: Color::rgba(0.96, 0.97, 0.99, 0.96),
    ink: Color::rgba(0.06, 0.09, 0.16, 1.0),
    border: Color::white(0.16),
    light: true,
};

/// Kính sáng (D133): trên nền sáng, Kính mờ và Kính lỏng chuyển sang hơi
/// trắng và vẽ bằng nét mực tối của kiểu Sáng. Màu nền không được dùng khi
/// hiệu ứng kính đang chạy (do shader trực tiếp vẽ).
pub const GLASS_LIGHT: Look = Look {
    ground: LIGHT.ground,
    ink: LIGHT.ink,
    border: LIGHT.border,
    light: true,
};

/// `Look` của từng kiểu hiển thị. Kính (kính mờ và kính lỏng) tự vẽ nền riêng
/// và dùng nét mực của kính khói.
pub fn look_for(style: crate::settings::Style) -> &'static Look {
    use crate::settings::Style;
    match style {
        Style::Classic => &CLASSIC,
        Style::Light => &LIGHT,
        Style::Smoke | Style::Frost | Style::Liquid => &SMOKE,
    }
}

impl Look {
    /// Màu dùng để tô một hình khối mà trang yêu cầu bằng màu `c`.
    pub fn paint(&self, c: Color) -> Color {
        self.map(c)
    }

    /// Màu dùng để tô chữ (và biểu tượng) mà trang yêu cầu bằng màu `c`.
    pub fn paint_text(&self, c: Color) -> Color {
        self.map(c)
    }

    fn map(&self, c: Color) -> Color {
        if self.ground == CLASSIC.ground && self.ink == CLASSIC.ink {
            return c;
        }
        if c.r == c.g && c.g == c.b {
            let base = match c.r {
                v if v <= 0.0 => self.ground,
                v if v >= 1.0 => self.ink,
                v => Color::lerp(self.ground, self.ink, v),
            };
            // Alpha được nhân chồng: nền bán trong suốt (kính khói) vẫn giữ
            // độ trong mờ của nó (D112).
            return base.with_alpha(base.a * c.a);
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_paints_what_it_is_given() {
        for c in [
            Color::white(0.62),
            Color::black(1.0),
            palette::GREEN,
            Color::rgba(0.16, 0.16, 0.16, 1.0),
            Color::hex(0x123456),
        ] {
            assert_eq!(CLASSIC.paint(c), c);
            assert_eq!(CLASSIC.paint_text(c), c);
        }
    }

    #[test]
    fn a_light_look_turns_greys_into_ink_on_its_ground() {
        let light = Look {
            ground: Color::hex(0xFFF1DE),
            ink: Color::hex(0x2B1B10),
            border: Color::black(0.1),
            light: true,
        };
        assert_eq!(light.paint(Color::black(1.0)), light.ground);
        assert_eq!(light.paint(Color::white(1.0)), light.ink);
        assert_eq!(light.paint(palette::TEXT_DIM), light.ink.with_alpha(0.62));
        assert_eq!(light.paint(palette::GREEN), palette::GREEN);
    }

    #[test]
    fn smoke_keeps_the_ground_translucent() {
        let g = SMOKE.paint(palette::ISLAND);
        assert!(g.a > 0.6 && g.a < 0.9, "{g:?}");
        assert_eq!(SMOKE.paint(Color::black(0.5)).a, g.a * 0.5, "alpha được nhân lên");
        assert_eq!(SMOKE.paint_text(palette::TEXT), palette::TEXT);
    }

    #[test]
    fn light_turns_ink_dark() {
        let ink = LIGHT.paint_text(Color::white(1.0));
        assert!(ink.luminance() < 0.15, "{ink:?}");
        assert!(LIGHT.paint(palette::ISLAND).luminance() > 0.85);
        assert!(LIGHT.light && !SMOKE.light);
    }

    #[test]
    fn inks_read_on_any_background() {
        use crate::settings_theme::contrast;
        // Nền notch đặt trên nền đen và nền trắng phía sau.
        for look in [&SMOKE, &LIGHT] {
            for behind in [Color::black(1.0), Color::white(1.0)] {
                let ground = look.paint(palette::ISLAND);
                let bg = Color::lerp(behind, ground.with_alpha(1.0), ground.a).with_alpha(1.0);
                let ink = look.paint_text(Color::white(1.0));
                assert!(contrast(ink, bg) >= 4.5, "{look:?} trên {behind:?}: {}", contrast(ink, bg));
            }
        }
    }

    #[test]
    fn each_style_has_its_look() {
        use crate::settings::Style;
        assert_eq!(look_for(Style::Classic), &CLASSIC);
        assert_eq!(look_for(Style::Smoke), &SMOKE);
        assert_eq!(look_for(Style::Light), &LIGHT);
        // Kính tự vẽ nền riêng; nét mực là của kính khói.
        assert_eq!(look_for(Style::Liquid), &SMOKE);
        assert_eq!(look_for(Style::Frost), &SMOKE);
    }

    #[test]
    fn glass_light_has_dark_ink() {
        assert!(GLASS_LIGHT.light);
        assert_eq!(GLASS_LIGHT.ink, LIGHT.ink);
    }
}
