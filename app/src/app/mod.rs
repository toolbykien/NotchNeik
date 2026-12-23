//! La app: posee la ventana del notch, el estado, el renderer y los
//! servicios; enruta mensajes de ventana, eventos de servicio y comandos de
//! las páginas.

use crate::activities;
use crate::clock;
use crate::commands::{ClipCmd, Command, MediaCmd, PomodoroCmd, ShelfCmd, TodoCmd};
use crate::events::{
    AppEvent, EventSink, SendHwnd, WM_APP_APPBAR, WM_APP_EVENT, WM_APP_FRAME, WM_APP_GPU_READY, WM_APP_REMOTE, WM_APP_TRAY,
};
use crate::gfx::{px_rect, px_union, scale_about, union_rect, Canvas, Gfx, HitMask, Renderer};
use crate::island::{shoulder_for, Geom, Island, HIT_MARGIN, MAX_SHOULDER};
use crate::pages::{self, PageKind};
use crate::saver::Saver;
use crate::services;
use crate::services::shelf_worker;
use crate::state::{self, AppState, HudKind, LyricsStatus, Mode, PeekKind};
use crate::tray::{self, Tray};
use crate::ui::{map_key, CursorKind, Hit, Input, KeyInput, MouseButton, Ui};
use crate::window::{self, FrameClock, FrameTick, MonitorInfo};
use crate::{autostart, dragdrop, paths, shell, sim};
use notchneik_core::activity::{arrive, HudTag, Incoming, Showing, Verdict};
use notchneik_core::alerts::{next_alert, Alert, TaskAlerts};
use notchneik_core::datetime::Date;
use notchneik_core::datetime::LocalDateTime;
use notchneik_core::equalizer;
use notchneik_core::frametime::ambient_divisor;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::glass_prefs::GlassPrefs;
use notchneik_core::hover::{HoverEvent, HoverFsm};
use notchneik_core::mascot::{can_rest, rest_wait, Mascot, RestBlockers, SLEEP_AFTER_S};
use notchneik_core::settings::{needs, next_monitor, RightClick, Settings};
use notchneik_core::shelf::PathInfo;
use notchneik_core::store::{load_json, save_json_atomic, LoadOutcome, Store};
use notchneik_core::sysnews::{quiet, ChargerWatch, NetNews, NetWatch, BRIGHTNESS_QUIET_S, RESUME_QUIET_S};
use notchneik_core::timeline::Timeline;
use notchneik_core::water::{self, ReminderQueue, WaterEntry};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::{self, Receiver};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE};
use windows::Win32::UI::WindowsAndMessaging::*;

/// No lo exporta el módulo WindowsAndMessaging de windows-rs 0.58.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CAPTURECHANGED_: u32 = 0x0215;

/// Temporizador del autómata de hover (abrir / cerrar).
const TIMER_HOVER: usize = 1;
/// El siguiente cambio visible (plan posterior: HUD, cuenta atrás).
const TIMER_WAKE: usize = 3;
/// Guardado con debounce.
const TIMER_SAVE: usize = 4;
/// El minuto cambia (reloj).
const TIMER_MINUTE: usize = 6;
/// Reintento del icono de bandeja.
pub const TIMER_TRAY: usize = 8;
/// Soltar el dispositivo GPU tras un rato cerrado y quieto.
const TIMER_GPU_IDLE: usize = 9;
/// `WM_WTSSESSION_CHANGE` y sus avisos de bloqueo (wtsapi32).
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
/// Cuánto reposo (cerrado, sin animar) antes de soltar el dispositivo GPU.
const GPU_IDLE_MS: u32 = 30_000;
/// El Pomodoro: el final de la fase o, con su página a la vista, el próximo
/// segundo. Solo existe mientras la cuenta corre.
const TIMER_POMODORO: usize = 10;
/// Cerrar el notch que abrió el final de una fase (D47).
const TIMER_AUTO_CLOSE: usize = 11;
/// Cuánto se queda abierto el notch al terminar una fase.
const AUTO_OPEN_MS: u32 = 3_000;
/// Caducidad del aviso que se ve (D52).
const TIMER_PEEK: usize = 12;
/// Las comprobaciones de los archivos sacados del Shelf (1, 5, 20 y 60 s
/// tras el arrastre, `RECHECK_S`; D85).
const TIMER_SHELF_RECHECK: usize = 13;
/// El HUD a la vista caduca (D92).
const TIMER_HUD: usize = 14;
/// Entrar en reposo cuando toque (`schedule_rest`, D101).
const TIMER_REST: usize = 16;
/// El siguiente cambio de la mascota (`Mascot::next_change`, D101).
const TIMER_MASCOT: usize = 17;
/// Tope de los frames de la mascota: se dibuja por software (O47).
const MASCOT_FPS: f64 = 30.0;
/// Volver a mirar la pantalla completa (`fullscreen_recheck_ms`, D93).
const TIMER_FULLSCREEN_RECHECK: usize = 18;
/// Guardado de `settings.json` con debounce (O10).
const TIMER_SAVE_SETTINGS: usize = 19;
/// Arranca los servicios poco después del primer frame (O41).
const TIMER_SERVICES: usize = 20;
/// Vence la espera de un cambio de lado del cristal (D133): un frame.
const TIMER_GLASS_FLIP: usize = 21;
/// Fin de la vista previa de mascota al elegir una en Ajustes.
const TIMER_MASCOT_PREVIEW: usize = 22;
const MASCOT_PREVIEW_MS: u32 = 4_000;
const SERVICES_DELAY_MS: u32 = 300;
/// `data.json` a partir del cual el log sugiere sacar el historial aparte (O42).
const BIG_STORE: usize = 256 * 1024;
/// Al salir o al cerrar sesión, lo más que se espera a que acaben los guardados.
const SAVE_FLUSH: std::time::Duration = std::time::Duration::from_secs(3);
/// Confirmar una pérdida de Internet (`NetWatch::due`, D95).
const TIMER_NET: usize = 15;
/// Lo que dura un HUD; otro del mismo tipo lo reinicia (D92).
const HUD_S: f64 = 1.5;
/// Cuánto dura un aviso (el de agua o "Time's up") si nadie lo toca.
const PEEK_S: f64 = 20.0;
/// Lo que dura un aviso del sistema (spec de avisos y HUDs, 5.1; D91).
const SYSTEM_PEEK_S: f64 = 2.5;
/// Lo que queda como mínimo al quitar el puntero de encima del aviso.
const PEEK_LEAVE_S: f64 = 3.0;

/// Los muelles de crecimiento sobrepasan un 3 %; la superficie deja un 5 %.
const OVERSHOOT: f32 = 1.05;
/// Cadencia de la máscara de clics mientras el notch se mueve (es invisible,
/// así que puede ir uno o dos frames por detrás del contorno).
const MASK_INTERVAL: f64 = 1.0 / 30.0;
/// Cuánto tarda en desaparecer el contenido saliente (segundos).
const OUTGOING_FADE: f64 = 0.14;
/// El puntero vuelve al notch tan poco después de salir (mientras aún se
/// encoge) que se reabre al instante.
const REOPEN_S: f64 = 0.3;
/// Crecimiento del notch cerrado (ancho, alto, radio) mientras el puntero está encima.
const HOVER_LIFT: (f32, f32, f32) = (12.0, 4.0, 2.0);
/// El contenido entrante empieza a esta escala y estos dp más arriba, y se
/// asienta desde el borde mientras aparece.
const CONTENT_SCALE_FROM: f32 = 0.94;
const CONTENT_DROP: f32 = 6.0;
/// Escala mínima a la que encoge el contenido saliente al estrecharse el contorno.
const GHOST_MIN_SCALE: f32 = 0.6;

/// Cuánto del contenido saliente queda a los `age` segundos de su fundido
/// (un smoothstep: aguanta, luego se va).
fn outgoing_left(age: f64) -> f32 {
    let t = ((age / OUTGOING_FADE) as f32).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Mensajes enviados mientras la app estaba prestada (un bucle de
    /// mensajes anidado corrió dentro de un handler). Se reenvían al soltarla.
    static MISSED: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
    /// Se perdió un WM_APP_FRAME: volver a armar el reloj de frames.
    static FRAME_MISSED: Cell<bool> = const { Cell::new(false) };
}

/// Trabajo modal que debe correr sin la App prestada (bombea mensajes).
pub enum Deferred {
    Menu(POINT),
    /// Sacar estas tarjetas del Shelf con `DoDragDrop` (D85).
    DragOut(Vec<u64>),
}

pub fn main_entry() -> i32 {
    match run() {
        Ok(code) => code,
        Err(e) => {
            perror!("fatal: {e}");
            3
        }
    }
}

fn run() -> Result<i32> {
    window::register_classes(island_wndproc, helper_wndproc, settings_wndproc)?;
    let hwnd = window::create_island_window()?;
    let helper = window::create_helper_window()?;
    // Bloquear y desbloquear la sesión llega a la auxiliar (el cristal, D116).
    unsafe {
        let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
            helper,
            windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
        );
    }
    pinfo!("windows created");

    let (raw_settings, s_out): (Settings, _) = load_json(&paths::settings_path());
    if let Some(m) = s_out.message() {
        pwarn!("settings: {m}");
    }
    let settings = raw_settings.clone().sanitized();
    // El idioma, antes de pintar nada ni crear el menú (D147).
    crate::language::apply(settings.language_chosen, settings.language);
    // Un archivo de una versión más nueva se lee pero nunca se reescribe:
    // perdería los campos que esta versión no conoce.
    let settings_writable = s_out.writable() && !raw_settings.from_a_newer_version();
    if raw_settings.from_a_newer_version() {
        pwarn!(
            "settings.json is from a newer version (v{}); using it read-only",
            raw_settings.settings_version
        );
    }
    // Escribir el archivo nuevo, y los valores saneados, para que la
    // migración ocurra una vez y se quede.
    if s_out == LoadOutcome::Missing || (settings != raw_settings && settings_writable) {
        if let Err(e) = save_json_atomic(&paths::settings_path(), &settings) {
            pwarn!("saving settings failed: {e}");
        }
    }
    let (raw_store, d_out): (Store, _) = load_json(&paths::store_path());
    if let Some(m) = d_out.message() {
        pwarn!("data: {m}");
    }
    // Igual que los ajustes: uno más nuevo se usa sin reescribirlo.
    let store_writable = d_out.writable() && !raw_store.from_a_newer_version();
    if raw_store.from_a_newer_version() {
        pwarn!("data.json is from a newer version (v{}); using it read-only", raw_store.version);
    }
    let store = raw_store.migrated();

    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, SendHwnd::new(hwnd));
    let first_run = s_out == LoadOutcome::Missing;
    let app = App::new(
        hwnd,
        helper,
        sink,
        rx,
        settings,
        store,
        settings_writable,
        store_writable,
        first_run,
    )?;
    APP.with(|c| *c.borrow_mut() = Some(app));
    with_app(|app| app.start());
    // Después de poner la app: el destino de arrastre le pregunta con `with_app`.
    if let Err(e) = dragdrop::register(hwnd) {
        pwarn!("drop target failed ({e}); the Shelf only takes items from the page");
    }
    pinfo!("started; entering message loop");

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let code = APP.with(|c| c.borrow_mut().take().map(|mut a| a.shutdown()).unwrap_or(0));
    Ok(code)
}

/// Ejecuta `f` con la app si no está ya prestada (a prueba de reentradas).
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let (r, hwnd) = APP.with(|c| match c.try_borrow_mut() {
        Ok(mut g) => match g.as_mut() {
            Some(app) => {
                let r = f(app);
                if FRAME_MISSED.with(|m| m.replace(false)) {
                    app.clock.frame_handled();
                    app.request_frame();
                }
                (Some(r), Some(app.hwnd))
            }
            None => (None, None),
        },
        Err(_) => (None, None),
    });
    if let Some(hwnd) = hwnd {
        let missed = MISSED.with(|m| std::mem::take(&mut *m.borrow_mut()));
        for (msg, wp, lp) in missed {
            unsafe {
                let _ = PostMessageW(hwnd, msg, wp, lp);
            }
        }
    }
    r
}

/// Lee `clipboard.json` (D142). Uno dañado o que no se lee da un historial
/// vacío; el archivo se reescribe al salir.
fn load_clips() -> notchneik_core::cliphist::ClipHistory {
    let (mut h, out): (notchneik_core::cliphist::ClipHistory, _) = load_json(&paths::clipboard_path());
    if let Some(m) = out.message() {
        pwarn!("clipboard: {m}");
    }
    h.sanitize();
    h
}

/// Recuerda un mensaje que no pudo atenderse porque la app estaba prestada.
fn note_missed(msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    match msg {
        WM_APP_FRAME => {
            FRAME_MISSED.with(|f| f.set(true));
            true
        }
        WM_APP_EVENT | WM_MOUSELEAVE | WM_TIMER | WM_LBUTTONUP | WM_APP_TRAY | WM_APP_APPBAR | WM_APP_GPU_READY => {
            MISSED.with(|m| {
                let mut v = m.borrow_mut();
                if v.len() < 64 && !(msg != WM_TIMER && v.iter().any(|x| x.0 == msg && x.1 == wp)) {
                    v.push((msg, wp, lp));
                }
            });
            true
        }
        _ => false,
    }
}

unsafe extern "system" fn island_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| app.handle_island(msg, wp, lp, &mut deferred));
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if note_missed(msg, wp, lp) => LRESULT(0),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn helper_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| app.handle_helper(msg, wp, lp, &mut deferred));
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if matches!(msg, WM_APP_TRAY | WM_APP_APPBAR) => {
            let _ = note_missed(msg, wp, lp);
            LRESULT(0)
        }
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// La ventana de ajustes: sus mensajes van a `App::handle_settings` (D106).
unsafe extern "system" fn settings_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match with_app(|app| app.handle_settings(msg, wp, lp)) {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn run_deferred(d: Deferred) {
    match d {
        Deferred::DragOut(ids) => {
            let Some(paths) = with_app(|app| app.begin_drag_out(&ids)).flatten() else {
                return;
            };
            let outcome = dragdrop::drag_out(&paths).unwrap_or_else(|e| {
                pwarn!("shelf: drag out failed: {e}");
                dragdrop::DragOutcome::default()
            });
            with_app(|app| app.end_drag_out(&ids, &outcome));
        }
        Deferred::Menu(pt) => {
            let Some((helper, items)) = with_app(|app| (app.helper, tray::menu_items(&app.st.settings, app.st.autostart))) else {
                return;
            };
            let cmd = tray::show_menu(helper, pt, &items);
            with_app(|app| {
                if let Some(cmd) = cmd {
                    app.on_menu(cmd);
                }
                app.request_frame();
            });
        }
    }
}

/// La ventana del notch: posición y tamaño en píxeles de pantalla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Surface {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

pub struct App {
    hwnd: HWND,
    helper: HWND,
    gfx: Gfx,
    pub st: AppState,
    island: Island,
    mode: Mode,
    input: Input,
    hits: Vec<Hit>,
    /// El puntero está sobre la parte de la ventana que coge el ratón.
    hovering: bool,
    hover: HoverFsm,
    expanded: bool,
    /// El planificador está abierto (`Mode::Planner`).
    planner_open: bool,
    /// La ventana tiene el tamaño del planificador: desde que se abre hasta
    /// que el contorno se asienta tras cerrarlo (D62).
    big_surface: bool,
    text_focus: bool,
    /// El cursor del campo enfocado en el último frame (dp), para el IME.
    ime_caret: Option<Rect>,
    prev_foreground: HWND,
    monitor: MonitorInfo,
    clock: FrameClock,
    /// El último frame tuvo movimiento real (contorno, animación, comandos).
    last_motion: bool,
    /// `TIMER_GPU_IDLE` está armado.
    gpu_idle_armed: bool,
    /// Último volumen anotado en el log.
    volume_logged: f32,
    /// El aviso que se ve con el notch cerrado, y hasta cuándo (`clock::mono`).
    peek: Option<PeekKind>,
    peek_until: f64,
    /// Los recordatorios de agua que esperan al cierre del notch (D52).
    water_queue: ReminderQueue,
    /// Los avisos "Time's up" que esperan su turno (D75).
    task_alerts: TaskAlerts,
    /// El último recordatorio de agua (para no repetirlo, D46).
    last_water_reminder: Option<LocalDateTime>,
    sink: EventSink,
    /// Hilos de servicio (medios, volumen, letras); se sueltan en `shutdown`.
    services: Option<services::Services>,
    rx: Receiver<AppEvent>,
    /// Tiempo de animación del último frame (el vblank en que se mostró).
    last_frame_t: f64,
    surface: Surface,
    /// Centro de la superficie en dp (de donde cuelga el notch).
    cx: f32,
    /// Píxeles del lienzo dibujados el frame anterior (el siguiente los limpia).
    prev_canvas_px: Option<RECT>,
    /// Renderer GPU: la última máscara de clics enviada a la ventana, y cuándo.
    mask: Option<(HitMask, f64)>,
    shown: bool,
    exit_code: i32,
    /// Ajustes tal como se escribieron por última vez (para detectar cambios).
    saved_settings: Settings,
    /// False si el archivo existía pero no pudo leerse: no sobrescribirlo nunca.
    settings_writable: bool,
    store_writable: bool,
    /// Huella de lo último que se escribió en `data.json`: un guardado con
    /// los mismos bytes no toca el disco (O16).
    saved_store_hash: Option<u64>,
    /// Escribe `data.json` y `settings.json` en un hilo corto (O15).
    saver: Saver,
    /// Si la ventana auxiliar escucha `WM_CLIPBOARDUPDATE` (D142).
    clip_listening: bool,
    /// Ya se anotó que `data.json` es grande (O42).
    big_store_logged: bool,
    /// Cuándo vence el `TIMER_POMODORO` armado (reloj de pared), para no
    /// rearmarlo en cada frame (O32).
    pomodoro_due: Option<f64>,
    /// La pulsación actual empezó como doble clic (su clic se ignora).
    dbl_press: bool,
    /// Una pulsación fuera de un campo quitó el cursor: el teclado vuelve a
    /// la otra ventana al terminar el clic, no al pulsar (D79).
    blur_on_release: bool,
    /// El aviso se sostiene porque el puntero quieto sigue encima (D78).
    peek_held: bool,
    /// Dónde estaba el puntero cuando terminó el último aviso: un
    /// `WM_MOUSEMOVE` en ese mismo punto no es un movimiento (D78).
    peek_end_at: Option<Point>,
    /// La página Shelf se veía en el frame anterior (al pasar a verse se
    /// comprueban sus rutas, D84).
    shelf_visible: bool,
    /// Trabajo modal que pidió un comando del frame; sale con `WM_APP_FRAME`.
    pending_deferred: Vec<Deferred>,
    /// Tarjetas sacadas que se vigilan: si su archivo deja de estar en su
    /// ruta (el destino lo movió), salen del Shelf (D85). Solo en memoria.
    moved_watch: Vec<u64>,
    /// Cuándo terminó el último arrastre hacia fuera (`clock::mono`).
    drag_out_at: f64,
    /// Surrogate alto pendiente de WM_CHAR.
    high_surrogate: Option<u16>,
    /// Muescas de rueda acumuladas para cambiar de página.
    wheel_acc: f32,
    wheel_t: f64,
    page_switch_t: f64,
    /// Contenido del modo anterior, desapareciendo mientras el contorno cambia:
    /// (modo, instante de inicio, su geometría, la opacidad desde la que se funde).
    outgoing: Option<(Mode, f64, Geom, f32)>,
    /// Cuándo cerró el notch por última vez el puntero al salir.
    left_at: f64,
    tray: Option<Tray>,
    tray_retries: u32,
    taskbar_created_msg: u32,
    /// Primer arranque con este archivo de ajustes: la clave Run se pone como dicen.
    first_run: bool,
    /// Una ventana a pantalla completa cubre el monitor del notch (D93).
    fullscreen: bool,
    /// La sesión está bloqueada (pantalla de bloqueo): el cristal se para (D116).
    locked: bool,
    /// El HUD a la vista con el notch cerrado (D92).
    hud: Option<HudKind>,
    /// La ventana de ajustes, mientras está abierta (D106).
    settings_win: Option<crate::settings_window::SettingsWindow>,
    /// Los ajustes del cristal que se arrastran en Ajustes, sin guardar
    /// todavía: el notch se dibuja con ellos (D133).
    glass_preview: Option<GlassPrefs>,
    /// El último cristal dibujado era claro: tinta oscura, también mientras
    /// está congelado (D133).
    glass_dark_ink: bool,
    /// La skin de Rusty Files que se sigue (D157); None sin ella: suelto, con
    /// el interruptor apagado o en simulación.
    skin: Option<notchneik_core::rusty_skin::Skin>,
    /// Vigila la pantalla completa y el primer plano (D93, D94); None si
    /// `hide_fullscreen` está apagado o no arrancó.
    fullscreen_watch: Option<services::fullscreen::FullscreenWatcher>,
    /// Una fase del Pomodoro terminó a pantalla completa: suena y se abre al
    /// salir (D93).
    pomodoro_pending: bool,
    /// Cuántas veces se volvió a mirar la pantalla completa desde que se
    /// escondió el notch (D93).
    fullscreen_rechecks: u32,
    /// El cargador, para avisar solo cuando cambia (D89).
    charger: ChargerWatch,
    /// Internet, con su espera de 3 s (D89, D95).
    net: NetWatch,
    /// La última Wi-Fi conocida, para "Back online" (D95).
    last_wifi: Option<String>,
    /// El último brillo conocido (el primero se guarda sin HUD, D97).
    brightness: Option<u8>,
    /// Bloq Mayús y la distribución de teclado conocidos (D98).
    caps: Option<bool>,
    lang: Option<(String, String)>,
    /// Cuándo cambió el cargador por última vez (la calma del brillo, D89).
    charger_changed_at: Option<f64>,
    /// Cuándo volvió el PC de suspensión por última vez (D89).
    resumed_at: Option<f64>,
    /// `NOTCHNEIK_SIMULATE=1` al arrancar: se aceptan eventos de prueba (D90).
    simulate: bool,
    /// El cristal del Esmerilado y el Líquido: la copia de la pantalla y la
    /// exclusión de las capturas (D113).
    glass: crate::glass::Glass,
    /// Segundos sin entrada para el reposo y de reposo para dormirse (90 y
    /// 60; con `simulate`, `NOTCHNEIK_REST_S` y `NOTCHNEIK_SLEEP_S`; D101).
    rest_after: f64,
    /// `NOTCHNEIK_REST_S` manda sobre el ajuste de la mascota (solo pruebas).
    rest_env: bool,
    sleep_after: f64,
    /// Ya se anotó `rest: asleep` en este reposo.
    asleep_logged: bool,
    /// Vista previa temporal en el notch al elegir una mascota en Ajustes.
    mascot_preview: bool,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        hwnd: HWND,
        helper: HWND,
        sink: EventSink,
        rx: Receiver<AppEvent>,
        settings: Settings,
        store: Store,
        settings_writable: bool,
        store_writable: bool,
        first_run: bool,
    ) -> Result<Self> {
        let monitor = window::pick_monitor(&settings.monitor);
        // El tamaño del notch de los ajustes multiplica la escala del monitor.
        let gfx = Gfx::new(monitor.dpi as f32 * settings.scale, hwnd)?;
        let rest_after = settings.mascot_after_s as f64;
        let mut st = AppState::new(settings, store);
        if st.settings.keep_clipboard {
            st.clips = load_clips();
        }
        st.now = clock::mono();
        st.local = clock::local_now();
        let mode = Mode::Closed;
        let clock = FrameClock::start(SendHwnd::new(hwnd), monitor.handle);
        let saved_settings = st.settings.clone();
        let island = Island::new(geom_for_mode(&mode, &st, false));
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        Ok(Self {
            hwnd,
            helper,
            gfx,
            st,
            island,
            mode,
            input: Input::default(),
            hits: Vec::new(),
            hovering: false,
            hover: HoverFsm::new(),
            expanded: false,
            planner_open: false,
            big_surface: false,
            text_focus: false,
            ime_caret: None,
            prev_foreground: HWND::default(),
            monitor,
            clock,
            last_motion: false,
            gpu_idle_armed: false,
            volume_logged: -1.0,
            peek: None,
            peek_until: 0.0,
            water_queue: ReminderQueue::default(),
            task_alerts: TaskAlerts::default(),
            last_water_reminder: None,
            sink,
            services: None,
            rx,
            last_frame_t: 0.0,
            surface: Surface::default(),
            cx: 0.0,
            prev_canvas_px: None,
            mask: None,
            shown: false,
            exit_code: 0,
            saved_settings,
            settings_writable,
            store_writable,
            saved_store_hash: None,
            saver: Saver::default(),
            clip_listening: false,
            big_store_logged: false,
            pomodoro_due: None,
            dbl_press: false,
            blur_on_release: false,
            peek_held: false,
            peek_end_at: None,
            shelf_visible: false,
            pending_deferred: Vec::new(),
            moved_watch: Vec::new(),
            drag_out_at: 0.0,
            high_surrogate: None,
            wheel_acc: 0.0,
            wheel_t: 0.0,
            page_switch_t: 0.0,
            outgoing: None,
            left_at: f64::NEG_INFINITY,
            tray: None,
            tray_retries: 0,
            taskbar_created_msg,
            first_run,
            fullscreen: false,
            locked: false,
            hud: None,
            settings_win: None,
            glass_preview: None,
            glass_dark_ink: false,
            skin: None,
            fullscreen_watch: None,
            pomodoro_pending: false,
            fullscreen_rechecks: 0,
            charger: ChargerWatch::default(),
            net: NetWatch::default(),
            last_wifi: None,
            brightness: None,
            caps: None,
            lang: None,
            charger_changed_at: None,
            resumed_at: None,
            simulate: std::env::var("NOTCHNEIK_SIMULATE").is_ok_and(|v| v == "1"),
            glass: crate::glass::Glass::new(glass_capture_test(
                std::env::var("NOTCHNEIK_SIMULATE").ok().as_deref(),
                std::env::var("NOTCHNEIK_GLASS_CAPTURE").ok().as_deref(),
            )),
            rest_after,
            rest_env: false,
            sleep_after: SLEEP_AFTER_S,
            asleep_logged: false,
            mascot_preview: false,
        })
    }

    pub(super) fn start(&mut self) {
        self.layout_surface();
        self.refresh_skin();
        self.st.power = services::power::query();
        // El primer valor se guarda sin avisar (D89).
        self.charger.update(self.st.power.has_battery, self.st.power.ac_online);
        services::power::register(self.helper);
        if self.simulate {
            pinfo!("sim: test events accepted (NOTCHNEIK_SIMULATE)");
            let secs = |var: &str| std::env::var(var).ok().and_then(|v| v.parse::<f64>().ok()).filter(|s| *s > 0.0);
            self.rest_env = secs("NOTCHNEIK_REST_S").is_some();
            self.rest_after = secs("NOTCHNEIK_REST_S").unwrap_or(self.st.settings.mascot_after_s as f64);
            self.sleep_after = secs("NOTCHNEIK_SLEEP_S").unwrap_or(SLEEP_AFTER_S);
        }
        if self.st.settings.hide_in_capture {
            window::hide_in_capture(self.hwnd, true);
        }
        if self.st.settings.hide_fullscreen {
            match services::fullscreen::FullscreenWatcher::start(self.helper, self.sink.clone()) {
                Ok(w) => self.fullscreen_watch = Some(w),
                Err(e) => pwarn!("fullscreen: service not started ({e})"),
            }
        }
        // Los servicios, cuando el primer frame ya salió (O41): crearlos
        // (COM, WinRT, sus hilos) no compite con él.
        unsafe {
            SetTimer(self.hwnd, TIMER_SERVICES, SERVICES_DELAY_MS, None);
        }
        self.hover.set_open_delay(self.st.settings.hover.open_delay_s());
        self.try_add_tray();
        // `notchneik.exe --settings` sin otra instancia: arranca y abre Ajustes
        // (con otra, la orden va a esa; D141).
        self.sync_clip_listener();
        if std::env::args().skip(1).any(|a| a == "--settings") {
            self.open_settings();
        }
        // La primera vez, la clave Run queda como dicen los ajustes (activada
        // por defecto); después solo se lee, por si la cambiaron fuera.
        let addon = crate::addon::layout().is_addon();
        autostart::report(
            self.sink.clone(),
            notchneik_core::addon::autostart_at_start(self.first_run, addon, self.st.settings.autostart),
        );
        self.schedule_minute_timer();
        // "Empezar al iniciar NotchNeik" (D126): NotchNeik arranca con Windows, y
        // entonces se entiende que el usuario se acaba de sentar.
        if launch_starts_pomodoro(&self.st.settings) {
            self.st.pomodoro.start(clock::wall());
            pinfo!("pomodoro: started at launch");
        }
        // Primero las tareas: si vencen a la vez, el agua espera (D75).
        self.check_tasks();
        self.check_water();
        self.schedule_rest();
        self.request_frame();
    }

    /// Añade el icono de bandeja; Explorer puede estar ocupado al iniciar
    /// sesión, así que reintenta unas cuantas veces.
    pub(super) fn try_add_tray(&mut self) {
        if self.tray.is_some() {
            return;
        }
        match Tray::add(self.helper) {
            Ok(t) => {
                self.tray = Some(t);
                self.tray_retries = 0;
            }
            Err(e) => {
                self.tray_retries += 1;
                if self.tray_retries <= 15 {
                    pwarn!("tray icon failed ({e}); retry {} in 2 s", self.tray_retries);
                    unsafe {
                        SetTimer(self.hwnd, TIMER_TRAY, 2000, None);
                    }
                } else {
                    pwarn!("tray icon failed ({e}); giving up");
                }
            }
        }
    }

    pub(super) fn on_menu(&mut self, cmd: tray::MenuCmd) {
        match cmd {
            tray::MenuCmd::Autostart(on) => {
                self.st.settings.autostart = on;
                self.st.cmd(Command::SetAutostart(on));
                self.st.cmd(Command::SaveSettings);
            }
            tray::MenuCmd::Mascot(on) => {
                pinfo!("tray: mascot {}", if on { "on" } else { "off" });
                self.st.settings.mascot = on;
                self.st.cmd(Command::SaveSettings);
                self.check_rest();
                self.request_frame();
            }
            tray::MenuCmd::Minimal(on) => self.set_minimal(on, "tray"),
            tray::MenuCmd::Settings => self.open_settings(),
            tray::MenuCmd::Exit => self.st.cmd(Command::Quit),
        }
        self.refresh_settings_window();
    }

    /// Enciende o apaga el modo minimalista (desde la bandeja o con el clic
    /// derecho, `from`). Al encenderlo con el notch abierto, se cierra para
    /// que se vea la raya.
    pub(super) fn set_minimal(&mut self, on: bool, from: &str) {
        pinfo!("{from}: minimal {}", if on { "on" } else { "off" });
        self.st.settings.minimal = on;
        self.st.cmd(Command::SaveSettings);
        if on && self.expanded {
            self.collapse();
        }
        self.check_rest();
        self.request_frame();
        self.refresh_settings_window();
    }

    /// El clic derecho sobre el notch, según `settings.right_click` (D135).
    /// Con una sola pantalla, "Otra pantalla" no hace nada.
    pub(super) fn on_right_click(&mut self) {
        match self.st.settings.right_click {
            RightClick::Minimal => self.set_minimal(!self.st.settings.minimal, "click"),
            RightClick::NextMonitor => {
                let list: Vec<(String, String, bool)> = window::displays().into_iter().map(|d| (d.id, d.name, d.primary)).collect();
                match next_monitor(&self.st.settings.monitor, &list) {
                    Some(m) => {
                        pinfo!("click: next monitor");
                        let mut s = self.st.settings.clone();
                        s.monitor = m;
                        self.apply_settings(s);
                    }
                    None => pinfo!("click: next monitor, but only one"),
                }
            }
        }
    }

    pub(super) fn shutdown(&mut self) -> i32 {
        dragdrop::revoke(self.hwnd);
        self.glass.stop(self.hwnd, &mut self.gfx);
        // Antes de destruir la auxiliar: quita su registro AppBar y los ganchos.
        if let Some(w) = self.fullscreen_watch.take() {
            w.stop();
        }
        // Primero lo que no se puede perder (O27); parar los servicios espera.
        self.save_now();
        self.save_settings_now();
        self.save_clips();
        self.saver.flush(SAVE_FLUSH);
        if self.clip_listening {
            services::clipboard::listen(self.helper, false);
        }
        self.services = None;
        if let Some(t) = self.tray.take() {
            t.remove();
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DestroyWindow(self.helper);
        }
        self.exit_code
    }

    /// Salir del bucle de mensajes. Nunca llamar a DestroyWindow con la app
    /// prestada: WM_DESTROY reentraría y se perdería.
    pub(super) fn quit(&mut self, code: i32) {
        self.exit_code = code;
        self.clock.set_active(false);
        unsafe { PostQuitMessage(code) };
    }

    pub fn request_frame(&mut self) {
        self.clock.set_active(true);
    }

    /// Cambia el renderer a `dpi` y dimensiona la ventana para esa escala.
    pub(super) fn set_dpi(&mut self, dpi: u32) {
        // El tamaño del notch de los ajustes multiplica la escala del monitor.
        self.gfx.set_dpi(dpi as f32 * self.st.settings.scale);
        services::media::set_art_scale(self.gfx.scale());
        self.layout_surface();
    }

    /// Dimensiona y coloca la ventana para el notch más grande que puede
    /// mostrar: el modo Letras, o el planificador mientras está abierto o
    /// encogiendo (`big_surface`, D62), más el rebote del muelle. El notch se
    /// dibuja centrado en ella y siempre en el mismo sitio de la pantalla. Se
    /// llama al principio de cada frame: si el tamaño no cambia, no hace nada.
    pub(super) fn layout_surface(&mut self) {
        let s = self.gfx.scale();
        let mon_w = self.monitor.rect.right - self.monitor.rect.left;
        let avail_h = (self.monitor.work.bottom - self.monitor.top()) as f32 / s;
        self.st.planner_size = planner_size(mon_w as f32 / s, avail_h);
        let (bw, bh) = if self.big_surface {
            let (pw, ph) = self.st.planner_size;
            (pages::LYRICS_W.max(pw), pages::PAGE_H.max(ph))
        } else {
            (pages::LYRICS_W, pages::PAGE_H)
        };
        let (w, h) = surface_size(&self.island, bw, bh, s, mon_w);
        let surface = Surface {
            x: self.monitor.rect.left + (mon_w - w) / 2,
            y: self.monitor.top(),
            w,
            h,
        };
        if surface != self.surface {
            self.surface = surface;
            self.cx = w as f32 / 2.0 / s;
            self.prev_canvas_px = None;
            self.mask = None;
            if let Err(e) = self.gfx.set_surface(w, h) {
                pwarn!("window surface {w}x{h} failed: {e}");
            }
        }
    }

    /// Escribe los ajustes solo si cambiaron y el archivo se puede sobrescribir.
    /// Guarda `settings.json` dentro de medio segundo, una vez por ráfaga de
    /// cambios (un contador mantenido, el interruptor que empieza una
    /// animación): nunca dentro del frame (O10, A18). Al salir y al cerrar
    /// sesión se guarda al momento con `save_settings_now`.
    pub(super) fn save_settings(&mut self) {
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE_SETTINGS, 500, None);
        }
    }

    pub(super) fn save_settings_now(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_SAVE_SETTINGS);
        }
        let path = paths::settings_path();
        if self.st.settings == self.saved_settings && !self.saver.failed(&path) {
            return;
        }
        if !self.settings_writable {
            pwarn!("settings.json couldn't be read at start; not overwriting it");
            return;
        }
        // Con sangría: es el que se toca a mano. Lo escribe `saver` (O15).
        match serde_json::to_vec_pretty(&self.st.settings) {
            Ok(bytes) => {
                self.saver.save(path, bytes);
                self.saved_settings = self.st.settings.clone();
            }
            Err(e) => pwarn!("saving settings failed: {e}"),
        }
    }

    /// Algo de `store` cambió: las vistas de las tareas se rehacen (O25) y
    /// se guarda dentro de medio segundo.
    pub(super) fn store_changed(&mut self) {
        self.st.store_rev += 1;
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE, 500, None);
        }
    }

    pub(super) fn save_now(&mut self) {
        if !self.store_writable {
            pwarn!("data.json is read-only this session (unreadable or from a newer version); not overwriting it");
            return;
        }
        // Compacto (O17) y solo si cambió algo desde el último guardado (O16).
        let bytes = match serde_json::to_vec(&self.st.store) {
            Ok(b) => b,
            Err(e) => {
                pwarn!("saving data failed: {e}");
                return;
            }
        };
        let hash = fnv64(&bytes);
        let path = paths::store_path();
        if self.saved_store_hash == Some(hash) && !self.saver.failed(&path) {
            return;
        }
        if bytes.len() > BIG_STORE && !self.big_store_logged {
            // Cuando pase de aquí, compensa sacar el historial a su archivo (O42, A11).
            self.big_store_logged = true;
            pinfo!(
                "data.json is {} KB; the task history could move to its own file",
                bytes.len() / 1024
            );
        }
        // El disco, en el hilo de `saver` (O15).
        self.saver.save(path, bytes);
        self.saved_store_hash = Some(hash);
    }

    pub(super) fn release_mouse(&mut self) {
        self.input.down = false;
        self.input.pressed_id = None;
        unsafe {
            let _ = ReleaseCapture();
        }
    }
}

mod commands;
mod frame;
mod helpers;
mod interaction;
mod messages;
#[cfg(test)]
mod tests;

use helpers::*;
