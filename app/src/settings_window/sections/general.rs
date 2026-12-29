//! Mục Chung và thẻ Giới thiệu dạng Bento + lưới 2×2.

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
            "Minimal, or switch to the next tab",
            "Chuyển tối giản hoặc chuyển sang tab tiếp theo"
        )),
        SEGMENTED_W,
        ctl.c(),
    );
    const CLICKS: [RightClick; 2] = [RightClick::Minimal, RightClick::NextTab];
    let at = CLICKS.iter().position(|c| *c == s.right_click).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.right_click"),
        slot,
        &[t!("Minimal", "Tối giản"), t!("Next tab", "Tab tiếp theo")],
        at,
    ) {
        s.right_click = CLICKS[i];
    }

    p.header(ui, ctl, t!("Notch pages", "Trang trên Notch"));
    let default_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let mut choices = vec![DefaultPage::Remember];
    let mut labels = vec![t!("Remember last tab", "Ghi nhớ trang cũ")];
    for page in crate::pages::enabled_pages(&s.pages) {
        if let Some(dp) = DefaultPage::from_page_key(page.key()) {
            choices.push(dp);
            labels.push(page.title());
        }
    }
    let cur_dp = if s.pages.is_on(s.default_page) {
        s.default_page
    } else {
        DefaultPage::Remember
    };
    let selected = choices.iter().position(|&c| c == cur_dp).unwrap_or(0);
    let slot = row(
        ui,
        default_rows[0],
        Some((Icon::Grid, Color::hex(0x0A84FF))),
        t!("Default tab on open", "Trang mặc định khi mở"),
        Some(t!(
            "Remember the last tab or always open a fixed one",
            "Ghi nhớ trang cũ hoặc luôn mở một trang cố định"
        )),
        196.0,
        ctl.c(),
    );
    if let Some(i) = dropdown(ui, ctl, wid("set.page.default"), slot, &labels, selected) {
        if let Some(&picked) = choices.get(i) {
            s.default_page = picked;
        }
    }

    let rows = p.card(ui, ctl, &[RowKind::Plain; 8]);
    let on = [
        s.pages.music,
        s.pages.pomodoro,
        s.pages.water,
        s.pages.shelf,
        s.pages.todo,
        s.pages.devices,
        s.pages.clipboard,
        s.pages.dashboard,
    ]
    .iter()
    .filter(|v| **v)
    .count();
    let order = s.pages.order;
    let mut shift = None;
    let c = ctl.c();
    for (slot, (&page, r)) in order.0.iter().zip(rows).enumerate() {
        let (key, title, icon, color) = match page {
            0 => ("set.page.music", t!("Music & video", "Nhạc & video"), Icon::Music, 0xFF375F),
            1 => ("set.page.pomodoro", "Pomodoro", Icon::Timer, 0xFF7A59),
            2 => ("set.page.water", t!("Water", "Nước"), Icon::Drop, 0x4AB3FF),
            3 => ("set.page.shelf", t!("Shelf", "Kệ tệp"), Icon::Tray, 0xFF9F0A),
            4 => ("set.page.todo", t!("Tasks", "Công việc"), Icon::ListChecks, 0xA78BFA),
            5 => ("set.page.devices", t!("Devices", "Thiết bị"), Icon::Battery, 0x30D158),
            6 => ("set.page.clipboard", t!("Clipboard", "Bộ nhớ tạm"), Icon::Clipboard, 0x0A84FF),
            _ => ("set.page.dashboard", t!("Dashboard", "Tổng quan"), Icon::Grid, 0x22D3EE),
        };
        let value = match page {
            0 => &mut s.pages.music,
            1 => &mut s.pages.pomodoro,
            2 => &mut s.pages.water,
            3 => &mut s.pages.shelf,
            4 => &mut s.pages.todo,
            5 => &mut s.pages.devices,
            6 => &mut s.pages.clipboard,
            _ => &mut s.pages.dashboard,
        };
        let slot_r = row(ui, r, Some((icon, Color::hex(color))), title, None, SWITCH_W + MOVE_W, c);
        let mut v = *value;
        if let Some(n) = toggle_switch(ui, ctl, wid(key), slot_r, v) {
            v = n;
        }
        // Trang cuối cùng đang bật không thể tắt.
        if v || on > 1 {
            *value = v;
        }
        for (dx, by, arrow, enabled) in [
            (0.0, -1, Icon::ChevronUp, slot > 0),
            (22.0, 1, Icon::ChevronDown, slot + 1 < order.0.len()),
        ] {
            let b = Rect::new(slot_r.x + dx, slot_r.center().y - 10.0, 20.0, 20.0);
            let color = if enabled { c.text2 } else { c.text2.with_alpha(0.25) };
            let id = wid_n(if by < 0 { "set.page.up" } else { "set.page.down" }, slot as u64);
            if ui.icon_button(id, b, arrow, color, 12.0).clicked && enabled {
                shift = Some((slot, by));
            }
        }
    }
    if let Some((slot, by)) = shift {
        s.pages.order.shift(slot, by);
    }
    if !s.pages.is_on(s.default_page) {
        s.default_page = DefaultPage::Remember;
    }
    p.note(
        ui,
        ctl,
        t!(
            "The arrows change the order of the pages. At least one page always stays on.",
            "Dùng mũi tên để đổi thứ tự các trang. Luôn giữ lại ít nhất một trang được bật."
        ),
    );

    p.header(ui, ctl, t!("Clipboard", "Bộ nhớ tạm"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.clip.keep",
        Some((Icon::Clipboard, Color::hex(0x0A84FF))),
        t!("Save clipboard history", "Lưu lịch sử bộ nhớ tạm"),
        Some(t!(
            "Otherwise it's cleared when NotchNeik closes",
            "Nếu tắt, lịch sử sẽ bị xóa khi đóng NotchNeik"
        )),
        &mut s.keep_clipboard,
    );
    p.note(
        ui,
        ctl,
        t!(
            "Anything password managers mark as private never enters the history, and nothing leaves your PC.",
            "Mọi mục được trình quản lý mật khẩu đánh dấu riêng tư sẽ không bao giờ được lưu, và dữ liệu không rời khỏi máy tính."
        ),
    );

    p.header(ui, ctl, "LAN Drop");
    let ld_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let has_custom_ld = !s.landrop_save_dir.trim().is_empty();
    let ld_sub = if has_custom_ld {
        shorten_path_start(s.landrop_save_dir.trim(), 44)
    } else {
        let def_str = crate::services::landrop::default_save_dir().to_string_lossy().into_owned();
        notchneik_core::tf!("Default: {}", "Mặc định: {}", shorten_path_start(&def_str, 34))
    };
    let ld_ctrl_w = if has_custom_ld { 120.0 } else { 90.0 };
    let ld_slot = row(
        ui,
        ld_rows[0],
        Some((Icon::Folder, palette::AURORA_CYAN)),
        t!("Received files folder", "Thư mục lưu tệp nhận"),
        Some(&ld_sub),
        ld_ctrl_w,
        c,
    );
    let browse_r = if has_custom_ld {
        Rect::new(ld_slot.x, ld_slot.y, (ld_slot.w - 30.0).max(60.0), ld_slot.h)
    } else {
        ld_slot
    };
    if link_button(ui, ctl, wid("set.landrop.folder"), browse_r, t!("Browse…", "Chọn…")) {
        ctl.action = Some(crate::settings_window::SettingsAction::PickLanDropFolder);
    }
    if has_custom_ld {
        let clr_r = Rect::new(ld_slot.right() - 24.0, ld_slot.center().y - 12.0, 24.0, 24.0);
        let clr_resp = ui.interact(wid("set.landrop.folder.clr"), clr_r, CursorKind::Hand);
        if clr_resp.hovered {
            ui.c.fill_circle(clr_r.center(), 11.0, c.hover);
        }
        ui.c.icon(Icon::Close, Rect::from_center(clr_r.center(), 11.0, 11.0), c.text2);
        if clr_resp.clicked {
            s.landrop_save_dir.clear();
        }
    }
}

fn shorten_path_start(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_string();
    }
    let tail: String = path.chars().skip(count.saturating_sub(max_chars.saturating_sub(1))).collect();
    format!("…{tail}")
}

pub(super) fn about(
    ui: &mut Ui,
    ctl: &mut Ctl,
    p: &mut Panel,
    update: &notchneik_core::updater::UpdateStatus,
    release_notes: &notchneik_core::updater::ReleaseNotesState,
    release_view: &mut super::ReleaseNotesView,
) {
    let c = ctl.c();
    let dark = c.card.luminance() < 0.5;

    // Biểu ngữ giới thiệu phong cách Hero của Music Hub
    let hero = p.free_card(ui, ctl, 86.0);
    ui.c.push_rrect_mask(hero, 14.0);
    ui.c.fill_circle_glow(
        Point::new(hero.x + 56.0, hero.center().y),
        120.0,
        Color::hex(0x38BDF8).with_alpha(if dark { 0.14 } else { 0.09 }),
    );
    ui.c.fill_circle_glow(
        Point::new(hero.right() - 48.0, hero.y + 18.0),
        110.0,
        Color::hex(0x818CF8).with_alpha(if dark { 0.10 } else { 0.06 }),
    );
    ui.c.pop_shape_mask();
    ui.c.stroke_rrect(hero.inset(0.5, 0.5), 13.5, c.selected.with_alpha(0.32), 1.0);
    crate::settings_window::draw_brand_emblem(ui, Rect::new(hero.x + 18.0, hero.center().y - 22.0, 44.0, 44.0));
    let tx = hero.x + 76.0;
    ui.c.text(
        "NotchNeik",
        Rect::new(tx, hero.y + 19.0, 126.0, 26.0),
        &TextStyle::new(21.0).weight(Weight::Bold).color(c.text),
    );
    let badge = Rect::new(tx + 118.0, hero.y + 23.0, 54.0, 20.0);
    ui.c.fill_rrect(badge, 10.0, c.selected.with_alpha(0.16));
    ui.c.stroke_rrect(badge.inset(0.5, 0.5), 9.5, c.selected.with_alpha(0.42), 1.0);
    let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
    ui.c.text(
        &ver,
        badge,
        &TextStyle::new(10.5).weight(Weight::Semibold).color(c.selected).center(),
    );
    ui.c.text(
        t!("A living notch for Windows", "Notch thông minh cho Windows"),
        Rect::new(tx, hero.y + 48.0, (hero.w - 94.0).max(100.0), 18.0),
        &TextStyle::new(12.2).color(c.text2),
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
            ui.c.push_rrect_mask(bar, 3.0);
            ui.c.fill_rrect_gradient(
                Rect::new(bar.x + pos, bar.y, seg_w, bar.h),
                3.0,
                palette::AURORA_CYAN,
                c.selected,
                true,
            );
            ui.c.pop_shape_mask();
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

    // Thẻ Thông tin phiên bản (lấy từ GitHub Releases, hỗ trợ Markdown, chiều cao vừa phải và cuộn chuột bên trong)
    use notchneik_core::updater::{parse_markdown, MdBlock, MdSpan, MdSpanKind, ReleaseNotesState};
    let pad_x = 14.0;
    let body_style = TextStyle::new(11.5).color(c.text2).wrap().line_spacing(1.36).top();
    let card_w = (p.w - 2.0 * super::BENTO_PAD).max(200.0);
    let scrollbar_reserve = 10.0;
    let text_w = (card_w - 2.0 * pad_x - scrollbar_reserve).max(80.0);
    match release_notes {
        ReleaseNotesState::Loaded(notes) if !notes.is_empty() => {
            let idx = release_view.selected.min(notes.len() - 1);
            release_view.selected = idx;
            let note = &notes[idx];
            let blocks = if note.body.trim().is_empty() {
                parse_markdown(t!(
                    "No release notes for this version.",
                    "Không có mô tả chi tiết cho phiên bản này."
                ))
            } else {
                parse_markdown(&note.body)
            };

            let to_rich = |spans: &[MdSpan]| -> Vec<crate::gfx::RichSpan> {
                spans
                    .iter()
                    .map(|sp| match sp.kind {
                        MdSpanKind::Bold => crate::gfx::RichSpan {
                            start_utf16: sp.start_utf16,
                            len_utf16: sp.len_utf16,
                            bold: true,
                            italic: false,
                            mono: false,
                            underline: false,
                            color: Some(c.text),
                        },
                        MdSpanKind::Italic => crate::gfx::RichSpan {
                            start_utf16: sp.start_utf16,
                            len_utf16: sp.len_utf16,
                            bold: false,
                            italic: true,
                            mono: false,
                            underline: false,
                            color: None,
                        },
                        MdSpanKind::Code => crate::gfx::RichSpan {
                            start_utf16: sp.start_utf16,
                            len_utf16: sp.len_utf16,
                            bold: false,
                            italic: false,
                            mono: true,
                            underline: false,
                            color: Some(palette::AURORA_CYAN),
                        },
                        MdSpanKind::Link => crate::gfx::RichSpan {
                            start_utf16: sp.start_utf16,
                            len_utf16: sp.len_utf16,
                            bold: false,
                            italic: false,
                            mono: false,
                            underline: true,
                            color: Some(c.selected),
                        },
                    })
                    .collect()
            };

            // Đo chiều cao thực tế của từng khối Markdown để cuộn chính xác.
            let mut laid: Vec<(f32, f32, Vec<crate::gfx::RichSpan>)> = Vec::with_capacity(blocks.len());
            let mut cur_y = 0.0_f32;
            for (bi, blk) in blocks.iter().enumerate() {
                match blk {
                    MdBlock::Heading { level, content } => {
                        if bi > 0 {
                            cur_y += 7.0;
                        }
                        let h_size = if *level <= 2 { 13.0 } else { 12.0 };
                        let h_style = TextStyle::new(h_size)
                            .weight(Weight::Bold)
                            .color(c.text)
                            .wrap()
                            .line_spacing(1.28)
                            .top();
                        let spans = to_rich(&content.spans);
                        let h = ui.c.measure_rich(&content.text, &h_style, text_w, &spans).1.max(17.0);
                        laid.push((cur_y, h, spans));
                        cur_y += h + 4.0;
                    }
                    MdBlock::Bullet { indent, marker, content } => {
                        let indent_x = 12.0 + (*indent as f32) * 12.0 + if marker.is_some() { 6.0 } else { 0.0 };
                        let w = (text_w - indent_x).max(60.0);
                        let spans = to_rich(&content.spans);
                        let h = ui.c.measure_rich(&content.text, &body_style, w, &spans).1.max(15.0);
                        laid.push((cur_y, h, spans));
                        cur_y += h + 3.0;
                    }
                    MdBlock::Quote(content) => {
                        let w = (text_w - 12.0).max(60.0);
                        let spans = to_rich(&content.spans);
                        let h = ui.c.measure_rich(&content.text, &body_style, w, &spans).1.max(15.0);
                        laid.push((cur_y, h, spans));
                        cur_y += h + 4.0;
                    }
                    MdBlock::Rule => {
                        if bi > 0 {
                            cur_y += 4.0;
                        }
                        laid.push((cur_y, 7.0, Vec::new()));
                        cur_y += 9.0;
                    }
                    MdBlock::Paragraph(content) => {
                        let spans = to_rich(&content.spans);
                        let h = ui.c.measure_rich(&content.text, &body_style, text_w, &spans).1.max(15.0);
                        laid.push((cur_y, h, spans));
                        cur_y += h + 4.0;
                    }
                }
            }
            let full_h = cur_y.max(24.0) + 4.0;
            let body_h = full_h.clamp(48.0, 176.0);
            let max_scroll = (full_h - body_h).max(0.0);
            release_view.scroll = release_view.scroll.clamp(0.0, max_scroll);
            release_view.content_h = full_h;

            let header_h = 54.0;
            let footer_h = 26.0;
            let card = p.free_card(ui, ctl, header_h + 1.0 + 10.0 + body_h + 8.0 + footer_h);

            let badge = Rect::new(card.x + pad_x, card.y + 13.0, 28.0, 28.0);
            ui.c.fill_rrect(badge, 8.0, palette::AURORA_CYAN.with_alpha(0.15));
            ui.c.stroke_rrect(badge.inset(0.5, 0.5), 7.5, palette::AURORA_CYAN.with_alpha(0.30), 1.0);
            ui.c.icon(
                Icon::ListChecks,
                Rect::from_center(badge.center(), 14.0, 14.0),
                palette::AURORA_CYAN,
            );

            let drop_w = 156.0_f32.min((card.w * 0.42).max(112.0));
            let title_x = card.x + 52.0;
            let title_w = (card.right() - pad_x - drop_w - 8.0 - title_x).max(60.0);
            ui.c.text(
                t!("Release notes", "Thông tin phiên bản"),
                Rect::new(title_x, card.y + 10.0, title_w, 18.0),
                &TextStyle::new(12.5).weight(Weight::Semibold).color(c.text),
            );
            let sub = if note.published_at.is_empty() {
                format!("v{}", note.version)
            } else {
                format!("v{} · {}", note.version, note.published_at)
            };
            ui.c.text(
                &sub,
                Rect::new(title_x, card.y + 29.0, title_w, 15.0),
                &TextStyle::new(11.0).color(c.text2),
            );

            let labels: Vec<String> = notes
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    if i == 0 {
                        notchneik_core::tf!("v{} (Latest)", "v{} (Mới nhất)", n.version)
                    } else {
                        format!("v{}", n.version)
                    }
                })
                .collect();
            let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            let drop_slot = Rect::new(card.right() - pad_x - drop_w, card.y + 13.0, drop_w, 28.0);
            if let Some(next_idx) = dropdown(ui, ctl, wid("set.about.relver"), drop_slot, &label_refs, idx) {
                release_view.selected = next_idx;
                release_view.scroll = 0.0;
            }

            let div_y = card.y + header_h;
            ui.c.fill_rect(Rect::new(card.x + pad_x, div_y, card.w - 2.0 * pad_x, 1.0), c.separator);

            let body_r = Rect::new(card.x + pad_x, div_y + 11.0, card.w - 2.0 * pad_x, body_h);
            release_view.body_rect = Some(body_r);

            ui.c.clip(body_r);
            for (blk, (by, bh, spans)) in blocks.iter().zip(&laid) {
                let y = body_r.y + *by - release_view.scroll;
                if y + *bh < body_r.y - 4.0 || y > body_r.bottom() + 4.0 {
                    continue;
                }
                match blk {
                    MdBlock::Heading { level, content } => {
                        let h_size = if *level <= 2 { 13.0 } else { 12.0 };
                        let h_style = TextStyle::new(h_size)
                            .weight(Weight::Bold)
                            .color(c.text)
                            .wrap()
                            .line_spacing(1.28)
                            .top();
                        ui.c.rich_text(&content.text, Rect::new(body_r.x, y, text_w, *bh + 2.0), &h_style, spans);
                    }
                    MdBlock::Bullet { indent, marker, content } => {
                        let base_x = body_r.x + (*indent as f32) * 12.0;
                        let indent_x = 12.0 + (*indent as f32) * 12.0 + if marker.is_some() { 6.0 } else { 0.0 };
                        let w = (text_w - indent_x).max(60.0);
                        if let Some(m) = marker {
                            ui.c.text(
                                m,
                                Rect::new(base_x, y, 18.0, 16.0),
                                &TextStyle::new(11.0).weight(Weight::Semibold).color(c.selected).top(),
                            );
                        } else if *indent == 0 {
                            ui.c.fill_circle(Point::new(base_x + 4.0, y + 7.5), 2.2, c.selected);
                        } else {
                            ui.c.stroke_circle(Point::new(base_x + 4.0, y + 7.5), 2.0, c.text2.with_alpha(0.75), 1.0);
                        }
                        ui.c.rich_text(&content.text, Rect::new(body_r.x + indent_x, y, w, *bh + 2.0), &body_style, spans);
                    }
                    MdBlock::Quote(content) => {
                        ui.c.fill_rrect(
                            Rect::new(body_r.x + 1.0, y + 1.0, 2.5, (*bh - 2.0).max(12.0)),
                            1.25,
                            c.selected.with_alpha(0.65),
                        );
                        let w = (text_w - 12.0).max(60.0);
                        ui.c.rich_text(&content.text, Rect::new(body_r.x + 12.0, y, w, *bh + 2.0), &body_style, spans);
                    }
                    MdBlock::Rule => {
                        ui.c.fill_rect(Rect::new(body_r.x, y + 3.0, text_w, 1.0), c.separator);
                    }
                    MdBlock::Paragraph(content) => {
                        ui.c.rich_text(&content.text, Rect::new(body_r.x, y, text_w, *bh + 2.0), &body_style, spans);
                    }
                }
            }
            ui.c.unclip();

            // Thanh cuộn mảnh bên phải vùng nội dung khi bản ghi chú dài hơn khung hiển thị.
            if max_scroll > 1.0 {
                let track_h = (body_h - 4.0).max(16.0);
                let thumb_h = ((body_h / full_h) * track_h).clamp(20.0_f32.min(track_h), track_h);
                let frac = (release_view.scroll / max_scroll).clamp(0.0, 1.0);
                let thumb_y = body_r.y + 2.0 + frac * (track_h - thumb_h);
                ui.c.fill_rrect(
                    Rect::new(body_r.right() - 4.0, thumb_y, 3.5, thumb_h),
                    1.75,
                    c.text2.with_alpha(0.32),
                );
            }

            let link_r = Rect::new(card.right() - pad_x - 122.0, card.bottom() - footer_h, 122.0, 20.0);
            if link_button(ui, ctl, wid("set.about.relopen"), link_r, t!("View on GitHub", "Xem trên GitHub")) {
                crate::shell::open_url(&note.html_url);
            }
        }
        ReleaseNotesState::Loading => {
            release_view.body_rect = None;
            release_view.content_h = 0.0;
            let rn_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
            row(
                ui,
                rn_rows[0],
                Some((Icon::ListChecks, palette::AURORA_CYAN)),
                t!("Release notes", "Thông tin phiên bản"),
                Some(t!("Loading release notes from GitHub…", "Đang tải thông tin phiên bản từ GitHub…")),
                0.0,
                c,
            );
        }
        ReleaseNotesState::Error(err) => {
            release_view.body_rect = None;
            release_view.content_h = 0.0;
            let rn_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
            let sub = notchneik_core::tf!("Could not load release notes ({})", "Không tải được thông tin phiên bản ({})", err);
            let slot = row(
                ui,
                rn_rows[0],
                Some((Icon::ListChecks, palette::RED)),
                t!("Release notes", "Thông tin phiên bản"),
                Some(&sub),
                90.0,
                c,
            );
            if link_button(ui, ctl, wid("set.about.relretry"), slot, t!("Retry", "Thử lại")) {
                ctl.action = Some(SettingsAction::FetchReleaseNotes);
            }
        }
        ReleaseNotesState::Idle | ReleaseNotesState::Loaded(_) => {
            release_view.body_rect = None;
            release_view.content_h = 0.0;
            let rn_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
            let slot = row(
                ui,
                rn_rows[0],
                Some((Icon::ListChecks, palette::AURORA_CYAN)),
                t!("Release notes", "Thông tin phiên bản"),
                Some(t!(
                    "Load release notes for latest & older versions",
                    "Tải nội dung cập nhật bản mới nhất và các phiên bản cũ"
                )),
                90.0,
                c,
            );
            if link_button(ui, ctl, wid("set.about.relload"), slot, t!("Load", "Tải")) {
                ctl.action = Some(SettingsAction::FetchReleaseNotes);
            }
        }
    }

    // Hàng 2 thẻ thư mục dữ liệu và nhật ký gọn gàng
    let draw_bento_tile = |ui: &mut Ui, r: Rect, icon: Icon, col: Color, title: &str, value: &str| {
        let b = Rect::new(r.x + 14.0, r.center().y - 14.0, 28.0, 28.0);
        ui.c.fill_rrect(b, 8.0, col.with_alpha(0.15));
        ui.c.stroke_rrect(b.inset(0.5, 0.5), 7.5, col.with_alpha(0.28), 1.0);
        ui.c.icon(icon, Rect::from_center(b.center(), 14.0, 14.0), col);
        let tw = (r.w - 140.0).max(40.0);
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

    let (left, right) = p.bento_pair(ui, ctl, 64.0);
    draw_bento_tile(
        ui,
        left,
        Icon::Folder,
        palette::AURORA_SKY,
        t!("Data folder", "Thư mục dữ liệu"),
        "%APPDATA%\\NotchNeik",
    );
    if link_button(
        ui,
        ctl,
        wid("set.about.data"),
        Rect::new(left.right() - 80.0, left.y, 68.0, left.h),
        t!("Open", "Mở"),
    ) {
        crate::shell::open(&crate::paths::data_dir().to_string_lossy());
    }
    draw_bento_tile(
        ui,
        right,
        Icon::File,
        palette::AURORA_INDIGO,
        t!("Logs folder", "Thư mục nhật ký"),
        "%LOCALAPPDATA%\\NotchNeik",
    );
    if link_button(
        ui,
        ctl,
        wid("set.about.log"),
        Rect::new(right.right() - 80.0, right.y, 68.0, right.h),
        t!("Open", "Mở"),
    ) {
        crate::shell::open(&crate::paths::cache_dir().to_string_lossy());
    }
}
