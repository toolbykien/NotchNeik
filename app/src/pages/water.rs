//! La página Agua (sección 5.6 del diseño): litros de hoy, objetivo y
//! porcentaje con su barra, Drink (siempre activo, D50), el interruptor de
//! recordatorios y el gráfico de lo bebido por hora. Sin botón Settings
//! hasta que exista la ventana de ajustes (D49).

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, PillStyle, Ui};
use notchneik_core::geom::{palette, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::water::{by_hour, fmt_liters, percent, today_ml};

// Textos de la interfaz (en español, D111).
const DRINK: Text = Text::new("Beber", "Drink", "Uống");
// "Avisos" y no "Recordatorios", que no cabe en los 56 dp del rótulo; en la
// ventana de ajustes, con sitio, sí se llama así (D111).
const REMINDERS: Text = Text::new("Avisos", "Reminders", "Nhắc nhở");

/// Litros de hoy, objetivo y porcentaje, barra.
const AMOUNT: (f32, f32, f32, f32) = (48.0, 44.0, 150.0, 26.0);
const AMOUNT_SIZE: f32 = 22.0;
const GOAL: (f32, f32, f32, f32) = (48.0, 70.0, 150.0, 14.0);
const GOAL_SIZE: f32 = 11.5;
const BAR: (f32, f32, f32, f32) = (48.0, 88.0, 150.0, 4.0);
/// Drink, botón de restar (−), etiqueta del interruptor e interruptor.
const DRINK_PILL: (f32, f32, f32, f32) = (48.0, 100.0, 68.0, 22.0);
const UNDRINK_PILL: (f32, f32, f32, f32) = (120.0, 100.0, 24.0, 22.0);
const REMINDERS_LABEL: (f32, f32, f32, f32) = (146.0, 100.0, 44.0, 22.0);
const SMALL_SIZE: f32 = 9.5;
const SWITCH: (f32, f32, f32, f32) = (194.0, 103.0, 30.0, 16.0);
/// Gráfico por horas: área, ancho de barra, marcas de hora debajo.
const CHART: (f32, f32, f32, f32) = (236.0, 46.0, 140.0, 62.0);
const CHART_BAR_W: f32 = 4.0;
const CHART_LABEL_Y: f32 = 118.0;
const CHART_LABEL_HOURS: [usize; 4] = [0, 6, 12, 18];
/// Opacidad de las horas que no son la actual.
const PAST_ALPHA: f32 = 0.45;

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let cfg = &st.settings.water;
    let today = &st.local;
    let ml = today_ml(&st.store.water, today);
    let pct = percent(ml, cfg.goal_ml);

    ui.c.text(&fmt_liters(ml), at(AMOUNT), &TextStyle::new(AMOUNT_SIZE).weight(Weight::Bold));
    let liters = fmt_liters(cfg.goal_ml);
    let goal = notchneik_core::tf!("de {liters} · {pct} %", "of {liters} · {pct}%", "/ {liters} · {pct}%");
    ui.c.text(&goal, at(GOAL), &TextStyle::new(GOAL_SIZE).color(palette::TEXT_DIM));
    let bar = at(BAR);
    ui.c.fill_rrect(bar, bar.h / 2.0, palette::TRACK);
    if pct > 0 {
        let fill = Rect::new(bar.x, bar.y, (bar.w * pct as f32 / 100.0).max(bar.h), bar.h);
        ui.c.fill_rrect_gradient(fill, bar.h / 2.0, palette::AURORA_CYAN, palette::WATER, true);
    }

    let mut cmds = Vec::new();
    let drink = ui.pill(
        wid("water.drink"),
        at(DRINK_PILL),
        &DRINK,
        Some(Icon::Drop),
        PillStyle::Primary(palette::WATER),
    );
    if drink.clicked {
        cmds.push(Command::Drink);
    }
    let undrink_style = if ml > 0 { PillStyle::Utility } else { PillStyle::Disabled };
    if ui
        .pill(wid("water.undrink"), at(UNDRINK_PILL), "", Some(Icon::Minus), undrink_style)
        .clicked
        && ml > 0
    {
        cmds.push(Command::Undrink);
    }
    let small = TextStyle::new(SMALL_SIZE).color(palette::TEXT_DIM);
    ui.c.text(&REMINDERS, at(REMINDERS_LABEL), &small.right());
    if ui.switch(wid("water.reminders"), at(SWITCH), cfg.reminders, palette::WATER) {
        cmds.push(Command::SetWaterReminders(!cfg.reminders));
    }

    // Gráfico: la altura de cada hora frente a la más alta (o dos tragos,
    // para que uno solo no llene la barra).
    let hours = by_hour(&st.store.water, today);
    let chart = at(CHART);
    let slot = chart.w / 24.0;
    let scale = hours.iter().copied().max().unwrap_or(0).max(2 * cfg.sip_ml).max(1) as f32;
    let now_hour = today.hour as usize;
    for (h, &v) in hours.iter().enumerate() {
        let x = chart.x + h as f32 * slot + (slot - CHART_BAR_W) / 2.0;
        if v == 0 {
            let stub = Rect::new(x, chart.bottom() - 2.0, CHART_BAR_W, 2.0);
            ui.c.fill_rrect(stub, 1.0, palette::TRACK);
            continue;
        }
        let bh = (v as f32 / scale * chart.h).max(2.0);
        let color = if h == now_hour {
            ui.c.fill_circle_glow(
                notchneik_core::geom::Point::new(x + CHART_BAR_W / 2.0, chart.bottom() - bh / 2.0),
                10.0,
                palette::AURORA_CYAN.with_alpha(0.28),
            );
            palette::AURORA_CYAN
        } else {
            palette::WATER.with_alpha(PAST_ALPHA)
        };
        ui.c.fill_rrect(Rect::new(x, chart.bottom() - bh, CHART_BAR_W, bh), CHART_BAR_W / 2.0, color);
    }
    for h in CHART_LABEL_HOURS {
        let cx = chart.x + (h as f32 + 0.5) * slot;
        let r = Rect::new(cx - 10.0, body.y + CHART_LABEL_Y - 6.0, 20.0, 12.0);
        ui.c.text(&h.to_string(), r, &small.center());
    }
    st.cmds.extend(cmds);
}
