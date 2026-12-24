//! Appearance and theme style sections with miniature desktop + live notch cards.

use super::*;

fn shape_section(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let c = ctl.c();
    p.header(ui, ctl, t!("Forma del notch", "Notch shape", "Hình dáng notch"));
    let area = p.free_card(ui, ctl, 122.0);
    let inner = area.inset(14.0, 12.0);
    let gap = 12.0;
    let cw = (inner.w - gap) / 2.0;
    let tiles = [
        (
            NotchShape::Classic,
            wid("set.shape.classic"),
            t!("Notch clásico", "Classic Notch", "Notch cổ điển"),
            t!("Pegado al borde superior", "Attached to top edge", "Dính cạnh trên, có tai lõm"),
        ),
        (
            NotchShape::Floating,
            wid("set.shape.floating"),
            t!("Píldora flotante", "Floating Pill", "Viên thuốc nổi"),
            t!(
                "Separado, 4 esquinas redondeadas",
                "Detached, 4 rounded corners",
                "Tách cạnh trên, bo tròn 4 góc"
            ),
        ),
    ];
    for (i, (shape, id, title, desc)) in tiles.iter().enumerate() {
        let r = Rect::new(inner.x + i as f32 * (cw + gap), inner.y, cw, inner.h);
        let chosen = s.shape == *shape;
        if choice_tile(ui, ctl, *id, r, chosen) {
            s.shape = *shape;
        }
        // Miniature screen preview on the left side of the card
        let screen = Rect::new(r.x + 10.0, r.y + 10.0, 108.0, r.h - 20.0);
        draw_shape_preview(ui, screen, *shape);

        let tx = screen.right() + 12.0;
        let tw = (r.right() - tx - 16.0).max(40.0);
        let title_col = if chosen { c.text } else { c.text.with_alpha(0.92) };
        let title_st = TextStyle::new(12.5).weight(Weight::Semibold).color(title_col);
        let desc_st = TextStyle::new(10.5).color(c.text2).wrap().top();
        ui.c.text(title, Rect::new(tx, r.y + 22.0, tw, 18.0), &title_st);
        ui.c.text(desc, Rect::new(tx, r.y + 42.0, tw, 36.0), &desc_st);
        if chosen {
            draw_selected_badge(ui, r, c);
        }
    }
}

fn draw_shape_preview(ui: &mut Ui, r: Rect, shape: NotchShape) {
    ui.c.clip(r);
    ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0x132033), Color::hex(0x281D3D), true);
    ui.c.fill_circle_glow(
        Point::new(r.x + r.w * 0.72, r.y + r.h * 0.52),
        r.w * 0.45,
        palette::AURORA_CYAN.with_alpha(0.26),
    );
    let dock = Rect::new(r.center().x - r.w * 0.24, r.bottom() - 8.0, r.w * 0.48, 3.5);
    ui.c.fill_rrect(dock, 1.75, Color::white(0.22));

    let nw = (r.w * 0.56).max(44.0);
    let nh = 16.0;
    match shape {
        NotchShape::Classic => {
            use notchneik_core::svgpath::Seg;
            let (x0, x1, y0, y1) = (r.center().x - nw / 2.0, r.center().x + nw / 2.0, r.y, r.y + nh);
            let rad = 7.0f32;
            let sh = 5.0f32;
            let segs = [
                Seg::MoveTo(x0 - sh, y0),
                Seg::ArcTo(sh, sh, 0.0, false, true, x0, y0 + sh),
                Seg::LineTo(x0, y1 - rad),
                Seg::ArcTo(rad, rad, 0.0, false, false, x0 + rad, y1),
                Seg::LineTo(x1 - rad, y1),
                Seg::ArcTo(rad, rad, 0.0, false, false, x1, y1 - rad),
                Seg::LineTo(x1, y0 + sh),
                Seg::ArcTo(sh, sh, 0.0, false, true, x1 + sh, y0),
                Seg::Close,
            ];
            ui.c.path(&segs, Some(Color::hex(0x04060A)), None);
            let ny = y0 + nh * 0.52;
            ui.c.fill_circle(Point::new(x0 + 9.0, ny), 2.1, palette::AURORA_CYAN);
            for (k, bh) in [2.6f32, 5.2, 3.4].iter().enumerate() {
                let bx = x1 - 14.0 + k as f32 * 3.2;
                ui.c.fill_rrect(Rect::new(bx, ny - bh / 2.0, 1.8, *bh), 0.9, palette::AURORA_CYAN.with_alpha(0.85));
            }
        }
        NotchShape::Floating => {
            let notch = Rect::new(r.center().x - nw / 2.0, r.y + 7.0, nw, nh);
            let rad = nh / 2.0;
            ui.c.fill_rrect(notch.offset(0.0, 2.0), rad, Color::black(0.35));
            ui.c.fill_rrect(notch, rad, Color::hex(0x04060A));
            ui.c.stroke_rrect(notch, rad, Color::white(0.24), 0.9);
            let ny = notch.center().y;
            ui.c.fill_circle(Point::new(notch.x + 9.0, ny), 2.1, palette::AURORA_CYAN);
            for (k, bh) in [2.6f32, 5.2, 3.4].iter().enumerate() {
                let bx = notch.right() - 14.0 + k as f32 * 3.2;
                ui.c.fill_rrect(Rect::new(bx, ny - bh / 2.0, 1.8, *bh), 0.9, palette::AURORA_CYAN.with_alpha(0.85));
            }
        }
    }
    ui.c.unclip();
    ui.c.stroke_rrect(r.inset(0.5, 0.5), 8.5, Color::white(0.14), 1.0);
}

fn styles(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let c = ctl.c();
    p.header(ui, ctl, t!("Estilo", "Style", "Kiểu dáng"));
    let area = p.free_card(ui, ctl, STYLE_H);
    const STYLES: [(Style, Text); 5] = [
        (Style::Classic, Text::new("Clásico", "Classic", "Cổ điển")),
        (Style::Smoke, Text::new("Ahumado", "Smoked", "Khói")),
        (Style::Frost, Text::new("Esmerilado", "Frosted", "Kính mờ")),
        (Style::Liquid, Text::new("Líquido", "Liquid", "Kính lỏng")),
        (Style::Light, Text::new("Claro", "Light", "Sáng")),
    ];
    let addon = crate::addon::layout().is_addon();
    let following = follows_rusty_skin(s);
    let n = STYLES.len() + usize::from(addon);
    let gap = 10.0;
    let w = ((area.w - 28.0 - gap * (n - 1) as f32) / n as f32).min(104.0);
    let h = (w * 0.60).clamp(50.0, 62.0);
    let x0 = area.x + (area.w - (w * n as f32 + gap * (n - 1) as f32)) / 2.0;
    let tile = |i: usize| Rect::new(x0 + i as f32 * (w + gap), area.y + 13.0, w, h);
    let name_at = |ui: &mut Ui, r: Rect, name: &str, chosen: bool| {
        let weight = if chosen { Weight::Bold } else { Weight::Medium };
        let col = if chosen { c.text } else { c.text2 };
        let st = TextStyle::new(11.0).weight(weight).color(col).center();
        ui.c.text(name, Rect::new(r.x - 4.0, r.bottom() + 6.0, r.w + 8.0, 16.0), &st);
    };
    if addon {
        let r = tile(0);
        if choice_tile(ui, ctl, wid("set.style.rusty"), r, following) {
            s.follow_rusty_skin = true;
        }
        draw_desktop_preview(ui, r, None, s.shape, c.on);
        if following {
            draw_selected_badge(ui, r, c);
        }
        name_at(ui, r, "Rusty Files", following);
    }
    for (i, (style, name)) in STYLES.iter().enumerate() {
        let r = tile(i + usize::from(addon));
        let chosen = !following && s.style == *style;
        if choice_tile(ui, ctl, wid_n("set.style", i as u64), r, chosen) {
            s.follow_rusty_skin = false;
            s.choose_style(*style);
        }
        draw_desktop_preview(ui, r, Some(*style), s.shape, c.selected);
        if chosen {
            draw_selected_badge(ui, r, c);
        }
        name_at(ui, r, name, chosen);
    }
    if following {
        p.note(
            ui,
            ctl,
            t!(
                "El notch sigue el tema, el color de énfasis y el fondo de Rusty Files (cristal, acrílico o sólido). Su estilo y su cristal de aquí se guardan para cuando elija otro.",
                "The notch follows Rusty Files' theme, accent colour and backdrop (glass, acrylic or solid). Your own style and glass here are kept for when you pick another one.",
                "Notch đồng bộ chủ đề, màu nhấn và nền của Rusty Files (kính, acrylic hoặc đặc). Kiểu dáng và kính riêng của bạn vẫn được giữ lại khi đổi sang kiểu khác."
            ),
        );
    }
}

fn draw_selected_badge(ui: &mut Ui, r: Rect, c: &notchneik_core::settings_theme::SettingsColors) {
    let dot = Point::new(r.right() - 8.0, r.bottom() - 8.0);
    ui.c.fill_circle(dot, 4.5, c.selected);
    ui.c.stroke_circle(dot, 4.5, c.card, 1.2);
}

/// Fresh miniature desktop monitor screen showing a sleek wallpaper gradient,
/// minimal bottom taskbar dock, and live top-edge NotchNeik island for each style.
fn draw_desktop_preview(ui: &mut Ui, r: Rect, style: Option<Style>, shape: NotchShape, accent: Color) {
    ui.c.clip(r);
    match style {
        None => {
            // Rusty Files dynamic dual-tone wallpaper
            ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0x0F172A), Color::hex(0x1E293B), false);
            ui.c.fill_rect(Rect::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h), Color::hex(0xE2E8F0));
        }
        Some(Style::Light) => {
            // Bright airy sky/alabaster wallpaper
            ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0xDBEAFE), Color::hex(0xEDE9FE), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.25, r.y + r.h * 0.35),
                r.w * 0.45,
                Color::hex(0xFFFFFF).with_alpha(0.75),
            );
        }
        Some(Style::Classic) => {
            ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0x0C1220), Color::hex(0x1A2238), false);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.78, r.y + r.h * 0.65),
                r.w * 0.45,
                palette::AURORA_INDIGO.with_alpha(0.28),
            );
        }
        Some(Style::Smoke) => {
            ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0x132033), Color::hex(0x281D3D), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.3, r.y + r.h * 0.45),
                r.w * 0.42,
                palette::AURORA_CYAN.with_alpha(0.32),
            );
        }
        Some(Style::Frost) => {
            ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0x1E3A5F), Color::hex(0x4C1D95), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.7, r.y + r.h * 0.25),
                r.w * 0.5,
                Color::hex(0x38BDF8).with_alpha(0.35),
            );
        }
        Some(Style::Liquid) => {
            ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0x0891B2), Color::hex(0x7C3AED), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.5, r.y + r.h * 0.32),
                r.w * 0.52,
                Color::hex(0x67E8F9).with_alpha(0.40),
            );
        }
    }

    // Minimalist bottom taskbar dock strip
    let dock = Rect::new(r.center().x - r.w * 0.24, r.bottom() - 7.0, r.w * 0.48, 3.5);
    let dock_col = if style == Some(Style::Light) {
        Color::rgba(0.06, 0.09, 0.16, 0.18)
    } else {
        Color::white(0.22)
    };
    ui.c.fill_rrect(dock, 1.75, dock_col);

    // Sculpted live top-edge notch or floating pill preview
    let nw = (r.w * 0.58).max(40.0);
    let nh = (r.h * 0.27).max(14.0);
    let is_floating = shape == NotchShape::Floating;
    let (notch, rad) = if is_floating {
        let nh_pill = (nh - 2.0).max(12.0);
        (Rect::new(r.center().x - nw / 2.0, r.y + 4.5, nw, nh_pill), nh_pill / 2.0)
    } else {
        (Rect::new(r.center().x - nw / 2.0, r.y - 2.0, nw, nh), nh * 0.42)
    };
    if is_floating {
        ui.c.fill_rrect(notch.offset(0.0, 1.5), rad, Color::black(0.28));
    }
    match style {
        None => {
            ui.c.fill_rrect(notch, rad, Color::hex(0x05070B));
            let half = Rect::new(notch.center().x, notch.y, notch.w / 2.0, notch.h);
            ui.c.clip(half);
            ui.c.fill_rrect(notch, rad, Color::hex(0xF8FAFC));
            ui.c.unclip();
            ui.c.stroke_rrect(notch, rad, accent.with_alpha(0.75), 1.0);
        }
        Some(Style::Classic) => {
            ui.c.fill_rrect(notch, rad, Color::hex(0x020408));
            if is_floating {
                ui.c.stroke_rrect(notch, rad, Color::white(0.18), 0.8);
            }
        }
        Some(Style::Smoke) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(0.04, 0.06, 0.11, 0.78));
            ui.c.stroke_rrect(notch, rad, Color::white(0.24), 0.9);
        }
        Some(Style::Frost) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(0.88, 0.92, 1.0, 0.26));
            ui.c.stroke_rrect(notch, rad, Color::white(0.36), 1.0);
        }
        Some(Style::Liquid) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(1.0, 1.0, 1.0, 0.20));
            ui.c.stroke_rrect_gradient(
                notch,
                rad,
                palette::AURORA_CYAN.with_alpha(0.9),
                palette::AURORA_VIOLET.with_alpha(0.9),
                1.2,
            );
        }
        Some(Style::Light) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(0.98, 0.99, 1.0, 0.95));
            ui.c.stroke_rrect(notch, rad, Color::rgba(0.06, 0.09, 0.16, 0.12), 0.9);
        }
    }

    // Mini status dot + equalizer bars inside the notch
    let ny = if is_floating { notch.center().y } else { notch.y + nh * 0.56 };
    let dot_col = if style == Some(Style::Light) {
        palette::AURORA_INDIGO
    } else {
        palette::AURORA_CYAN
    };
    ui.c.fill_circle(Point::new(notch.x + 8.0, ny), 2.0, dot_col);
    for (k, bh) in [2.5f32, 5.0, 3.2].iter().enumerate() {
        let bx = notch.right() - 13.0 + k as f32 * 3.2;
        ui.c.fill_rrect(Rect::new(bx, ny - bh / 2.0, 1.8, *bh), 0.9, dot_col.with_alpha(0.85));
    }
    ui.c.unclip();
    ui.c.stroke_rrect(r.inset(0.5, 0.5), 8.5, Color::white(0.14), 1.0);
}

fn follows_rusty_skin(s: &Settings) -> bool {
    s.follow_rusty_skin && crate::addon::layout().is_addon()
}

pub(super) fn appearance(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    shape_section(ui, ctl, p, s);
    styles(ui, ctl, p, s);
    if !follows_rusty_skin(s) {
        glass_controls::draw(ui, ctl, p, s);
    }
    p.header(
        ui,
        ctl,
        t!("Reloj y estilo cerrado", "Closed notch & clock", "Notch đóng & đồng hồ"),
    );
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::Plain, RowKind::Plain]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.minimal",
        Some((Icon::Minus, palette::AURORA_SKY)),
        t!("Minimalista", "Minimal", "Tối giản"),
        Some(t!(
            "El notch cerrado se queda en una raya",
            "The closed notch shrinks to a thin line",
            "Notch khi đóng thu gọn thành một vạch mảnh"
        )),
        &mut s.minimal,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.clock_date",
        Some((Icon::Clock, palette::AURORA_INDIGO)),
        t!(
            "Fecha completa en el notch cerrado",
            "Full date on the closed notch",
            "Hiển thị ngày đầy đủ khi đóng"
        ),
        Some(t!(
            "Junto a la hora; el notch se ensancha",
            "Next to the time; the notch gets wider",
            "Nằm cạnh đồng hồ; notch sẽ rộng hơn"
        )),
        &mut s.clock_date,
    );
    let slot = row(
        ui,
        rows[2],
        None,
        t!("Formato de hora", "Time format", "Định dạng giờ"),
        None,
        SEGMENTED_W,
        ctl.c(),
    );
    const FORMATS: [TimeFormat; 3] = [TimeFormat::System, TimeFormat::H24, TimeFormat::H12];
    let at = FORMATS.iter().position(|f| *f == s.time_format).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.time_format"),
        slot,
        &[t!("Como Windows", "Like Windows", "Theo Windows"), "24 h", "12 h"],
        at,
    ) {
        s.time_format = FORMATS[i];
    }
    let slot = row(
        ui,
        rows[3],
        None,
        t!("Formato de fecha", "Date format", "Định dạng ngày"),
        None,
        SEGMENTED_W,
        ctl.c(),
    );
    const DATES: [DateFormat; 4] = [DateFormat::Full, DateFormat::Short, DateFormat::DayMonth, DateFormat::Numeric];
    let at = DATES.iter().position(|f| *f == s.date_format).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.date_format"),
        slot,
        &[
            t!("Completa", "Full", "Đầy đủ"),
            t!("Corta", "Short", "Ngắn"),
            t!("Día y mes", "Day and month", "Ngày/tháng"),
            t!("Números", "Numbers", "Số"),
        ],
        at,
    ) {
        s.date_format = DATES[i];
    }

    p.header(ui, ctl, t!("Ocultar el notch", "Hide the notch", "Ẩn notch"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.capture",
        Some((Icon::Monitor, palette::AURORA_VIOLET)),
        t!(
            "En capturas y al compartir pantalla",
            "In screenshots and screen sharing",
            "Khi chụp và chia sẻ màn hình"
        ),
        Some(t!(
            "Capturas, grabaciones y videollamadas no lo ven",
            "Screenshots, recordings and video calls don't show it",
            "Ảnh chụp, quay màn hình và gọi video sẽ không thấy notch"
        )),
        &mut s.hide_in_capture,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.fullscreen",
        Some((Icon::Play, palette::ORANGE)),
        t!("En pantalla completa", "In full screen", "Khi toàn màn hình"),
        Some(t!(
            "Juegos, vídeos y presentaciones",
            "Games, videos and presentations",
            "Trò chơi, video và bản trình chiếu"
        )),
        &mut s.hide_fullscreen,
    );
    if s.style.is_glass() && !s.hide_in_capture {
        p.note(
            ui,
            ctl,
            t!(
                "Sin ocultarse en capturas, el Esmerilado y el Líquido se ven como el Ahumado: el cristal necesita copiar lo que hay detrás sin copiarse a sí mismo.",
                "If the notch isn't hidden from captures, Frosted and Liquid look like Smoked: the glass has to copy what's behind it without copying itself.",
                "Nếu không ẩn khỏi ảnh chụp, kiểu Kính mờ và Kính lỏng sẽ giống kiểu Khói: hiệu ứng kính cần sao chép nền phía sau mà không tự chụp lại chính nó."
            ),
        );
    }
}
