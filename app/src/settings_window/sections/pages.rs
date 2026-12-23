//! Pages, Devices, Notifications, and Mascot sections.

use super::*;

pub(super) fn pages(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::Plain; 7]);
    let on = [
        s.pages.music,
        s.pages.pomodoro,
        s.pages.water,
        s.pages.shelf,
        s.pages.todo,
        s.pages.devices,
        s.pages.clipboard,
    ]
    .iter()
    .filter(|v| **v)
    .count();
    // En el orden del usuario, con ↑ y ↓ para moverlas (D128); en
    // `PAGE_KEYS`, la posición de cada una.
    let order = s.pages.order;
    let mut shift = None;
    let c = ctl.c();
    for (slot, (&page, r)) in order.0.iter().zip(rows).enumerate() {
        let (key, title, icon, color) = match page {
            0 => (
                "set.page.music",
                t!("Música y vídeo", "Music & video", "Nhạc & video"),
                Icon::Music,
                0xFF375F,
            ),
            1 => ("set.page.pomodoro", "Pomodoro", Icon::Timer, 0xFF7A59),
            2 => ("set.page.water", t!("Agua", "Water", "Nước"), Icon::Drop, 0x4AB3FF),
            3 => ("set.page.shelf", t!("Estante", "Shelf", "Kệ tệp"), Icon::Tray, 0xFF9F0A),
            4 => ("set.page.todo", t!("Tareas", "Tasks", "Công việc"), Icon::ListChecks, 0xA78BFA),
            5 => (
                "set.page.devices",
                t!("Dispositivos", "Devices", "Thiết bị"),
                Icon::Battery,
                0x30D158,
            ),
            _ => (
                "set.page.clipboard",
                t!("Portapapeles", "Clipboard", "Bộ nhớ tạm"),
                Icon::Clipboard,
                0x0A84FF,
            ),
        };
        let value = match page {
            0 => &mut s.pages.music,
            1 => &mut s.pages.pomodoro,
            2 => &mut s.pages.water,
            3 => &mut s.pages.shelf,
            4 => &mut s.pages.todo,
            5 => &mut s.pages.devices,
            _ => &mut s.pages.clipboard,
        };
        let slot_r = row(ui, r, Some((icon, Color::hex(color))), title, None, SWITCH_W + MOVE_W, c);
        let mut v = *value;
        if let Some(n) = toggle_switch(ui, ctl, wid(key), slot_r, v) {
            v = n;
        }
        // La última encendida no se apaga.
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
    p.note(
        ui,
        ctl,
        t!(
            "Las flechas cambian el orden de las páginas. Siempre queda al menos una encendida.",
            "The arrows change the order of the pages. At least one page always stays on.",
            "Dùng mũi tên để đổi thứ tự các trang. Luôn giữ lại ít nhất một trang được bật."
        ),
    );
    // El historial del portapapeles (D142): de serie, solo en memoria.
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.clip.keep",
        Some((Icon::Clipboard, Color::hex(0x0A84FF))),
        t!(
            "Guardar el historial del portapapeles",
            "Save clipboard history",
            "Lưu lịch sử bộ nhớ tạm"
        ),
        Some(t!(
            "Si no, se borra al cerrar NotchNeik",
            "Otherwise it's cleared when NotchNeik closes",
            "Nếu tắt, lịch sử sẽ bị xóa khi đóng NotchNeik"
        )),
        &mut s.keep_clipboard,
    );
    p.note(
        ui,
        ctl,
        t!(
            "Lo que los gestores de contraseñas marcan como privado nunca entra en el historial, y nada sale del PC.",
            "Anything password managers mark as private never enters the history, and nothing leaves your PC.",
            "Mọi mục được trình quản lý mật khẩu đánh dấu riêng tư sẽ không bao giờ được lưu, và dữ liệu không rời khỏi máy tính."
        ),
    );
}

/// Ajustes > Dispositivos (spec de dispositivos, 6.3).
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
        t!(
            "Leer la batería de los dispositivos inalámbricos",
            "Read the battery of wireless devices",
            "Đọc mức pin của thiết bị không dây"
        ),
        Some(t!(
            "Pregunta a los dispositivos cada pocos minutos",
            "Asks the devices every few minutes",
            "Tự kiểm tra mức pin sau mỗi vài phút"
        )),
        &mut s.devices.enabled,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.dev.bar",
        None,
        t!("Mostrar en la barra", "Show in the bar", "Hiển thị trên thanh"),
        None,
        &mut s.devices.in_bar,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.dev.page",
        None,
        t!("Página Dispositivos", "Devices page", "Trang Thiết bị"),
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
        t!("Avisar con batería baja", "Low battery alert", "Cảnh báo pin yếu"),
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
        t!("Umbral", "Threshold", "Ngưỡng cảnh báo"),
        &mut t,
        (lo as u32, hi as u32, 5),
        &label,
    );
    s.devices.low_threshold = t as u8;

    p.header(ui, ctl, t!("Detectados", "Detected", "Đã phát hiện"));
    if list.is_empty() {
        p.note(
            ui,
            ctl,
            t!("Ninguno detectado todavía.", "None detected yet.", "Chưa phát hiện thiết bị nào."),
        );
        return;
    }
    let rows = p.card(ui, ctl, &vec![RowKind::TwoLine; list.len()]);
    for (i, (d, r)) in list.iter().zip(rows).enumerate() {
        let family = match d.source {
            Source::Vendor => t!("Marca", "Brand", "Hãng"),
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
    p.header(ui, ctl, t!("Avisos", "Notifications", "Thông báo"));
    let rows = p.card(ui, ctl, &[RowKind::Plain; 3]);
    let n = &mut s.notices;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.n.charger",
        Some((Icon::Bolt, Color::hex(0x30D158))),
        t!("Cargador", "Charger", "Bộ sạc"),
        None,
        &mut n.charger,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.n.headphones",
        Some((Icon::Headphones, Color::hex(0x0A84FF))),
        t!("Auriculares", "Headphones", "Tai nghe"),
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
    p.header(ui, ctl, "HUD");
    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    let h = &mut s.huds;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.h.volume",
        Some((Icon::Volume, Color::hex(0xFF375F))),
        t!("Volumen", "Volume", "Âm lượng"),
        None,
        &mut h.volume,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.h.brightness",
        Some((Icon::Sun, Color::hex(0xFF9F0A))),
        t!("Brillo", "Brightness", "Độ sáng"),
        None,
        &mut h.brightness,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.h.caps",
        Some((Icon::CapsLock, Color::hex(0x8E8E93))),
        t!("Bloq Mayús", "Caps Lock", "Caps Lock"),
        None,
        &mut h.caps_lock,
    );
    switch_row(
        ui,
        ctl,
        rows[3],
        "set.h.language",
        Some((Icon::Keyboard, Color::hex(0x8E8E93))),
        t!("Idioma del teclado", "Keyboard language", "Ngôn ngữ bàn phím"),
        None,
        &mut h.language,
    );
    p.note(
        ui,
        ctl,
        t!(
            "Con Bloq Mayús e Idioma del teclado apagados, NotchNeik deja de mirar el teclado.",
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
        t!("Mascota", "Mascot", "Linh vật"),
        Some(t!(
            "Sale en el notch cuando no usa el PC",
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
        t!("Mostrar siempre la mascota", "Always show mascot", "Luôn hiển thị linh vật"),
        Some(t!(
            "Reemplaza el notch cerrado; duerme tras 3 min sin actividad",
            "Replaces the closed notch; sleeps after 3 min idle",
            "Hiển thị thay cho notch mặc định; chỉ ngủ khi không hoạt động quá 3 phút"
        )),
        &mut s.mascot_always,
    );
    if !prev_always && s.mascot_always {
        s.mascot = true;
    }
    let slot = row(
        ui,
        rows[2],
        None,
        t!("Sale tras", "Appears after", "Xuất hiện sau"),
        None,
        SEGMENTED_W,
        ctl.c(),
    );
    let at = MASCOT_AFTER_OPTIONS.iter().position(|v| *v == s.mascot_after_s).unwrap_or(2);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.mascot.after"),
        slot,
        &[
            t!("30 s", "30 s", "30 giây"),
            t!("1 min", "1 min", "1 phút"),
            t!("1,5 min", "1.5 min", "1,5 phút"),
            t!("3 min", "3 min", "3 phút"),
        ],
        at,
    ) {
        s.mascot_after_s = MASCOT_AFTER_OPTIONS[i];
    }
    p.header(ui, ctl, t!("Elige tu mascota", "Choose your mascot", "Chọn linh vật"));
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
        // Fondo oscuro tipo notch para ver con claridad cada mascota.
        let pill = Rect::from_center(r.center(), (r.w - 10.0).clamp(0.0, 78.0), 30.0);
        ui.c.clip(r);
        ui.c.fill_rrect(pill, 12.0, Color::hex(0x090C12));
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
            ui.c.fill_circle_glow(dot, 6.0, palette::AURORA_CYAN.with_alpha(0.55));
            ui.c.fill_circle(dot, 4.5, palette::AURORA_CYAN);
            ui.c.stroke_circle(dot, 4.5, Color::hex(0x0B1120), 1.2);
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
            "No sale con música sonando, en pantalla completa ni en minimalista.",
            "It doesn't appear while music is playing, in full screen or in minimal mode.",
            "Không xuất hiện khi đang phát nhạc, ở chế độ toàn màn hình hoặc tối giản."
        ),
    );
}
