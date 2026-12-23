//! La cabecera común de las páginas: barra de estado arriba (batería, fecha
//! y hora), flechas laterales, y abajo una barra de pestañas flotante oculta
//! por defecto que aparece separada bajo el notch al pasar el ratón por el
//! borde inferior.

use crate::activities::{draw_battery_ring, draw_vinyl_disc};
use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::PageKind;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, Ui};
use crate::winfmt;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::spring::Spring;

/// Fila superior: centro vertical.
const TOP_Y: f32 = 18.0;
/// Centro horizontal de la barra de pestañas (en dp desde el cuerpo de 420).
const DOTS_X: f32 = 210.0;
/// Medidas del dock flotante separado bajo el notch y las píldoras de pestaña.
const DOCK_GAP: f32 = 7.0;
const DOCK_H: f32 = 28.0;
const DOCK_PAD_X: f32 = 5.0;
const PIN_GAP: f32 = 6.0;
const TAB_H: f32 = 20.0;
const TAB_BAR_Y: f32 = crate::pages::PAGE_H + DOCK_GAP + DOCK_H / 2.0;
const TRIGGER_H: f32 = 12.0;
const TAB_ICON_W: f32 = 26.0;
const TAB_GAP: f32 = 3.0;
const TAB_ICON_SIZE: f32 = 13.0;
const DIVIDER_W: f32 = 9.0;
const ACTIVE_MIN_W: f32 = 62.0;
const ACTIVE_MAX_W: f32 = 102.0;
const TAB_LABEL_SIZE: f32 = 10.5;
/// Flechas laterales: diámetro y centros (en la fila superior, para que la
/// carátula de Música no las pise).
const ARROW: f32 = 20.0;
const ARROW_Y: f32 = 18.0;
const ARROW_LEFT_X: f32 = 22.0;
const ARROW_RIGHT_X: f32 = 395.0;
/// Ancho de página para el que están pensadas las posiciones fijas.
const BASE_W: f32 = 420.0;
/// Centro de la batería en la página de 420, y lo que hay hasta la fecha.
const BATTERY_X: f32 = 146.0;
const DATE_GAP: f32 = 17.0;
/// En modo Letras, el centro de la batería: su borde izquierdo en la columna
/// de texto de Música (x=100), a la derecha de la carátula (D118).
const LYRICS_BATTERY_X: f32 = 100.0 + crate::activities::RING_D / 2.0;

/// Hueco entre los anillos de dispositivo, y hasta el del PC.
pub const DEVICE_RING_GAP: f32 = 4.0;
/// En la barra caben dos dispositivos; el resto va como "+N" (spec de
/// dispositivos, 6.1).
pub const BAR_DEVICES: usize = 2;
/// Ancho del "+N".
const MORE_W: f32 = 18.0;

/// Dónde acaban (a la derecha) los anillos de dispositivo: junto al del PC, o
/// en su sitio si el PC no tiene batería.
pub fn device_rings_right(pc_ring: bool) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    if pc_ring {
        BATTERY_X - r - DEVICE_RING_GAP
    } else {
        BATTERY_X + r
    }
}

/// Dónde va cada anillo de dispositivo (de izquierda a derecha) y el "+N"
/// con su número.
pub struct DeviceBar {
    pub rings: Vec<Rect>,
    pub more: Option<(Rect, usize)>,
}

/// Los anillos de `count` dispositivos y el "+N" de `overflow` más, acabando
/// en `right` (dp desde el cuerpo). Nada pasa a la izquierda de la flecha:
/// los que no caben se suman al "+N".
pub fn device_ring_rects(right: f32, cy: f32, count: usize, overflow: usize) -> DeviceBar {
    let d = crate::activities::RING_D;
    let min_x = ARROW_LEFT_X + ARROW / 2.0 + 8.0;
    let width = |n: usize, more: usize| {
        let rings = n as f32 * d + n.saturating_sub(1) as f32 * DEVICE_RING_GAP;
        rings + if more > 0 { MORE_W + DEVICE_RING_GAP } else { 0.0 }
    };
    let (mut n, mut more) = (count, overflow);
    while n > 0 && right - width(n, more) < min_x {
        n -= 1;
        more += 1;
    }
    let mut x = right - width(n, 0);
    let rings = (0..n)
        .map(|_| {
            let r = Rect::new(x, cy - d / 2.0, d, d);
            x += d + DEVICE_RING_GAP;
            r
        })
        .collect::<Vec<_>>();
    let left = rings.first().map_or(right, |r| r.x);
    let more = (more > 0).then(|| (Rect::new(left - DEVICE_RING_GAP - MORE_W, cy - 10.0, MORE_W, 20.0), more));
    DeviceBar { rings, more }
}

/// El anillo de un dispositivo: como el del PC (rojo con poca batería, rayo
/// cargando), con el icono de su tipo dentro; atenuado si duerme.
pub fn draw_device_ring(ui: &mut Ui, d: &notchneik_core::devices::Device, c: Point, threshold: u8) {
    let alpha = if d.asleep { 0.45 } else { 1.0 };
    let r = crate::activities::RING_D / 2.0;
    let charging = d.battery.and_then(|b| b.charging) == Some(true);
    let (pct, fill) = match d.battery {
        Some(b) if b.percent <= threshold && !charging => (b.percent, palette::RED),
        Some(b) => (b.percent, palette::GREEN),
        None => (0, Color::white(0.6)),
    };
    let fill = fill.with_alpha(alpha);
    ui.c.ring(c, r, 2.0, pct as f32 / 100.0, fill.with_alpha(0.28 * alpha), fill);
    let icon = if charging {
        Icon::Bolt
    } else {
        crate::activities::device_icon(d.kind)
    };
    ui.c.icon(icon, Rect::from_center(c, 8.0, 8.0), Color::white(0.95 * alpha));
}

/// Estado animado de la cabecera, dentro de `PageUiState`.
#[derive(Clone, Debug)]
pub struct HeaderUi {
    /// Ancho animado de cada píldora de pestaña (una por página de `PageKind::ALL`).
    tab_w: [Spring; PageKind::ALL.len()],
    /// 0 = dock oculto, 1 = dock flotante visible bajo el notch.
    reveal: Spring,
    last_t: f64,
}

impl Default for HeaderUi {
    fn default() -> Self {
        Self {
            tab_w: [Spring::smooth(TAB_ICON_W); PageKind::ALL.len()],
            reveal: Spring::smooth(0.0),
            last_t: 0.0,
        }
    }
}

/// Franja del borde inferior del notch que despliega el dock flotante.
fn trigger_zone(body: Rect) -> Rect {
    Rect::new(body.x + 28.0, body.bottom() - TRIGGER_H, body.w - 56.0, TRIGGER_H + 2.0)
}

/// Zona continua desde el borde inferior del notch, cruzando el hueco, hasta cubrir el dock y el botón pin.
fn dock_hover_zone(body: Rect, dock: Rect, pin: Rect) -> Rect {
    let x = dock.x.min(body.x + 28.0) - 8.0;
    let right = dock.right().max(pin.right()).max(body.right() - 28.0) + 8.0;
    let y = body.bottom() - TRIGGER_H;
    let bottom = dock.bottom().max(pin.bottom()) + 5.0;
    Rect::new(x, y, right - x, bottom - y)
}

/// Rectángulos de la barra de pestañas inferior (dock, píldoras, separador, engranaje y pin).
pub struct TabBarLayout {
    pub dock: Rect,
    pub tabs: Vec<Rect>,
    pub divider_x: f32,
    pub gear: Rect,
    pub pin: Rect,
}

/// Calcula la geometría centrada en `(cx, cy)` para las pestañas con anchos `widths`,
/// seguidas de un separador vertical, el botón de Configuración y un botón pin circular separado.
pub fn tab_bar_layout(cx: f32, cy: f32, widths: &[f32]) -> TabBarLayout {
    let tabs_w: f32 = widths.iter().sum::<f32>() + TAB_GAP * widths.len().saturating_sub(1) as f32;
    let inner_w = tabs_w + DIVIDER_W + TAB_ICON_W;
    let dock_w = inner_w + DOCK_PAD_X * 2.0;
    let dock = Rect::new(cx - dock_w / 2.0, cy - DOCK_H / 2.0, dock_w, DOCK_H);
    let mut x = dock.x + DOCK_PAD_X;
    let tab_y = cy - TAB_H / 2.0;
    let mut tabs = Vec::with_capacity(widths.len());
    for &w in widths {
        tabs.push(Rect::new(x, tab_y, w, TAB_H));
        x += w + TAB_GAP;
    }
    if !widths.is_empty() {
        x -= TAB_GAP;
    }
    let divider_x = x + DIVIDER_W / 2.0;
    let gear = Rect::new(x + DIVIDER_W, tab_y, TAB_ICON_W, TAB_H);
    let pin = Rect::new(dock.right() + PIN_GAP, dock.y, DOCK_H, DOCK_H);
    TabBarLayout {
        dock,
        tabs,
        divider_x,
        gear,
        pin,
    }
}

fn page_icon(p: PageKind) -> Icon {
    match p {
        PageKind::Music => Icon::Music,
        PageKind::Pomodoro => Icon::Timer,
        PageKind::Water => Icon::Drop,
        PageKind::Shelf => Icon::Tray,
        PageKind::Todo => Icon::ListChecks,
        PageKind::Devices => Icon::Battery,
        PageKind::Clipboard => Icon::Clipboard,
    }
}

/// Centro x de la flecha derecha para un cuerpo de ancho `body_w` (dp, relativo al cuerpo).
pub fn arrow_right_x(body_w: f32) -> f32 {
    ARROW_RIGHT_X + (body_w - BASE_W)
}

/// Centro x de la fila de puntos para un cuerpo de ancho `body_w`.
pub fn dots_x(body_w: f32) -> f32 {
    DOTS_X + center_shift(body_w)
}

/// Cuánto se desplaza la barra de estado: nada en la página de 420; en el
/// modo Letras, a la columna de texto de la izquierda, alineada con el título
/// (centrada sobre la columna caía encima de la carátula; D118).
pub fn status_shift(body_w: f32) -> f32 {
    if body_w > BASE_W {
        LYRICS_BATTERY_X - BATTERY_X
    } else {
        0.0
    }
}

/// Dónde empieza lo que haya más a la izquierda en la barra de estado de la
/// página de 420: el "+N" o el primer anillo de dispositivo, el anillo del PC
/// o la fecha.
fn status_left(pc_ring: bool, devices: Option<&DeviceBar>) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    let pc = if pc_ring { BATTERY_X - r } else { BATTERY_X + DATE_GAP };
    devices.map_or(pc, |b| b.more.map(|m| m.0.x).or(b.rings.first().map(|r| r.x)).unwrap_or(pc))
}

/// Cuánto se desplaza la barra de estado con un vídeo en la página Música:
/// lo justo para que nada pise la miniatura, alineada con el título (D158).
fn video_shift(left: f32) -> f32 {
    (notchneik_core::music_layout::VIDEO_TEXT_X - left).max(0.0)
}

/// Cuánto se desplaza lo que va centrado (barra de estado, puntos) en un
/// cuerpo más ancho que la página de 420 (el modo Letras).
fn center_shift(body_w: f32) -> f32 {
    (body_w - BASE_W) / 2.0
}

/// Dibuja la cabecera, la barra de pestañas fija y las flechas, y pide el
/// cambio de página que el usuario haya pulsado.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let page = st.page;
    // Solo las páginas encendidas en los ajustes (D105).
    let pages = crate::pages::enabled_pages(&st.settings.pages);
    let toggles = st.settings.pages;
    // --- barra de estado
    let cy = body.y + TOP_Y;
    let lyrics = body.w > BASE_W;
    let has_left_ring = page == PageKind::Music || has_pc_ring(st);
    // En el modo Letras no hay sitio a la izquierda (la carátula).
    let bar = if lyrics { None } else { device_bar(st, has_left_ring) };
    let video = page == PageKind::Music && st.media.as_ref().is_some_and(|m| m.is_video());
    let shift = if video && !lyrics {
        video_shift(status_left(has_left_ring, bar.as_ref()))
    } else {
        status_shift(body.w)
    };
    let status_c = Point::new(body.x + shift + BATTERY_X, cy);
    if page == PageKind::Music {
        let playing = st.media.as_ref().is_some_and(|m| m.is_playing());
        draw_vinyl_disc(ui, status_c, crate::activities::RING_D / 2.0 + 1.0, playing, st.now);
    } else {
        draw_battery_ring(ui, &st.power, status_c);
    }
    if let Some(bar) = bar {
        draw_device_rings(ui, st, &bar, Point::new(body.x + shift, body.y));
    }
    let date = winfmt::date_short(&st.local);
    let time = winfmt::time_short(&st.local, st.settings.time_format);
    let date_st = TextStyle::footnote().color(palette::TEXT_DIM);
    let time_st = TextStyle::footnote().weight(Weight::Semibold).tabular();
    let dw = ui.c.measure(&date, &date_st, 200.0).0;
    let x0 = body.x + shift + BATTERY_X + DATE_GAP;
    ui.c.text(&date, Rect::new(x0, cy - 10.0, dw + 2.0, 20.0), &date_st);
    ui.c.text(&time, Rect::new(x0 + dw + 6.0, cy - 10.0, 80.0, 20.0), &time_st);

    // --- flechas laterales (píldoras traslúcidas discretas)
    let arrow = |ui: &mut Ui, id: &str, x: f32, icon: Icon| -> bool {
        let r = Rect::from_center(Point::new(body.x + x, body.y + ARROW_Y), ARROW, ARROW);
        ui.c.fill_circle(r.center(), ARROW / 2.0, Color::white(0.08));
        ui.icon_button(wid(id), r, icon, palette::TEXT, 11.0).clicked
    };
    if pages.first() != Some(&page) && arrow(ui, "hdr.prev", ARROW_LEFT_X, Icon::ChevronLeft) {
        st.cmd(Command::SetPage(page.prev_on(&toggles)));
    }
    if pages.last() != Some(&page) && arrow(ui, "hdr.next", arrow_right_x(body.w), Icon::ChevronRight) {
        st.cmd(Command::SetPage(page.next_on(&toggles)));
    }

    // --- barra de pestañas flotante separada (oculta por defecto; sale al pasar por el borde inferior)
    let label_st = TextStyle::new(TAB_LABEL_SIZE).weight(Weight::Semibold).color(palette::TEXT);
    let active_label_w = ui.c.measure(page.short_title(), &label_st, ACTIVE_MAX_W).0;
    let active_w = (active_label_w + 30.0).clamp(ACTIVE_MIN_W, ACTIVE_MAX_W);

    let now = ui.now;
    let h = &mut st.ui.header;
    let dt = if h.last_t == 0.0 {
        1.0 / 60.0
    } else {
        (now - h.last_t).clamp(0.0, 0.05) as f32
    };
    h.last_t = now;
    for (i, s) in h.tab_w.iter_mut().enumerate() {
        s.set_target(if i == page.index() { active_w } else { TAB_ICON_W });
        s.step(dt);
    }
    let widths: Vec<f32> = pages.iter().map(|p| h.tab_w[p.index()].value.max(TAB_ICON_W)).collect();
    let cx = body.x + dots_x(body.w);
    let base_layout = tab_bar_layout(cx, body.y + TAB_BAR_Y, &widths);

    let want_open = if h.reveal.value > 0.05 {
        ui.hovered(dock_hover_zone(body, base_layout.dock, base_layout.pin))
    } else {
        ui.hovered(trigger_zone(body))
    };
    h.reveal.set_target(if want_open { 1.0 } else { 0.0 });
    h.reveal.step(dt);
    let k = h.reveal.value.clamp(0.0, 1.0);
    if !h.reveal.is_settled_eps(0.002) || h.tab_w.iter().any(|s| !s.is_settled()) {
        ui.request_anim();
    }

    // Indicador discreto en el borde inferior del notch cuando la barra está oculta.
    if k < 0.98 {
        let handle = Rect::from_center(Point::new(cx, body.bottom() - 4.5), 28.0, 2.5);
        ui.c.fill_rrect(handle, 1.25, Color::white(0.20 * (1.0 - k)));
    }

    if k > 0.005 {
        let slide_y = (1.0 - k) * -10.0;
        let dock = base_layout.dock.offset(0.0, slide_y);
        let tabs: Vec<Rect> = base_layout.tabs.iter().map(|r| r.offset(0.0, slide_y)).collect();
        let divider_x = base_layout.divider_x;
        let gear = base_layout.gear.offset(0.0, slide_y);
        let pin = base_layout.pin.offset(0.0, slide_y);
        let interactive = k > 0.25;

        // Sombra suave y cuerpo flotante acorde al tema activo.
        ui.c.fill_rrect(dock.offset(0.0, 3.0), dock.h / 2.0, Color::black(0.28 * k));
        let border = ui.c.look().border.mul_alpha(k);
        ui.c.fill_rrect(dock, dock.h / 2.0, palette::ISLAND.with_alpha(0.94 * k));
        ui.c.stroke_rrect(dock.inset(0.5, 0.5), (dock.h - 1.0) / 2.0, border, 1.0);

        let mut go: Option<PageKind> = None;
        let mut hovered_tip: Option<(f32, &'static str)> = None;
        for (p, r) in pages.iter().zip(&tabs) {
            let active = *p == page;
            let resp = if interactive {
                ui.interact(wid_n("hdr.icon", p.index() as u64), *r, CursorKind::Hand)
            } else {
                Default::default()
            };
            if active {
                ui.c.fill_rrect_gradient(
                    *r,
                    r.h / 2.0,
                    palette::AURORA_CYAN.with_alpha(0.24 * k),
                    palette::AURORA_VIOLET.with_alpha(0.24 * k),
                    true,
                );
                ui.c.stroke_rrect_gradient(
                    r.inset(0.5, 0.5),
                    (r.h - 1.0) / 2.0,
                    palette::AURORA_CYAN.with_alpha(0.60 * k),
                    palette::AURORA_VIOLET.with_alpha(0.60 * k),
                    1.0,
                );
                let icon_r = Rect::from_center(Point::new(r.x + 12.5, r.center().y), TAB_ICON_SIZE, TAB_ICON_SIZE);
                ui.c.icon(page_icon(*p), icon_r, palette::AURORA_CYAN.mul_alpha(k));
                let label_alpha = (((r.w - (TAB_ICON_W + 12.0)) / 24.0).clamp(0.0, 1.0)) * k;
                if label_alpha > 0.02 {
                    let text_r = Rect::new(r.x + 22.0, r.y, (r.w - 28.0).max(0.0), r.h);
                    ui.c.clip(text_r);
                    ui.c.text(p.short_title(), text_r, &label_st.color(palette::TEXT.mul_alpha(label_alpha)));
                    ui.c.unclip();
                }
            } else {
                if resp.hovered {
                    ui.c.fill_rrect(*r, r.h / 2.0, Color::white(0.10 * k));
                    hovered_tip = Some((r.center().x, p.title()));
                }
                let icon_col = if resp.hovered { palette::TEXT } else { palette::TEXT_FAINT };
                let icon_r = Rect::from_center(r.center(), TAB_ICON_SIZE, TAB_ICON_SIZE);
                ui.c.icon(page_icon(*p), icon_r, icon_col.mul_alpha(k));
                if resp.clicked {
                    go = Some(*p);
                }
            }
        }

        // Separador vertical y botón de Configuración.
        let dy = dock.center().y;
        ui.c.line(
            Point::new(divider_x, dy - 6.0),
            Point::new(divider_x, dy + 6.0),
            Color::white(0.14 * k),
            1.0,
        );
        let gear_resp = if interactive {
            ui.interact(wid("hdr.gear"), gear, CursorKind::Hand)
        } else {
            Default::default()
        };
        if gear_resp.hovered {
            ui.c.fill_rrect(gear, gear.h / 2.0, Color::white(0.10 * k));
            hovered_tip = Some((gear.center().x, notchneik_core::t!("Configuración", "Settings", "Cài đặt")));
        }
        let gear_col = if gear_resp.hovered { palette::TEXT } else { palette::TEXT_FAINT };
        ui.c.icon(
            Icon::Gear,
            Rect::from_center(gear.center(), TAB_ICON_SIZE, TAB_ICON_SIZE),
            gear_col.mul_alpha(k),
        );
        if gear_resp.clicked {
            st.cmd(Command::OpenSettings);
        }

        // Botón pin circular separado a la derecha de la barra.
        ui.c.fill_circle(pin.offset(0.0, 3.0).center(), pin.w / 2.0, Color::black(0.28 * k));
        ui.c.fill_circle(pin.center(), pin.w / 2.0, palette::ISLAND.with_alpha(0.94 * k));
        let pin_resp = if interactive {
            ui.interact(wid("hdr.pin"), pin, CursorKind::Hand)
        } else {
            Default::default()
        };
        if st.pinned {
            ui.c.fill_rrect_gradient(
                pin,
                pin.w / 2.0,
                palette::AURORA_CYAN.with_alpha(0.24 * k),
                palette::AURORA_VIOLET.with_alpha(0.24 * k),
                true,
            );
            ui.c.stroke_rrect_gradient(
                pin.inset(0.5, 0.5),
                (pin.w - 1.0) / 2.0,
                palette::AURORA_CYAN.with_alpha(0.75 * k),
                palette::AURORA_VIOLET.with_alpha(0.75 * k),
                1.0,
            );
            ui.c.icon(
                Icon::PinFill,
                Rect::from_center(pin.center(), TAB_ICON_SIZE, TAB_ICON_SIZE),
                palette::AURORA_CYAN.mul_alpha(k),
            );
        } else {
            ui.c.stroke_rrect(pin.inset(0.5, 0.5), (pin.w - 1.0) / 2.0, border, 1.0);
            if pin_resp.hovered {
                ui.c.fill_circle(pin.center(), (pin.w - 2.0) / 2.0, Color::white(0.10 * k));
            }
            let pin_col = if pin_resp.hovered { palette::TEXT } else { palette::TEXT_FAINT };
            ui.c.icon(
                Icon::Pin,
                Rect::from_center(pin.center(), TAB_ICON_SIZE, TAB_ICON_SIZE),
                pin_col.mul_alpha(k),
            );
        }
        if pin_resp.hovered {
            hovered_tip = Some((
                pin.center().x,
                if st.pinned {
                    notchneik_core::t!("Soltar notch", "Unpin notch", "Bỏ ghim")
                } else {
                    notchneik_core::t!("Fijar notch", "Pin notch", "Ghim notch")
                },
            ));
        }
        if pin_resp.clicked {
            st.cmd(Command::TogglePin);
        }
        if let (Some((tx, tip_text)), true) = (hovered_tip, k > 0.4) {
            let tip_st = TextStyle::new(TAB_LABEL_SIZE).weight(Weight::Semibold).color(palette::TEXT);
            let tw = ui.c.measure(tip_text, &tip_st, 220.0).0;
            let w = tw + 16.0;
            let h = 20.0;
            let x = (tx - w / 2.0).clamp(body.x + 8.0, (body.right() - w - 8.0).max(body.x + 8.0));
            let tip = Rect::new(x, dock.bottom() + 5.0, w, h);
            ui.c.fill_rrect(tip.offset(0.0, 2.0), h / 2.0, Color::black(0.28 * k));
            ui.c.fill_rrect(tip, h / 2.0, palette::ISLAND.with_alpha(0.95 * k));
            ui.c.stroke_rrect(tip.inset(0.5, 0.5), (h - 1.0) / 2.0, border, 1.0);
            ui.c.text(tip_text, tip, &tip_st.color(palette::TEXT.mul_alpha(k)).center());
        }
        if let Some(p) = go {
            st.cmd(Command::SetPage(p));
        }
    }
}

/// El rectángulo que cubre `a` y `b`.
fn hull(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// Si la barra de estado lleva el anillo de la batería del PC.
fn has_pc_ring(st: &AppState) -> bool {
    st.power.has_battery && st.power.percent.is_some()
}

/// Los anillos de dispositivo que tocan en la barra de estado, si hay.
fn device_bar(st: &AppState, has_left_ring: bool) -> Option<DeviceBar> {
    let s = &st.settings.devices;
    if !(s.enabled && s.in_bar) {
        return None;
    }
    let (shown, rest) = st.devices.bar(&s.hidden, BAR_DEVICES);
    (!shown.is_empty()).then(|| device_ring_rects(device_rings_right(has_left_ring), TOP_Y, shown.len(), rest))
}

/// Los anillos de los dispositivos (spec de dispositivos, 6.1) de `bar`, con
/// su origen en `at`; un clic abre la página Dispositivos si está encendida.
fn draw_device_rings(ui: &mut Ui, st: &mut AppState, bar: &DeviceBar, at: Point) {
    let s = &st.settings.devices;
    let (shown, _) = st.devices.bar(&s.hidden, BAR_DEVICES);
    let threshold = s.low_threshold;
    let mut area: Option<Rect> = None;
    for (d, r) in shown.iter().zip(&bar.rings) {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        draw_device_ring(ui, d, r.center(), threshold);
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some((r, n)) = bar.more {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        let st_more = TextStyle::footnote().color(palette::TEXT_DIM).right().tabular();
        ui.c.text(&format!("+{n}"), r, &st_more);
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some(a) = area {
        if st.settings.pages.devices && ui.button(wid("hdr.devices"), a).clicked {
            st.cmd(Command::SetPage(PageKind::Devices));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_rings_stay_clear_of_the_arrow() {
        let min = ARROW_LEFT_X + ARROW / 2.0 + 8.0;
        for right in [device_rings_right(true), device_rings_right(false)] {
            let bar = device_ring_rects(right, TOP_Y, 2, 3);
            assert_eq!(bar.rings.len(), 2);
            assert_eq!(bar.more.map(|m| m.1), Some(3));
            let left = bar.more.map(|m| m.0.x).unwrap_or(bar.rings[0].x);
            assert!(left >= min, "{left} pisa la flecha ({min})");
            // Con muchos, el "+N" se queda los que no caben.
            let many = device_ring_rects(right, TOP_Y, 9, 0);
            let left = many.more.map(|m| m.0.x).unwrap_or(many.rings[0].x);
            assert!(left >= min, "{left}");
            assert_eq!(many.rings.len() + many.more.map(|m| m.1).unwrap_or(0), 9);
        }
    }

    #[test]
    fn device_rings_sit_left_of_pc_ring() {
        let bar = device_ring_rects(device_rings_right(true), TOP_Y, 2, 0);
        let last = bar.rings.last().unwrap();
        assert_eq!(last.right(), BATTERY_X - crate::activities::RING_D / 2.0 - DEVICE_RING_GAP);
        assert!(bar.more.is_none());
        // Sin batería en el PC, el último ocupa su sitio.
        let bar = device_ring_rects(device_rings_right(false), TOP_Y, 1, 0);
        assert_eq!(bar.rings[0].center().x, BATTERY_X);
    }

    #[test]
    fn the_status_bar_clears_the_video_thumbnail() {
        use notchneik_core::music_layout::{video_layout, VIDEO_TEXT_X};
        let art = video_layout(Rect::new(0.0, 0.0, 420.0, 140.0)).art;
        let more = device_ring_rects(device_rings_right(true), TOP_Y, 2, 3);
        let rings = device_ring_rects(device_rings_right(false), TOP_Y, 1, 0);
        for left in [
            status_left(true, None),
            status_left(true, Some(&more)),
            status_left(false, Some(&rings)),
        ] {
            // Lo de más a la izquierda queda alineado con el título.
            let shift = video_shift(left);
            assert_eq!(left + shift, VIDEO_TEXT_X, "{left}");
            assert!(left + shift >= art.right() + 8.0);
            // Con todo puesto, la fecha y la hora (unos 120 dp en 12 h) no
            // llegan a la flecha.
            assert!(BATTERY_X + 17.0 + shift + 120.0 <= ARROW_RIGHT_X - ARROW / 2.0 - 8.0, "{shift}");
        }
        // Sin anillos la fecha ya queda a la derecha: no se mueve.
        assert_eq!(video_shift(status_left(false, None)), 0.0);
    }

    #[test]
    fn arrows_and_dots_follow_the_body_width() {
        // Página de 420: como siempre.
        assert_eq!(arrow_right_x(420.0), 395.0);
        assert_eq!(dots_x(420.0), 210.0);
        // Modo Letras de 520: la flecha al borde derecho, los puntos centrados.
        assert_eq!(arrow_right_x(520.0), 495.0);
        assert_eq!(dots_x(520.0), 260.0);
    }

    #[test]
    fn status_bar_moves_over_the_left_column_in_lyrics_mode() {
        use notchneik_core::geom::Rect;
        use notchneik_core::music_layout::{layout, LYRICS_SPLIT_X};
        assert_eq!(status_shift(420.0), 0.0);
        // A 520 la barra de estado (batería, fecha, hora) va a la columna de
        // texto: ni encima de la carátula ni pasado el separador.
        let s = status_shift(520.0);
        let l = layout(Rect::new(0.0, 0.0, 520.0, 140.0), true);
        let battery_left = BATTERY_X + s - crate::activities::RING_D / 2.0;
        assert!(
            battery_left >= l.art.right() + 8.0,
            "{battery_left} pisa la carátula ({})",
            l.art.right()
        );
        assert_eq!(battery_left, l.title.x, "alineada con el título");
        // La fecha y la hora ocupan unos 100 dp ("30/10/2026 16:05" a 12 dp).
        let text_end = BATTERY_X + 17.0 + s + 100.0;
        assert!(text_end < LYRICS_SPLIT_X - 8.0, "{text_end}");
    }

    #[test]
    fn music_controls_stay_clear_of_the_tab_bar() {
        use crate::pages::PAGE_H;
        use notchneik_core::geom::Rect;
        use notchneik_core::music_layout::{layout, video_layout};
        for (w, lyrics) in [(420.0, false), (520.0, true)] {
            let body = Rect::new(0.0, 0.0, w, PAGE_H);
            let l = layout(body, lyrics);
            let zone = trigger_zone(body);
            for r in [l.prev, l.play, l.next, l.lyrics_btn, l.volume_btn] {
                let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
                assert!(apart, "{r:?} pisa la zona inferior {zone:?} (letras: {lyrics})");
            }
        }
        let body = Rect::new(0.0, 0.0, 420.0, PAGE_H);
        let (v, zone) = (video_layout(body), trigger_zone(body));
        for r in [v.open_btn, v.lyrics_btn, v.prev, v.back, v.play, v.forward, v.next, v.volume_btn] {
            let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
            assert!(apart, "{r:?} pisa la zona inferior {zone:?} (vídeo)");
        }
    }

    #[test]
    fn every_page_has_its_tab_width() {
        let h = HeaderUi::default();
        assert_eq!(h.tab_w.len(), PageKind::ALL.len());
        for p in PageKind::ALL {
            assert!(p.index() < h.tab_w.len(), "{p:?}");
        }
    }

    #[test]
    fn detached_tab_bar_sits_below_notch_within_canvas() {
        use crate::island::DETACHED_DOCK_ROOM;
        use crate::pages::{PAGE_H, PAGE_W};
        let body = Rect::new(0.0, 0.0, PAGE_W, PAGE_H);
        let widths = [ACTIVE_MAX_W, TAB_ICON_W, TAB_ICON_W, TAB_ICON_W, TAB_ICON_W, TAB_ICON_W, TAB_ICON_W];
        let bar = tab_bar_layout(dots_x(PAGE_W), TAB_BAR_Y, &widths);
        assert_eq!(bar.tabs.len(), PageKind::ALL.len());
        assert!((bar.dock.center().x - dots_x(PAGE_W)).abs() < 1e-3, "centred horizontally");
        assert!(bar.dock.y >= PAGE_H + 6.0, "detached below notch: {:?}", bar.dock);
        assert!(
            bar.dock.bottom() + 25.0 <= PAGE_H + DETACHED_DOCK_ROOM,
            "dock and hover tooltip fit inside canvas: {:?}",
            bar.dock
        );
        assert!(
            bar.dock.x >= 20.0 && bar.dock.right() <= PAGE_W - 20.0,
            "fits within PAGE_W: {:?}",
            bar.dock
        );
        let bridge = dock_hover_zone(body, bar.dock, bar.pin);
        assert!(bridge.y < PAGE_H && bridge.bottom() >= bar.dock.bottom());
        assert!(bridge.x <= bar.dock.x && bridge.right() >= bar.dock.right());
        assert!(bar.pin.x >= bar.dock.right() + PIN_GAP - 1e-3);
        assert!((bar.pin.w - bar.pin.h).abs() < 1e-3);
        assert!(bar.pin.right() <= PAGE_W - 10.0, "pin fits within PAGE_W: {:?}", bar.pin);
        assert!(bridge.right() >= bar.pin.right());
        assert!(bar.divider_x > bar.tabs.last().unwrap().right());
        assert!(bar.gear.x > bar.divider_x);
        assert!(bar.gear.right() <= bar.dock.right() - DOCK_PAD_X + 1e-3);
        let small = tab_bar_layout(dots_x(PAGE_W), TAB_BAR_Y, &[ACTIVE_MIN_W, TAB_ICON_W, TAB_ICON_W]);
        assert_eq!(small.tabs.len(), 3);
        assert!(small.gear.x > small.divider_x);
    }

    #[test]
    fn every_page_has_an_icon() {
        let icons: Vec<Icon> = PageKind::ALL.iter().map(|p| page_icon(*p)).collect();
        for (i, a) in icons.iter().enumerate() {
            assert!(!icons[..i].contains(a), "icon {a:?} used twice");
        }
    }
}
