//! Trang Nước (mục 5.6 của bản thiết kế): số lít hôm nay, mục tiêu và
//! phần trăm kèm thanh tiến trình, Drink (luôn bật, D50), công tắc
//! nhắc nhở và biểu đồ lượng nước uống theo giờ. Chưa có nút Settings
//! cho tới khi có cửa sổ cài đặt (D49).

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, PillStyle, Ui};
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::water::{by_hour, fmt_liters, percent, today_ml};

// Chuỗi văn bản giao diện (tiếng Tây Ban Nha, D111).
const DRINK: Text = Text::new("Drink", "Uống");
// Dùng "Avisos" chứ không dùng "Recordatorios" vì không vừa 56 dp của nhãn; trong
// cửa sổ cài đặt có đủ chỗ thì vẫn gọi đầy đủ như vậy (D111).
const REMINDERS: Text = Text::new("Reminders", "Nhắc nhở");

/// Số lít hôm nay, mục tiêu và phần trăm, thanh tiến trình (cột trái: x = 28..232).
const AMOUNT: (f32, f32, f32, f32) = (28.0, 44.0, 204.0, 30.0);
const AMOUNT_SIZE: f32 = 26.0;
const GOAL: (f32, f32, f32, f32) = (28.0, 76.0, 204.0, 16.0);
const GOAL_SIZE: f32 = 12.0;
const BAR: (f32, f32, f32, f32) = (28.0, 96.0, 204.0, 5.0);
/// Drink, nút trừ (−), nhãn công tắc và công tắc.
const DRINK_PILL: (f32, f32, f32, f32) = (28.0, 112.0, 76.0, 24.0);
const UNDRINK_PILL: (f32, f32, f32, f32) = (110.0, 112.0, 26.0, 24.0);
const REMINDERS_LABEL: (f32, f32, f32, f32) = (140.0, 112.0, 56.0, 24.0);
const SMALL_SIZE: f32 = 10.5;
const SWITCH: (f32, f32, f32, f32) = (202.0, 116.0, 30.0, 16.0);
/// Biểu đồ theo giờ (cột phải: x = 252..432, thẻ nền nhẹ).
const CHART_CARD: (f32, f32, f32, f32) = (252.0, 44.0, 180.0, 92.0);
const CHART: (f32, f32, f32, f32) = (260.0, 52.0, 164.0, 66.0);
const CHART_BAR_W: f32 = 4.5;
const CHART_LABEL_Y: f32 = 127.0;
const CHART_LABEL_SIZE: f32 = 9.5;
const CHART_LABEL_HOURS: [usize; 4] = [0, 6, 12, 18];
/// Độ mờ của các giờ không phải giờ hiện tại.
const PAST_ALPHA: f32 = 0.45;

/// Vẽ trang lên `body` và xử lý đầu vào của nó.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let cfg = &st.settings.water;
    let today = &st.local;
    let ml = today_ml(&st.store.water, today);
    let pct = percent(ml, cfg.goal_ml);

    ui.c.text(&fmt_liters(ml), at(AMOUNT), &TextStyle::new(AMOUNT_SIZE).weight(Weight::Bold));
    let liters = fmt_liters(cfg.goal_ml);
    let goal = notchneik_core::tf!("of {liters} · {pct}%", "/ {liters} · {pct}%");
    ui.c.text(&goal, at(GOAL), &TextStyle::new(GOAL_SIZE).color(palette::TEXT_DIM));
    let bar = at(BAR);
    ui.c.fill_rrect(bar, bar.h / 2.0, palette::TRACK);
    if pct > 0 {
        let fill = Rect::new(bar.x, bar.y, (bar.w * pct as f32 / 100.0).max(bar.h), bar.h);
        ui.c.fill_rrect_gradient(fill, bar.h / 2.0, palette::AURORA_CYAN, palette::AURORA_SKY, true);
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

    // Biểu đồ: chiều cao từng giờ so với giờ cao nhất (hoặc hai ngụm,
    // để chỉ một ngụm không làm đầy cột).
    let card = at(CHART_CARD);
    ui.c.fill_rrect(card, 12.0, Color::white(0.055));
    ui.c.stroke_rrect(card.inset(0.5, 0.5), 11.5, Color::white(0.11), 1.0);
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
                Point::new(x + CHART_BAR_W / 2.0, chart.bottom() - bh / 2.0),
                10.0,
                palette::AURORA_CYAN.with_alpha(0.28),
            );
            palette::AURORA_CYAN
        } else {
            palette::WATER.with_alpha(PAST_ALPHA)
        };
        ui.c.fill_rrect(Rect::new(x, chart.bottom() - bh, CHART_BAR_W, bh), CHART_BAR_W / 2.0, color);
    }
    let tick_style = TextStyle::new(CHART_LABEL_SIZE).color(palette::TEXT_DIM).center();
    for h in CHART_LABEL_HOURS {
        let cx = chart.x + (h as f32 + 0.5) * slot;
        let r = Rect::new(cx - 10.0, body.y + CHART_LABEL_Y - 6.0, 20.0, 12.0);
        ui.c.text(&h.to_string(), r, &tick_style);
    }
    st.cmds.extend(cmds);
}
