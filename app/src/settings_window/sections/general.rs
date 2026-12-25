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
