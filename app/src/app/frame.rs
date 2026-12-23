//! Layout, animation, glass compositing, rendering, and presentation loop.

use super::*;

impl App {
    // ------------------------------------------------------------ frame

    pub(super) fn refresh_time(&mut self) {
        self.st.now = clock::mono();
        self.st.local = clock::local_now();
        self.st.wall = clock::wall();
    }

    /// Dibuja y muestra un frame. `tick` es el vblank que lo disparó.
    pub(super) fn frame(&mut self, tick: Option<FrameTick>) {
        let rendered_at = clock::mono();
        self.refresh_time();
        let shelf_visible = self.expanded && !self.planner_open && self.st.page == PageKind::Shelf;
        if shelf_visible && !self.shelf_visible {
            self.refresh_shelf();
        }
        self.shelf_visible = shelf_visible;
        // La ventana crece o encoge justo antes de un frame entero, nunca
        // entre dos (D62).
        self.layout_surface();
        // El frame se marca con el vblank tras el que se mostrará, así cada
        // paso de animación es un número entero de periodos de refresco.
        let period = tick.map_or_else(|| self.clock.period(), |t| t.period);
        let anim_t = tick.map_or(rendered_at, |t| t.vblank + t.period).max(self.last_frame_t);
        let resumed = tick.is_some_and(|t| t.resumed) || self.last_frame_t == 0.0;
        // Al salir del reposo, un movimiento avanza un refresco, no todo el
        // tiempo que el reloj estuvo parado.
        let mut dt = if resumed { period } else { anim_t - self.last_frame_t };
        self.last_frame_t = anim_t;
        self.st.now = self.st.now.max(anim_t);
        let now = self.st.now;

        let target = self.target_mode();
        let mut retarget = false;
        if target != self.mode {
            let new_content = activities::content_key(&target) != activities::content_key(&self.mode);
            // Un cambio que se da la vuelta a medio fundido (el puntero volvió
            // mientras el notch cerraba): el contenido que vuelve es el que aún
            // se está yendo, y reaparece desde donde está, no desde cero.
            let back = self
                .outgoing
                .as_ref()
                .filter(|o| new_content && activities::content_key(&o.0) == activities::content_key(&target))
                .map(|(_, t0, _, from)| from * outgoing_left(now - t0));
            if new_content {
                self.outgoing = Some((self.mode.clone(), now, self.island.target(), self.island.content_alpha()));
            }
            self.island.set_target(self.geom_for(&target), now, new_content);
            if let Some(a) = back {
                self.island.resume_content(a);
            }
            self.mode = target;
            retarget = true;
        } else {
            // El tamaño puede cambiar dentro de un modo (la elevación del hover).
            let g = self.geom_for(&self.mode);
            if g != self.island.target() {
                self.island.set_target(g, now, false);
                retarget = true;
            }
        }
        // Un movimiento que empieza en este frame avanza un refresco, aunque el
        // frame anterior fuera uno ambiental más lento.
        if retarget {
            dt = dt.min(period);
        }
        let dt = dt.clamp(0.0, 0.05) as f32;
        self.island.step(dt, now);

        let scale = self.gfx.scale();
        let (sw, sh) = (self.surface.w, self.surface.h);
        let body = self.island.body_rect_at(self.cx);
        let canvas_r = self.island.canvas_rect_at(self.cx);
        let geom = self.island.current();
        let shoulder = shoulder_for(geom.r);
        let content_alpha = self.island.content_alpha();
        // Limpiar lo que el notch cubría el frame anterior y este.
        let canvas_px = px_rect(canvas_r, scale, 1, sw, sh);
        let full = RECT {
            left: 0,
            top: 0,
            right: sw,
            bottom: sh,
        };
        let dirty = px_union(self.prev_canvas_px.unwrap_or(full), canvas_px);
        self.prev_canvas_px = Some(canvas_px);
        // Los botones de este frame; si no llega a empezar, siguen los del
        // último que se vio (D80).
        let mut hits = std::mem::take(&mut self.hits);

        // El contenido se enmascara a la silueta solo mientras el contorno o el
        // contenido se mueven. En reposo todo cabe dentro del cuerpo, y
        // ahorrarse la capa mantiene baratos los frames ambientales.
        let morphing = !self.island.settled() || self.outgoing.is_some();
        let mode = self.mode.clone();
        // Las páginas se disponen a su tamaño final, centradas en el contorno en
        // movimiento, así la cabecera y el cuerpo no se deslizan con los bordes:
        // el contorno los va descubriendo.
        let lay = match mode {
            Mode::Open(_) | Mode::Lyrics | Mode::Planner => {
                let tgt = self.island.target();
                Rect::new(body.center().x - tgt.w / 2.0, body.y, tgt.w, tgt.h)
            }
            _ => body,
        };
        let mut wheel_left = 0.0;
        // Cristal (D113): la copia de la pantalla en marcha solo con el
        // Esmerilado o el Líquido, el notch a la vista y la GPU de verdad
        // dibujando (ni software ni WARP); el cristal se dibuja antes de
        // empezar el frame. Sin él, el ahumado. Se dibuja con los ajustes del
        // cristal, o con los que se arrastran en Ajustes (D133). Con la skin
        // de Rusty Files, su estilo y su cristal (D157).
        let style = self.style();
        let tuning = notchneik_core::glass::tuning_for(style);
        let prefs = self.glass_prefs();
        let glass_live = self.glass_live();
        if glass_live {
            // Si la GPU se soltó en reposo (otro estilo, o escondido), vuelve:
            // sin ella no hay cristal.
            self.gfx.wake();
        } else if self.glass_running() {
            // Reposo largo (O23): el último cristal se guarda en memoria antes
            // de parar la copia; se sigue viendo, también por software.
            self.gfx.freeze_glass(canvas_px);
        }
        let copy_on = glass_live && self.gfx.renderer() == Renderer::Gpu { warp: false } && !self.gfx.software_gpu();
        let window_px = RECT {
            left: self.surface.x,
            top: self.surface.y,
            right: self.surface.x + sw,
            bottom: self.surface.y + sh,
        };
        self.glass
            .sync(copy_on, self.hwnd, &self.sink, self.monitor.handle, window_px, &mut self.gfx);
        self.glass.set_pace(&prefs, self.expanded, !self.island.settled());
        let mut glass_fading = false;
        let mut glass_flip_due = None;
        let glass_ready = match tuning.filter(|_| copy_on) {
            Some(t) => match self
                .glass
                .frame(body, geom.r, shoulder, scale, &prefs, t, self.expanded, now, dt, &mut self.gfx)
            {
                Some(g) => {
                    glass_fading = g.fading;
                    glass_flip_due = g.flip_due;
                    self.glass_dark_ink = g.dark_ink;
                    self.gfx.prepare_glass(&g.params, canvas_px)
                }
                None => false,
            },
            None => false,
        };
        // El estilo elegido pinta el fondo, la tinta y el borde (D112). El
        // cristal claro (y el congelado mientras era claro) pinta con la tinta
        // oscura (D133); sin cristal, el ahumado con la blanca.
        let frozen_shown = !glass_ready && self.gfx.has_frozen_glass(canvas_px);
        let dark_ink = ink_is_dark(self.glass_dark_ink, glass_ready, frozen_shown);
        self.gfx.set_look(if dark_ink {
            &notchneik_core::look::GLASS_LIGHT
        } else {
            notchneik_core::look::look_for(style)
        });
        // Un cambio de lado que espera: un frame cuando venza, no un ritmo.
        if let Some(due) = glass_flip_due {
            let ms = ((due - now) * 1000.0).ceil().max(1.0) as u32;
            unsafe {
                SetTimer(self.hwnd, TIMER_GLASS_FLIP, ms, None);
            }
        }
        let mut drawn = false;
        let (repaint, anim, focus, ui_live, live_fps) = match self.gfx.begin(dirty) {
            Ok(mut canvas) => {
                hits.clear();
                if self.expanded && !canvas.on_gpu() {
                    // Margen de clics casi invisible: un borde tolerante para el
                    // panel abierto. (El renderer GPU lo lleva en su máscara.)
                    canvas.fill_rect(canvas_r, Color::black(1.0 / 255.0));
                }
                // Con el cristal listo, su textura; si no (otro estilo, o el
                // cristal sin copia ni sombreador), el cuerpo con el `Look` del
                // estilo: el Esmerilado y el Líquido se ven entonces como el
                // Ahumado, nunca en blanco (D113).
                let glassy = if glass_ready {
                    canvas.glass(canvas_r)
                } else {
                    canvas.frozen_glass(canvas_px)
                };
                if !glassy {
                    let border = Some(canvas.look().border);
                    canvas.notch(body, geom.r, shoulder, palette::ISLAND, border);
                }

                // El contenido escala sobre el centro superior, de donde cuelga el notch.
                let pivot = Point::new(body.center().x, body.y);
                if morphing {
                    canvas.clip(body);
                    canvas.push_shape_mask(body, geom.r, shoulder);
                }

                // Contenido saliente: dispuesto a su tamaño (viejo), centrado,
                // encogiendo con el contorno en vez de recortarse, y fundiéndose
                // con un smoothstep. Una sola capa, así encoge como una imagen.
                if let Some((m, t0, g, from)) = self.outgoing.clone() {
                    if now - t0 >= OUTGOING_FADE {
                        self.outgoing = None;
                    } else {
                        let old_body = Rect::new(body.center().x - g.w / 2.0, body.y, g.w, g.h);
                        let alpha = from * outgoing_left(now - t0);
                        let shrink = (geom.w / g.w.max(1.0)).clamp(GHOST_MIN_SCALE, 1.0);
                        let xf = scale_about(pivot, shrink);
                        let st = &mut self.st;
                        canvas.layered(old_body, alpha, xf, |c| {
                            let mut ghost_input = Input::default();
                            let mut ghost_hits = Vec::new();
                            let mut ghost = Ui::new(c, &mut ghost_input, &mut ghost_hits, now);
                            draw_mode(&mut ghost, st, &m, old_body);
                        });
                    }
                }

                // El contenido entrante se asienta desde el borde mientras aparece,
                // como una capa, para que su texto no se re-hinte cada frame.
                let out = if content_alpha < 1.0 {
                    let grow = scale_about(pivot, CONTENT_SCALE_FROM + (1.0 - CONTENT_SCALE_FROM) * content_alpha);
                    let xf = grow * windows::Foundation::Numerics::Matrix3x2::translation(0.0, -CONTENT_DROP * (1.0 - content_alpha));
                    let (input, st) = (&mut self.input, &mut self.st);
                    canvas.layered(union_rect(lay, body), content_alpha, xf, |c| {
                        draw_content(c, input, &mut hits, st, &mode, lay, now)
                    })
                } else {
                    draw_content(&mut canvas, &mut self.input, &mut hits, &mut self.st, &mode, lay, now)
                };
                wheel_left = self.input.wheel;
                if morphing {
                    canvas.pop_shape_mask();
                    canvas.unclip();
                }
                drawn = true;
                out
            }
            Err(e) => {
                pwarn!("begin frame failed: {e}");
                (false, false, None, false, None)
            }
        };
        if drawn {
            if let Err(e) = self.gfx.end() {
                pwarn!("EndDraw failed: {e}");
            }
        } else {
            // Lo que se vio no es este lienzo: el próximo frame limpia toda la
            // superficie (D80).
            self.prev_canvas_px = None;
        }
        self.hits = hits;
        // Lo que copió o cortó un campo, al portapapeles (D55); el cursor,
        // para la ventana de composición del IME (D56).
        if let Some(t) = self.input.copy_out.take() {
            services::clipboard::set_text(self.hwnd, &t);
        }
        self.ime_caret = self.input.caret_rect.take();

        // La rueda que nadie consumió cambia de página: una por muesca entera,
        // con un pequeño enfriamiento para que los touchpads no se disparen.
        // Con la letra desplegada también: es la página Música (D117).
        if let Some(p) = wheel_page(&self.mode) {
            if wheel_left != 0.0 {
                if now - self.wheel_t > 0.25 || wheel_left.signum() != self.wheel_acc.signum() {
                    self.wheel_acc = 0.0;
                }
                self.wheel_t = now;
                self.wheel_acc += wheel_left;
                if self.wheel_acc.abs() >= 1.0 && now - self.page_switch_t > 0.3 {
                    let toggles = self.st.settings.pages;
                    let next = if self.wheel_acc < 0.0 {
                        p.next_on(&toggles)
                    } else {
                        p.prev_on(&toggles)
                    };
                    self.st.cmds.push(Command::SetPage(next));
                    self.wheel_acc = 0.0;
                    self.page_switch_t = now;
                }
            }
        }
        self.input.end_frame();

        // Presentar, solo lo que se dibujó: un frame que no pudo empezar no se
        // presenta ni cambia la máscara (D80). Un cambio de renderer deja el
        // contenido del otro en el bitmap de la ventana: enviar la máscara
        // entera y redibujar todo.
        let mut renderer_changed = false;
        if drawn {
            renderer_changed = self.gfx.take_renderer_changed();
            let (x, y) = (self.surface.x, self.surface.y);
            if let Err(e) = self.gfx.present(x, y) {
                pwarn!("present failed: {e}");
            }
            renderer_changed |= self.gfx.take_renderer_changed();
            if renderer_changed {
                self.mask = None;
                self.prev_canvas_px = None;
            }
            if self.gfx.needs_hit_mask() {
                self.update_hit_mask(now);
            }
        }
        if drawn && !self.shown && !self.fullscreen {
            self.shown = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            self.gfx.set_shown(true);
        }

        match focus {
            Some(true) => self.focus_text(),
            Some(false) => self.blur_text(),
            None => {}
        }
        // Un comando puede cambiar lo que el siguiente frame muestra (otra
        // página): ese frame tiene que llegar aunque nada más se mueva.
        let had_cmds = !self.st.cmds.is_empty();
        self.run_commands();
        if self.blur_on_release && !self.input.down {
            self.blur_on_release = false;
            if !self.planner_open {
                self.blur_text();
            }
        }
        self.schedule_pomodoro();

        // Decidir si el reloj de frames sigue. El movimiento real va a la
        // frecuencia completa; el ambiental (ecualizador) cada n refrescos.
        // Movimiento de verdad: ni el redibujado por cambiar de renderer ni
        // los frames ambientales (`ui_live`, el ecualizador) cuentan.
        let motion = !self.island.settled() || anim || repaint || had_cmds || self.outgoing.is_some() || glass_fading;
        let moving = motion || renderer_changed;
        // Ambiental: la barra de progreso abierta a ~30 fps, el ecualizador
        // cerrado a ~8 fps (D39).
        let hz = self.clock.nominal_hz();
        let ambient_fps = live_fps.unwrap_or_else(|| ambient_fps(self.expanded, self.st.mascot.is_some(), hz));
        self.clock.set_divisor(if moving { 1 } else { ambient_divisor(hz, ambient_fps) });
        self.last_motion = motion;
        self.clock.set_active(clock_active(moving, ui_live, self.fullscreen));
        // Algo se mueve: el siguiente frame vuelve al GPU si estaba soltado.
        // Quieto y cerrado: el GPU se suelta pasado `GPU_IDLE_MS`; los frames
        // sueltos (cambio de minuto) o ambientales no tocan el plazo.
        if motion {
            // La GPU vuelve con lo que el usuario abre o señala; un HUD, un
            // aviso o la mascota del notch cerrado se animan con el renderer
            // que ya esté activo (O11): recrearla cuesta 60-120 ms y ~30 MB.
            if gpu_wanted_for_motion(self.expanded, self.hovering, self.planner_open) {
                self.gfx.wake();
            }
            if self.gpu_idle_armed {
                self.gpu_idle_armed = false;
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GPU_IDLE);
                }
            }
        } else if !self.gpu_idle_armed && gpu_idle_due(&self.mode, true, self.glass_live()) && self.gfx.gpu_active() {
            self.gpu_idle_armed = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_GPU_IDLE, GPU_IDLE_MS, None);
            }
        }
        // Cerrado el planificador y asentado el contorno, la ventana vuelve a
        // su tamaño de siempre en el frame siguiente (D62).
        if self.big_surface && !keep_big_surface(self.planner_open, self.island.settled()) {
            self.big_surface = false;
            self.request_frame();
        }
    }

    /// Renderer GPU: mantener la máscara de clics invisible sobre el notch.
    /// Mientras el contorno se mueve lo sigue a [`MASK_INTERVAL`]; en reposo
    /// coincide exactamente.
    pub(super) fn update_hit_mask(&mut self, now: f64) {
        let mask = self.hit_mask();
        let due = match &self.mask {
            None => true,
            Some((m, at)) => *m != mask && (self.island.settled() || now - at >= MASK_INTERVAL),
        };
        if !due {
            return;
        }
        let prev = self.mask.map(|(m, _)| m);
        match self.gfx.push_hit_mask(self.surface.x, self.surface.y, &mask, prev.as_ref()) {
            Ok(()) => self.mask = Some((mask, now)),
            Err(e) => {
                pwarn!("hit mask update failed: {e}");
                self.mask = None;
            }
        }
    }

    /// Apunta un trago ahora, poda lo viejo y guarda (con debounce).
    pub(super) fn drink(&mut self) {
        let now = clock::local_now();
        let ml = self.st.settings.water.sip_ml;
        let log = &mut self.st.store.water;
        log.push(WaterEntry { at: now, ml });
        water::prune(log, &now);
        pinfo!(
            "water: +{ml} ml ({} of {} today)",
            water::today_ml(&self.st.store.water, &now),
            self.st.settings.water.goal_ml
        );
        self.store_changed();
        self.water_queue.clear();
        if self.peek == Some(PeekKind::Water) {
            self.end_peek();
        }
    }

    /// Quita hasta un trago del día de hoy (por si se pulsó + por error).
    pub(super) fn undrink(&mut self) {
        let now = clock::local_now();
        let sip = self.st.settings.water.sip_ml;
        let removed = water::remove_sip(&mut self.st.store.water, &now, sip);
        if removed > 0 {
            pinfo!(
                "water: -{removed} ml ({} of {} today)",
                water::today_ml(&self.st.store.water, &now),
                self.st.settings.water.goal_ml
            );
            self.store_changed();
        }
    }

    /// Las tareas a las que toca avisar ("Time's up", D70, D75): se apunta
    /// el aviso en la tarea (un reinicio no lo repite) y sale, o espera su
    /// turno si el notch está abierto o ya se ve otro aviso.
    pub(super) fn check_tasks(&mut self) {
        // Sin la página To-do o sin sus avisos no hay "Time's up" (D105).
        if !(self.st.settings.pages.todo && self.st.settings.todo.alerts) {
            return;
        }
        let now = clock::local_now();
        let due = self.st.store.todo.due_alerts(&now);
        if due.is_empty() {
            return;
        }
        for (id, at) in due {
            self.st.store.todo.mark_alerted(id, at);
            pinfo!("todo: alert #{id}");
            self.offer_task(id);
        }
        self.store_changed();
    }

    /// Muestra el aviso de `id` ya, o lo pone en la cola.
    pub(super) fn offer_task(&mut self, id: u64) {
        if self.alert_must_wait() {
            self.task_alerts.push(id, true);
        } else {
            self.show_peek(PeekKind::Task(id), true);
        }
    }

    /// Con el notch cerrado y libre, el siguiente aviso que espera: primero
    /// las tareas cuyo aviso siga valiendo (abiertas y con el mismo momento;
    /// D76), después el agua si aún hace falta (D75).
    pub(super) fn show_next_alert(&mut self) {
        if self.alert_must_wait() {
            return;
        }
        let now = clock::local_now();
        let wanted = water::reminder_still_wanted(&now, &self.st.store.water, self.last_water_reminder, &self.st.settings.water);
        let todo = &self.st.store.todo;
        let still_open = |id| todo.alert_pending(id);
        match next_alert(&mut self.task_alerts, &mut self.water_queue, still_open, wanted) {
            Some(Alert::Task { id, sound }) => self.show_peek(PeekKind::Task(id), sound),
            Some(Alert::Water { sound }) => {
                // Cuenta desde que se ve, no desde que venció.
                self.last_water_reminder = Some(now);
                self.show_peek(PeekKind::Water, sound);
            }
            None => {}
        }
    }

    /// Aplica una orden sobre las tareas y guarda con el debounce de 500 ms
    /// (spec 6.2). El log dice qué se hizo y con qué id, nunca el título ni
    /// la nota (D60); las ediciones, que llegan con cada tecla, no se anotan.
    pub(super) fn todo_cmd(&mut self, c: TodoCmd) {
        let now = clock::local_now();
        // Done o Snooze sobre una tarea cuyo aviso se ve: se va y sale el siguiente.
        let mut peek_done = None;
        let todo = &mut self.st.store.todo;
        let (changed, note) = match c {
            TodoCmd::Add { title, date } => match todo.add(&title, date, now) {
                Some(id) => (true, Some(("added", id))),
                None => {
                    if todo.open_count() >= notchneik_core::todo::MAX_OPEN {
                        pwarn!("todo: {} open tasks; not adding", notchneik_core::todo::MAX_OPEN);
                    }
                    (false, None)
                }
            },
            TodoCmd::Check(id) => {
                peek_done = Some(id);
                (todo.check(id, now), Some(("done", id)))
            }
            TodoCmd::Snooze(id) => {
                peek_done = Some(id);
                let minutes = self.st.settings.todo.snooze_min as i64;
                (todo.snooze_for(id, &now, minutes), Some(("snoozed", id)))
            }
            TodoCmd::SetTitle(id, s) => (todo.set_title(id, &s), None),
            // Un día, una hora o una repetición que dejan el aviso en el
            // pasado no avisan (D70); tampoco reabrir una tarea cuya hora ya
            // pasó (D77).
            TodoCmd::Uncheck(id, day) => (todo.uncheck(id, day) && settle(todo, id, &now), Some(("reopened", id))),
            TodoCmd::SetDate(id, d) => (todo.set_date(id, d) && settle(todo, id, &now), None),
            TodoCmd::SetTime(id, t) => (todo.set_time(id, t) && settle(todo, id, &now), None),
            TodoCmd::SetRepeat(id, r) => (todo.set_repeat(id, r, Date::of(&now)) && settle(todo, id, &now), None),
            TodoCmd::SetNote(id, s) => (todo.set_note(id, &s), None),
            TodoCmd::SetList(id, list) => (todo.set_list(id, list), None),
            TodoCmd::Delete(id) => (todo.delete(id), Some(("deleted", id))),
            TodoCmd::AddList { for_task, name } => {
                let color = todo.next_free_color();
                match todo.add_list(&name, color) {
                    Some(list) => {
                        todo.set_list(for_task, list);
                        pinfo!("todo: list added #{list}");
                        // Abre su editor de lista con el nombre a la vista.
                        let p = &mut self.st.ui.planner;
                        p.list_edit = Some(list);
                        p.list_name_buf = name;
                        p.menu = None;
                        (true, None)
                    }
                    None => (false, None),
                }
            }
            TodoCmd::RenameList(list, name) => (todo.rename_list(list, &name), None),
            TodoCmd::RecolorList(list, color) => (todo.recolor_list(list, color), None),
            TodoCmd::DeleteList(list) => {
                let ok = todo.delete_list(list);
                if ok {
                    pinfo!("todo: list deleted #{list}");
                }
                (ok, None)
            }
        };
        if !changed {
            return;
        }
        if let Some((what, id)) = note {
            pinfo!("todo: {what} #{id}");
        }
        self.store_changed();
        if let Some(id) = peek_done.filter(|id| self.peek == Some(PeekKind::Task(*id))) {
            self.task_alerts.remove(id);
            self.end_peek();
        }
    }

    /// Si toca recordar beber (D46): con el notch cerrado sale el aviso; abierto,
    /// queda pendiente hasta que se cierre.
    /// Aplica una orden de la página Shelf sobre `store.shelf` y guarda con
    /// el debounce de siempre. El log lleva cuentas, nunca rutas ni textos.
    pub(super) fn shelf_cmd(&mut self, c: ShelfCmd) {
        let shelf = &mut self.st.store.shelf;
        let changed = match c {
            ShelfCmd::Remove(ids) => {
                let n = shelf.remove(&ids);
                if n > 0 {
                    pinfo!("shelf: removed {n}");
                }
                n > 0
            }
            ShelfCmd::Open(id) => {
                if let Some(item) = shelf.get(id) {
                    shell::open(&item.path);
                }
                false
            }
            ShelfCmd::WantThumbs(paths) => {
                let px = (notchneik_core::shelf_layout::THUMB * self.gfx.scale()).ceil() as u32;
                for p in paths {
                    if !self.st.shelf_thumbs.contains_key(&p) {
                        self.st.shelf_thumbs.insert(p.clone(), None);
                        shelf_worker::request_thumb(p, px, self.sink.clone());
                    }
                }
                false
            }
            ShelfCmd::DragOut(ids) => {
                // Uno solo: un segundo empezaría con el botón ya suelto y
                // soltaría otra vez en el destino.
                if !self.pending_deferred.iter().any(|d| matches!(d, Deferred::DragOut(_))) {
                    self.pending_deferred.push(Deferred::DragOut(ids));
                }
                false
            }
            ShelfCmd::Clear => {
                let n = shelf.clear();
                if n > 0 {
                    pinfo!("shelf: cleared");
                }
                n > 0
            }
        };
        if changed {
            self.store_changed();
        }
    }

    pub(super) fn check_water(&mut self) {
        // Sin la página Agua no hay recordatorios (D105).
        if !self.st.settings.pages.water {
            return;
        }
        let now = clock::local_now();
        if !water::reminder_due(&now, &self.st.store.water, self.last_water_reminder, &self.st.settings.water) {
            return;
        }
        self.last_water_reminder = Some(now);
        pinfo!("water: reminder");
        // Con el notch abierto o con otro aviso a la vista, espera (D75).
        if let Some(sound) = self.water_queue.due(self.alert_must_wait()) {
            self.show_peek(PeekKind::Water, sound);
        }
    }

    /// Lo que se ve ahora con el notch cerrado (spec de avisos y HUDs, 6.1).
    pub(super) fn showing(&self) -> Showing {
        match (&self.peek, &self.hud) {
            (Some(k), _) if is_reminder(k) => Showing::Reminder,
            (Some(_), _) => Showing::System,
            (None, Some(h)) => Showing::Hud(hud_tag(h)),
            (None, None) => Showing::Nothing,
        }
    }

    /// Un HUD: sale ya (sustituye a un aviso del sistema o a otro HUD), se
    /// reinicia si es del mismo tipo, o se pierde (D88, D92).
    pub(super) fn offer_hud(&mut self, k: HudKind) {
        if !hud_allowed(&k, &self.st.settings) {
            return;
        }
        match arrive(self.blocked(), self.showing(), Incoming::Hud(hud_tag(&k))) {
            Verdict::Show | Verdict::Restart => {
                if self.hud.as_ref() != Some(&k) {
                    pinfo!("hud: {}", hud_log(&k));
                }
                self.dismiss_peek();
                self.hud = Some(k);
                unsafe {
                    SetTimer(self.hwnd, TIMER_HUD, (HUD_S * 1000.0) as u32, None);
                }
                self.request_frame();
            }
            Verdict::Wait | Verdict::Drop => {}
        }
    }

    /// Lo que dijo `NetWatch`: el aviso si hay noticia, y el temporizador
    /// hasta la próxima comprobación de una pérdida (D95).
    pub(super) fn net_news(&mut self, news: Option<NetNews>) {
        unsafe {
            match self.net.due() {
                Some(t) => {
                    let ms = ((t - clock::mono()).max(0.0) * 1000.0).ceil() as u32;
                    SetTimer(self.hwnd, TIMER_NET, ms.max(1), None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, TIMER_NET);
                }
            }
        }
        if let Some(n) = news {
            self.offer_system(net_peek(n, self.last_wifi.clone()));
        }
    }

    pub(super) fn dismiss_hud(&mut self) {
        if self.hud.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HUD);
            }
            self.request_frame();
        }
    }

    /// El cristal tiene que estar en marcha: estilo de cristal y el notch a
    /// la vista (D113).
    pub(super) fn glass_wanted(&self) -> bool {
        let s = &self.st.settings;
        notchneik_core::glass::glass_wanted(self.style(), !self.fullscreen && !self.locked, s.hide_in_capture)
    }

    /// El cristal puede dibujar de verdad: lo quiere el estilo, no se rindió
    /// (Escritorio remoto, pantalla girada…) y el sombreador corre aquí. Solo
    /// entonces se queda la GPU en reposo y se copia la pantalla (D116).
    pub(super) fn glass_running(&self) -> bool {
        self.glass_wanted() && self.glass.can_run() && self.gfx.glass_available()
    }

    /// El cristal en marcha de verdad: corriendo y fuera del reposo largo.
    /// Con la mascota dormida se queda congelado, sin copia de la pantalla y
    /// sin retener la GPU (O23), salvo que el usuario apague Congelar (D134).
    pub(super) fn glass_live(&self) -> bool {
        self.glass_running() && !glass_frozen(&self.glass_prefs(), self.st.mascot.as_ref(), clock::mono())
    }

    /// Los ajustes del cristal elegido, o los que se arrastran en Ajustes
    /// (vista en directo, D133). Sin cristal, los del Líquido (no se usan).
    pub(super) fn glass_prefs(&self) -> GlassPrefs {
        // Con la skin de Rusty Files, el cristal de su fondo (D157).
        if let Some(skin) = self.skin {
            return skin.glass;
        }
        let style = self.st.settings.style;
        self.glass_preview
            .or_else(|| self.st.settings.glass_prefs(style).copied())
            .unwrap_or_else(|| GlassPrefs::defaults(style))
    }

    /// El estilo que se pinta: el de Rusty Files si se sigue su skin (D157);
    /// si no, el elegido.
    pub(super) fn style(&self) -> notchneik_core::settings::Style {
        self.skin.map_or(self.st.settings.style, |s| s.style)
    }

    /// Lee otra vez la skin de Rusty Files (D157): al arrancar, al abrir el
    /// notch, cuando Windows avisa de un cambio y al tocar el interruptor. Sin
    /// hilo ni temporizador: un cambio en Rusty Files con el notch cerrado se
    /// ve al abrirlo.
    pub(super) fn refresh_skin(&mut self) {
        let on = self.st.settings.follow_rusty_skin && crate::addon::layout().is_addon() && !self.simulate;
        let skin = on.then(crate::addon::rusty_skin);
        if skin == self.skin {
            return;
        }
        match skin {
            Some(s) => pinfo!(
                "skin: Rusty Files, {} {:?} with accent #{:06X}",
                if s.dark { "dark" } else { "light" },
                s.style,
                s.notch_accent
            ),
            None => pinfo!("skin: NotchNeik's own"),
        }
        let old_style = self.style();
        self.skin = skin;
        self.gfx.set_accent(skin.map(|s| Color::hex(s.notch_accent)));
        // Pasar a un cristal saca el notch de las capturas, como al elegirlo
        // a mano (D118): si no, el cristal se vería a sí mismo.
        if self.style() != old_style && self.style().is_glass() && !self.st.settings.hide_in_capture {
            pinfo!("skin: glass backdrop, hiding the notch from captures");
            self.st.settings.hide_in_capture = true;
            window::hide_in_capture(self.hwnd, true);
            self.st.cmd(Command::SaveSettings);
        }
        if !self.glass_wanted() {
            self.glass.stop(self.hwnd, &mut self.gfx);
        }
        self.request_frame();
        if let Some(w) = &mut self.settings_win {
            w.set_skin(skin);
        }
    }

    /// Notch abierto o en pantalla completa: los recordatorios esperan y lo
    /// demás se pierde (D88).
    pub(super) fn blocked(&self) -> bool {
        blocked_by(self.expanded, self.fullscreen)
    }

    /// Entra o sale de la pantalla completa (spec 6.2, D93). Al entrar se
    /// cierra todo lo abierto, el recordatorio a la vista vuelve a su cola y
    /// las ventanas se esconden; al salir se muestran sin activarse, se
    /// ponen encima, y salen el Pomodoro aplazado y lo que esperaba.
    pub(super) fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        if on {
            if self.planner_open {
                self.close_planner(false);
            }
            if self.text_focus {
                self.blur_text();
            }
            self.let_go();
            if self.expanded {
                self.collapse();
            }
            match self.peek {
                Some(PeekKind::Water) => self.water_queue.hidden_by_auto_open(),
                Some(PeekKind::Task(id)) => self.task_alerts.requeue_front(id),
                _ => {}
            }
            self.dismiss_peek();
            self.dismiss_hud();
            // Un hover en marcha no abrirá nada escondido, y al volver el
            // puntero empieza de cero.
            self.hover.force_close();
            self.sync_hover_timer();
            self.hovering = false;
            self.input.mouse = None;
            // Sin animar escondido: al volver ya está cerrado.
            let g = self.geom_for(&Mode::Closed);
            self.island.snap(g);
            self.mode = Mode::Closed;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.gfx.set_shown(false);
            self.shown = false;
            // Escondido, el cristal no gasta: sin copia de la pantalla (D113).
            self.glass.stop(self.hwnd, &mut self.gfx);
            self.leave_rest(RestExit::Fullscreen);
            pinfo!("fullscreen: notch hidden");
            self.fullscreen_rechecks = 0;
            self.arm_fullscreen_recheck();
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.gfx.set_shown(true);
            self.shown = true;
            self.raise();
            pinfo!("fullscreen: notch shown");
            if std::mem::take(&mut self.pomodoro_pending) {
                self.pomodoro_alert();
            }
            self.show_next_alert();
            self.schedule_rest();
        }
        self.request_frame();
    }

    /// Escucha el portapapeles solo con la página Portapapeles encendida
    /// (D142): Windows avisa cuando alguien copia, sin hilo ni sondeo.
    pub(super) fn sync_clip_listener(&mut self) {
        let want = needs(&self.st.settings).clipboard;
        if want != self.clip_listening && services::clipboard::listen(self.helper, want) {
            self.clip_listening = want;
            pinfo!("clipboard: listener {}", if want { "on" } else { "off" });
        }
    }

    /// Alguien copió algo: al historial, salvo lo privado (D142). El log no
    /// dice el texto.
    pub(super) fn on_clipboard_update(&mut self) {
        if !self.clip_listening {
            return;
        }
        match services::clipboard::read_for_history(self.helper) {
            services::clipboard::HistoryRead::Text(t) => {
                if self.st.clips.add(&t, clock::wall() as i64).is_some() {
                    pdebug!("clipboard: added");
                    if self.expanded && self.st.page == PageKind::Clipboard {
                        self.request_frame();
                    }
                }
            }
            services::clipboard::HistoryRead::Private => pdebug!("clipboard: skipped (private)"),
            services::clipboard::HistoryRead::Nothing => {}
        }
    }

    pub(super) fn clip_cmd(&mut self, c: ClipCmd) {
        let clips = &mut self.st.clips;
        match c {
            ClipCmd::Copy(id) => {
                if let Some(text) = clips.get(id).map(|c| c.text.clone()) {
                    // Vuelve por WM_CLIPBOARDUPDATE y sube arriba sin repetirse.
                    services::clipboard::set_text(self.hwnd, &text);
                    pinfo!("clipboard: copied again");
                }
            }
            ClipCmd::Pin(id, on) => {
                if !clips.set_pinned(id, on) {
                    pinfo!("clipboard: pin refused (full)");
                }
            }
            ClipCmd::Remove(id) => clips.remove(id),
            ClipCmd::Clear => {
                clips.clear_unpinned();
                pinfo!("clipboard: cleared");
            }
        }
        self.request_frame();
    }

    /// Con "Guardar el historial", lo escribe en `clipboard.json` (al salir,
    /// al encenderlo y al cerrar la sesión de Windows; nunca por copia).
    pub(super) fn save_clips(&mut self) {
        if !self.st.settings.keep_clipboard {
            return;
        }
        match serde_json::to_vec(&self.st.clips) {
            Ok(bytes) => self.saver.save(paths::clipboard_path(), bytes),
            Err(e) => pwarn!("clipboard: saving the history failed ({e})"),
        }
    }

    /// Abre la ventana de ajustes, o la trae al frente si ya está (D106).
    pub(super) fn open_settings(&mut self) {
        if let Some(w) = &self.settings_win {
            w.bring_to_front();
            return;
        }
        match crate::settings_window::SettingsWindow::open(&self.monitor, self.simulate) {
            Ok(mut w) => {
                pinfo!("settings: open");
                w.set_skin(self.skin);
                self.settings_win = Some(w);
            }
            Err(e) => pwarn!("settings: window not created ({e})"),
        }
    }

    /// Los mensajes de la ventana de ajustes. La pinta con los ajustes de
    /// ahora y aplica lo que cambie; al cerrarla la suelta entera.
    pub(super) fn handle_settings(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let win = self.settings_win.as_mut()?;
        if msg == WM_PAINT {
            let settings = shown_settings(&self.st.settings, self.st.autostart);
            win.set_devices(self.st.devices.all());
            let new = win.paint(&settings, clock::mono());
            // Un deslizador del cristal que se arrastra: el notch lo enseña
            // sin guardarlo; al soltarlo, `apply_settings` lo aplica (D133).
            let preview = win.take_preview().and_then(|s| s.glass_prefs(s.style).copied());
            if let Some(new) = new {
                self.apply_settings(new);
            }
            if preview != self.glass_preview {
                self.glass_preview = preview;
                self.request_frame();
            }
            return Some(LRESULT(0));
        }
        let (res, close) = win.handle(msg, wp, lp);
        if close {
            self.settings_win = None;
            pinfo!("settings: closed");
            if self.glass_preview.take().is_some() {
                self.request_frame();
            }
            return Some(LRESULT(0));
        }
        res
    }

    /// Aplica unos ajustes nuevos al momento (spec de ajustes, 5.4; D105):
    /// acota, compara con los de ahora, cambia lo que haga falta y guarda.
    /// Vuelve a decidir el idioma con los ajustes de ahora; si cambió (con
    /// "Sistema", porque cambió el de Rusty Files o el de Windows), rehace lo
    /// calculado y pide un frame (D147, D149).
    pub(super) fn reapply_language(&mut self) {
        let before = notchneik_core::i18n::lang();
        let now = crate::language::apply(self.st.settings.language_chosen, self.st.settings.language);
        if now != before {
            self.st.store_rev += 1;
            self.request_frame();
        }
    }
}
