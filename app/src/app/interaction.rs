//! Hover automaton, shelf drag-and-drop, text focus/IME, monitor and mouse handling.

use super::*;

impl App {
    // ------------------------------------------------------------ hover

    /// Arma el temporizador para el siguiente plazo del autómata de hover.
    pub(super) fn sync_hover_timer(&mut self) {
        match self.hover.next_deadline() {
            Some(t) => {
                let ms = (((t - clock::mono()) * 1000.0).ceil() as u32).clamp(1, 10_000);
                unsafe {
                    SetTimer(self.hwnd, TIMER_HOVER, ms, None);
                }
            }
            None => unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HOVER);
            },
        }
    }

    /// El puntero ha dejado la parte de la ventana que coge el ratón.
    pub(super) fn pointer_left(&mut self) {
        self.hovering = false;
        self.input.mouse = None;
        if self.peek.is_some() {
            // El aviso vuelve a caducar, con unos segundos al menos.
            let left = (self.peek_until - clock::mono()).max(PEEK_LEAVE_S);
            unsafe {
                SetTimer(self.hwnd, TIMER_PEEK, (left * 1000.0) as u32, None);
            }
        }
        if self.free_to_collapse() {
            self.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    pub(super) fn expand(&mut self) {
        // Escondido por una pantalla completa no se abre (D93): ni la bandeja
        // ni un hover que estaba en marcha.
        if self.fullscreen {
            return;
        }
        self.leave_rest(RestExit::Open);
        // Abrir el notch descarta el aviso o el HUD que se veía (cuenta como
        // mostrado).
        self.dismiss_peek();
        self.dismiss_hud();
        if !self.expanded {
            self.expanded = true;
        }
        // Rusty Files pudo cambiar de tema o de énfasis con el notch cerrado (D157).
        self.refresh_skin();
        // Abierto por el puntero que vuelve, por un clic o desde la bandeja: el
        // autómata tiene que saberlo, o la próxima salida no lo cerraría.
        self.hover.open_now();
        self.sync_hover_timer();
        self.gfx.wake();
        self.request_frame();
        // Lecturas de batería de hace más de un minuto: una ronda (spec de
        // dispositivos, 5.3).
        let now = clock::mono();
        if self.st.settings.devices.enabled && notchneik_core::devices::schedule::stale(self.st.devices_round_s, now) {
            self.st.devices_round_s = Some(now);
            self.st.cmd(Command::RefreshDevices);
        }
    }

    pub(super) fn collapse(&mut self) {
        self.st.pinned = false;
        if self.expanded {
            self.expanded = false;
            if self.planner_open {
                self.planner_open = false;
                pinfo!("planner: closed");
            }
            if self.text_focus {
                self.blur_text();
            }
        }
        self.hover.force_close();
        self.sync_hover_timer();
        // Lo que esperaba a que se cerrara el notch sale ahora (D53, D75).
        self.show_next_alert();
        self.schedule_rest();
        self.request_frame();
    }

    /// Nada retiene el notch abierto: ni un campo de texto, ni una pulsación,
    /// ni el planificador (que no se cierra al apartar el ratón), ni un
    /// arrastre de archivos encima (D83), ni el botón de fijar (pin).
    pub(super) fn free_to_collapse(&self) -> bool {
        !self.text_focus && self.input.pressed_id.is_none() && !self.planner_open && self.st.drop_zone.is_none() && !self.st.pinned
    }

    // ------------------------------------------------------------ shelf

    /// Entra un arrastre de archivos (lo llama el destino de arrastre): abre
    /// el notch en la página Shelf con la zona de soltar y dice si lo acepta.
    /// Con el planificador abierto, o si es un arrastre del propio Shelf, ni
    /// abre ni acepta; si no cabe, abre para decirlo y no acepta (D83).
    pub(crate) fn drag_enter(&mut self, paths: &[String]) -> bool {
        let v = self.st.store.shelf.verdict(paths);
        let (open, accept) = accepts_drop(self.st.settings.pages.shelf, self.planner_open, dragdrop::is_dragging_out(), v);
        if !open {
            return false;
        }
        self.set_page(PageKind::Shelf);
        self.st.drop_zone = Some(v);
        // Abrirse así cuenta como abrirlo con el ratón (avisos, hover).
        self.expand();
        accept
    }

    /// El arrastre se fue sin soltar.
    pub(crate) fn drag_leave(&mut self) {
        if self.st.drop_zone.take().is_some() {
            self.let_go();
        }
    }

    /// Se soltaron archivos que caben: al Shelf, con el primero a la
    /// izquierda, y el contorno "traga" (D81, D83).
    pub(crate) fn drop_in(&mut self, paths: Vec<String>) -> usize {
        self.st.drop_zone = None;
        let n = self.st.store.shelf.add(&paths, clock::local_now());
        pinfo!("shelf: added {n}");
        self.refresh_shelf();
        self.store_changed();
        self.island.gulp();
        if !self.cursor_on_target() {
            self.let_go();
        }
        self.request_frame();
        n
    }

    /// Empieza a sacar tarjetas: suelta el ratón (OLE lo captura), deja
    /// fuera las que faltan y da el puntero por salido, para que el notch
    /// se cierre y no tape el destino. None si no queda nada que sacar.
    pub(crate) fn begin_drag_out(&mut self, ids: &[u64]) -> Option<Vec<String>> {
        // Con el botón ya suelto, `DoDragDrop` soltaría en el acto donde esté
        // el puntero.
        if !self.input.down {
            return None;
        }
        self.release_mouse();
        let shelf = &self.st.store.shelf;
        let items: Vec<&notchneik_core::shelf::ShelfItem> = ids.iter().filter_map(|id| shelf.get(*id)).collect();
        let info = &self.st.shelf_info;
        // Ni lo que falta ni lo que está en un recurso de red caído: leer su
        // ruta congelaría el notch lo que tarde la red en rendirse (D85).
        let paths = notchneik_core::shelf::drag_payload(&items, |p| drag_skips(info.get(p), shelf_worker::is_blocked(p)));
        if paths.is_empty() {
            return None;
        }
        self.hovering = false;
        self.input.mouse = None;
        self.let_go();
        Some(paths)
    }

    /// Terminó un arrastre hacia fuera. Si se soltó en un destino, se vigilan
    /// las tarjetas que salieron de verdad (no con Escape ni las que el Shell
    /// no pudo leer) y se comprueban sus rutas ahora y a 1, 5, 20 y 60 s
    /// (D85).
    pub(crate) fn end_drag_out(&mut self, ids: &[u64], outcome: &dragdrop::DragOutcome) {
        let items: Vec<(u64, &str)> = ids
            .iter()
            .filter_map(|id| self.st.store.shelf.get(*id))
            .map(|i| (i.id, i.path.as_str()))
            .collect();
        for id in watched_after_drag(outcome.dropped, &outcome.parsed, &items) {
            if !self.moved_watch.contains(&id) {
                self.moved_watch.push(id);
            }
        }
        if outcome.dropped {
            pinfo!("shelf: dragged out {}", outcome.parsed.len());
        } else {
            pinfo!("shelf: drag out cancelled");
        }
        self.drag_out_at = clock::mono();
        self.refresh_shelf();
        if let Some(s) = next_recheck(0.0) {
            unsafe {
                SetTimer(self.hwnd, TIMER_SHELF_RECHECK, (s * 1000.0) as u32, None);
            }
        }
        self.request_frame();
    }

    /// Pide al trabajador que compruebe todas las rutas del Shelf: al pasar
    /// a verse la página, tras meter y tras sacar (D84).
    pub(super) fn refresh_shelf(&mut self) {
        let paths: Vec<String> = self.st.store.shelf.items.iter().map(|i| i.path.clone()).collect();
        shelf_worker::request_stat(paths, self.sink.clone());
    }

    /// Lo que contestó el trabajador: tamaños, si faltan y qué es carpeta
    /// (al meter, todo entra como archivo, D81).
    pub(super) fn apply_shelf_stat(&mut self, found: Vec<(String, PathInfo)>) {
        let mut fixed = false;
        let mut missing = Vec::new();
        for (path, info) in found {
            if info == PathInfo::Missing {
                missing.extend(self.st.store.shelf.items.iter().filter(|i| i.path == path).map(|i| i.id));
            }
            if info != PathInfo::Missing {
                let ids: Vec<u64> = self.st.store.shelf.items.iter().filter(|i| i.path == path).map(|i| i.id).collect();
                for id in ids {
                    fixed |= self.st.store.shelf.set_folder(id, info == PathInfo::Folder);
                }
            }
            self.st.shelf_info.insert(path, info);
        }
        // Lo sacado que ya no está en su ruta lo movió el destino (D85).
        let moved = self.st.store.shelf.remove_moved(&mut self.moved_watch, &missing);
        if moved > 0 {
            pinfo!("shelf: moved away {moved}");
        }
        if fixed || moved > 0 {
            self.store_changed();
        }
        self.request_frame();
    }

    /// Sin puntero encima, el notch se cierra como cuando se aparta el
    /// ratón (durante un arrastre OLE no llega `WM_MOUSELEAVE`).
    pub(super) fn let_go(&mut self) {
        if !self.hovering && self.free_to_collapse() {
            self.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    /// Abre el planificador (con `task` en el editor si se da): el notch crece
    /// y toma el teclado, como al pulsar un campo de texto (D62, D63).
    pub(super) fn open_planner(&mut self, task: Option<u64>) {
        if !self.expanded {
            self.expand();
        }
        let today = Date::of(&clock::local_now());
        self.st.ui.planner = pages::planner::PlannerUi::open_at(today, task.and_then(|id| self.st.store.todo.task(id)));
        if !self.planner_open {
            self.planner_open = true;
            // La ventana crece en el próximo frame, antes de que el muelle empiece.
            self.big_surface = true;
            pinfo!("planner: open");
        }
        self.focus_text();
        self.request_frame();
    }

    /// Cierra el planificador y vuelve a la página To-do; con `restore_focus`
    /// devuelve el teclado a la ventana anterior (si otra lo cogió, no). La
    /// ventana encoge cuando el contorno se asienta.
    pub(super) fn close_planner(&mut self, restore_focus: bool) {
        if !self.planner_open {
            return;
        }
        self.planner_open = false;
        pinfo!("planner: closed");
        if restore_focus {
            self.blur_text();
        } else {
            self.input.focused = None;
            self.input.edit = None;
        }
        // Con el puntero fuera, el hover decide como siempre.
        if !self.hovering {
            self.pointer_left();
        }
        self.request_frame();
    }

    // ------------------------------------------------------------ foco de texto

    pub(super) fn set_noactivate(&self, on: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let new = if on { ex | flag } else { ex & !flag };
            if new != ex {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new);
            }
        }
    }

    pub(super) fn focus_text(&mut self) {
        if self.text_focus {
            return;
        }
        self.text_focus = true;
        unsafe {
            self.prev_foreground = GetForegroundWindow();
            self.set_noactivate(false);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    pub(super) fn blur_text(&mut self) {
        self.input.focused = None;
        self.input.edit = None;
        // Con el planificador abierto, soltar un campo no devuelve el teclado (D63).
        if !self.text_focus || self.planner_open {
            return;
        }
        self.text_focus = false;
        self.set_noactivate(true);
        unsafe {
            if !self.prev_foreground.is_invalid() && IsWindow(self.prev_foreground).as_bool() && GetForegroundWindow() == self.hwnd {
                let _ = SetForegroundWindow(self.prev_foreground);
            }
        }
        if !self.hovering {
            self.pointer_left();
        }
    }

    // ------------------------------------------------------------ monitor y ratón

    pub(super) fn refresh_monitor(&mut self) {
        let m = window::pick_monitor(&self.st.settings.monitor);
        if m != self.monitor {
            pinfo!("monitor: {:?} dpi {}", m.rect, m.dpi);
            self.monitor = m;
            self.set_dpi(m.dpi);
            self.layout_surface();
        }
        // La frecuencia también puede haber cambiado (60 <-> 144 Hz).
        self.clock.set_monitor(m.handle);
        self.request_frame();
    }

    pub(super) fn mouse_dip(&self, lp: LPARAM) -> Point {
        let x = (lp.0 & 0xffff) as u16 as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        let s = self.gfx.scale();
        Point::new(x / s, y / s)
    }

    pub(super) fn hit_at(&self, p: Point) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    /// Si `p` está sobre una parte de la ventana que coge el ratón: todo el
    /// lienzo abierto (margen tolerante), solo el notch cerrado.
    pub(super) fn hovering_inside(&self, p: Point) -> bool {
        if self.expanded {
            return self.island.canvas_rect_at(self.cx).contains(p);
        }
        self.island.body_rect_at(self.cx).contains(p)
    }

    /// Dónde coge el ratón la ventana ahora.
    pub(super) fn hit_mask(&self) -> HitMask {
        hit_mask_for(&self.island, self.cx, self.expanded)
    }

    /// Si `p`, donde la ventana cogió el ratón, está fuera del notch. Renderer
    /// GPU: la máscara invisible va hasta [`MASK_INTERVAL`] por detrás de un
    /// contorno en movimiento, y un puntero sobre la parte que el notch ya
    /// dejó no cuenta como hover.
    pub(super) fn over_stale_mask(&self, p: Point) -> bool {
        if self.input.down || !self.gfx.needs_hit_mask() || self.island.settled() {
            return false;
        }
        let r = if self.expanded {
            self.island.canvas_rect_at(self.cx)
        } else {
            self.island
                .hover_rect_at(self.cx)
                .inset(-shoulder_for(self.island.current().r) - 2.0, 0.0)
        };
        !Rect::new(r.x, r.y, r.w, r.h + 2.0).contains(p)
    }

    pub(super) fn target_mode(&self) -> Mode {
        target_mode_for(
            self.expanded,
            self.planner_open,
            self.st.page,
            self.st.settings.lyrics_mode,
            self.st.media.is_some(),
            self.peek.as_ref(),
            self.hud.as_ref(),
            self.st.mascot.is_some(),
        )
    }

    /// Geometría del notch para `m`. Cerrado, se eleva un poco bajo el
    /// puntero: respuesta inmediata mientras corre el retardo de apertura.
    pub(super) fn geom_for(&self, m: &Mode) -> Geom {
        geom_for_mode(m, &self.st, self.hovering && !self.expanded)
    }
}
