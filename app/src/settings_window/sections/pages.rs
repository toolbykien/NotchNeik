//! Các mục Trang, Thiết bị, Thông báo và Linh vật.

use super::*;

pub(super) fn pages(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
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
    // Theo thứ tự của người dùng, có ↑ và ↓ để di chuyển (D128); trong
    // `PAGE_KEYS` là vị trí của từng trang.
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
    // Lịch sử bộ nhớ tạm (D142): mặc định chỉ lưu trong bộ nhớ.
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

/// Cài đặt > Tiện ích & Lịch Âm.
pub(super) fn widgets_section(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.wx.lunar",
        Some((Icon::Calendar, palette::AURORA_VIOLET)),
        t!("Vietnamese Lunar Calendar", "Lịch Âm Việt Nam"),
        Some(t!(
            "Shown in Planner, Dashboard and beside closed notch date",
            "Hiển thị trên Lịch biểu, Tổng quan và cạnh ngày ở Notch đóng"
        )),
        &mut s.show_lunar,
    );

    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::Plain]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.wx.enabled",
        Some((Icon::Cloud, palette::AURORA_SKY)),
        t!("Weather widget", "Widget Thời tiết"),
        Some(t!(
            "Runs only while the Dashboard page is enabled",
            "Chỉ chạy nền khi trang Tổng quan đang được bật"
        )),
        &mut s.weather_enabled,
    );
    let slot = row(
        ui,
        rows[1],
        None,
        t!("City", "Thành phố"),
        Some(t!("Leave blank to auto-locate by IP", "Để trống để tự động định vị theo IP")),
        FIELD_W,
        ctl.c(),
    );
    let look = field_look(ctl);
    let field = Rect::new(slot.right() - FIELD_W, slot.center().y - 13.0, FIELD_W, 26.0);
    ui.text_field_with(
        wid("set.wx.city"),
        field,
        &mut s.weather_city,
        t!("Auto (IP)", "Tự động (IP)"),
        64,
        &look,
    );
    let refresh_slot = row(
        ui,
        rows[2],
        None,
        t!("Refresh weather now", "Làm mới thời tiết ngay"),
        None,
        110.0,
        ctl.c(),
    );
    if link_button(ui, ctl, wid("set.wx.refresh"), refresh_slot, t!("Refresh", "Làm mới")) {
        ctl.action = Some(crate::settings_window::SettingsAction::RefreshWeather);
    }

    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.wx.telemetry",
        Some((Icon::Activity, palette::AURORA_CYAN)),
        t!(
            "System telemetry (CPU / RAM / GPU / Net)",
            "Giám sát hệ thống (CPU / RAM / GPU / Mạng)"
        ),
        Some(t!(
            "Updates every 2 s while Dashboard page is enabled",
            "Cập nhật mỗi 2 giây khi trang Tổng quan đang bật"
        )),
        &mut s.telemetry_enabled,
    );
    p.note(
        ui,
        ctl,
        t!(
            "When Weather is enabled, NotchNeik queries ipwho.is (auto location) and api.open-meteo.com every 30 minutes.",
            "Khi bật Thời tiết, NotchNeik chỉ gọi ipwho.is (định vị tự động) và api.open-meteo.com mỗi 30 phút."
        ),
    );
}

/// Cài đặt > Thiết bị (đặc tả thiết bị, 6.3).
pub(super) fn devices_section(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, list: &[notchneik_core::devices::Device]) {
    use notchneik_core::devices::Source;
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::Plain, RowKind::Plain]);
    let green = Color::hex(0x30D158);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.dev.enabled",
        Some((Icon::Battery, green)),
        t!("Read the battery of wireless devices", "Đọc mức pin của thiết bị không dây"),
        Some(t!("Asks the devices every few minutes", "Tự kiểm tra mức pin sau mỗi vài phút")),
        &mut s.devices.enabled,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.dev.bar",
        None,
        t!("Show in the bar", "Hiển thị trên thanh"),
        None,
        &mut s.devices.in_bar,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.dev.page",
        None,
        t!("Devices page", "Trang Thiết bị"),
        None,
        &mut s.pages.devices,
    );

    let rows = p.card(ui, ctl, &[RowKind::Plain; 2]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.dev.alert",
        Some((Icon::Bell, Color::hex(0xFF453A))),
        t!("Low battery alert", "Cảnh báo pin yếu"),
        None,
        &mut s.devices.low_alert,
    );
    let (lo, hi) = notchneik_core::settings::LOW_THRESHOLD_RANGE;
    let mut t = s.devices.low_threshold as u32;
    let label = notchneik_core::i18n::percent(t);
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.dev.threshold",
        t!("Threshold", "Ngưỡng cảnh báo"),
        &mut t,
        (lo as u32, hi as u32, 5),
        &label,
    );
    s.devices.low_threshold = t as u8;

    p.header(ui, ctl, t!("Detected", "Đã phát hiện"));
    if list.is_empty() {
        p.note(ui, ctl, t!("None detected yet.", "Chưa phát hiện thiết bị nào."));
        return;
    }
    let rows = p.card(ui, ctl, &vec![RowKind::TwoLine; list.len()]);
    for (i, (d, r)) in list.iter().zip(rows).enumerate() {
        let family = match d.source {
            Source::Vendor => t!("Brand", "Hãng"),
            Source::HidStandard => "HID",
            Source::Bluetooth => "Bluetooth",
            Source::Gamepad => "Xbox",
        };
        let sub = match d.battery {
            Some(b) => format!("{family} · {}", notchneik_core::i18n::percent(b.percent)),
            None => family.to_string(),
        };
        let mut shown = !s.devices.hidden.contains(&d.id.0);
        let icon = crate::activities::device_icon(d.kind);
        let slot = row(ui, r, Some((icon, green)), &d.name, Some(&sub), SWITCH_W, ctl.c());
        if let Some(v) = toggle_switch(ui, ctl, wid_n("set.dev.show", i as u64), slot, shown) {
            shown = v;
            s.devices.hidden.retain(|h| *h != d.id.0);
            if !shown {
                s.devices.hidden.push(d.id.0.clone());
            }
        }
    }
}

pub(super) fn notices(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    p.header(ui, ctl, t!("Notifications", "Thông báo"));
    let rows = p.card(
        ui,
        ctl,
        &[RowKind::Plain, RowKind::Plain, RowKind::Plain, RowKind::TwoLine, RowKind::TwoLine],
    );
    let n = &mut s.notices;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.n.charger",
        Some((Icon::Bolt, Color::hex(0x30D158))),
        t!("Charger", "Bộ sạc"),
        None,
        &mut n.charger,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.n.headphones",
        Some((Icon::Headphones, Color::hex(0x0A84FF))),
        t!("Headphones", "Tai nghe"),
        None,
        &mut n.headphones,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.n.network",
        Some((Icon::Wifi, Color::hex(0x64D2FF))),
        "Internet",
        None,
        &mut n.network,
    );
    switch_row(
        ui,
        ctl,
        rows[3],
        "set.n.apps",
        Some((Icon::Bell, palette::AURORA_VIOLET)),
        t!("Windows app notifications", "Thông báo ứng dụng Windows"),
        Some(t!(
            "Mirror Windows toast banners onto the notch",
            "Hiển thị nhanh các thông báo toast của Windows trên notch"
        )),
        &mut n.app_notifications,
    );
    switch_row(
        ui,
        ctl,
        rows[4],
        "set.n.discord",
        Some((Icon::Mic, Color::hex(0x5865F2))),
        t!("Discord voice controls", "Điều khiển giọng nói Discord"),
        Some(t!(
            "Live voice status, Mute & Deafen on Dashboard",
            "Trạng thái thoại, Tắt mic & Tắt tai ngay trên Tổng quan"
        )),
        &mut s.discord_enabled,
    );
    p.header(ui, ctl, "HUD");
    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    let h = &mut s.huds;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.h.volume",
        Some((Icon::Volume, Color::hex(0xFF375F))),
        t!("Volume", "Âm lượng"),
        None,
        &mut h.volume,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.h.brightness",
        Some((Icon::Sun, Color::hex(0xFF9F0A))),
        t!("Brightness", "Độ sáng"),
        None,
        &mut h.brightness,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.h.caps",
        Some((Icon::CapsLock, Color::hex(0x8E8E93))),
        t!("Caps Lock", "Caps Lock"),
        None,
        &mut h.caps_lock,
    );
    switch_row(
        ui,
        ctl,
        rows[3],
        "set.h.language",
        Some((Icon::Keyboard, Color::hex(0x8E8E93))),
        t!("Keyboard language", "Ngôn ngữ bàn phím"),
        None,
        &mut h.language,
    );
    p.note(
        ui,
        ctl,
        t!(
            "With Caps Lock and Keyboard language off, NotchNeik stops watching the keyboard.",
            "Khi tắt cả Caps Lock và Ngôn ngữ bàn phím, NotchNeik sẽ ngừng theo dõi bàn phím."
        ),
    );
}

pub(super) fn mascot(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::Plain]);
    let prev_mascot = s.mascot;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.mascot",
        None,
        t!("Mascot", "Linh vật"),
        Some(t!(
            "Appears on the notch when you're away from the PC",
            "Xuất hiện trên notch khi bạn tạm rời máy tính"
        )),
        &mut s.mascot,
    );
    if prev_mascot && !s.mascot {
        s.mascot_always = false;
    }
    let prev_always = s.mascot_always;
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.mascot.always",
        None,
        t!("Always show mascot", "Luôn hiển thị linh vật"),
        Some(t!(
            "Replaces the closed notch; sleeps after 3 min idle",
            "Hiển thị thay cho notch mặc định; chỉ ngủ khi không hoạt động quá 3 phút"
        )),
        &mut s.mascot_always,
    );
    if !prev_always && s.mascot_always {
        s.mascot = true;
    }
    let slot = row(ui, rows[2], None, t!("Appears after", "Xuất hiện sau"), None, SEGMENTED_W, ctl.c());
    let at = MASCOT_AFTER_OPTIONS.iter().position(|v| *v == s.mascot_after_s).unwrap_or(2);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.mascot.after"),
        slot,
        &[
            t!("30 s", "30 giây"),
            t!("1 min", "1 phút"),
            t!("1.5 min", "1,5 phút"),
            t!("3 min", "3 phút"),
        ],
        at,
    ) {
        s.mascot_after_s = MASCOT_AFTER_OPTIONS[i];
    }
    p.header(ui, ctl, t!("Choose your mascot", "Chọn linh vật"));
    let area = p.free_card(ui, ctl, 98.0);
    let c = ctl.c();
    let kinds = notchneik_core::mascot::MascotKind::ALL;
    let n = kinds.len();
    let gap = 10.0;
    let avail = (area.w - 28.0 - gap * (n - 1) as f32).max(0.0);
    let w = (avail / n as f32).min(104.0);
    let h = (w * 0.60).clamp(50.0_f32.min(area.h), 62.0);
    let x0 = area.x + (area.w - (w * n as f32 + gap * (n - 1) as f32)) / 2.0;
    for (i, kind) in kinds.iter().enumerate() {
        let r = Rect::new(x0 + i as f32 * (w + gap), area.y + 13.0, w, h);
        let chosen = s.mascot_kind == *kind;
        let hovered = ui.hovered(r);
        if choice_tile(ui, ctl, wid_n("set.mascot.kind", i as u64), r, chosen) {
            s.mascot_kind = *kind;
        }
        // Nền tối kiểu notch để nhìn rõ từng linh vật.
        let pill = Rect::from_center(r.center(), (r.w - 10.0).clamp(0.0, 78.0), 30.0);
        ui.c.clip(r);
        ui.c.fill_rrect(pill, 12.0, Color::hex(0x111216));
        ui.c.stroke_rrect(pill.inset(0.5, 0.5), 11.5, Color::white(0.10), 1.0);
        let pose = if hovered && !chosen {
            notchneik_core::mascot::Pose {
                look: 0.45,
                tilt: 0.55,
                curious: 0.7,
                cheeks: 0.85,
                ..Default::default()
            }
        } else {
            notchneik_core::mascot::Pose {
                cheeks: 0.8,
                ..Default::default()
            }
        };
        crate::mascot::draw_mascot(ui, pill, *kind, pose);
        ui.c.unclip();
        if chosen {
            let dot = Point::new(r.right() - 8.0, r.bottom() - 8.0);
            ui.c.fill_circle(dot, 4.5, c.selected);
            ui.c.stroke_circle(dot, 4.5, c.card, 1.2);
        }
        let weight = if chosen { Weight::Bold } else { Weight::Medium };
        let col = if chosen { c.text } else { c.text2 };
        let st = TextStyle::new(11.0).weight(weight).color(col).center();
        let name = kind.name();
        ui.c.text(&name, Rect::new(r.x - 4.0, r.bottom() + 6.0, r.w + 8.0, 16.0), &st);
    }
    p.note(
        ui,
        ctl,
        t!(
            "It doesn't appear while music is playing, in full screen or in minimal mode.",
            "Không xuất hiện khi đang phát nhạc, ở chế độ toàn màn hình hoặc tối giản."
        ),
    );
}
