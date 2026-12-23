//! Window procedure, timers, and service event routing.

use super::*;

impl App {
    // ------------------------------------------------------------ mensajes

    pub(super) fn handle_island(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        match msg {
            WM_APP_FRAME => {
                // Limpiar `pending` después del frame, para que un frame lento
                // no deje la cola siempre ocupada (eso mataría WM_TIMER).
                let tick = self.clock.tick();
                self.frame(Some(tick));
                self.clock.frame_handled();
                // Lo modal que pidió un comando del frame (sacar del Shelf).
                deferred.append(&mut self.pending_deferred);
                Some(LRESULT(0))
            }
            WM_APP_EVENT => {
                while let Ok(ev) = self.rx.try_recv() {
                    self.on_event(ev);
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.on_timer(wp.0);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let p = self.mouse_dip(lp);
                if self.over_stale_mask(p) {
                    // El puntero está sobre una parte de la máscara que el
                    // contorno ya dejó: no está sobre el notch.
                    if self.hovering {
                        self.pointer_left();
                    }
                    return Some(LRESULT(0));
                }
                self.input.mouse = Some(p);
                if !self.hovering && !is_real_move(p, self.peek_end_at) {
                    // El reenvío de Windows tras terminar un aviso, sin que el
                    // puntero se mueva: no cuenta como entrar (D78).
                    self.input.mouse = None;
                    return Some(LRESULT(0));
                }
                self.peek_end_at = None;
                if !self.hovering
                    && !counts_as_entering(
                        self.expanded,
                        self.peek.is_some(),
                        clock::mono() - self.left_at,
                        self.target_hover_rect().contains(p),
                    )
                {
                    // Sobre lo que queda de un aviso que se encoge (D78).
                    self.input.mouse = None;
                    return Some(LRESULT(0));
                }
                if !self.hovering {
                    self.hovering = true;
                    self.track_leave();
                    let now = clock::mono();
                    if !self.expanded && self.peek.is_some() {
                        // Sobre el aviso: no abre la página y no caduca mientras se lee.
                        self.peek_held = false;
                        unsafe {
                            let _ = KillTimer(self.hwnd, TIMER_PEEK);
                        }
                    } else if !self.expanded && now - self.left_at < REOPEN_S {
                        // De vuelta al notch mientras aún se cierra.
                        self.expand();
                    } else {
                        self.hover.pointer_inside(now);
                        self.sync_hover_timer();
                    }
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.pointer_left();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let p = self.mouse_dip(lp);
                self.dbl_press = msg == WM_LBUTTONDBLCLK;
                self.input.mouse = Some(p);
                self.input.down = true;
                self.input.just_pressed = true;
                self.input.press_pos = Some(p);
                (self.input.ctrl, self.input.shift) = press_mods(wp.0);
                let hit = self.hit_at(p);
                self.input.pressed_id = hit.map(|h| h.id);
                unsafe { SetCapture(self.hwnd) };
                if !self.expanded && self.peek.is_some() && self.input.pressed_id.is_some() {
                    // Un botón del aviso (Drink): lo atiende la interfaz al soltar.
                } else if !self.expanded && !self.dbl_press {
                    // Un clic sobre el notch cerrado lo abre sin esperar al
                    // retardo; sobre un aviso, en su página (Agua, To-do). La
                    // segunda pulsación de un doble clic no: si tocaba abrirlo,
                    // ya lo abrió la primera; si no, la primera fue un botón
                    // del aviso, como Drink (D78).
                    if let Some(page) = self.peek.as_ref().and_then(peek_page) {
                        self.set_page(page);
                    }
                    self.hover.pointer_inside(clock::mono());
                    self.expand();
                } else if press_releases_focus(self.text_focus, hit.map(|h| h.cursor)) {
                    // Fuera de un campo: el campo pierde el cursor ya, y el
                    // teclado vuelve a la otra ventana al terminar el clic; si
                    // el clic abre el planificador, se queda (D79). Sobre otro
                    // campo, el foco pasa a él sin devolver el teclado a nadie.
                    self.input.focused = None;
                    self.input.edit = None;
                    self.blur_on_release = true;
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let p = self.mouse_dip(lp);
                self.input.mouse = Some(p);
                let hit = self.hit_at(p).map(|h| h.id);
                if let (Some(pid), Some(h)) = (self.input.pressed_id, hit) {
                    if pid == h && press_clicks(self.dbl_press, h) {
                        self.input.clicked = Some((h, MouseButton::Left));
                    }
                }
                if self.input.down {
                    self.input.released = self.input.pressed_id.map(|id| (id, p));
                }
                self.dbl_press = false;
                self.release_mouse();
                if !self.hovering_inside(p) {
                    self.input.mouse = None;
                    if self.hovering {
                        self.pointer_left();
                    }
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED_ => {
                if lp.0 != self.hwnd.0 as isize && (self.input.down || self.input.pressed_id.is_some()) {
                    self.input.down = false;
                    self.input.pressed_id = None;
                    self.request_frame();
                }
                Some(LRESULT(0))
            }
            WM_SYSCOMMAND if (wp.0 & 0xFFF0) == SC_CLOSE as usize => {
                // Alt+F4 escribiendo en un campo solo cierra el notch, no la app.
                self.blur_text();
                self.collapse();
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                // El menú sale solo desde el icono de la bandeja (D115): el clic
                // derecho sobre el notch alterna el modo minimalista (D117) o
                // lo lleva a la pantalla siguiente (D135), según el ajuste,
                // salvo escribiendo o con el planificador abierto.
                if right_click_acts(self.text_focus, self.planner_open) {
                    self.on_right_click();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / WHEEL_DELTA as f32;
                self.input.wheel += delta;
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                let kind = self
                    .input
                    .mouse
                    .and_then(|p| self.hit_at(p))
                    .map(|h| h.cursor)
                    .unwrap_or(CursorKind::Arrow);
                unsafe {
                    let id = match kind {
                        CursorKind::Arrow => IDC_ARROW,
                        CursorKind::Hand => IDC_HAND,
                        CursorKind::Text => IDC_IBEAM,
                    };
                    if let Ok(c) = LoadCursorW(None, id) {
                        SetCursor(c);
                    }
                }
                Some(LRESULT(1))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(if self.text_focus {
                MA_ACTIVATE as isize
            } else {
                MA_NOACTIVATE as isize
            })),
            WM_CHAR => {
                if self.text_focus {
                    let u = wp.0 as u32;
                    let c = if (0xD800..0xDC00).contains(&u) {
                        self.high_surrogate = Some(u as u16);
                        None
                    } else if (0xDC00..0xE000).contains(&u) {
                        self.high_surrogate
                            .take()
                            .and_then(|h| char::decode_utf16([h, u as u16]).next().and_then(|r| r.ok()))
                    } else {
                        self.high_surrogate = None;
                        char::from_u32(u)
                    };
                    if let Some(c) = c.filter(|c| !c.is_control()) {
                        self.input.keys.push(KeyInput::Char(c));
                        self.request_frame();
                    }
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                // Escape sin campo enfocado cierra el menú o el editor de lista
                // que se vea y, si no hay, el planificador (D63, D72).
                if self.planner_open && vk == VK_ESCAPE && self.input.focused.is_none() {
                    let p = &mut self.st.ui.planner;
                    if p.menu.take().is_none() && p.list_edit.take().is_none() {
                        self.close_planner(true);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                if self.text_focus {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let k = if wants_paste(vk, ctrl, self.input.focused.is_some()) {
                        // Ctrl+V en un campo: el texto del portapapeles, en el hilo de UI (D55, D71).
                        services::clipboard::read_text(self.hwnd).map(KeyInput::Paste)
                    } else {
                        map_key(vk, ctrl, shift)
                    };
                    if let Some(k) = k {
                        self.input.keys.push(k);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                // Sin foco de texto, las flechas que lleguen cambian de página.
                if self.expanded {
                    match vk {
                        VK_LEFT => self.set_page(self.st.page.prev_on(&self.st.settings.pages)),
                        VK_RIGHT => self.set_page(self.st.page.next_on(&self.st.settings.pages)),
                        _ => return None,
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                None
            }
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.text_focus {
                    self.text_focus = false;
                    self.input.focused = None;
                    self.input.edit = None;
                    self.set_noactivate(true);
                    self.request_frame();
                }
                // Un clic fuera del notch (otra ventana se activa) cierra el
                // planificador; el foco ya lo tiene quien lo cogió (D63).
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.planner_open {
                    self.close_planner(false);
                }
                None
            }
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION => {
                // La ventana de composición del IME, junto al cursor (D56);
                // el resto lo hace DefWindowProc, que manda el resultado como WM_CHAR.
                if let (true, Some(caret)) = (self.text_focus, self.ime_caret) {
                    let (x, y) = ime_point(caret, self.gfx.scale());
                    unsafe {
                        let himc = ImmGetContext(self.hwnd);
                        if !himc.is_invalid() {
                            let form = COMPOSITIONFORM {
                                dwStyle: CFS_POINT,
                                ptCurrentPos: POINT { x, y },
                                ..Default::default()
                            };
                            let _ = ImmSetCompositionWindow(himc, &form);
                            let _ = ImmReleaseContext(self.hwnd, himc);
                        }
                    }
                }
                None
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                self.refresh_monitor();
                self.refresh_skin();
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                self.quit(0);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    pub(super) fn handle_helper(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        if msg == self.taskbar_created_msg && msg != 0 {
            // Explorer reiniciado: el icono hay que volver a ponerlo, y el
            // registro AppBar de la pantalla completa también.
            if let Some(w) = &self.fullscreen_watch {
                w.on_taskbar_created();
            }
            if let Some(t) = self.tray.take() {
                t.remove();
            }
            self.tray_retries = 0;
            self.try_add_tray();
            return Some(LRESULT(0));
        }
        match msg {
            WM_APP_TRAY => {
                let ev = (lp.0 & 0xffff) as u32;
                match ev {
                    WM_LBUTTONUP => {
                        if self.expanded {
                            self.collapse();
                        } else {
                            self.expand();
                        }
                        self.request_frame();
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let mut pt = POINT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut pt);
                        }
                        deferred.push(Deferred::Menu(pt));
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_WTSSESSION_CHANGE => {
                // Bloquear la sesión para la copia de la pantalla (Windows la
                // niega y se reintentaría toda la noche); desbloquear la vuelve
                // a encender con el siguiente frame (D116).
                match wp.0 {
                    WTS_SESSION_LOCK => {
                        self.locked = true;
                        self.glass.stop(self.hwnd, &mut self.gfx);
                    }
                    WTS_SESSION_UNLOCK => {
                        self.locked = false;
                        self.request_frame();
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_POWERBROADCAST => {
                if wp.0 == PBT_APMRESUMEAUTOMATIC as usize {
                    self.on_event(AppEvent::Resumed);
                }
                let p = services::power::query();
                self.on_event(AppEvent::Power(p));
                self.request_frame();
                Some(LRESULT(1))
            }
            WM_COPYDATA if self.simulate => {
                // SAFETY: WM_COPYDATA trae un COPYDATASTRUCT válido mientras
                // dura el mensaje; el texto se copia antes de volver.
                let cds = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
                if cds.dwData != sim::COPYDATA_TAG || cds.lpData.is_null() {
                    return None;
                }
                let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
                match std::str::from_utf8(bytes).ok().and_then(sim::parse) {
                    Some(ev) => {
                        pinfo!("sim: {}", sim::kind(&ev));
                        if let (AppEvent::Media(_), Some(s)) = (&ev, self.services.as_mut()) {
                            s.simulate_media();
                        }
                        self.on_event(ev);
                        self.request_frame();
                    }
                    None => pwarn!("sim: unknown event"),
                }
                Some(LRESULT(1))
            }
            WM_CLIPBOARDUPDATE => {
                self.on_clipboard_update();
                Some(LRESULT(0))
            }
            WM_APP_REMOTE => {
                // Una segunda instancia (el botón Abrir de Rusty Files, el
                // exe lanzado otra vez o `--quit`; D141).
                let Some(remote) = notchneik_core::addon::Remote::from_code(wp.0) else {
                    return Some(LRESULT(0));
                };
                let reply = notchneik_core::addon::reply(remote, lp.0 as u32, crate::addon::my_version());
                pinfo!("remote: {remote:?} -> {reply:?}");
                match reply {
                    notchneik_core::addon::Reply::OpenSettings => {
                        // Abrir desde Rusty Files: si allí cambió el idioma,
                        // se ve ya (D149).
                        self.reapply_language();
                        self.open_settings();
                        Some(LRESULT(0))
                    }
                    notchneik_core::addon::Reply::Quit => {
                        self.quit(0);
                        Some(LRESULT(1))
                    }
                }
            }
            WM_APP_GPU_READY => {
                // El frame siguiente recoge el dispositivo (O30).
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_APP_APPBAR => {
                // `on_appbar_message` también manda el evento por el canal.
                if let Some(w) = &self.fullscreen_watch {
                    w.on_appbar_message(wp, lp, self.monitor.handle);
                }
                Some(LRESULT(0))
            }
            WM_INPUT => {
                // Raw Input solo está apuntado en reposo: el primer ratón o
                // tecla despierta a la mascota. Los datos no se leen (D101).
                if let Some(m) = self.st.mascot.as_ref() {
                    if !self.mascot_preview {
                        let now = clock::mono();
                        if !self.st.settings.mascot_always || m.pose(now).asleep > 0.05 {
                            self.leave_rest(RestExit::Input);
                        }
                    }
                }
                None
            }
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            WM_ENDSESSION => {
                self.save_now();
                self.save_settings_now();
                self.save_clips();
                self.saver.flush(SAVE_FLUSH);
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                self.refresh_monitor();
                self.refresh_skin();
                None
            }
            WM_TIMECHANGE => {
                self.on_time_change();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// La hora o la zona horaria del sistema cambió: lo que depende de la hora
    /// se recalcula ya, no al minuto siguiente (D80).
    pub(super) fn on_time_change(&mut self) {
        pinfo!("clock: system time changed");
        self.schedule_minute_timer();
        self.pomodoro_tick();
        self.schedule_pomodoro();
        self.check_tasks();
        self.check_water();
        self.request_frame();
    }

    pub(super) fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_SHELF_RECHECK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SHELF_RECHECK);
                }
                self.refresh_shelf();
                if let Some(s) = next_recheck(clock::mono() - self.drag_out_at) {
                    unsafe {
                        SetTimer(self.hwnd, TIMER_SHELF_RECHECK, (s * 1000.0).ceil() as u32, None);
                    }
                }
            }
            TIMER_HOVER => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_HOVER);
                }
                match self.hover.tick(clock::mono()) {
                    Some(HoverEvent::Open) => self.expand(),
                    Some(HoverEvent::Close) if self.free_to_collapse() => {
                        self.collapse();
                        self.left_at = clock::mono();
                    }
                    Some(HoverEvent::Close) | None => {}
                }
                self.sync_hover_timer();
            }
            TIMER_WAKE => unsafe {
                let _ = KillTimer(self.hwnd, TIMER_WAKE);
            },
            TIMER_SAVE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SAVE);
                }
                self.save_now();
            }
            TIMER_SAVE_SETTINGS => self.save_settings_now(),
            TIMER_SERVICES => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SERVICES);
                }
                if self.services.is_none() {
                    self.services = Some(services::Services::start(&self.sink, &needs(&self.st.settings)));
                }
            }
            TIMER_MINUTE => {
                self.schedule_minute_timer();
                // Red de seguridad del reposo: hubo entrada que Raw Input no
                // trajo (una ventana elevada delante, UIPI; D101).
                let now = clock::mono();
                if self.st.settings.mascot_always && !self.mascot_preview {
                    let idle = idle_seconds();
                    let wake = self.st.mascot.as_ref().is_some_and(|m| m.pose(now).asleep > 0.05 && idle < 5.0);
                    if wake {
                        self.leave_rest(RestExit::Input);
                    } else if idle + 1.0 < notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S {
                        let need_extend = self
                            .st
                            .mascot
                            .as_ref()
                            .is_some_and(|m| m.pose(now).asleep <= 0.05 && m.sleep_at() - now < 65.0);
                        if need_extend {
                            if let Some(m) = self.st.mascot.as_mut() {
                                m.keep_awake(now, notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S - idle);
                            }
                            self.arm_mascot();
                        }
                    }
                } else if let Some(m) = self.st.mascot.as_ref() {
                    if !self.mascot_preview && m.pose(now).smile < 0.5 && missed_input(idle_seconds(), now - m.entered()) {
                        self.leave_rest(RestExit::Input);
                    }
                }
                // También la red del Pomodoro: tras dormir el PC, su
                // temporizador puede haberse perdido. Antes que el agua: si
                // vencen a la vez, el aviso espera a que se cierre el notch.
                self.pomodoro_tick();
                self.check_tasks();
                self.check_water();
            }
            TIMER_POMODORO => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_POMODORO);
                }
                self.pomodoro_due = None;
                self.pomodoro_tick();
                self.schedule_pomodoro();
            }
            TIMER_GLASS_FLIP => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GLASS_FLIP);
                }
                self.request_frame();
            }
            TIMER_PEEK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_PEEK);
                }
                let on_peek = self.peek.is_some() && self.cursor_on_target();
                match peek_expiry(self.peek.is_some(), self.expanded, on_peek, self.peek_held) {
                    // Uno reenviado cuando ya no hay aviso (el notch se abrió).
                    PeekExpiry::Ignore => {}
                    // Bajo el puntero quieto no caduca: se vuelve a mirar en
                    // PEEK_LEAVE_S; cuando el puntero se va, quedan otros
                    // PEEK_LEAVE_S (D78). Sin TrackMouseEvent: con un puntero
                    // que nunca entró, Windows da la salida al momento.
                    PeekExpiry::Hold | PeekExpiry::Grace => {
                        self.peek_held = on_peek;
                        unsafe {
                            SetTimer(self.hwnd, TIMER_PEEK, (PEEK_LEAVE_S * 1000.0) as u32, None);
                        }
                    }
                    // Al caducar uno, sale el siguiente que espere (D75).
                    PeekExpiry::End => self.end_peek(),
                }
            }
            TIMER_REST => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_REST);
                }
                if self.st.mascot.is_none() && can_rest(&self.rest_blockers()) && idle_seconds() + 0.05 >= self.rest_after {
                    self.enter_rest();
                } else {
                    self.schedule_rest();
                }
            }
            TIMER_MASCOT => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_MASCOT);
                }
                let now = clock::mono();
                if self.st.settings.mascot_always && !self.mascot_preview {
                    if self.st.mascot.as_ref().is_some_and(|m| m.greeting_done(now)) {
                        self.enter_always_mascot();
                    } else if self
                        .st
                        .mascot
                        .as_ref()
                        .is_some_and(|m| now + 0.05 >= m.sleep_at() && m.pose(now).asleep < 0.05)
                    {
                        let idle = idle_seconds();
                        if idle + 1.0 < notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S {
                            if let Some(m) = self.st.mascot.as_mut() {
                                m.keep_awake(now, notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S - idle);
                            }
                            self.arm_mascot();
                        } else {
                            raw_input_sink(self.helper, true);
                            self.arm_mascot();
                        }
                    } else {
                        self.arm_mascot();
                    }
                } else if self.st.mascot.as_ref().is_some_and(|m| m.greeting_done(now)) {
                    // Terminó el saludo: vuelve el cerrado (con fundido).
                    self.st.mascot = None;
                    self.schedule_rest();
                } else {
                    self.arm_mascot();
                }
            }
            TIMER_MASCOT_PREVIEW => self.stop_mascot_preview(),
            TIMER_FULLSCREEN_RECHECK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_FULLSCREEN_RECHECK);
                }
                if self.fullscreen {
                    if let Some(w) = &self.fullscreen_watch {
                        w.recheck();
                    }
                    self.fullscreen_rechecks += 1;
                    self.arm_fullscreen_recheck();
                }
            }
            TIMER_NET => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_NET);
                }
                let news = self.net.tick(clock::mono());
                self.net_news(news);
            }
            TIMER_HUD => {
                // Caduca el HUD y sale el recordatorio que esperaba (D92).
                self.dismiss_hud();
                self.show_next_alert();
                self.schedule_rest();
            }
            TIMER_AUTO_CLOSE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_AUTO_CLOSE);
                }
                if self.expanded && !self.hovering && self.free_to_collapse() {
                    self.collapse();
                }
            }
            TIMER_TRAY => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_TRAY);
                }
                self.try_add_tray();
            }
            TIMER_GPU_IDLE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GPU_IDLE);
                }
                self.gpu_idle_armed = false;
                // El frame que sigue redibuja el notch en software; el GPU
                // vuelve con la próxima animación (`frame`) o apertura.
                if gpu_idle_due(&self.mode, !self.last_motion, self.glass_live()) {
                    self.gfx.release_gpu_for_idle();
                    // Las miniaturas del Shelf se vuelven a pedir al abrirlo; el
                    // trabajador suelta también las suyas (D84, D86).
                    self.st.shelf_thumbs.clear();
                    shelf_worker::forget();
                }
            }
            _ => {}
        }
        // Guardar no cambia nada que se vea: sin frame (O32).
        if !matches!(id, TIMER_SAVE | TIMER_SAVE_SETTINGS | TIMER_WAKE | TIMER_SERVICES) {
            self.request_frame();
        }
    }

    pub(super) fn on_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Power(p) => {
                self.st.power = p;
                if let Some(charging) = self.charger.update(p.has_battery, p.ac_online) {
                    self.charger_changed_at = Some(clock::mono());
                    self.offer_system(PeekKind::Charger {
                        charging,
                        percent: p.percent,
                    });
                }
            }
            AppEvent::Autostart(on) => {
                // La primera lectura decide si se pregunta (D148).
                let first = self.st.autostart.is_none();
                self.st.autostart = Some(on);
                if first
                    && notchneik_core::addon::should_ask_autostart(crate::addon::layout().is_addon(), self.st.settings.autostart_asked, on)
                {
                    pinfo!("autostart: asking (add-on of Rusty Files)");
                    self.offer_system(PeekKind::AskAutostart);
                }
                self.refresh_settings_window();
            }
            AppEvent::Media(session) => {
                let changed = state::apply_media(&mut self.st, session);
                self.check_rest();
                // El GPU no se despierta aquí: el ecualizador se dibuja igual en
                // software y abrir el notch ya lo despierta (D25).
                if changed {
                    self.request_lyrics();
                }
            }
            AppEvent::MediaTimeline { track_key, timeline } => {
                let mut duration_arrived = false;
                if let Some(m) = self.st.media.as_mut().filter(|m| m.track_key == track_key) {
                    duration_arrived = !m.timeline.has_duration() && timeline.has_duration();
                    m.timeline = timeline;
                }
                // Los navegadores a veces dan la duración un momento después:
                // con ella LRCLIB encuentra la letra exacta (y sincronizada).
                let synced = self.st.lyrics.lyrics.as_ref().is_some_and(|l| l.synced);
                if duration_arrived && !(self.st.lyrics.status == LyricsStatus::Found && synced) {
                    self.request_lyrics();
                }
                self.check_rest();
            }
            AppEvent::MediaArt { track_key, art } => state::apply_art(&mut self.st, &track_key, art),
            AppEvent::Lyrics { track_key, result } => state::apply_lyrics(&mut self.st, &track_key, result),
            AppEvent::ShelfStat(found) => self.apply_shelf_stat(found),
            AppEvent::ShelfThumb { path, image } => {
                // Solo si aún se espera (un reposo del GPU pudo vaciarlas).
                if let Some(slot) = self.st.shelf_thumbs.get_mut(&path) {
                    *slot = image;
                }
            }
            AppEvent::Volume { level, muted, user } => {
                // Al log solo los saltos de 5 % (o de silencio) desde lo último anotado.
                let v = &mut self.st.volume;
                let known = v.known;
                if !v.known || (self.volume_logged - level).abs() >= 0.05 || v.muted != muted {
                    pinfo!("volume: {:.2}{}", level, if muted { " (muted)" } else { "" });
                    self.volume_logged = level;
                }
                *v = state::VolumeState { level, muted, known: true };
                // El primer valor y el de un dispositivo nuevo no sacan el HUD.
                if user && known {
                    let level = (level * 100.0).round() as u8;
                    self.offer_hud(HudKind::Volume { level, muted });
                }
            }
            // Sus fuentes llegan en las tareas siguientes del plan A.
            AppEvent::CapsLock(on) => {
                if changed_after_first(&mut self.caps, on) {
                    self.offer_hud(HudKind::CapsLock(on));
                }
            }
            AppEvent::Language { short, layout } => {
                if changed_after_first(&mut self.lang, (short.clone(), layout.clone())) {
                    self.offer_hud(HudKind::Language { short, layout });
                }
            }
            AppEvent::Brightness(n) => {
                let before = self.brightness.replace(n);
                let calm = !brightness_news(clock::mono(), self.charger_changed_at, self.resumed_at);
                if before.is_some_and(|b| b != n) && !calm {
                    self.offer_hud(HudKind::Brightness(n));
                }
            }
            AppEvent::Fullscreen(on) => {
                if on != self.fullscreen {
                    self.set_fullscreen(on);
                }
            }
            AppEvent::Foreground => {
                if !self.fullscreen {
                    self.raise();
                }
            }
            AppEvent::Backdrop => {
                // Una copia nueva de la pantalla (o la copia se paró): el
                // frame que sigue al evento la pinta.
                self.glass.on_backdrop(self.hwnd, &mut self.gfx);
            }
            AppEvent::SimSettings(v) => {
                // Lo que trae se mezcla sobre los ajustes de ahora (D90).
                let mut base = serde_json::to_value(&self.st.settings).unwrap_or_default();
                merge_json(&mut base, v);
                match serde_json::from_value::<Settings>(base) {
                    Ok(s) => self.apply_settings(s),
                    Err(e) => pwarn!("sim: bad settings ({e})"),
                }
            }
            AppEvent::SimAskAutostart => self.offer_system(PeekKind::AskAutostart),
            AppEvent::Resumed => {
                self.resumed_at = Some(clock::mono());
                // Al despertar, una ronda de batería (spec de dispositivos, 5.3).
                if let Some(s) = &self.services {
                    s.refresh_devices();
                }
                self.net.forget();
                self.net_news(None);
            }
            AppEvent::Bluetooth {
                name,
                connected,
                battery,
                audio,
            } => {
                let calm = quiet(clock::mono(), self.resumed_at, RESUME_QUIET_S);
                if headphones_news(connected, audio, calm) {
                    self.offer_system(PeekKind::Headphones { name, battery });
                }
            }
            // Con la función apagada no se apunta nada (un hilo que tarda en
            // parar aún puede mandar).
            AppEvent::Device(_) | AppEvent::DeviceGone { .. } if !self.st.settings.devices.enabled => {}
            AppEvent::Device(r) => {
                let now = clock::mono();
                let id = r.id.clone();
                if self.st.devices.upsert(r, now) {
                    self.check_low_battery(&id, now);
                }
            }
            AppEvent::DeviceGone { id, source } => {
                self.st.devices.gone(&id, source);
            }
            AppEvent::Network { online, wifi } => {
                if online {
                    self.last_wifi = wifi;
                }
                let now = clock::mono();
                let news = self.net.update(online, now, quiet(now, self.resumed_at, RESUME_QUIET_S));
                self.net_news(news);
            }
        }
    }

    /// Pide la letra de la canción actual. Sin servicio de letras (no
    /// arrancó) contesta "no hay letra" en vez de quedarse cargando.
    pub(super) fn request_lyrics(&mut self) {
        // Sin la página Música no hay letras que pedir (D105). Y solo con el
        // modo Letras, que es donde se ven: activarlo la pide (O3, D121).
        if !self.st.settings.pages.music || !self.st.settings.lyrics_mode {
            return;
        }
        let Some(m) = self.st.media.as_ref().filter(|m| !m.title.trim().is_empty()) else {
            return;
        };
        let duration = m.timeline.has_duration().then_some(m.timeline.duration_s);
        if m.untitled || !notchneik_core::lyrics_lookup::worth_lookup(&m.title, &m.artist, duration) {
            self.st.lyrics.track_key = m.track_key.clone();
            self.st.lyrics.status = LyricsStatus::NotFound;
            return;
        }
        let taken = self.services.as_ref().is_some_and(|s| s.request_lyrics(m));
        self.st.lyrics.track_key = m.track_key.clone();
        if self.st.lyrics.status != LyricsStatus::Found || !taken {
            self.st.lyrics.status = if taken { LyricsStatus::Loading } else { LyricsStatus::NotFound };
        }
    }
}
