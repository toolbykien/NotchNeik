//! Các mục Tiện ích, Thiết bị, Thông báo và Linh vật.

use super::*;

/// Cài đặt > Tiện ích & Lịch Âm.
pub(super) fn widgets_section(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    p.header(ui, ctl, t!("Vietnamese Lunar Calendar", "Lịch Âm Việt Nam"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.wx.lunar.planner",
        Some((Icon::Calendar, palette::AURORA_VIOLET)),
        t!("In Planner calendar", "Trên Lịch biểu"),
        Some(t!(
            "Show lunar dates on calendar cells and selected day header",
            "Hiển thị ngày âm trên từng ô lịch và tiêu đề ngày đang chọn"
        )),
        &mut s.lunar_planner,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.wx.lunar.dashboard",
        Some((Icon::Grid, palette::AURORA_SKY)),
        t!("On Dashboard", "Trên Tổng quan"),
        Some(t!(
            "Show today's lunar date on the Dashboard calendar card",
            "Hiển thị ngày âm hôm nay trên thẻ lịch ở trang Tổng quan"
        )),
        &mut s.lunar_dashboard,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.wx.lunar.closed",
        Some((Icon::Clock, palette::AURORA_CYAN)),
        t!("Beside closed notch date", "Cạnh ngày ở Notch đóng"),
        Some(t!(
            "Show lunar date beside the date when Show date is enabled",
            "Hiển thị ngày âm cạnh ngày dương khi bật hiển thị ngày"
        )),
        &mut s.lunar_closed,
    );

    p.header(ui, ctl, t!("Weather & System", "Thời tiết & Hệ thống"));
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
    let scan_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let scan_slot = row(
        ui,
        scan_rows[0],
        Some((Icon::Reset, green)),
        t!("Scan for connected devices", "Quét lại thiết bị đã kết nối"),
        Some(t!(
            "Search Bluetooth, HID and Xbox devices now",
            "Tìm ngay thiết bị Bluetooth, HID và tay cầm Xbox"
        )),
        110.0,
        ctl.c(),
    );
    if link_button(ui, ctl, wid("set.dev.refresh"), scan_slot, t!("Rescan", "Quét lại")) {
        ctl.action = Some(crate::settings_window::SettingsAction::RefreshDevices);
    }
    if list.is_empty() {
        p.note(ui, ctl, t!("None detected yet.", "Chưa phát hiện thiết bị nào."));
        return;
    }
    let rows = p.card(ui, ctl, &vec![RowKind::TwoLine; list.len()]);
    for (i, (d, r)) in list.iter().zip(rows).enumerate() {
        let family = match d.source {
            Source::Vendor => t!("Brand / 2.4 GHz", "Hãng / 2.4 GHz"),
            Source::HidStandard => "HID",
            Source::Bluetooth => "Bluetooth",
            Source::Gamepad => "Xbox",
            Source::Present => t!("Connected", "Đang kết nối"),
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
    let rows = p.card(ui, ctl, &[RowKind::Plain, RowKind::Plain, RowKind::Plain, RowKind::TwoLine]);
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
