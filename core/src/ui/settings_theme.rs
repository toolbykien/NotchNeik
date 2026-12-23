//! Los colores de la ventana de Configuración en modo claro y oscuro: los
//! de la Configuración de Rusty Files (`theme.rs`, clásico, D145), que son
//! los de Fluent en Windows 11. El énfasis es el suyo sin el color de
//! Windows (`#60CDFF` en oscuro, `#005FB8` en claro).

use crate::geom::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsColors {
    /// Fondo de la ventana (la columna de navegación y el panel).
    pub window: Color,
    /// Fondo de la columna izquierda (el mismo que la ventana).
    pub sidebar: Color,
    /// Fondo de las tarjetas.
    pub card: Color,
    /// Borde de las tarjetas, los botones y las listas.
    pub border: Color,
    pub text: Color,
    /// Texto secundario: explicaciones, notas, "Activado".
    pub text2: Color,
    pub separator: Color,
    /// Resaltado bajo el puntero (filas, botones) y fondo de los botones.
    pub hover: Color,
    /// El color de énfasis: la sección elegida, el interruptor encendido.
    pub selected: Color,
    /// Lo que va encima del énfasis (la bola del interruptor encendido).
    pub accent_text: Color,
    /// Interruptor encendido.
    pub on: Color,
    /// El borde y la bola del interruptor apagado; la pista del deslizador.
    pub off: Color,
    /// El fondo de las listas que se despliegan.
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

/// La razón de contraste WCAG entre `fg` (con su alfa, sobre `bg`) y `bg`.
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
            assert!(contrast(c.text2, c.card) >= 4.5, "{:?} sobre la tarjeta", c.text2);
            assert!(contrast(c.text2, c.window) >= 4.5, "{:?} sobre la ventana", c.text2);
            assert!(contrast(c.text, c.card) >= 7.0);
            assert!(contrast(c.accent_text, c.on) >= 4.5, "la bola sobre el énfasis");
        }
    }

    #[test]
    fn contrast_of_black_on_white_is_21() {
        assert!((contrast(Color::hex(0x000000), Color::hex(0xFFFFFF)) - 21.0).abs() < 0.01);
        assert!((contrast(Color::hex(0x777777), Color::hex(0x777777)) - 1.0).abs() < 0.01);
    }
}
