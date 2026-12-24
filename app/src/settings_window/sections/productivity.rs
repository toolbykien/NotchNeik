//! Music, Pomodoro, Water, and Tasks sections.

use super::*;

pub(super) fn music(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.lyrics",
        None,
        t!("Letras", "Lyrics", "Lời bài hát"),
        Some(t!(
            "Letras sincronizadas en la página Música",
            "Synced lyrics on the Music page",
            "Hiển thị lời bài hát đồng bộ trên trang Nhạc"
        )),
        &mut s.lyrics_mode,
    );
    p.note(
        ui,
        ctl,
        t!(
            "Lo único que NotchNeik envía por Internet: el título, el artista, el álbum y la duración de la canción, a LRCLIB.",
            "The only thing NotchNeik sends over the internet: the song's title, artist, album and length, to LRCLIB.",
            "Dữ liệu duy nhất NotchNeik gửi qua Internet: tên bài hát, nghệ sĩ, album và thời lượng tới LRCLIB."
        ),
    );
    // Khi không có cả trang lẫn bộ cân bằng âm thanh thì không ai xem thứ đang phát: ảnh thu nhỏ
    // không thể hiện ra, nên hàng của nó cũng ẩn (D161).
    let thumb = s.pages.music || s.equalizer || s.closed_song_title || s.closed_lyrics;
    let rows = p.card(ui, ctl, &[RowKind::Plain; 2][..if thumb { 2 } else { 1 }]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.equalizer",
        None,
        t!(
            "Ecualizador en el notch cerrado",
            "Equalizer on the closed notch",
            "Bộ cân bằng âm thanh khi đóng"
        ),
        None,
        &mut s.equalizer,
    );
    if thumb {
        switch_row(
            ui,
            ctl,
            rows[1],
            "set.video_thumb",
            None,
            t!(
                "Miniatura del vídeo en el notch cerrado",
                "Video thumbnail on the closed notch",
                "Hình thu nhỏ video khi đóng"
            ),
            None,
            &mut s.video_thumb,
        );
    }
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine]);
    let prev_title = s.closed_song_title;
    let prev_lyrics = s.closed_lyrics;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.closed_song_title",
        Some((Icon::Music, palette::AURORA_CYAN)),
        t!(
            "Mostrar título al reproducir",
            "Show song title while playing",
            "Hiển thị tên bài hát khi phát nhạc"
        ),
        Some(t!(
            "Reemplaza la fecha y la hora en el notch cerrado",
            "Replaces date and clock on the closed notch",
            "Thay cho ngày tháng và đồng hồ trên notch đóng"
        )),
        &mut s.closed_song_title,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.closed_lyrics",
        Some((Icon::Lyrics, palette::AURORA_VIOLET)),
        t!(
            "Letras en el notch cerrado",
            "Live lyrics on closed notch",
            "Lời bài hát trực tiếp trên notch đóng"
        ),
        Some(t!(
            "Muestra la línea actual en tiempo real al reproducir",
            "Shows the current lyric line live while playing",
            "Hiển thị câu hát theo thời gian thực khi phát nhạc"
        )),
        &mut s.closed_lyrics,
    );
    if !prev_title && s.closed_song_title {
        s.closed_lyrics = false;
    } else if !prev_lyrics && s.closed_lyrics {
        s.closed_song_title = false;
    }
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let border_sub = if s.music_border_width <= 0.05 {
        t!("Desactivado", "Off", "Tắt").to_string()
    } else {
        format!("{:.1} dp", s.music_border_width)
    };
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Grosor del borde musical", "Music border width", "Độ dày viền khi phát nhạc"),
        Some(&border_sub),
        SLIDER_W,
        ctl.c(),
    );
    if let Some(v) = slider(
        ui,
        ctl,
        wid("set.music_border"),
        slot,
        s.music_border_width,
        (
            notchneik_core::settings::MUSIC_BORDER_MIN,
            notchneik_core::settings::MUSIC_BORDER_MAX,
            0.5,
        ),
    ) {
        s.music_border_width = (v * 10.0).round() / 10.0;
    }
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let offset = s.lyrics_sync_offset;
    let sync_sub = if offset == 0 {
        notchneik_core::tf!(
            "0 (predeterminado · {:.2} s)",
            "0 (default · {:.2} s)",
            "0 (mặc định · {:.2} s)",
            crate::pages::lyrics::SYNC_LAG_S
        )
    } else {
        format!(
            "{offset:+} ({:+.1} s · {:.2} s)",
            offset as f64 * notchneik_core::settings::LYRICS_SYNC_STEP_S,
            crate::pages::lyrics::effective_sync_lag(offset)
        )
    };
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Compensación de retraso de letra", "Lyrics sync offset", "Bù độ trễ lời bài hát"),
        Some(&sync_sub),
        SLIDER_W,
        ctl.c(),
    );
    if let Some(v) = slider(
        ui,
        ctl,
        wid("set.lyrics_sync"),
        slot,
        offset as f32,
        (
            notchneik_core::settings::LYRICS_SYNC_MIN as f32,
            notchneik_core::settings::LYRICS_SYNC_MAX as f32,
            1.0,
        ),
    ) {
        s.lyrics_sync_offset =
            (v.round() as i32).clamp(notchneik_core::settings::LYRICS_SYNC_MIN, notchneik_core::settings::LYRICS_SYNC_MAX);
    }
}

pub(super) fn pomodoro(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    // Cấu hình mẫu điền toàn bộ giá trị; chạm vào bất kỳ giá trị nào sẽ chuyển sang
    // "Personalizado" (D126).
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let pm = &mut s.pomodoro;
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Preajuste", "Preset", "Cấu hình mẫu"),
        Some(t!(
            "Rellena todo de golpe",
            "Sets everything at once",
            "Áp dụng nhanh tất cả thông số"
        )),
        SEGMENTED_W,
        ctl.c(),
    );
    let mut labels: Vec<&str> = Preset::ALL.iter().map(|p| p.label()).collect();
    labels.push(t!("Personalizado", "Custom", "Tùy chỉnh"));
    let at = Preset::of(pm).map_or(Preset::ALL.len(), |p| Preset::ALL.iter().position(|x| *x == p).unwrap_or(0));
    if let Some(i) = dropdown(ui, ctl, wid("set.pomo.preset"), slot, &labels, at) {
        if let Some(preset) = Preset::ALL.get(i) {
            preset.apply(pm);
        }
    }

    // Tên các pha; nếu để trống sẽ dùng tên mặc định.
    let rows = p.card(ui, ctl, &[RowKind::Plain; 3]);
    let look = field_look(ctl);
    for (r, key, title, buf, phase) in [
        (
            rows[0],
            "set.pomo.name.focus",
            t!("Nombre de la concentración", "Focus name", "Tên phiên tập trung"),
            &mut pm.focus_name,
            Phase::Focus,
        ),
        (
            rows[1],
            "set.pomo.name.short",
            t!("Nombre del descanso", "Break name", "Tên giờ nghỉ ngắn"),
            &mut pm.short_name,
            Phase::ShortBreak,
        ),
        (
            rows[2],
            "set.pomo.name.long",
            t!("Nombre del descanso largo", "Long break name", "Tên giờ nghỉ dài"),
            &mut pm.long_name,
            Phase::LongBreak,
        ),
    ] {
        let slot = row(ui, r, None, title, None, FIELD_W, ctl.c());
        let field = Rect::new(slot.right() - FIELD_W, slot.center().y - 13.0, FIELD_W, 26.0);
        ui.text_field_with(wid(key), field, buf, phase.label(), PHASE_NAME_MAX, &look);
    }

    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    let m = pm.focus_min;
    let l = notchneik_core::tf!("{m} min", "{m} min", "{m} phút");
    let title = phase_name(pm, Phase::Focus).to_string();
    stepper_row(ui, ctl, rows[0], "set.pomo.focus", &title, &mut pm.focus_min, (1, 120, 5), &l);
    let m = pm.short_min;
    let l = notchneik_core::tf!("{m} min", "{m} min", "{m} phút");
    let title = phase_name(pm, Phase::ShortBreak).to_string();
    stepper_row(ui, ctl, rows[1], "set.pomo.short", &title, &mut pm.short_min, (1, 60, 1), &l);
    let m = pm.long_min;
    let l = notchneik_core::tf!("{m} min", "{m} min", "{m} phút");
    let title = phase_name(pm, Phase::LongBreak).to_string();
    stepper_row(ui, ctl, rows[2], "set.pomo.long", &title, &mut pm.long_min, (1, 60, 5), &l);
    let l = match pm.long_every {
        0 => t!("Nunca", "Never", "Không bao giờ").to_string(),
        1 => t!("Cada vez", "Every time", "Mỗi lần").to_string(),
        n => notchneik_core::tf!("Cada {n}", "Every {n}", "Sau mỗi {n} phiên"),
    };
    stepper_row(
        ui,
        ctl,
        rows[3],
        "set.pomo.every",
        t!("Descanso largo", "Long break", "Nghỉ dài"),
        &mut pm.long_every,
        (0, 8, 1),
        &l,
    );

    let rows = p.card(ui, ctl, &[RowKind::Plain, RowKind::Plain, RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.pomo.auto",
        None,
        t!(
            "Los descansos empiezan solos",
            "Breaks start on their own",
            "Tự động bắt đầu giờ nghỉ"
        ),
        None,
        &mut pm.auto_breaks,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.pomo.autofocus",
        None,
        t!(
            "La concentración empieza sola",
            "Focus starts on its own",
            "Tự động bắt đầu tập trung"
        ),
        None,
        &mut pm.auto_focus,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.pomo.launch",
        None,
        t!(
            "Empezar al iniciar NotchNeik",
            "Start when NotchNeik opens",
            "Bắt đầu khi mở NotchNeik"
        ),
        Some(t!(
            "NotchNeik arranca con Windows: empieza en cuanto se siente",
            "NotchNeik starts with Windows, so focus begins as soon as you sit down",
            "NotchNeik khởi động cùng Windows để bắt đầu tập trung ngay"
        )),
        &mut pm.start_on_launch,
    );

    let rows = p.card(ui, ctl, &[RowKind::Plain; 2]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.pomo.open",
        None,
        t!(
            "Abrir el notch al acabar cada fase",
            "Open the notch when each phase ends",
            "Mở notch khi kết thúc mỗi phiên"
        ),
        None,
        &mut pm.open_on_end,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.pomo.sound",
        None,
        t!("Sonido", "Sound", "Âm thanh"),
        None,
        &mut pm.sound,
    );
}

/// Màu sắc của ô nhập văn bản trong Cài đặt theo chủ đề hiện tại (D126).
pub(super) fn water(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::Plain; 2]);
    let w = &mut s.water;
    let l = format!("{} ml", w.goal_ml);
    stepper_row(
        ui,
        ctl,
        rows[0],
        "set.water.goal",
        t!("Objetivo diario", "Daily goal", "Mục tiêu hằng ngày"),
        &mut w.goal_ml,
        (250, 5000, 250),
        &l,
    );
    let l = format!("{} ml", w.sip_ml);
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.water.sip",
        t!("Tamaño del trago", "Sip size", "Lượng mỗi lần uống"),
        &mut w.sip_ml,
        (50, 1000, 50),
        &l,
    );
    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.water.reminders",
        None,
        t!("Recordatorios", "Reminders", "Nhắc nhở"),
        None,
        &mut w.reminders,
    );
    // Mỗi mốc giờ dừng trước mốc kia: không bao giờ giao nhau (D108).
    let (from_range, to_range) = water_hour_ranges(w.from_hour, w.to_hour);
    let mut from = w.from_hour as u32;
    let l = format!("{from}:00");
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.water.from",
        t!("Desde", "From", "Từ"),
        &mut from,
        (from_range.0, from_range.1, 1),
        &l,
    );
    w.from_hour = from as u8;
    let mut to = w.to_hour as u32;
    let l = format!("{to}:00");
    stepper_row(
        ui,
        ctl,
        rows[2],
        "set.water.to",
        t!("Hasta", "Until", "Đến"),
        &mut to,
        (to_range.0, to_range.1, 1),
        &l,
    );
    w.to_hour = to as u8;
    let m = w.every_min;
    let l = notchneik_core::tf!("{m} min", "{m} min", "{m} phút");
    stepper_row(
        ui,
        ctl,
        rows[3],
        "set.water.every",
        t!("Cada", "Every", "Mỗi"),
        &mut w.every_min,
        (15, 240, 15),
        &l,
    );
}

pub(super) fn todo(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::Plain]);
    let t = &mut s.todo;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.todo.alerts",
        None,
        t!("Avisos de «Es la hora»", "\"It's time\" alerts", "Thông báo \"Đến giờ\""),
        Some(t!(
            "Un aviso cuando llega la hora de una tarea",
            "An alert when a task's time comes",
            "Nhắc khi đến giờ thực hiện một công việc"
        )),
        &mut t.alerts,
    );
    let m = t.snooze_min;
    let l = notchneik_core::tf!("{m} min", "{m} min", "{m} phút");
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.todo.snooze",
        t!("Posponer", "Snooze", "Báo lại"),
        &mut t.snooze_min,
        (1, 60, 5),
        &l,
    );
}
