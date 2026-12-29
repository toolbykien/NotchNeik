//! Mục Giao diện và kiểu dáng kèm bản xem trước màn hình thu nhỏ và notch sống.

use super::*;

fn shape_section(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let c = ctl.c();
    p.header(ui, ctl, t!("Shape & style", "Hình dáng & kiểu dáng"));
    let area = p.free_card(ui, ctl, 72.0);
    let inner = area.inset(10.0, 8.0);
    let gap = 10.0;
    let cw = (inner.w - gap) / 2.0;
    let tiles = [
        (
            NotchShape::Classic,
            wid("set.shape.classic"),
            t!("Classic Notch", "Notch cổ điển"),
            t!("Attached to top edge", "Dính cạnh trên, có tai lõm"),
        ),
        (
            NotchShape::Floating,
            wid("set.shape.floating"),
            t!("Floating Pill", "Viên thuốc nổi"),
            t!("Detached, 4 rounded corners", "Tách cạnh trên, bo tròn 4 góc"),
        ),
    ];
    for (i, (shape, id, title, desc)) in tiles.iter().enumerate() {
        let r = Rect::new(inner.x + i as f32 * (cw + gap), inner.y, cw, inner.h);
        let chosen = s.shape == *shape;
        if choice_tile(ui, ctl, *id, r, chosen) {
            s.shape = *shape;
        }
        // Hình minh họa thu nhỏ gọn gàng ở bên trái thẻ
        let screen = Rect::new(r.x + 7.0, r.y + 7.0, 68.0, r.h - 14.0);
        draw_shape_preview(ui, screen, *shape);

        let tx = screen.right() + 10.0;
        let tw = (r.right() - tx - 10.0).max(40.0);
        let title_col = if chosen { c.text } else { c.text.with_alpha(0.92) };
        let title_st = TextStyle::new(12.0).weight(Weight::Semibold).color(title_col);
        let desc_st = TextStyle::new(10.0).color(c.text2);
        ui.c.text(title, Rect::new(tx, r.y + 11.0, tw, 16.0), &title_st);
        ui.c.text(desc, Rect::new(tx, r.y + 29.0, tw, 15.0), &desc_st);
    }
}

fn draw_shape_preview(ui: &mut Ui, r: Rect, shape: NotchShape) {
    ui.c.clip(r);
    ui.c.fill_rrect_gradient(r, 7.0, Color::hex(0x132033), Color::hex(0x281D3D), true);
    ui.c.fill_circle_glow(
        Point::new(r.x + r.w * 0.72, r.y + r.h * 0.62),
        r.w * 0.45,
        palette::AURORA_CYAN.with_alpha(0.24),
    );

    let nw = (r.w * 0.56).max(34.0);
    let nh = 12.0;
    match shape {
        NotchShape::Classic => {
            use notchneik_core::svgpath::Seg;
            let (x0, x1, y0, y1) = (r.center().x - nw / 2.0, r.center().x + nw / 2.0, r.y, r.y + nh);
            let rad = 5.5f32;
            let sh = 4.0f32;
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
            ui.c.fill_circle(Point::new(x0 + 7.0, ny), 1.6, palette::AURORA_CYAN);
            for (k, bh) in [2.2f32, 4.2, 2.8].iter().enumerate() {
                let bx = x1 - 11.0 + k as f32 * 2.6;
                ui.c.fill_rrect(Rect::new(bx, ny - bh / 2.0, 1.5, *bh), 0.75, palette::AURORA_CYAN.with_alpha(0.85));
            }
        }
        NotchShape::Floating => {
            let notch = Rect::new(r.center().x - nw / 2.0, r.y + 5.5, nw, nh);
            let rad = nh / 2.0;
            ui.c.fill_rrect(notch.offset(0.0, 1.5), rad, Color::black(0.32));
            ui.c.fill_rrect(notch, rad, Color::hex(0x04060A));
            ui.c.stroke_rrect(notch, rad, Color::white(0.24), 0.8);
            let ny = notch.center().y;
            ui.c.fill_circle(Point::new(notch.x + 7.0, ny), 1.6, palette::AURORA_CYAN);
            for (k, bh) in [2.2f32, 4.2, 2.8].iter().enumerate() {
                let bx = notch.right() - 11.0 + k as f32 * 2.6;
                ui.c.fill_rrect(Rect::new(bx, ny - bh / 2.0, 1.5, *bh), 0.75, palette::AURORA_CYAN.with_alpha(0.85));
            }
        }
    }
    ui.c.unclip();
    ui.c.stroke_rrect(r.inset(0.5, 0.5), 6.5, Color::white(0.14), 1.0);
}

fn styles(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let c = ctl.c();
    let area = p.free_card(ui, ctl, STYLE_H);
    const STYLES: [(Style, Text); 5] = [
        (Style::Classic, Text::new("Classic", "Cổ điển")),
        (Style::Smoke, Text::new("Smoked", "Khói")),
        (Style::Frost, Text::new("Frosted", "Kính mờ")),
        (Style::Liquid, Text::new("Liquid", "Kính lỏng")),
        (Style::Light, Text::new("Light", "Sáng")),
    ];
    let addon = crate::addon::layout().is_addon();
    let following = follows_rusty_skin(s);
    let n = STYLES.len() + usize::from(addon);
    let gap = 8.0;
    let w = ((area.w - 22.0 - gap * (n - 1) as f32) / n as f32).min(108.0);
    let h = 40.0;
    let x0 = area.x + (area.w - (w * n as f32 + gap * (n - 1) as f32)) / 2.0;
    let tile = |i: usize| Rect::new(x0 + i as f32 * (w + gap), area.y + 9.0, w, h);
    let name_at = |ui: &mut Ui, r: Rect, name: &str, chosen: bool| {
        let weight = if chosen { Weight::Bold } else { Weight::Medium };
        let col = if chosen { c.text } else { c.text2 };
        let st = TextStyle::new(10.5).weight(weight).color(col).center();
        ui.c.text(name, Rect::new(r.x - 2.0, r.bottom() + 5.0, r.w + 4.0, 15.0), &st);
    };
    if addon {
        let r = tile(0);
        if choice_tile(ui, ctl, wid("set.style.rusty"), r, following) {
            s.follow_rusty_skin = true;
        }
        draw_desktop_preview(ui, r, None, s.shape, c.on);
        name_at(ui, r, "Mahpneik", following);
    }
    for (i, (style, name)) in STYLES.iter().enumerate() {
        let r = tile(i + usize::from(addon));
        let chosen = !following && s.style == *style;
        if choice_tile(ui, ctl, wid_n("set.style", i as u64), r, chosen) {
            s.follow_rusty_skin = false;
            s.choose_style(*style);
        }
        draw_desktop_preview(ui, r, Some(*style), s.shape, c.selected);
        name_at(ui, r, name, chosen);
    }
    if following {
        p.note(
            ui,
            ctl,
            t!(
                "The notch follows theme, accent colour and backdrop (glass, acrylic or solid). Your own style and glass here are kept for when you pick another one.",
                "Notch đồng bộ chủ đề, màu nhấn và nền. Kiểu dáng và kính riêng của bạn vẫn được giữ lại khi đổi sang kiểu khác."
            ),
        );
    }
}

/// Màn hình thu nhỏ gọn gàng minh họa nền gradient và notch theo từng kiểu dáng.
fn draw_desktop_preview(ui: &mut Ui, r: Rect, style: Option<Style>, shape: NotchShape, accent: Color) {
    ui.c.clip(r);
    match style {
        None => {
            ui.c.fill_rrect_gradient(r, 7.0, Color::hex(0x0F172A), Color::hex(0x1E293B), false);
            ui.c.fill_rect(Rect::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h), Color::hex(0xE2E8F0));
        }
        Some(Style::Light) => {
            ui.c.fill_rrect_gradient(r, 7.0, Color::hex(0xDBEAFE), Color::hex(0xEDE9FE), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.25, r.y + r.h * 0.35),
                r.w * 0.42,
                Color::hex(0xFFFFFF).with_alpha(0.75),
            );
        }
        Some(Style::Classic) => {
            ui.c.fill_rrect_gradient(r, 7.0, Color::hex(0x0C1220), Color::hex(0x1A2238), false);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.78, r.y + r.h * 0.65),
                r.w * 0.42,
                palette::AURORA_INDIGO.with_alpha(0.26),
            );
        }
        Some(Style::Smoke) => {
            ui.c.fill_rrect_gradient(r, 7.0, Color::hex(0x132033), Color::hex(0x281D3D), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.3, r.y + r.h * 0.45),
                r.w * 0.40,
                palette::AURORA_CYAN.with_alpha(0.30),
            );
        }
        Some(Style::Frost) => {
            ui.c.fill_rrect_gradient(r, 7.0, Color::hex(0x1E3A5F), Color::hex(0x4C1D95), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.7, r.y + r.h * 0.25),
                r.w * 0.45,
                Color::hex(0x38BDF8).with_alpha(0.32),
            );
        }
        Some(Style::Liquid) => {
            ui.c.fill_rrect_gradient(r, 7.0, Color::hex(0x0891B2), Color::hex(0x7C3AED), true);
            ui.c.fill_circle_glow(
                Point::new(r.x + r.w * 0.5, r.y + r.h * 0.35),
                r.w * 0.48,
                Color::hex(0x67E8F9).with_alpha(0.38),
            );
        }
    }

    // Xem trước notch dính cạnh trên hoặc viên thuốc nổi
    let nw = (r.w * 0.56).max(36.0);
    let nh = 12.0;
    let is_floating = shape == NotchShape::Floating;
    let (notch, rad) = if is_floating {
        (Rect::new(r.center().x - nw / 2.0, r.y + 4.5, nw, nh), nh / 2.0)
    } else {
        (Rect::new(r.center().x - nw / 2.0, r.y - 2.0, nw, nh + 1.5), (nh + 1.5) * 0.42)
    };
    if is_floating {
        ui.c.fill_rrect(notch.offset(0.0, 1.2), rad, Color::black(0.28));
    }
    match style {
        None => {
            ui.c.fill_rrect(notch, rad, Color::hex(0x05070B));
            let half = Rect::new(notch.center().x, notch.y, notch.w / 2.0, notch.h);
            ui.c.clip(half);
            ui.c.fill_rrect(notch, rad, Color::hex(0xF8FAFC));
            ui.c.unclip();
            ui.c.stroke_rrect(notch, rad, accent.with_alpha(0.75), 0.9);
        }
        Some(Style::Classic) => {
            ui.c.fill_rrect(notch, rad, Color::hex(0x020408));
            if is_floating {
                ui.c.stroke_rrect(notch, rad, Color::white(0.18), 0.75);
            }
        }
        Some(Style::Smoke) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(0.04, 0.06, 0.11, 0.78));
            ui.c.stroke_rrect(notch, rad, Color::white(0.24), 0.85);
        }
        Some(Style::Frost) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(0.88, 0.92, 1.0, 0.26));
            ui.c.stroke_rrect(notch, rad, Color::white(0.36), 0.9);
        }
        Some(Style::Liquid) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(1.0, 1.0, 1.0, 0.20));
            ui.c.stroke_rrect_gradient(
                notch,
                rad,
                palette::AURORA_CYAN.with_alpha(0.9),
                palette::AURORA_VIOLET.with_alpha(0.9),
                1.1,
            );
        }
        Some(Style::Light) => {
            ui.c.fill_rrect(notch, rad, Color::rgba(0.98, 0.99, 1.0, 0.95));
            ui.c.stroke_rrect(notch, rad, Color::rgba(0.06, 0.09, 0.16, 0.12), 0.85);
        }
    }

    let ny = if is_floating {
        notch.center().y
    } else {
        notch.y + (nh + 1.5) * 0.56
    };
    let dot_col = if style == Some(Style::Light) {
        palette::AURORA_INDIGO
    } else {
        palette::AURORA_CYAN
    };
    ui.c.fill_circle(Point::new(notch.x + 6.5, ny), 1.6, dot_col);
    for (k, bh) in [2.0f32, 4.0, 2.6].iter().enumerate() {
        let bx = notch.right() - 10.5 + k as f32 * 2.5;
        ui.c.fill_rrect(Rect::new(bx, ny - bh / 2.0, 1.4, *bh), 0.7, dot_col.with_alpha(0.85));
    }
    ui.c.unclip();
    ui.c.stroke_rrect(r.inset(0.5, 0.5), 6.5, Color::white(0.14), 1.0);
}

fn follows_rusty_skin(s: &Settings) -> bool {
    s.follow_rusty_skin && crate::addon::layout().is_addon()
}

fn display_and_position(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, displays: &[Display]) {
    let c = ctl.c();
    p.header(ui, ctl, t!("Display & position", "Màn hình & vị trí"));
    let list: Vec<(String, String, bool)> = displays.iter().map(|d| (d.id.clone(), d.name.clone(), d.primary)).collect();
    let chosen = choose_monitor(&s.monitor, &list).map(|d| d.0.clone());
    let area = p.free_card(ui, ctl, MONITORS_H);

    // Ánh sáng nền dịu phía sau các màn hình
    ui.c.fill_circle_glow(area.center(), area.h * 0.85, c.selected.with_alpha(0.06));

    let rects: Vec<(i32, i32, i32, i32)> = displays
        .iter()
        .map(|d| (d.rect.left, d.rect.top, d.rect.right, d.rect.bottom))
        .collect();
    for (i, (m, d)) in fit_monitors(&rects, area.inset(20.0, 9.0)).iter().zip(displays).enumerate() {
        let screen = m.inset(3.0, 3.0);
        let resp = ui.interact(wid_n("set.monitor", i as u64), screen, CursorKind::Hand);
        let on = chosen.as_deref() == Some(d.id.as_str());

        // Chân đế và cổ màn hình tối giản phía dưới
        let neck_w = (screen.w * 0.14).clamp(8.0, 18.0);
        let neck = Rect::new(screen.center().x - neck_w / 2.0, screen.bottom(), neck_w, 4.0);
        let base_w = (screen.w * 0.32).clamp(22.0, 42.0);
        let base = Rect::new(screen.center().x - base_w / 2.0, neck.bottom(), base_w, 2.0);
        let stand_col = if on { c.selected.with_alpha(0.65) } else { c.off.with_alpha(0.45) };
        ui.c.fill_rect(neck, stand_col);
        ui.c.fill_rrect(base, 1.0, stand_col);

        // Viền màn hình và bề mặt hiển thị
        if on {
            ui.c.stroke_rrect(screen.inset(-2.5, -2.5), 9.5, c.selected.with_alpha(0.14), 2.0);
            ui.c.fill_rrect_gradient(screen, 7.0, Color::hex(0x1E2533), Color::hex(0x171C28), true);
            ui.c.stroke_rrect(screen, 7.0, c.selected, 1.5);
        } else {
            let fill = if resp.hovered { c.hover } else { c.window };
            ui.c.fill_rrect(screen, 7.0, fill);
            ui.c.stroke_rrect(screen.inset(0.5, 0.5), 6.5, c.border, 1.0);
        }

        // Viên notch NotchNeik ở cạnh trên màn hình đang chọn
        let nw = (screen.w * 0.34).clamp(20.0, 38.0);
        let notch = Rect::new(screen.center().x - nw / 2.0, screen.y + 1.0, nw, 4.5);
        ui.c.fill_rrect(notch, 2.25, if on { c.selected } else { c.off.with_alpha(0.35) });

        let txt_col = if on { Color::hex(0xFFFFFF) } else { c.text };
        let num = TextStyle::new(14.0).weight(Weight::Bold).color(txt_col).center();
        let num_y = if d.primary {
            screen.center().y - 12.0
        } else {
            screen.center().y - 8.0
        };
        ui.c.text(&(i + 1).to_string(), Rect::new(screen.x, num_y, screen.w, 18.0), &num);
        if d.primary {
            let pill_w = 42.0;
            let badge = Rect::new(screen.center().x - pill_w / 2.0, screen.center().y + 5.0, pill_w, 12.0);
            ui.c.fill_rrect(badge, 6.0, if on { Color::white(0.16) } else { c.hover });
            let st = TextStyle::new(9.0).weight(Weight::Semibold).color(txt_col).center();
            ui.c.text(t!("Main", "Chính"), badge, &st);
        }
        if resp.clicked {
            s.monitor = MonitorChoice::Device {
                id: d.id.clone(),
                name: d.name.clone(),
            };
        }
    }

    // Một thẻ Bento gọn duy nhất cho 4 thiết lập màn hình & vị trí.
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::TwoLine, RowKind::TwoLine]);
    let mut main = s.monitor == MonitorChoice::Primary;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.monitor.main",
        Some((Icon::Monitor, palette::AURORA_SKY)),
        t!("Follow the main display", "Theo màn hình chính"),
        Some(t!(
            "If the main display changes, the notch moves with it",
            "Khi đổi màn hình chính, notch sẽ tự chuyển theo"
        )),
        &mut main,
    );
    if main != (s.monitor == MonitorChoice::Primary) {
        s.monitor = if main {
            MonitorChoice::Primary
        } else {
            displays
                .iter()
                .find(|d| Some(d.id.as_str()) == chosen.as_deref())
                .map_or(MonitorChoice::Primary, |d| MonitorChoice::Device {
                    id: d.id.clone(),
                    name: d.name.clone(),
                })
        };
    }

    let pct = notchneik_core::i18n::percent((s.scale * 100.0).round() as u32);
    let scale_slot = row(
        ui,
        rows[1],
        Some((Icon::Sliders, palette::AURORA_VIOLET)),
        t!("Notch size", "Kích thước notch"),
        Some(&pct),
        SLIDER_W,
        ctl.c(),
    );
    if let Some(v) = slider(ui, ctl, wid("set.scale"), scale_slot, s.scale, (0.8, 1.6, 0.05)) {
        s.scale = (v * 100.0).round() / 100.0;
    }

    let pos_slot = row(
        ui,
        rows[2],
        Some((Icon::Grid, palette::AURORA_CYAN)),
        t!("Anchor edge", "Vị trí neo"),
        Some(t!(
            "Snap Notch to the left, center or right of the top edge",
            "Neo Notch ở bên trái, giữa hoặc bên phải cạnh trên"
        )),
        SEGMENTED_W,
        ctl.c(),
    );
    const ANCHORS: [notchneik_core::settings::NotchAnchor; 3] = [
        notchneik_core::settings::NotchAnchor::TopLeft,
        notchneik_core::settings::NotchAnchor::TopCenter,
        notchneik_core::settings::NotchAnchor::TopRight,
    ];
    let cur_a = ANCHORS.iter().position(|a| *a == s.anchor).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.anchor"),
        pos_slot,
        &[t!("Left", "Trái"), t!("Center", "Giữa"), t!("Right", "Phải")],
        cur_a,
    ) {
        s.anchor = ANCHORS[i];
        s.offset_x = 0;
        s.offset_y = 0;
    }

    let off_sub = format!("X: {} dp · Y: {} dp", s.offset_x, s.offset_y);
    let reset_slot = row(
        ui,
        rows[3],
        Some((Icon::Reset, palette::AURORA_INDIGO)),
        t!("Reset drag offset", "Đặt lại vị trí kéo thả"),
        Some(&off_sub),
        110.0,
        ctl.c(),
    );
    if link_button(ui, ctl, wid("set.anchor.reset"), reset_slot, t!("Reset", "Đặt lại")) {
        s.offset_x = 0;
        s.offset_y = 0;
    }
    p.note(
        ui,
        ctl,
        t!(
            "Click a display above to move the notch, or hold Alt and drag it freely.",
            "Nhấn vào một màn hình ở trên để đặt notch, hoặc giữ phím Alt và kéo để di chuyển tự do."
        ),
    );
}

pub(super) fn appearance(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, displays: &[Display]) {
    shape_section(ui, ctl, p, s);
    styles(ui, ctl, p, s);
    if !follows_rusty_skin(s) {
        glass_controls::draw(ui, ctl, p, s);
    }
    display_and_position(ui, ctl, p, s, displays);
    p.header(ui, ctl, t!("Closed notch & clock", "Notch đóng & đồng hồ"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::Plain, RowKind::Plain]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.minimal",
        Some((Icon::Minus, palette::AURORA_SKY)),
        t!("Minimal", "Tối giản"),
        Some(t!(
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
        t!("Full date on the closed notch", "Hiển thị ngày đầy đủ khi đóng"),
        Some(t!("Next to the time; the notch gets wider", "Nằm cạnh đồng hồ; notch sẽ rộng hơn")),
        &mut s.clock_date,
    );
    let slot = row(ui, rows[2], None, t!("Time format", "Định dạng giờ"), None, SEGMENTED_W, ctl.c());
    const FORMATS: [TimeFormat; 3] = [TimeFormat::System, TimeFormat::H24, TimeFormat::H12];
    let at = FORMATS.iter().position(|f| *f == s.time_format).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.time_format"),
        slot,
        &[t!("Like Windows", "Theo Windows"), "24 h", "12 h"],
        at,
    ) {
        s.time_format = FORMATS[i];
    }
    let slot = row(ui, rows[3], None, t!("Date format", "Định dạng ngày"), None, SEGMENTED_W, ctl.c());
    const DATES: [DateFormat; 4] = [DateFormat::Full, DateFormat::Short, DateFormat::DayMonth, DateFormat::Numeric];
    let at = DATES.iter().position(|f| *f == s.date_format).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.date_format"),
        slot,
        &[
            t!("Full", "Đầy đủ"),
            t!("Short", "Ngắn"),
            t!("Day and month", "Ngày/tháng"),
            t!("Numbers", "Số"),
        ],
        at,
    ) {
        s.date_format = DATES[i];
    }

    p.header(ui, ctl, t!("Hide the notch", "Ẩn notch"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.capture",
        Some((Icon::Monitor, palette::AURORA_VIOLET)),
        t!("In screenshots and screen sharing", "Khi chụp và chia sẻ màn hình"),
        Some(t!(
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
        t!("In full screen", "Khi toàn màn hình"),
        Some(t!("Games, videos and presentations", "Trò chơi, video và bản trình chiếu")),
        &mut s.hide_fullscreen,
    );
    if s.style.is_glass() && !s.hide_in_capture {
        p.note(
            ui,
            ctl,
            t!(
                "If the notch isn't hidden from captures, Frosted and Liquid look like Smoked: the glass has to copy what's behind it without copying itself.",
                "Nếu không ẩn khỏi ảnh chụp, kiểu Kính mờ và Kính lỏng sẽ giống kiểu Khói: hiệu ứng kính cần sao chép nền phía sau mà không tự chụp lại chính nó."
            ),
        );
    }
}
