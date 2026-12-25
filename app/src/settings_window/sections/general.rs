//! Mục Chung, Khu vực Màn hình và thẻ Giới thiệu dạng Bento + lưới 2×2.

use super::*;

pub(super) fn general(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    p.header(ui, ctl, t!("Startup & language", "Khởi động & ngôn ngữ"));
    let rows = p.card(ui, ctl, &[RowKind::Plain, RowKind::Plain]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.autostart",
        Some((Icon::Bolt, palette::GREEN)),
        t!("Start with Windows", "Khởi động cùng Windows"),
        None,
        &mut s.autostart,
    );
    let slot = row(
        ui,
        rows[1],
        Some((Icon::Keyboard, palette::AURORA_SKY)),
        t!("Language", "Ngôn ngữ"),
        None,
        SEGMENTED_W,
        ctl.c(),
    );
    let system = notchneik_core::tf!("System ({})", "Hệ thống ({})", crate::language::system().native_name());
    let names = [system.as_str(), Lang::En.native_name(), Lang::Vi.native_name()];
    let at = choice_index(s.language_chosen, s.language);
    if let Some(i) = dropdown(ui, ctl, wid("set.language"), slot, &names, at) {
        (s.language_chosen, s.language) = from_choice(i, s.language);
    }

    p.header(ui, ctl, t!("Interaction", "Tương tác"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::TwoLine]);
    let slot = row(
        ui,
        rows[0],
        Some((Icon::Timer, palette::AURORA_CYAN)),
        t!("Open the notch", "Mở notch"),
        Some(t!("When the pointer reaches it", "Khi di chuột đến")),
        SEGMENTED_W,
        ctl.c(),
    );
    const HOVER: [HoverOpen; 4] = [HoverOpen::Fast, HoverOpen::Normal, HoverOpen::Slow, HoverOpen::ClickOnly];
    let at = HOVER.iter().position(|h| *h == s.hover).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.hover"),
        slot,
        &[
            t!("Fast", "Nhanh"),
            t!("Normal", "Thường"),
            t!("Slow", "Chậm"),
            t!("Click only", "Chỉ nhấp"),
        ],
        at,
    ) {
        s.hover = HOVER[i];
    }
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.lift",
        Some((Icon::ChevronUp, palette::AURORA_INDIGO)),
        t!("Lift on hover", "Nổi lên khi di chuột"),
        Some(t!(
            "The closed notch grows a little under the pointer",
            "Notch đang đóng phóng to nhẹ dưới con trỏ chuột"
        )),
        &mut s.lift_on_hover,
    );
    let slot = row(
        ui,
        rows[2],
        Some((Icon::Mouse, palette::AURORA_VIOLET)),
        t!("Right-click on the notch", "Nhấp chuột phải vào notch"),
        Some(t!(
            "Minimal, or move it to the next display",
            "Chuyển tối giản hoặc dời sang màn hình tiếp theo"
        )),
        SEGMENTED_W,
        ctl.c(),
    );
    const CLICKS: [RightClick; 2] = [RightClick::Minimal, RightClick::NextMonitor];
    let at = CLICKS.iter().position(|c| *c == s.right_click).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.right_click"),
        slot,
        &[t!("Minimal", "Tối giản"), t!("Next display", "Màn hình kế")],
        at,
    ) {
        s.right_click = CLICKS[i];
    }
}

pub(super) fn display(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, displays: &[Display]) {
    let c = ctl.c();
    p.header(ui, ctl, t!("Display stage", "Sân khấu màn hình"));
    let list: Vec<(String, String, bool)> = displays.iter().map(|d| (d.id.clone(), d.name.clone(), d.primary)).collect();
    let chosen = choose_monitor(&s.monitor, &list).map(|d| d.0.clone());
    let area = p.free_card(ui, ctl, MONITORS_H);

    // Ánh sáng nền dịu phía sau các màn hình
    ui.c.fill_circle_glow(area.center(), area.h * 0.85, c.selected.with_alpha(0.06));

    let rects: Vec<(i32, i32, i32, i32)> = displays
        .iter()
        .map(|d| (d.rect.left, d.rect.top, d.rect.right, d.rect.bottom))
        .collect();
    for (i, (m, d)) in fit_monitors(&rects, area.inset(24.0, 20.0)).iter().zip(displays).enumerate() {
        let screen = m.inset(5.0, 5.0);
        let resp = ui.interact(wid_n("set.monitor", i as u64), screen, CursorKind::Hand);
        let on = chosen.as_deref() == Some(d.id.as_str());

        // Chân đế và cổ màn hình tối giản phía dưới
        let neck_w = (screen.w * 0.14).clamp(10.0, 22.0);
        let neck = Rect::new(screen.center().x - neck_w / 2.0, screen.bottom(), neck_w, 6.0);
        let base_w = (screen.w * 0.34).clamp(24.0, 54.0);
        let base = Rect::new(screen.center().x - base_w / 2.0, neck.bottom(), base_w, 3.0);
        let stand_col = if on { c.selected.with_alpha(0.65) } else { c.off.with_alpha(0.45) };
        ui.c.fill_rect(neck, stand_col);
        ui.c.fill_rrect(base, 1.5, stand_col);

        // Viền màn hình và bề mặt hiển thị
        if on {
            ui.c.stroke_rrect(screen.inset(-3.5, -3.5), 11.5, c.selected.with_alpha(0.16), 2.5);
            ui.c.fill_rrect_gradient(screen, 8.0, Color::hex(0x1E2533), Color::hex(0x171C28), true);
            ui.c.stroke_rrect(screen, 8.0, c.selected, 1.8);
        } else {
            let fill = if resp.hovered { c.hover } else { c.window };
            ui.c.fill_rrect(screen, 8.0, fill);
            ui.c.stroke_rrect(screen.inset(0.5, 0.5), 7.5, c.border, 1.2);
        }

        // Viên notch NotchNeik phát sáng ở chính giữa cạnh trên màn hình đang chọn
        let nw = (screen.w * 0.36).clamp(22.0, 48.0);
        let notch = Rect::new(screen.center().x - nw / 2.0, screen.y + 1.0, nw, 6.0);
        if on {
            ui.c.fill_rrect(notch, 3.0, c.selected);
        } else {
            ui.c.fill_rrect(notch, 3.0, c.off.with_alpha(0.35));
        }

        let txt_col = if on { Color::hex(0xFFFFFF) } else { c.text };
        let num = TextStyle::new(18.0).weight(Weight::Bold).color(txt_col).center();
        ui.c.text(
            &(i + 1).to_string(),
            Rect::new(screen.x, screen.center().y - 14.0, screen.w, 22.0),
            &num,
        );
        if d.primary {
            let pill_w = 48.0;
            let badge = Rect::new(screen.center().x - pill_w / 2.0, screen.center().y + 9.0, pill_w, 14.0);
            ui.c.fill_rrect(badge, 7.0, if on { Color::white(0.18) } else { c.hover });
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
    p.note(
        ui,
        ctl,
        t!(
            "Click a display to put the notch on it.",
            "Nhấn vào một màn hình để đặt notch trên đó."
        ),
    );

    p.header(ui, ctl, t!("Behavior & scale", "Hành vi & tỷ lệ"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine]);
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
    let slot = row(
        ui,
        rows[1],
        Some((Icon::Palette, palette::AURORA_VIOLET)),
        t!("Notch size", "Kích thước notch"),
        Some(&pct),
        SLIDER_W,
        ctl.c(),
    );
    if let Some(v) = slider(ui, ctl, wid("set.scale"), slot, s.scale, (0.8, 1.6, 0.05)) {
        s.scale = (v * 100.0).round() / 100.0;
    }

    p.header(ui, ctl, t!("Notch position", "Vị trí Notch"));
    let pos_rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::Plain]);
    let pos_slot = row(
        ui,
        pos_rows[0],
        Some((Icon::Monitor, palette::AURORA_CYAN)),
        t!("Anchor edge", "Vị trí neo"),
        Some(t!(
            "Snap Notch to top corners, center or bottom",
            "Neo Notch ở cạnh trên, góc hoặc cạnh dưới"
        )),
        SEGMENTED_W,
        ctl.c(),
    );
    const ANCHORS: [notchneik_core::settings::NotchAnchor; 4] = [
        notchneik_core::settings::NotchAnchor::TopCenter,
        notchneik_core::settings::NotchAnchor::TopLeft,
        notchneik_core::settings::NotchAnchor::TopRight,
        notchneik_core::settings::NotchAnchor::BottomCenter,
    ];
    let cur_a = ANCHORS.iter().position(|a| *a == s.anchor).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.anchor"),
        pos_slot,
        &[t!("Center", "Giữa"), t!("Left", "Trái"), t!("Right", "Phải"), t!("Bottom", "Dưới")],
        cur_a,
    ) {
        s.anchor = ANCHORS[i];
    }
    let off_sub = format!("X: {} dp · Y: {} dp", s.offset_x, s.offset_y);
    let reset_slot = row(
        ui,
        pos_rows[1],
        None,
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
            "Tip: Hold Alt and drag the Notch to reposition it freely on screen.",
            "Mẹo: Giữ phím Alt và kéo Notch để di chuyển tự do trên màn hình."
        ),
    );
}

pub(super) fn about(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, update: &notchneik_core::updater::UpdateStatus) {
    let c = ctl.c();
    let dark = c.card.luminance() < 0.5;

    // Biểu ngữ giới thiệu gọn gàng
    let hero = p.free_card(ui, ctl, 78.0);
    ui.c.clip(hero);
    ui.c.fill_circle_glow(
        Point::new(hero.x + 56.0, hero.center().y),
        100.0,
        c.selected.with_alpha(if dark { 0.08 } else { 0.06 }),
    );
    ui.c.unclip();
    ui.c.stroke_rrect(hero, 10.0, c.selected.with_alpha(0.28), 1.0);
    crate::settings_window::draw_brand_emblem(ui, Rect::new(hero.x + 18.0, hero.center().y - 21.0, 42.0, 42.0));
    let tx = hero.x + 74.0;
    ui.c.text(
        "NotchNeik",
        Rect::new(tx, hero.y + 16.0, 120.0, 26.0),
        &TextStyle::new(20.0).weight(Weight::Bold).color(c.text),
    );
    let badge = Rect::new(tx + 112.0, hero.y + 20.0, 52.0, 18.0);
    ui.c.fill_rrect(badge, 9.0, c.selected.with_alpha(0.14));
    ui.c.stroke_rrect(badge, 9.0, c.selected.with_alpha(0.38), 1.0);
    let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
    ui.c.text(
        &ver,
        badge,
        &TextStyle::new(10.5).weight(Weight::Semibold).color(c.selected).center(),
    );
    ui.c.text(
        t!("A living notch for Windows", "Notch thông minh cho Windows"),
        Rect::new(tx, hero.y + 44.0, (hero.w - 92.0).max(100.0), 18.0),
        &TextStyle::new(12.0).color(c.text2),
    );

    // Thẻ cập nhật từ GitHub
    use crate::settings_window::SettingsAction;
    use notchneik_core::updater::{format_bytes, UpdateStatus};
    if let UpdateStatus::Downloading {
        version,
        downloaded,
        total,
    } = update
    {
        let card = p.free_card(ui, ctl, 82.0);
        let badge = Rect::new(card.x + 14.0, card.y + 14.0, 28.0, 28.0);
        ui.c.fill_rrect(badge, 8.0, c.selected.with_alpha(0.15));
        ui.c.stroke_rrect(badge.inset(0.5, 0.5), 7.5, c.selected.with_alpha(0.28), 1.0);
        ui.c.icon(Icon::Reset, Rect::from_center(badge.center(), 14.0, 14.0), c.selected);

        let frac = if *downloaded == 0 { None } else { update.download_fraction() };
        let pct_w = if frac.is_some() { 52.0 } else { 0.0 };
        let tx = card.x + 52.0;
        let tw = (card.w - 66.0 - pct_w).max(60.0);
        ui.c.text(
            t!("GitHub updates", "Cập nhật từ GitHub"),
            Rect::new(tx, card.y + 11.0, tw, 18.0),
            &TextStyle::new(12.5).weight(Weight::Semibold).color(c.text),
        );
        let sub = if *downloaded == 0 {
            notchneik_core::tf!("Connecting to download v{}…", "Đang kết nối tải v{}…", version)
        } else {
            match total {
                Some(tot) if *tot > 0 => notchneik_core::tf!(
                    "Downloading v{}… {} / {}",
                    "Đang tải xuống v{}… {} / {}",
                    version,
                    format_bytes(*downloaded),
                    format_bytes(*tot)
                ),
                _ => notchneik_core::tf!("Downloading v{}… {}", "Đang tải xuống v{}… {}", version, format_bytes(*downloaded)),
            }
        };
        ui.c.text(&sub, Rect::new(tx, card.y + 30.0, tw, 16.0), &TextStyle::new(11.0).color(c.text2));
        if let Some(f) = frac {
            let pct = format!("{}%", (f * 100.0).round() as u32);
            ui.c.text(
                &pct,
                Rect::new(card.right() - 62.0, card.y + 19.0, 48.0, 18.0),
                &TextStyle::new(12.5).weight(Weight::Semibold).color(c.selected).right().tabular(),
            );
        }

        let bar = Rect::new(card.x + 14.0, card.bottom() - 20.0, (card.w - 28.0).max(40.0), 6.0);
        ui.c.fill_rrect(bar, 3.0, c.text2.with_alpha(0.16));
        if let Some(f) = frac {
            let fw = (bar.w * f).max(6.0);
            ui.c.fill_rrect_gradient(Rect::new(bar.x, bar.y, fw, bar.h), 3.0, palette::AURORA_CYAN, c.selected, true);
        } else {
            let seg_w = (bar.w * 0.28).max(32.0);
            let travel = bar.w + seg_w;
            let pos = ((ui.now * 0.85).fract() as f32) * travel - seg_w;
            ui.c.clip(bar);
            ui.c.fill_rrect_gradient(
                Rect::new(bar.x + pos, bar.y, seg_w, bar.h),
                3.0,
                palette::AURORA_CYAN,
                c.selected,
                true,
            );
            ui.c.unclip();
            ui.request_anim();
        }
    } else {
        let upd_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
        let (icon_col, sub, btn_label, action): (Color, String, Option<&'static str>, Option<SettingsAction>) = match update {
            UpdateStatus::Idle => (
                c.selected,
                notchneik_core::tf!("Current version: v{}", "Phiên bản hiện tại: v{}", env!("CARGO_PKG_VERSION")),
                Some(t!("Check", "Kiểm tra")),
                Some(SettingsAction::CheckUpdate),
            ),
            UpdateStatus::Checking => (
                c.selected,
                t!("Checking GitHub for updates…", "Đang kiểm tra bản mới trên GitHub…").to_string(),
                None,
                None,
            ),
            UpdateStatus::UpToDate => (
                c.selected,
                t!("You're up to date", "Bạn đang dùng phiên bản mới nhất").to_string(),
                Some(t!("Check", "Kiểm tra")),
                Some(SettingsAction::CheckUpdate),
            ),
            UpdateStatus::Available(info) => (
                palette::GREEN,
                notchneik_core::tf!("New version available: v{}", "Đã có phiên bản mới: v{}", info.version),
                Some(t!("Update", "Cập nhật")),
                Some(SettingsAction::InstallUpdate(info.clone())),
            ),
            UpdateStatus::Downloading { .. } => unreachable!(),
            UpdateStatus::ReadyToInstall { version } => (
                palette::GREEN,
                notchneik_core::tf!("Installing v{} and restarting…", "Đang cài đặt v{} và khởi động lại…", version),
                None,
                None,
            ),
            UpdateStatus::Error { message, retry } => (
                palette::RED,
                notchneik_core::tf!("Error: {}", "Lỗi: {}", message),
                Some(t!("Retry", "Thử lại")),
                Some(match retry {
                    Some(info) => SettingsAction::InstallUpdate(info.clone()),
                    None => SettingsAction::CheckUpdate,
                }),
            ),
        };
        let upd_slot = row(
            ui,
            upd_rows[0],
            Some((Icon::Reset, icon_col)),
            t!("GitHub updates", "Cập nhật từ GitHub"),
            Some(&sub),
            104.0,
            c,
        );
        if let (Some(lbl), Some(act)) = (btn_label, action) {
            if link_button(ui, ctl, wid("set.about.update"), upd_slot, lbl) {
                ctl.action = Some(act);
            }
        }
    }

    // Lưới thông tin & hành động 2×2 gọn gàng
    let draw_bento_tile = |ui: &mut Ui, r: Rect, icon: Icon, col: Color, title: &str, value: &str, has_btn: bool| {
        let b = Rect::new(r.x + 14.0, r.center().y - 14.0, 28.0, 28.0);
        ui.c.fill_rrect(b, 8.0, col.with_alpha(0.15));
        ui.c.stroke_rrect(b.inset(0.5, 0.5), 7.5, col.with_alpha(0.28), 1.0);
        ui.c.icon(icon, Rect::from_center(b.center(), 14.0, 14.0), col);
        let tw = (r.w - if has_btn { 140.0 } else { 66.0 }).max(40.0);
        ui.c.text(
            title,
            Rect::new(r.x + 52.0, r.y + 14.0, tw, 18.0),
            &TextStyle::new(12.5).weight(Weight::Semibold).color(c.text),
        );
        ui.c.text(
            value,
            Rect::new(r.x + 52.0, r.y + 33.0, tw, 16.0),
            &TextStyle::new(11.0).color(c.text2),
        );
    };

    let (tl, tr) = p.bento_pair(ui, ctl, 64.0);
    draw_bento_tile(
        ui,
        tl,
        Icon::Info,
        palette::AURORA_CYAN,
        t!("Version", "Phiên bản"),
        env!("CARGO_PKG_VERSION"),
        true,
    );
    if link_button(
        ui,
        ctl,
        wid("set.about.releases"),
        Rect::new(tl.right() - 80.0, tl.y, 68.0, tl.h),
        "GitHub",
    ) {
        crate::shell::open_url(notchneik_core::updater::RELEASES_URL);
    }
    draw_bento_tile(
        ui,
        tr,
        Icon::Folder,
        palette::AURORA_SKY,
        t!("Data folder", "Thư mục dữ liệu"),
        "%APPDATA%\\NotchNeik",
        true,
    );
    if link_button(
        ui,
        ctl,
        wid("set.about.data"),
        Rect::new(tr.right() - 80.0, tr.y, 68.0, tr.h),
        t!("Open", "Mở"),
    ) {
        crate::shell::open(&crate::paths::data_dir().to_string_lossy());
    }

    let (bl, br) = p.bento_pair(ui, ctl, 64.0);
    draw_bento_tile(
        ui,
        bl,
        Icon::File,
        palette::AURORA_INDIGO,
        t!("Logs folder", "Thư mục nhật ký"),
        "%LOCALAPPDATA%\\NotchNeik",
        true,
    );
    if link_button(
        ui,
        ctl,
        wid("set.about.log"),
        Rect::new(bl.right() - 80.0, bl.y, 68.0, bl.h),
        t!("Open", "Mở"),
    ) {
        crate::shell::open(&crate::paths::cache_dir().to_string_lossy());
    }
    draw_bento_tile(
        ui,
        br,
        Icon::ListChecks,
        palette::AURORA_VIOLET,
        t!("Licenses", "Giấy phép"),
        "MIT License",
        true,
    );
    if link_button(
        ui,
        ctl,
        wid("set.about.licenses"),
        Rect::new(br.right() - 80.0, br.y, 68.0, br.h),
        t!("Open", "Mở"),
    ) {
        if let Some(path) = license_file() {
            crate::shell::open(&path.to_string_lossy());
        }
    }
}

fn license_file() -> Option<std::path::PathBuf> {
    let by_exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("LICENSE.txt")));
    let in_repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(|d| d.join("LICENSE"));
    [by_exe, in_repo].into_iter().flatten().find(|p| p.is_file())
}
