//! Mục Giao diện và kiểu dáng kèm bản xem trước màn hình thu nhỏ và notch sống.

use super::*;

fn shape_section(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let c = ctl.c();
    p.header(ui, ctl, t!("Shape & style", "Hình dáng & kiểu dáng"));
    let area = p.free_card(ui, ctl, 96.0);
    let inner = area.inset(12.0, 10.0);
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
        // Xem trước màn hình thu nhỏ gọn ở bên trái thẻ
        let screen = Rect::new(r.x + 8.0, r.y + 8.0, 92.0, r.h - 16.0);
        draw_shape_preview(ui, screen, *shape);

        let tx = screen.right() + 10.0;
        let tw = (r.right() - tx - 14.0).max(40.0);
        let title_col = if chosen { c.text } else { c.text.with_alpha(0.92) };
        let title_st = TextStyle::new(12.5).weight(Weight::Semibold).color(title_col);
        let desc_st = TextStyle::new(10.5).color(c.text2).wrap().top();
        ui.c.text(title, Rect::new(tx, r.y + 18.0, tw, 18.0), &title_st);
        ui.c.text(desc, Rect::new(tx, r.y + 37.0, tw, 30.0), &desc_st);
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
    let gap = 10.0;
    let w = ((area.w - 28.0 - gap * (n - 1) as f32) / n as f32).min(104.0);
    let h = (w * 0.56).clamp(46.0, 58.0);
    let x0 = area.x + (area.w - (w * n as f32 + gap * (n - 1) as f32)) / 2.0;
    let tile = |i: usize| Rect::new(x0 + i as f32 * (w + gap), area.y + 11.0, w, h);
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

/// Màn hình thu nhỏ minh họa hình nền gradient gọn gàng,
/// thanh tác vụ tối giản ở đáy và notch NotchNeik trực tiếp theo từng kiểu.
fn draw_desktop_preview(ui: &mut Ui, r: Rect, style: Option<Style>, shape: NotchShape, accent: Color) {
    ui.c.clip(r);
    match style {
        None => {
            // Hình nền hai tông màu động kiểu Rusty Files
            ui.c.fill_rrect_gradient(r, 9.0, Color::hex(0x0F172A), Color::hex(0x1E293B), false);
            ui.c.fill_rect(Rect::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h), Color::hex(0xE2E8F0));
        }
        Some(Style::Light) => {
            // Hình nền sáng thoáng tông trời xanh / trắng sứ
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

    // Thanh tác vụ tối giản ở cạnh dưới
    let dock = Rect::new(r.center().x - r.w * 0.24, r.bottom() - 7.0, r.w * 0.48, 3.5);
    let dock_col = if style == Some(Style::Light) {
        Color::rgba(0.06, 0.09, 0.16, 0.18)
    } else {
        Color::white(0.22)
    };
    ui.c.fill_rrect(dock, 1.75, dock_col);

    // Xem trước notch dính cạnh trên hoặc viên thuốc nổi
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

    // Chấm trạng thái mini và thanh equalizer trong notch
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
    for (i, (m, d)) in fit_monitors(&rects, area.inset(24.0, 14.0)).iter().zip(displays).enumerate() {
        let screen = m.inset(4.0, 4.0);
        let resp = ui.interact(wid_n("set.monitor", i as u64), screen, CursorKind::Hand);
        let on = chosen.as_deref() == Some(d.id.as_str());

        // Chân đế và cổ màn hình tối giản phía dưới
        let neck_w = (screen.w * 0.14).clamp(10.0, 22.0);
        let neck = Rect::new(screen.center().x - neck_w / 2.0, screen.bottom(), neck_w, 5.0);
        let base_w = (screen.w * 0.34).clamp(24.0, 50.0);
        let base = Rect::new(screen.center().x - base_w / 2.0, neck.bottom(), base_w, 2.5);
        let stand_col = if on { c.selected.with_alpha(0.65) } else { c.off.with_alpha(0.45) };
        ui.c.fill_rect(neck, stand_col);
        ui.c.fill_rrect(base, 1.25, stand_col);

        // Viền màn hình và bề mặt hiển thị
        if on {
            ui.c.stroke_rrect(screen.inset(-3.0, -3.0), 11.0, c.selected.with_alpha(0.16), 2.5);
            ui.c.fill_rrect_gradient(screen, 8.0, Color::hex(0x1E2533), Color::hex(0x171C28), true);
            ui.c.stroke_rrect(screen, 8.0, c.selected, 1.8);
        } else {
            let fill = if resp.hovered { c.hover } else { c.window };
            ui.c.fill_rrect(screen, 8.0, fill);
            ui.c.stroke_rrect(screen.inset(0.5, 0.5), 7.5, c.border, 1.2);
        }

        // Viên notch NotchNeik phát sáng ở chính giữa cạnh trên màn hình đang chọn
        let nw = (screen.w * 0.36).clamp(22.0, 44.0);
        let notch = Rect::new(screen.center().x - nw / 2.0, screen.y + 1.0, nw, 5.5);
        ui.c.fill_rrect(notch, 2.75, if on { c.selected } else { c.off.with_alpha(0.35) });

        let txt_col = if on { Color::hex(0xFFFFFF) } else { c.text };
        let num = TextStyle::new(16.0).weight(Weight::Bold).color(txt_col).center();
        ui.c.text(
            &(i + 1).to_string(),
            Rect::new(screen.x, screen.center().y - 13.0, screen.w, 20.0),
            &num,
        );
        if d.primary {
            let pill_w = 46.0;
            let badge = Rect::new(screen.center().x - pill_w / 2.0, screen.center().y + 7.0, pill_w, 13.0);
            ui.c.fill_rrect(badge, 6.5, if on { Color::white(0.18) } else { c.hover });
            let st = TextStyle::new(9.5).weight(Weight::Semibold).color(txt_col).center();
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
    if s.style == Style::Frost {
        let fr = p.card(ui, ctl, &[RowKind::TwoLine]);
        switch_row(
            ui,
            ctl,
            fr[0],
            "set.frost_native",
            Some((Icon::Palette, palette::AURORA_CYAN)),
            t!("Native DWM Frosted Blur", "Kính mờ DWM gốc (HostBackdrop)"),
            Some(t!(
                "Zero-copy GPU blur that works in screenshots, RDP & rotated screens",
                "Làm mờ GPU gốc không sao chép màn hình, dùng được khi chụp & RDP"
            )),
            &mut s.frost_native_backdrop,
        );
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
