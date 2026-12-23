//! Pure helper functions and decision enums for `App`.

use super::*;

pub(super) fn geom_for_mode(m: &Mode, st: &AppState, lifted: bool) -> Geom {
    let g = match m {
        Mode::Rest | Mode::Closed => {
            if st.settings.minimal {
                Geom::new(150.0, 6.0, 3.0)
            } else if matches!(m, Mode::Closed) {
                // Un texto largo (la fecha completa, la hora en 12 h) ensancha
                // el cerrado (D126, D128); la mascota no.
                Geom::new(activities::closed_width(st.closed_text_w, activities::closed_side(st)), 30.0, 14.0)
            } else {
                Geom::new(150.0, 30.0, 14.0)
            }
        }
        Mode::Open(_) => Geom::new(pages::PAGE_W, pages::PAGE_H, 32.0),
        Mode::Lyrics => Geom::new(pages::LYRICS_W, pages::PAGE_H, 32.0),
        Mode::Peek(_) => Geom::new(310.0, 60.0, 19.0),
        Mode::Hud(_) => Geom::new(220.0, 36.0, 16.0),
        Mode::Planner => Geom::new(st.planner_size.0, st.planner_size.1, 32.0),
    };
    if lifted && matches!(m, Mode::Rest | Mode::Closed) && !st.settings.minimal && st.settings.lift_on_hover {
        Geom::new(g.w + HOVER_LIFT.0, g.h + HOVER_LIFT.1, g.r + HOVER_LIFT.2)
    } else {
        g
    }
}

/// El contenido de un modo, abierto (una página) o cerrado.
pub(super) fn draw_mode(ui: &mut Ui, st: &mut AppState, m: &Mode, body: Rect) {
    match m {
        Mode::Open(page) => pages::draw_open(ui, st, body, *page),
        Mode::Lyrics => pages::draw_lyrics_mode(ui, st, body),
        Mode::Peek(PeekKind::Water) => activities::draw_water_peek(ui, st, body),
        Mode::Peek(PeekKind::Task(id)) => activities::draw_task_peek(ui, st, body, *id),
        Mode::Peek(PeekKind::AskAutostart) => activities::draw_autostart_peek(ui, st, body),
        Mode::Peek(k) => activities::draw_system_peek(ui, body, k),
        Mode::Hud(k) => activities::draw_hud(ui, body, k),
        Mode::Rest => {
            if let Some(m) = &st.mascot {
                let now = clock::mono();
                crate::mascot::draw_mascot(ui, body, st.settings.mascot_kind, m.pose(now));
                if m.animating(now) {
                    ui.request_live();
                }
            }
        }
        Mode::Planner => pages::planner::draw(ui, st, body),
        _ => {
            // El notch cerrado mide lo que su texto si no cabe en el de
            // siempre (D126, D128): si cambió (otro día, otro formato), el
            // frame siguiente lo sigue. El layout está en la caché.
            let w = ui.c.measure(&activities::closed_label(st), &activities::closed_style(), 10_000.0).0;
            if (w - st.closed_text_w).abs() > 0.5 {
                st.closed_text_w = w;
                ui.request_repaint();
            }
            activities::draw_closed(ui, st, body)
        }
    }
}

/// El contenido actual del notch. Devuelve (repaint, anim, focus, live, fps de lo ambiental)
/// tal como lo pidió el código de dibujo.
pub(super) fn draw_content(
    c: &mut Canvas,
    input: &mut Input,
    hits: &mut Vec<Hit>,
    st: &mut AppState,
    mode: &Mode,
    lay: Rect,
    now: f64,
) -> (bool, bool, Option<bool>, bool, Option<f64>) {
    let mut ui = Ui::new(c, input, hits, now);
    draw_mode(&mut ui, st, mode, lay);
    (
        ui.repaint_requested(),
        ui.anim_requested(),
        ui.focus_request(),
        ui.live_requested(),
        ui.live_fps(),
    )
}

/// Tamaño de la ventana en píxeles para un cuerpo de hasta `body_w`×`body_h`
/// dp a `scale`, en un monitor de `mon_w` px de ancho: sitio para el rebote
/// del muelle y para las orejas y el margen de clics.
pub(super) fn surface_size(island: &Island, body_w: f32, body_h: f32, scale: f32, mon_w: i32) -> (i32, i32) {
    let mut w = ((body_w * OVERSHOOT + 2.0 * island.side_room()) * scale).ceil() as i32;
    // Un margen par a ambos lados pone el centro en el centro del monitor.
    if (mon_w - w) % 2 != 0 {
        w += 1;
    }
    let h = ((body_h * OVERSHOOT + island.bottom_room()) * scale).ceil() as i32;
    (w, h)
}

/// El ancho mínimo del planificador: por debajo la columna derecha no cabe (D72).
const PLANNER_MIN_W: f32 = 600.0;

/// El tamaño del planificador (dp) en un área de trabajo de `avail_w`×`avail_h`
/// dp bajo el borde del notch: 760×460, o lo que quepa con las orejas, el
/// margen de clics y el rebote del muelle; como mínimo 600×360 (D64, D72).
pub(super) fn planner_size(avail_w: f32, avail_h: f32) -> (f32, f32) {
    let w = pages::PLANNER_W.min(avail_w - 2.0 * (MAX_SHOULDER + HIT_MARGIN)).max(PLANNER_MIN_W);
    let h = pages::PLANNER_H.min((avail_h - HIT_MARGIN) / OVERSHOOT).max(360.0);
    (w, h)
}

/// La ventana sigue con el tamaño del planificador mientras está abierto o
/// el contorno aún se mueve al cerrarlo (D62).
pub(super) fn keep_big_surface(planner_open: bool, settled: bool) -> bool {
    planner_open || !settled
}

/// Dónde coge el ratón la ventana del notch (dp, espacio de ventana).
/// Abierto: todo el lienzo, un margen tolerante alrededor del panel.
/// Cerrado: la propia silueta del notch, orejas incluidas.
pub(super) fn hit_mask_for(island: &Island, cx: f32, expanded: bool) -> HitMask {
    if expanded {
        return HitMask {
            rect: Some(island.canvas_rect_at(cx)),
            notch: None,
        };
    }
    let body = island.body_rect_at(cx);
    let r = island.current().r;
    HitMask {
        rect: None,
        notch: Some((body, r, shoulder_for(r))),
    }
}

/// Milisegundos de `TIMER_POMODORO` para despertar dentro de `next_wake`
/// segundos: hacia arriba y 5 ms más, para llegar ya pasada la frontera.
/// Si dos vencimientos son el mismo (20 ms de margen) o los dos faltan.
pub(super) fn same_due(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < 0.02,
        _ => false,
    }
}

pub(super) fn pomodoro_timer_ms(next_wake: Option<f64>) -> Option<u32> {
    next_wake.map(|s| ((s * 1000.0 - 1e-6).ceil().max(0.0) as u32).saturating_add(5))
}

/// Tras cambiar el día, la hora o la repetición de una tarea, un momento de
/// aviso que ya pasó se da por avisado (D70). Siempre verdadero: el cambio
/// ya se hizo.
pub(super) fn settle(todo: &mut notchneik_core::todo::Todo, id: u64, now: &LocalDateTime) -> bool {
    todo.settle_alert(id, now);
    true
}

/// La tecla `vk` para el campo enfocado, con Ctrl y Mayús. Ctrl+V no está:
/// la app lee el portapapeles aparte. Las letras llegan por `WM_CHAR`.
/// Ctrl+V solo lee el portapapeles con un campo de texto enfocado: con el
/// planificador abierto y sin campo, no (D55, D71).
pub(super) fn wants_paste(vk: VIRTUAL_KEY, ctrl: bool, field_focused: bool) -> bool {
    ctrl && field_focused && vk == VIRTUAL_KEY(0x56)
}

/// Dónde va la ventana de composición del IME: el cursor `caret` (dp de la
/// ventana) en píxeles de su área cliente.
pub(super) fn ime_point(caret: Rect, scale: f32) -> (i32, i32) {
    ((caret.x * scale).round() as i32, (caret.y * scale).round() as i32)
}

/// Las tarjetas que quedan vigiladas tras un arrastre hacia fuera: solo si
/// se soltó en un destino, y solo las que salieron de verdad. Con Escape o
/// un fallo, ninguna, para que un USB que luego se desconecta deje su
/// tarjeta como "Missing" (6.6) en vez de quitarla (D85).
pub(super) fn watched_after_drag(dropped: bool, parsed: &[String], items: &[(u64, &str)]) -> Vec<u64> {
    if !dropped {
        return Vec::new();
    }
    items
        .iter()
        .filter(|(_, p)| parsed.iter().any(|q| q == p))
        .map(|(id, _)| *id)
        .collect()
}

/// Si una tarjeta no sale al arrastrar: la que falta, o la que está en un
/// recurso de red en respiro (D85).
pub(super) fn drag_skips(info: Option<&PathInfo>, blocked: bool) -> bool {
    blocked || info == Some(&PathInfo::Missing)
}

/// Segundos hasta la siguiente comprobación de lo sacado (`RECHECK_S`,
/// contados desde el final del arrastre), o None tras la de 60 s. Un
/// temporizador que llega un poco antes no repite la misma (D85).
pub(super) fn next_recheck(elapsed: f64) -> Option<f64> {
    notchneik_core::shelf::RECHECK_S
        .iter()
        .find(|&&t| t > elapsed + 0.05)
        .map(|t| t - elapsed)
}

/// Si un arrastre que entra abre el notch y si se acepta: nada con el
/// planificador abierto ni con un arrastre del propio Shelf; si no cabe,
/// abre para decirlo sin aceptar (D83).
pub(super) fn accepts_drop(shelf_on: bool, planner_open: bool, dragging_out: bool, v: notchneik_core::shelf::DropVerdict) -> (bool, bool) {
    use notchneik_core::shelf::DropVerdict::*;
    // Con el Shelf apagado no hay dónde soltar (spec de ajustes, 5.4).
    if !shelf_on || planner_open || dragging_out {
        return (false, false);
    }
    match v {
        Keep(_) => (true, true),
        Room(_) | Full => (true, false),
        Nothing => (false, false),
    }
}

/// Ctrl y Mayús de una pulsación del ratón (los `MK_*` de `WM_LBUTTONDOWN`):
/// el Shelf los lee sin tomar el teclado (D82).
pub(super) fn press_mods(wp: usize) -> (bool, bool) {
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
    (wp & MK_CONTROL.0 as usize != 0, wp & MK_SHIFT.0 as usize != 0)
}

/// Si soltar sobre el botón `id` cuenta como clic. La segunda pulsación de un
/// doble clic no vuelve a hacer clic, salvo en controles pensados para
/// pulsaciones rápidas seguidas (−10/+10, agua y calendario/editor).
pub(super) fn press_clicks(double: bool, id: crate::ui::WidgetId) -> bool {
    use crate::ui::{wid, wid_n};
    if !double {
        return true;
    }
    if [
        wid("music.back"),
        wid("music.forward"),
        wid("water.drink"),
        wid("water.undrink"),
        wid("pomodoro.minus"),
        wid("pomodoro.plus"),
        wid("planner.prev"),
        wid("planner.next"),
        wid("planner.edit.minus"),
        wid("planner.edit.plus"),
    ]
    .contains(&id)
    {
        return true;
    }
    (0..42u64).any(|i| wid_n("planner.cell", i) == id)
}

/// Si una pulsación suelta el teclado: con él tomado, todo lo que no sea un
/// campo de texto (sobre otro campo, el foco pasa a ese sin soltarlo).
pub(super) fn press_releases_focus(text_focus: bool, pressed: Option<CursorKind>) -> bool {
    text_focus && pressed != Some(CursorKind::Text)
}

/// Qué hace un aviso cuando vence `TIMER_PEEK` (D78).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PeekExpiry {
    /// No hay aviso que caducar (un `WM_TIMER` reenviado tras abrirse el notch).
    Ignore,
    /// Sigue bajo el puntero: se sostiene y se vuelve a mirar.
    Hold,
    /// Se sostenía y el puntero se fue: quedan `PEEK_LEAVE_S`.
    Grace,
    /// Caduca y sale el siguiente.
    End,
}

pub(super) fn peek_expiry(peek: bool, expanded: bool, cursor_on_peek: bool, held: bool) -> PeekExpiry {
    match (peek && !expanded, cursor_on_peek, held) {
        (false, _, _) => PeekExpiry::Ignore,
        (true, true, _) => PeekExpiry::Hold,
        (true, false, true) => PeekExpiry::Grace,
        (true, false, false) => PeekExpiry::End,
    }
}

/// Si `p` es un movimiento del puntero y no el `WM_MOUSEMOVE` que Windows
/// reenvía en el mismo punto (`still_at`) cuando la ventana cambia bajo él
/// (D78).
pub(super) fn is_real_move(p: Point, still_at: Option<Point>) -> bool {
    still_at.is_none_or(|q| (q.x - p.x).abs() >= 0.5 || (q.y - p.y).abs() >= 0.5)
}

/// Si un puntero que llega a la ventana cuenta como entrar en el notch. Con
/// el notch cerrado y sin aviso, solo sobre su forma final: lo que queda de un
/// aviso que se encoge no cuenta (si no, el notch se abriría bajo un puntero
/// quieto tras Drink). Volver en menos de `REOPEN_S` a un notch que se cierra
/// sí cuenta (D78).
pub(super) fn counts_as_entering(expanded: bool, peek: bool, since_left: f64, in_target: bool) -> bool {
    expanded || peek || since_left < REOPEN_S || in_target
}

/// Guarda `v` y dice si es noticia: el primer valor de una fuente no lo es
/// (es el de arrancar); los siguientes, sí (D98). El hilo de teclas solo
/// manda pulsaciones de Bloq Mayús y cambios de distribución dentro de una
/// misma ventana (`LayoutWatch`).
pub(super) fn changed_after_first<T>(slot: &mut Option<T>, v: T) -> bool {
    slot.replace(v).is_some()
}

/// Si un cambio de brillo saca el HUD: no en los `BRIGHTNESS_QUIET_S`
/// siguientes a un cambio de cargador o a volver de suspensión, cuando lo
/// cambia Windows y no el usuario (D97).
pub(super) fn brightness_news(now: f64, charger_changed_at: Option<f64>, resumed_at: Option<f64>) -> bool {
    !quiet(now, charger_changed_at, BRIGHTNESS_QUIET_S) && !quiet(now, resumed_at, BRIGHTNESS_QUIET_S)
}

/// Si un cambio de Bluetooth es noticia: solo unos auriculares (audio) que se
/// conectan, y no en la calma tras volver de suspensión (D96).
pub(super) fn headphones_news(connected: bool, audio: bool, quiet: bool) -> bool {
    connected && audio && !quiet
}

/// El aviso de una noticia de la red: sin nombre al perderse; al volver, la
/// Wi-Fi (o "Ethernet", que pone el dibujo) (D95).
pub(super) fn net_peek(news: NetNews, wifi: Option<String>) -> PeekKind {
    match news {
        NetNews::Lost => PeekKind::Network { online: false, name: None },
        NetNews::Back => PeekKind::Network { online: true, name: wifi },
    }
}

/// Cuánto esperar al vistazo `n` (desde 0) a la pantalla completa tras
/// esconderse: a 1, 3 y 6 s, y después nada (D93).
pub(super) fn fullscreen_recheck_ms(n: u32) -> Option<u32> {
    [1000, 2000, 3000].get(n as usize).copied()
}

/// Si el reloj de frames sigue: con movimiento, o con frames ambientales
/// (el ecualizador) salvo escondido por una pantalla completa (D93).
pub(super) fn clock_active(moving: bool, ambient: bool, fullscreen: bool) -> bool {
    moving || (ambient && !fullscreen)
}

/// Abierto o a pantalla completa: los recordatorios esperan y lo demás se
/// pierde (D88, D93).
pub(super) fn blocked_by(expanded: bool, fullscreen: bool) -> bool {
    expanded || fullscreen
}

/// Qué hacer cuando termina una fase del Pomodoro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PomodoroAction {
    /// Sonar y abrirse 3 s (D47).
    Alert,
    /// A pantalla completa: ni suena ni se abre hasta salir (D93).
    Defer,
}

pub(super) fn pomodoro_on_phase_end(fullscreen: bool) -> PomodoroAction {
    if fullscreen {
        PomodoroAction::Defer
    } else {
        PomodoroAction::Alert
    }
}

/// Cuánto dura un aviso: 20 s un recordatorio (D52), 2,5 s uno del sistema.
pub(super) fn peek_secs(kind: &PeekKind) -> f64 {
    if is_reminder(kind) {
        PEEK_S
    } else {
        SYSTEM_PEEK_S
    }
}

/// Cómo se anota un aviso del sistema en el log: sin nombres de aparatos
/// ni de redes.
pub(super) fn system_log_name(kind: &PeekKind) -> &'static str {
    match kind {
        PeekKind::Charger { charging: true, .. } => "charger on",
        PeekKind::Charger { charging: false, .. } => "charger off",
        PeekKind::Headphones { .. } => "headphones",
        PeekKind::LowBattery { .. } => "low battery",
        PeekKind::Network { online: false, .. } => "network lost",
        PeekKind::Network { online: true, .. } => "network back",
        PeekKind::Water => "water",
        PeekKind::Task(_) => "task",
        PeekKind::AskAutostart => "autostart question",
    }
}

/// Si el aviso es un recordatorio (agua o "Time's up"), con botones y cola.
pub(super) fn is_reminder(kind: &PeekKind) -> bool {
    matches!(kind, PeekKind::Water | PeekKind::Task(_) | PeekKind::AskAutostart)
}

/// La página que abre un clic en un aviso fuera de sus botones.
pub(super) fn peek_page(kind: &PeekKind) -> Option<PageKind> {
    match kind {
        PeekKind::Water => Some(PageKind::Water),
        PeekKind::Task(_) => Some(PageKind::Todo),
        _ => None,
    }
}

/// Lo que el notch debe mostrar: abierto gana a un aviso; cerrado, el aviso
/// si hay uno.
#[allow(clippy::too_many_arguments)]
pub(super) fn target_mode_for(
    expanded: bool,
    planner: bool,
    page: PageKind,
    lyrics_mode: bool,
    has_media: bool,
    peek: Option<&PeekKind>,
    hud: Option<&HudKind>,
    rest: bool,
) -> Mode {
    match (expanded, peek, hud) {
        (true, _, _) if planner => Mode::Planner,
        (true, _, _) => open_mode(page, lyrics_mode, has_media),
        (false, Some(k), _) => Mode::Peek(k.clone()),
        (false, None, Some(h)) => Mode::Hud(h.clone()),
        (false, None, None) if rest => Mode::Rest,
        (false, None, None) => Mode::Closed,
    }
}

/// Por qué se sale del reposo (D101).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RestExit {
    /// El ratón o el teclado: la mascota saluda.
    Input,
    Open,
    Music,
    Setting,
    Fullscreen,
}

impl RestExit {
    pub(super) fn label(self) -> &'static str {
        match self {
            RestExit::Input => "input",
            RestExit::Open => "open",
            RestExit::Music => "music",
            RestExit::Setting => "setting",
            RestExit::Fullscreen => "fullscreen",
        }
    }
}

/// Lo que obliga a salir del reposo, si algo lo hace (D101).
pub(super) fn rest_exit_for(music_playing: bool, expanded: bool, fullscreen: bool, setting_off: bool) -> Option<RestExit> {
    if setting_off {
        Some(RestExit::Setting)
    } else if fullscreen {
        Some(RestExit::Fullscreen)
    } else if expanded {
        Some(RestExit::Open)
    } else if music_playing {
        Some(RestExit::Music)
    } else {
        None
    }
}

/// Segundos desde la última entrada de ratón o teclado (`GetLastInputInfo`).
pub(super) fn idle_seconds() -> f64 {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0.0;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    now.wrapping_sub(info.dwTime) as f64 / 1000.0
}

/// Apunta (o quita) Raw Input de ratón y teclado en `hwnd` con
/// `RIDEV_INPUTSINK`, para saber del primer movimiento o tecla en reposo.
/// Devuelve si lo consiguió.
pub(super) fn raw_input_sink(hwnd: HWND, on: bool) -> bool {
    let (flags, target) = if on {
        (RIDEV_INPUTSINK, hwnd)
    } else {
        (RIDEV_REMOVE, HWND::default())
    };
    let dev = |usage: u16| RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: target,
    };
    let devices = [dev(2), dev(6)];
    match unsafe { RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => true,
        Err(e) => {
            pwarn!("rest: raw input {} failed ({e})", if on { "register" } else { "remove" });
            false
        }
    }
}

/// El ritmo de los frames en vivo sin movimiento: 30 fps abierto (la barra
/// de progreso), [`MASCOT_FPS`] con la mascota (un parpadeo de 150 ms; son
/// ráfagas cortas) y el del ecualizador cerrado (D39, D101).
pub(super) fn ambient_fps(expanded: bool, resting: bool, hz: f64) -> f64 {
    if expanded {
        30.0
    } else if resting {
        hz.min(MASCOT_FPS)
    } else {
        equalizer::FPS
    }
}

/// Si hubo entrada durante el reposo que Raw Input no trajo: la última es
/// de después de entrar (con medio segundo de margen) (D101).
pub(super) fn missed_input(idle_s: f64, rested_for: f64) -> bool {
    idle_s + 0.5 < rested_for
}

/// De qué tipo es un HUD (para fundir dos del mismo tipo en uno).
pub(super) fn hud_tag(k: &HudKind) -> HudTag {
    match k {
        HudKind::Volume { .. } => HudTag::Volume,
        HudKind::Brightness(_) => HudTag::Brightness,
        HudKind::CapsLock(_) => HudTag::CapsLock,
        HudKind::Language { .. } => HudTag::Language,
    }
}

/// Si un HUD está encendido en los ajustes (D105).
pub(super) fn hud_allowed(k: &HudKind, s: &Settings) -> bool {
    match k {
        HudKind::Volume { .. } => s.huds.volume,
        HudKind::Brightness(_) => s.huds.brightness,
        HudKind::CapsLock(_) => s.huds.caps_lock,
        HudKind::Language { .. } => s.huds.language,
    }
}

/// Si un aviso está encendido en los ajustes: los del sistema por su
/// interruptor; los recordatorios, por su página y su opción (D105).
pub(super) fn system_peek_allowed(k: &PeekKind, s: &Settings) -> bool {
    match k {
        PeekKind::Charger { .. } => s.notices.charger,
        PeekKind::Headphones { .. } => s.notices.headphones,
        PeekKind::LowBattery { .. } => s.devices.enabled && s.devices.low_alert,
        PeekKind::Network { .. } => s.notices.network,
        PeekKind::Water => s.pages.water && s.water.reminders,
        PeekKind::Task(_) => s.pages.todo && s.todo.alerts,
        PeekKind::AskAutostart => true,
    }
}

/// Los ajustes que enseña la ventana: los de la app, con "Start with
/// Windows" como está de verdad en la clave Run (`autostart`, si ya se leyó).
pub(super) fn shown_settings(s: &Settings, autostart: Option<bool>) -> Settings {
    let mut shown = s.clone();
    if let Some(on) = autostart {
        shown.autostart = on;
    }
    shown
}

/// Lo que cambia al pasar de unos ajustes a otros (D105).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Effects {
    /// La página actual se apagó: el notch pasa a esta.
    pub(super) page_moves_to: Option<PageKind>,
    pub(super) monitor_changed: bool,
    pub(super) scale_changed: bool,
    /// Se apagó el Pomodoro: la cuenta se para.
    pub(super) pomodoro_stop: bool,
    /// To-do o sus avisos se apagaron: los "Time's up" en cola se van.
    pub(super) task_alerts_off: bool,
    /// Los medios dejan de hacer falta: la sesión de música se olvida.
    pub(super) media_off: bool,
}

pub(super) fn settings_effects(old: &Settings, new: &Settings, page: PageKind) -> Effects {
    let next = pages::next_enabled_page(page, &new.pages);
    Effects {
        page_moves_to: (next != page).then_some(next),
        monitor_changed: old.monitor != new.monitor,
        scale_changed: old.scale != new.scale,
        pomodoro_stop: old.pages.pomodoro && !new.pages.pomodoro,
        task_alerts_off: (old.pages.todo && old.todo.alerts) && !(new.pages.todo && new.todo.alerts),
        media_off: needs(old).media && !needs(new).media,
    }
}

/// Los campos de primer nivel que cambiaron, para el log (sin valores).
pub(super) fn changed_fields(old: &Settings, new: &Settings) -> Vec<String> {
    let (a, b) = (
        serde_json::to_value(old).unwrap_or_default(),
        serde_json::to_value(new).unwrap_or_default(),
    );
    match (a, b) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            b.iter().filter(|(k, v)| a.get(*k) != Some(v)).map(|(k, _)| k.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// Mezcla `patch` sobre `base`: los objetos se mezclan campo a campo, lo
/// demás se sustituye.
pub(super) fn merge_json(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                merge_json(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, p) => *b = p,
    }
}

/// Cómo se anota un HUD en el log (`hud: …`).
pub(super) fn hud_log(k: &HudKind) -> String {
    match k {
        HudKind::Volume { muted: true, .. } => "volume mute".to_string(),
        HudKind::Volume { level, .. } => format!("volume {level}"),
        HudKind::Brightness(n) => format!("brightness {n}"),
        HudKind::CapsLock(on) => format!("caps {}", if *on { "on" } else { "off" }),
        HudKind::Language { short, .. } => format!("language {short}"),
    }
}

/// El modo abierto para `page`: Letras (520 dp) solo en Música, con el
/// modo activado y una sesión de música; si no, la página a 420 dp.
/// Si un clic derecho sobre el notch hace lo suyo (minimalista u otra
/// pantalla): no mientras se escribe en un campo ni con el planificador
/// abierto, donde un clic de más cerraría lo que se está haciendo.
pub(super) fn right_click_acts(text_focus: bool, planner_open: bool) -> bool {
    !text_focus && !planner_open
}

/// La página desde la que la rueda cambia de página: una página abierta o,
/// con la letra desplegada, Música. Ninguna con el notch cerrado, un aviso,
/// un HUD o el planificador.
pub(super) fn wheel_page(m: &Mode) -> Option<PageKind> {
    match m {
        Mode::Open(p) => Some(*p),
        Mode::Lyrics => Some(PageKind::Music),
        _ => None,
    }
}

/// Si un frame con movimiento despierta la GPU soltada (O11): solo abierto,
/// con el puntero encima (que la precalienta antes de abrir, D25) o con el
/// planificador; lo que anuncia el sistema en el notch cerrado, no.
pub(super) fn gpu_wanted_for_motion(expanded: bool, hovering: bool, planner: bool) -> bool {
    expanded || hovering || planner
}

/// Huella FNV-1a de 64 bits: para saber si unos bytes ya se guardaron (O16).
pub(super) fn fnv64(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

pub(super) fn open_mode(page: PageKind, lyrics_mode: bool, has_media: bool) -> Mode {
    if page == PageKind::Music && lyrics_mode && has_media {
        Mode::Lyrics
    } else {
        Mode::Open(page)
    }
}

/// El dispositivo GPU puede soltarse: el notch está cerrado (o en reposo) y
/// nada anima (`parked`). Abierto, o animando, el GPU se queda; con el
/// cristal en marcha también, porque sin GPU no hay cristal (D113).
/// Si el Pomodoro arranca solo con la app: con su página encendida (D126).
pub(super) fn launch_starts_pomodoro(s: &Settings) -> bool {
    s.pages.pomodoro && s.pomodoro.start_on_launch
}

/// El reposo largo: la mascota dormida y quieta (sin más cambios que
/// esperar). El cristal se congela y la GPU puede soltarse (O23).
pub(super) fn deep_rest(m: Option<&Mascot>, now: f64) -> bool {
    m.is_some_and(|m| m.next_change(now).is_none())
}

/// La tinta oscura (D133): el último cristal era claro y lo que se ve es
/// cristal, vivo o el congelado (también al despertar, hasta que llega el
/// primer cristal vivo). Si no, el ahumado con la tinta blanca.
pub(super) fn ink_is_dark(last_dark: bool, glass_ready: bool, frozen_shown: bool) -> bool {
    last_dark && (glass_ready || frozen_shown)
}

/// El cristal se congela: en el reposo largo, si el usuario lo deja (D134).
pub(super) fn glass_frozen(prefs: &GlassPrefs, m: Option<&Mascot>, now: f64) -> bool {
    prefs.freeze_in_rest && deep_rest(m, now)
}

pub(super) fn gpu_idle_due(mode: &Mode, parked: bool, glass: bool) -> bool {
    parked && !glass && matches!(mode, Mode::Closed | Mode::Rest)
}

/// Las capturas de prueba del cristal (D113): solo con `NOTCHNEIK_SIMULATE=1`
/// y `NOTCHNEIK_GLASS_CAPTURE=1` el notch vuelve a las capturas tras la
/// primera copia de la pantalla.
pub(super) fn glass_capture_test(simulate: Option<&str>, capture: Option<&str>) -> bool {
    simulate == Some("1") && capture == Some("1")
}
