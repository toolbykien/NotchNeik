//! Skin của Rusty Files (D157): khi dùng như plugin và bật công tắc,
//! NotchNeik đi theo Rusty Files hoàn toàn. Chủ đề của nó quyết định sáng
//! hay tối; nền (`backdrop`) quyết định kiểu: glass là Liquid, dùng các thanh
//! trượt kính (`hg_*`); acrylic là Frost; Mica và solid là Light hoặc Classic.
//! Màu nhấn của nó tô màu xanh cho các điểm nhấn. Cài đặt riêng về kiểu và
//! kính vẫn được lưu nhưng không dùng tới.
//!
//! Màu nhấn được chọn giống cách Rusty Files chọn (`theme.rs`): lấy `accent`
//! từ chủ đề cửa hàng đang dùng nếu có; nếu không thì lấy màu người dùng chọn
//! trong Cài đặt (`accent_color`), và nếu không nữa thì lấy bảng màu nhấn của
//! Windows (`Explorer\Accent\AccentPalette`). Ở chế độ tối dùng tông nhạt
//! (`light2`) và ở chế độ sáng dùng tông đậm (`dark1`), giống bảng màu của nó.

use crate::geom::{palette, Color};
use crate::glass_prefs::{GlassMode, GlassPrefs, BLUR, LENS, SATURATION, SEE_THROUGH};
use crate::settings::Style;
use crate::settings_theme::SettingsColors;

/// Màu nhấn của Rusty Files khi không có màu Windows: màu của Fluent.
pub const DEFAULT_DARK: u32 = 0x60CDFF;
pub const DEFAULT_LIGHT: u32 = 0x005FB8;

/// Một màu theo định dạng Rusty Files viết: `#1A2B3C`, `1a2b3c`, dạng ngắn
/// `#abc` hoặc trong `theme.toml` là `#RRGGBBAA` (alpha không tính ở đây).
pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match t.len() {
        6 => u32::from_str_radix(t, 16).ok(),
        8 => u32::from_str_radix(&t[..6], 16).ok(),
        3 => {
            let d: Vec<u32> = t.chars().filter_map(|c| c.to_digit(16)).collect();
            Some(((d[0] * 17) << 16) | ((d[1] * 17) << 8) | (d[2] * 17))
        }
        _ => None,
    }
}

/// Bảy sắc độ của `AccentPalette` (tám giá trị RGBA liên tiếp trong registry;
/// giá trị thứ tám không dùng). `None` nếu dữ liệu ngắn hơn.
pub fn palette_shades(raw: &[u8]) -> Option<[u32; 7]> {
    if raw.len() < 28 {
        return None;
    }
    let mut shades = [0u32; 7];
    for (i, s) in shades.iter_mut().enumerate() {
        let c = &raw[i * 4..i * 4 + 4];
        *s = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32;
    }
    Some(shades)
}

/// Các sắc độ mà Rusty Files tạo ra từ một màu riêng: ba mức hướng về trắng,
/// màu gốc và ba mức hướng về đen.
pub fn shades_from(base: u32) -> [u32; 7] {
    let base = base & 0xFF_FFFF;
    [
        mix(base, 0xFF_FFFF, 0.54),
        mix(base, 0xFF_FFFF, 0.36),
        mix(base, 0xFF_FFFF, 0.18),
        base,
        mix(base, 0, 0.15),
        mix(base, 0, 0.30),
        mix(base, 0, 0.45),
    ]
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xFF) as f32;
    let one = |s: u32| ((ch(a, s) + (ch(b, s) - ch(a, s)) * t).round() as u32).min(255) << s;
    one(16) | one(8) | one(0)
}

/// Giá trị `accent` ở phía tương ứng (`[dark]` hoặc `[light]`) trong tệp
/// `theme.toml` của Rusty Files. Chỉ xét bảng đó; giá trị không phải màu
/// sẽ bị bỏ qua.
pub fn theme_accent(theme_toml: &str, dark: bool) -> Option<u32> {
    let want = if dark { "dark" } else { "light" };
    let mut inside = false;
    for line in theme_toml.lines() {
        let l = line.trim();
        if let Some(table) = l.strip_prefix('[') {
            inside = table.split(']').next().map(str::trim) == Some(want);
            continue;
        }
        if !inside {
            continue;
        }
        let Some(rest) = l.strip_prefix("accent") else { continue };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        // Giá trị nằm trong ngoặc kép; phần phía sau (chú thích) không tính.
        let value = value.trim();
        let value = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or(""),
            _ => value.split_whitespace().next().unwrap_or(""),
        };
        return parse_hex(value);
    }
    None
}

/// Màu nhấn của Rusty Files ở phía đó: của chủ đề cửa hàng, của riêng người
/// dùng hoặc của Windows, theo thứ tự đó; mặc định là Fluent nếu không có gì.
pub fn accent(dark: bool, from_theme: Option<u32>, own: Option<u32>, windows: Option<[u32; 7]>) -> u32 {
    if let Some(c) = from_theme {
        return c;
    }
    match own.map(shades_from).or(windows) {
        Some(s) if dark => s[1],
        Some(s) => s[4],
        None if dark => DEFAULT_DARK,
        None => DEFAULT_LIGHT,
    }
}

/// Màu nhấn dành cho notch. Các điểm nhấn của notch có nội dung trắng bên
/// trên (`palette::ON_ACCENT`: nút nhạc, các viên thuốc), nên ở chế độ tối
/// dùng tông gốc chứ không dùng tông nhạt của Cài đặt (nền nhạt với chữ
/// trắng sẽ không đọc được); ở chế độ sáng dùng tông đậm như Rusty Files.
/// Khi không có màu nào thì dùng màu xanh quen thuộc của NotchNeik.
pub fn notch_accent(dark: bool, from_theme: Option<u32>, own: Option<u32>, windows: Option<[u32; 7]>) -> u32 {
    if let Some(c) = from_theme {
        return c;
    }
    match own.map(shades_from).or(windows) {
        Some(s) if dark => s[3],
        Some(s) => s[4],
        None if dark => NOTCHNEIK_BLUE,
        None => DEFAULT_LIGHT,
    }
}

/// `palette::BLUE` dưới dạng số.
pub const NOTCHNEIK_BLUE: u32 = 0x0A84FF;

/// Các thanh trượt kính của Rusty Files (`hg_frost`, `hg_tint`,
/// `hg_refraction`, `hg_saturation`), từ 0 đến 100; `None` nếu không có.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HyperGlass {
    pub frost: Option<u8>,
    pub tint: Option<u8>,
    pub refraction: Option<u8>,
    pub saturation: Option<u8>,
}

/// Các giá trị mặc định của nó (`HG_DEFAULT` của Rusty Files): với chúng,
/// kính của NotchNeik ra đúng cấu hình mặc định của mình.
pub const HG_DEFAULT: [u8; 4] = [52, 50, 67, 62];

/// Kiểu notch tương ứng với nền của Rusty Files (`backdrop`): `glass` là
/// Liquid; `acrylic` là Frost; phần còn lại (`mica`, `micaalt`, `solid`, hoặc
/// không rõ) là đặc: Light ở chế độ sáng và Classic ở chế độ tối.
pub fn style_for(backdrop: &str, dark: bool) -> Style {
    match backdrop {
        "glass" => Style::Liquid,
        "acrylic" => Style::Frost,
        _ if dark => Style::Classic,
        _ => Style::Light,
    }
}

/// Các thiết lập kính của `style` theo Rusty Files: chế độ sáng/tối và các
/// thanh trượt tỉ lệ theo giá trị mặc định (mặc định của Rusty Files cho ra
/// mặc định của NotchNeik). Độ phủ màu (tint) ngược với độ nhìn xuyên thấu.
/// Những gì Rusty Files không có (viền sáng, tán sắc, bóng đổ, độ mượt) giữ mặc định.
pub fn glass_for(style: Style, dark: bool, hg: HyperGlass) -> GlassPrefs {
    let k = |v: Option<u8>, d: u8| v.map_or(1.0, |v| f32::from(v.min(100)) / f32::from(d));
    let mut p = GlassPrefs::defaults(style);
    p.mode = glass_mode(dark);
    p.blur = BLUR.clamp(k(hg.frost, HG_DEFAULT[0]));
    p.see_through = SEE_THROUGH.clamp(1.0 - (1.0 - p.see_through) * k(hg.tint, HG_DEFAULT[1]));
    p.lens = LENS.clamp(p.lens * k(hg.refraction, HG_DEFAULT[2]));
    p.saturation = SATURATION.clamp(p.saturation * k(hg.saturation, HG_DEFAULT[3]));
    p
}

/// Những gì đọc từ Rusty Files để vẽ: chế độ sáng/tối, kiểu và kính theo
/// nền, cùng màu nhấn của Cài đặt ([`accent`]) và của notch ([`notch_accent`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
    pub dark: bool,
    pub style: Style,
    pub glass: GlassPrefs,
    pub accent: u32,
    pub notch_accent: u32,
}

/// Màu nhấn theo cách Rusty Files lưu: từ chủ đề cửa hàng, màu tự chọn và
/// bảng màu Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accents {
    pub from_theme: Option<u32>,
    pub own: Option<u32>,
    pub windows: Option<[u32; 7]>,
}

impl Skin {
    pub fn new(dark: bool, backdrop: &str, hg: HyperGlass, a: Accents) -> Self {
        let style = style_for(backdrop, dark);
        Self {
            dark,
            style,
            glass: glass_for(style, dark, hg),
            accent: accent(dark, a.from_theme, a.own, a.windows),
            notch_accent: notch_accent(dark, a.from_theme, a.own, a.windows),
        }
    }
}

/// Kiểm tra `theme_folder` của Rusty Files có phải chỉ là tên thư mục hay
/// không: Rusty Files chỉ đọc chủ đề trong thư mục `themes`, không bao giờ
/// đọc đường dẫn.
pub fn theme_folder_ok(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".."
}

/// Nội dung văn bản của `theme.toml`: UTF-8 (có hoặc không có BOM) hoặc
/// UTF-16 có BOM, đúng như Rusty Files chấp nhận.
pub fn toml_text(bytes: &[u8]) -> Option<String> {
    let units = |be: bool| -> Vec<u16> {
        bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| if be { u16::from_be_bytes(*p) } else { u16::from_le_bytes(*p) })
            .collect()
    };
    match bytes {
        [0xFF, 0xFE, ..] => String::from_utf16(&units(false)).ok(),
        [0xFE, 0xFF, ..] => String::from_utf16(&units(true)).ok(),
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok().map(str::to_string),
        _ => std::str::from_utf8(bytes).ok().map(str::to_string),
    }
}

/// Chế độ kính theo phía của Rusty Files: luôn theo phía của nó, không bao giờ Tự động.
pub fn glass_mode(dark: bool) -> GlassMode {
    if dark {
        GlassMode::Dark
    } else {
        GlassMode::Light
    }
}

/// `c` với màu nhấn thay cho màu xanh của NotchNeik (`palette::BLUE`), giữ
/// nguyên độ trong suốt alpha. Các màu khác không đổi: xanh lá, đỏ và màu
/// của các trang đều có ý nghĩa riêng.
pub fn with_accent(c: Color, accent: Color) -> Color {
    let b = palette::BLUE;
    if c.r == b.r && c.g == b.g && c.b == b.b {
        accent.with_alpha(c.a)
    } else {
        c
    }
}

/// Màu của Cài đặt với màu nhấn của Rusty Files: mục đang chọn và công tắc bật.
pub fn settings_colors(base: &SettingsColors, accent: u32) -> SettingsColors {
    SettingsColors {
        selected: Color::hex(accent),
        on: Color::hex(accent),
        ..*base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_reads_as_rusty_files_writes_it() {
        assert_eq!(parse_hex("#F7630C"), Some(0xF7630C));
        assert_eq!(parse_hex("f7630c"), Some(0xF7630C));
        assert_eq!(parse_hex("#abc"), Some(0xAABBCC));
        assert_eq!(parse_hex("#F7630C80"), Some(0xF7630C));
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("naranja"), None);
        assert_eq!(parse_hex("#12345"), None);
    }

    #[test]
    fn the_registry_palette_gives_seven_shades() {
        let mut raw = Vec::new();
        for i in 0..8u8 {
            raw.extend_from_slice(&[i, i + 1, i + 2, 0]);
        }
        let s = palette_shades(&raw).unwrap();
        assert_eq!(s[0], 0x000102);
        assert_eq!(s[6], 0x060708);
        assert_eq!(palette_shades(&raw[..20]), None);
    }

    #[test]
    fn own_colour_shades_go_towards_white_and_black() {
        let s = shades_from(0x0078D4);
        assert_eq!(s[3], 0x0078D4);
        assert_eq!(s[0] >> 16, (0xFF as f32 * 0.54).round() as u32);
        assert!(s[4] < 0x0078D4 && s[6] < s[4]);
        assert_eq!(shades_from(0xFF00_0000 | 0x123456)[3], 0x123456);
    }

    #[test]
    fn a_store_theme_accent_is_read_from_its_side() {
        let toml = "font = \"Segoe UI\"\n[dark]\ntext = \"#FFFFFF\"\naccent = \"#FF8800\" # naranja\n[light]\naccent = '#0055AA'\n";
        assert_eq!(theme_accent(toml, true), Some(0xFF8800));
        assert_eq!(theme_accent(toml, false), Some(0x0055AA));
        assert_eq!(theme_accent("[dark]\naccent = \"#FF8800\"\n", false), None);
        assert_eq!(theme_accent("[dark]\naccent_text = \"#000000\"\n", true), None);
        assert_eq!(theme_accent("accent = \"#FF8800\"\n", true), None);
        assert_eq!(theme_accent("[dark]\naccent = \"rojo\"\n", true), None);
    }

    #[test]
    fn the_accent_is_picked_like_rusty_files_does() {
        let win = [0xA, 0xB, 0xC, 0xD, 0xE, 0xF, 0x10];
        // chủ đề cửa hàng được ưu tiên
        assert_eq!(accent(true, Some(0x112233), Some(0x445566), Some(win)), 0x112233);
        // tiếp theo là màu riêng, theo sắc độ nhạt hoặc đậm
        assert_eq!(accent(true, None, Some(0x0078D4), Some(win)), shades_from(0x0078D4)[1]);
        assert_eq!(accent(false, None, Some(0x0078D4), Some(win)), shades_from(0x0078D4)[4]);
        // tiếp theo là Windows
        assert_eq!(accent(true, None, None, Some(win)), 0xB);
        assert_eq!(accent(false, None, None, Some(win)), 0xE);
        // và nếu không có gì, dùng màu của Fluent
        assert_eq!(accent(true, None, None, None), DEFAULT_DARK);
        assert_eq!(accent(false, None, None, None), DEFAULT_LIGHT);
    }

    #[test]
    fn the_notch_accent_keeps_white_readable() {
        let win = [0xA, 0xB, 0xC, 0xD, 0xE, 0xF, 0x10];
        assert_eq!(notch_accent(true, None, None, Some(win)), 0xD, "ở chế độ tối, dùng tông gốc");
        assert_eq!(notch_accent(false, None, None, Some(win)), 0xE, "ở chế độ sáng, dùng tông đậm");
        assert_eq!(notch_accent(true, Some(0x112233), None, Some(win)), 0x112233);
        assert_eq!(notch_accent(true, None, None, None), NOTCHNEIK_BLUE);
        assert_eq!(Color::hex(NOTCHNEIK_BLUE), palette::BLUE);
        let own = Accents {
            own: Some(0x0078D4),
            ..Default::default()
        };
        let s = Skin::new(true, "mica", HyperGlass::default(), own);
        assert_eq!(s.accent, shades_from(0x0078D4)[1]);
        assert_eq!(s.notch_accent, 0x0078D4);
        assert!(s.dark);
    }

    #[test]
    fn a_theme_is_a_folder_name_and_nothing_else() {
        assert!(theme_folder_ok("Nord"));
        for bad in ["", ".", "..", "..\\x", "C:x", "\\\\host\\share", "a/b"] {
            assert!(!theme_folder_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn theme_text_in_utf8_or_utf16() {
        assert_eq!(toml_text(b"accent = 1").as_deref(), Some("accent = 1"));
        assert_eq!(toml_text(b"\xEF\xBB\xBFa").as_deref(), Some("a"));
        let le: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("añ".encode_utf16().flat_map(|u| u.to_le_bytes()))
            .collect();
        assert_eq!(toml_text(&le).as_deref(), Some("añ"));
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain("a".encode_utf16().flat_map(|u| u.to_be_bytes()))
            .collect();
        assert_eq!(toml_text(&be).as_deref(), Some("a"));
        assert_eq!(toml_text(&[0xC3, 0x28]), None);
    }

    #[test]
    fn the_backdrop_of_rusty_files_picks_the_style() {
        assert_eq!(style_for("glass", true), Style::Liquid);
        assert_eq!(style_for("glass", false), Style::Liquid);
        assert_eq!(style_for("acrylic", false), Style::Frost);
        for b in ["mica", "micaalt", "solid", "", "otro"] {
            assert_eq!(style_for(b, true), Style::Classic, "{b} ở chế độ tối");
            assert_eq!(style_for(b, false), Style::Light, "{b} ở chế độ sáng");
        }
        assert_eq!(glass_mode(true), GlassMode::Dark);
        assert_eq!(glass_mode(false), GlassMode::Light);
    }

    #[test]
    fn rusty_files_glass_sliders_drive_notchneiks_glass() {
        let serie = GlassPrefs::defaults(Style::Liquid);
        // Không có thanh trượt, hoặc dùng mặc định của Rusty Files: cho ra mặc định của NotchNeik, theo chế độ sáng/tối.
        let hg_serie = HyperGlass {
            frost: Some(52),
            tint: Some(50),
            refraction: Some(67),
            saturation: Some(62),
        };
        for hg in [HyperGlass::default(), hg_serie] {
            let g = glass_for(Style::Liquid, false, hg);
            assert_eq!(g.mode, GlassMode::Light);
            assert!((g.blur - serie.blur).abs() < 1e-6);
            assert!((g.see_through - serie.see_through).abs() < 1e-6);
            assert!((g.lens - serie.lens).abs() < 1e-6);
            assert!((g.saturation - serie.saturation).abs() < 1e-6);
            assert_eq!(g.rim, serie.rim);
            assert_eq!(g.freeze_in_rest, serie.freeze_in_rest);
        }
        // Tăng độ mờ (frost) làm mờ hơn; tăng độ phủ (tint) làm ít nhìn xuyên hơn; không khúc xạ thì không có hiệu ứng thấu kính.
        let g = glass_for(
            Style::Liquid,
            true,
            HyperGlass {
                frost: Some(100),
                tint: Some(100),
                refraction: Some(0),
                saturation: Some(0),
            },
        );
        assert_eq!(g.mode, GlassMode::Dark);
        assert!(g.blur > serie.blur && g.blur <= BLUR.max);
        assert!(g.see_through < serie.see_through && g.see_through >= SEE_THROUGH.min);
        assert_eq!(g.lens, LENS.min);
        assert_eq!(g.saturation, SATURATION.min);
        // Giá trị lớn hơn 100 được tính như 100.
        let over = glass_for(
            Style::Liquid,
            true,
            HyperGlass {
                frost: Some(250),
                ..Default::default()
            },
        );
        let top = glass_for(
            Style::Liquid,
            true,
            HyperGlass {
                frost: Some(100),
                ..Default::default()
            },
        );
        assert_eq!(over.blur, top.blur);
    }

    #[test]
    fn a_skin_puts_it_all_together() {
        let a = Accents {
            own: Some(0xF7630C),
            ..Default::default()
        };
        let s = Skin::new(false, "acrylic", HyperGlass::default(), a);
        assert_eq!(s.style, Style::Frost);
        assert_eq!(s.glass.mode, GlassMode::Light);
        assert_eq!(s.accent, accent(false, None, Some(0xF7630C), None));
        let s = Skin::new(true, "mica", HyperGlass::default(), Accents::default());
        assert_eq!((s.style, s.accent, s.notch_accent), (Style::Classic, DEFAULT_DARK, NOTCHNEIK_BLUE));
    }

    #[test]
    fn only_notchneiks_blue_takes_the_accent() {
        let accent = Color::hex(0xFF8800);
        assert_eq!(with_accent(palette::BLUE, accent), accent);
        assert_eq!(with_accent(palette::BLUE.with_alpha(0.3), accent), accent.with_alpha(0.3));
        for c in [palette::GREEN, palette::RED, palette::WATER, Color::white(1.0), palette::ON_ACCENT] {
            assert_eq!(with_accent(c, accent), c);
        }
    }

    #[test]
    fn settings_take_the_accent_and_keep_the_rest() {
        let c = settings_colors(&crate::settings_theme::DARK, 0xFF8800);
        assert_eq!(c.selected, Color::hex(0xFF8800));
        assert_eq!(c.on, Color::hex(0xFF8800));
        assert_eq!(c.window, crate::settings_theme::DARK.window);
        assert_eq!(c.accent_text, crate::settings_theme::DARK.accent_text);
    }
}
