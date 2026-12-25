//! Trang Dashboard dạng lưới 2 cột Carousel: mỗi ô xoay vòng độc lập qua
//! 6 mini-widget (Thời tiết, Telemetry, Pomodoro, Uống nước, Lịch & Âm lịch,
//! Thiết bị) bằng con lăn chuột hoặc nút mũi tên nhỏ.

use crate::commands::{Command, PomodoroCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, Ui};
use notchneik_core::datetime::{fmt_countdown, Date};
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::lunar;
use notchneik_core::pomodoro::phase_name;
use notchneik_core::telemetry::fmt_speed;
use notchneik_core::water::{fmt_liters, today_ml};
use notchneik_core::weather;

const WEATHER_TITLE: Text = Text::new("Weather", "Thời tiết");
const TELEMETRY_TITLE: Text = Text::new("System", "Hệ thống");
const POMO_TITLE: Text = Text::new("Pomodoro", "Pomodoro");
const WATER_TITLE: Text = Text::new("Water", "Nước");
const CAL_TITLE: Text = Text::new("Calendar", "Lịch");
const DEV_TITLE: Text = Text::new("Devices", "Thiết bị");
const LOADING: Text = Text::new("Loading…", "Đang tải…");
const NO_DEVICES: Text = Text::new("No wireless devices", "Không có thiết bị");
const LUNAR_SUFFIX: Text = Text::new("Lunar", "ÂL");
const DISCORD_TITLE: Text = Text::new("Discord", "Discord");
const DC_SPEAKING: Text = Text::new("Speaking", "Đang nói");
const DC_IN_VOICE: Text = Text::new("In voice", "Đang trong kênh thoại");
const DC_RUNNING: Text = Text::new("Running", "Đang chạy");
const DC_IDLE: Text = Text::new("Not in voice", "Chưa vào kênh thoại");
const DC_MUTE: Text = Text::new("Mute", "Tắt mic");
const DC_UNMUTE: Text = Text::new("Muted", "Đã tắt mic");
const DC_DEAF: Text = Text::new("Deafen", "Tắt tai");
const DC_DEAFED: Text = Text::new("Deafened", "Đã tắt tai");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniWidget {
    Weather,
    Telemetry,
    Pomodoro,
    Water,
    Calendar,
    Devices,
    Discord,
}

impl MiniWidget {
    pub const ALL: [MiniWidget; 7] = [
        MiniWidget::Weather,
        MiniWidget::Telemetry,
        MiniWidget::Pomodoro,
        MiniWidget::Water,
        MiniWidget::Calendar,
        MiniWidget::Devices,
        MiniWidget::Discord,
    ];

    fn title(self) -> &'static str {
        match self {
            MiniWidget::Weather => WEATHER_TITLE.get(),
            MiniWidget::Telemetry => TELEMETRY_TITLE.get(),
            MiniWidget::Pomodoro => POMO_TITLE.get(),
            MiniWidget::Water => WATER_TITLE.get(),
            MiniWidget::Calendar => CAL_TITLE.get(),
            MiniWidget::Devices => DEV_TITLE.get(),
            MiniWidget::Discord => DISCORD_TITLE.get(),
        }
    }

    fn icon(self) -> (Icon, Color) {
        match self {
            MiniWidget::Weather => (Icon::Cloud, palette::AURORA_SKY),
            MiniWidget::Telemetry => (Icon::Activity, palette::AURORA_CYAN),
            MiniWidget::Pomodoro => (Icon::Timer, Color::hex(0xFF7A59)),
            MiniWidget::Water => (Icon::Drop, palette::WATER),
            MiniWidget::Calendar => (Icon::Calendar, palette::AURORA_VIOLET),
            MiniWidget::Devices => (Icon::Battery, palette::GREEN),
            MiniWidget::Discord => (Icon::Mic, Color::hex(0x5865F2)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DashboardUi {
    pub left: usize,
    pub right: usize,
}

impl Default for DashboardUi {
    fn default() -> Self {
        Self { left: 0, right: 1 }
    }
}

/// Xoay vòng chỉ số carousel trong `[0, len)`.
pub fn cycle_index(idx: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    ((idx as isize + delta).rem_euclid(len as isize)) as usize
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let pad_x = 16.0;
    let gap = 10.0;
    let top = body.y + 38.0;
    let h = (body.bottom() - 8.0 - top).max(76.0);
    let card_w = (body.w - pad_x * 2.0 - gap) / 2.0;
    let left_r = Rect::new(body.x + pad_x, top, card_w, h);
    let right_r = Rect::new(left_r.right() + gap, top, card_w, h);

    for (slot, rect) in [(0usize, left_r), (1usize, right_r)] {
        let len = MiniWidget::ALL.len();
        let idx = if slot == 0 { st.ui.dashboard.left } else { st.ui.dashboard.right } % len;
        let kind = MiniWidget::ALL[idx];

        ui.c.fill_rrect(rect, 14.0, palette::SURFACE);
        ui.c.stroke_rrect(rect.inset(0.5, 0.5), 13.5, Color::white(0.10), 1.0);

        // Header mini: icon + tiêu đề + nút < > xoay vòng carousel.
        let (ico, col) = kind.icon();
        ui.c.icon(ico, Rect::new(rect.x + 10.0, rect.y + 9.0, 12.0, 12.0), col);
        ui.c.text(
            kind.title(),
            Rect::new(rect.x + 26.0, rect.y + 6.0, rect.w - 72.0, 18.0),
            &TextStyle::new(11.0).weight(Weight::Semibold).color(palette::TEXT_DIM),
        );
        let prev_r = Rect::new(rect.right() - 40.0, rect.y + 6.0, 16.0, 16.0);
        let next_r = Rect::new(rect.right() - 22.0, rect.y + 6.0, 16.0, 16.0);
        if ui
            .icon_button(wid_n("dash.prev", slot as u64), prev_r, Icon::ChevronLeft, palette::TEXT_DIM, 11.0)
            .clicked
        {
            let cur = if slot == 0 {
                &mut st.ui.dashboard.left
            } else {
                &mut st.ui.dashboard.right
            };
            *cur = cycle_index(*cur, -1, len);
        }
        if ui
            .icon_button(wid_n("dash.next", slot as u64), next_r, Icon::ChevronRight, palette::TEXT_DIM, 11.0)
            .clicked
        {
            let cur = if slot == 0 {
                &mut st.ui.dashboard.left
            } else {
                &mut st.ui.dashboard.right
            };
            *cur = cycle_index(*cur, 1, len);
        }

        let inner = Rect::new(rect.x + 10.0, rect.y + 26.0, rect.w - 20.0, (rect.h - 32.0).max(20.0));
        match kind {
            MiniWidget::Weather => draw_weather(ui, st, inner, slot),
            MiniWidget::Telemetry => draw_telemetry(ui, st, inner),
            MiniWidget::Pomodoro => draw_pomodoro(ui, st, inner),
            MiniWidget::Water => draw_water(ui, st, inner),
            MiniWidget::Calendar => draw_calendar(ui, st, inner, slot),
            MiniWidget::Devices => draw_devices(ui, st, inner),
            MiniWidget::Discord => draw_discord(ui, st, inner, slot),
        }

        // Chấm chỉ báo vị trí carousel ở mép dưới thẻ.
        let dot_gap = 6.0;
        let total_w = (len - 1) as f32 * dot_gap;
        let dx0 = rect.center().x - total_w / 2.0;
        let dy = rect.bottom() - 6.0;
        for i in 0..len {
            let active = i == idx;
            ui.c.fill_circle(
                Point::new(dx0 + i as f32 * dot_gap, dy),
                if active { 2.0 } else { 1.3 },
                if active { col } else { Color::white(0.22) },
            );
        }
    }
}

fn draw_weather(ui: &mut Ui, st: &mut AppState, r: Rect, slot: usize) {
    let Some(w) = st.weather.as_ref() else {
        ui.c.text(&LOADING, r, &TextStyle::new(11.5).color(palette::TEXT_DIM).center());
        let refresh_r = Rect::new(r.right() - 18.0, r.bottom() - 20.0, 18.0, 18.0);
        if ui
            .icon_button(
                wid_n("dash.wx.refresh", slot as u64),
                refresh_r,
                Icon::Reset,
                palette::TEXT_DIM,
                11.0,
            )
            .clicked
        {
            st.cmds.push(Command::RefreshWeather);
        }
        return;
    };
    let temp = format!("{:.0}°", w.temp_c);
    ui.c.text(
        &temp,
        Rect::new(r.x, r.y + 2.0, 68.0, 32.0),
        &TextStyle::new(26.0).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    let cond = weather::condition_label(w.code);
    ui.c.text(
        cond,
        Rect::new(r.x + 68.0, r.y + 4.0, (r.w - 68.0).max(20.0), 16.0),
        &TextStyle::new(11.0).weight(Weight::Semibold).color(palette::AURORA_SKY),
    );
    let hl = match (w.high_c, w.low_c) {
        (Some(hi), Some(lo)) => format!("H:{hi:.0}°  L:{lo:.0}°"),
        _ => String::new(),
    };
    if !hl.is_empty() {
        ui.c.text(
            &hl,
            Rect::new(r.x + 68.0, r.y + 20.0, (r.w - 68.0).max(20.0), 14.0),
            &TextStyle::new(10.0).color(palette::TEXT_DIM).tabular(),
        );
    }
    let city = if w.city.is_empty() { "—" } else { &w.city };
    ui.c.text(
        city,
        Rect::new(r.x, r.y + 38.0, r.w - 22.0, 14.0),
        &TextStyle::new(10.5).color(palette::TEXT_DIM),
    );
    let refresh_r = Rect::new(r.right() - 18.0, r.y + 35.0, 18.0, 18.0);
    if ui
        .icon_button(
            wid_n("dash.wx.refresh", slot as u64),
            refresh_r,
            Icon::Reset,
            palette::TEXT_DIM,
            11.0,
        )
        .clicked
    {
        st.cmds.push(Command::RefreshWeather);
    }
}

fn draw_bar_row(ui: &mut Ui, label: &str, pct: f32, val: &str, row_r: Rect, col: Color) {
    let (x, y, w) = (row_r.x, row_r.y, row_r.w);
    ui.c.text(label, Rect::new(x, y, 30.0, 12.0), &TextStyle::new(9.5).color(palette::TEXT_DIM));
    let bar = Rect::new(x + 32.0, y + 3.5, (w - 78.0).max(30.0), 4.5);
    ui.c.fill_rrect(bar, 2.2, palette::TRACK);
    let fill_w = bar.w * (pct / 100.0).clamp(0.0, 1.0);
    if fill_w > 0.5 {
        ui.c.fill_rrect(Rect::new(bar.x, bar.y, fill_w.max(4.0), bar.h), 2.2, col);
    }
    ui.c.text(
        val,
        Rect::new(x + w - 44.0, y, 44.0, 12.0),
        &TextStyle::new(9.5).weight(Weight::Semibold).right().tabular().color(palette::TEXT),
    );
}

fn draw_telemetry(ui: &mut Ui, st: &AppState, r: Rect) {
    let t = &st.telemetry;
    draw_bar_row(
        ui,
        "CPU",
        t.cpu_pct,
        &format!("{:.0}%", t.cpu_pct),
        Rect::new(r.x, r.y, r.w, 12.0),
        palette::AURORA_CYAN,
    );
    draw_bar_row(
        ui,
        "RAM",
        t.ram_pct,
        &format!("{:.0}%", t.ram_pct),
        Rect::new(r.x, r.y + 14.0, r.w, 12.0),
        palette::AURORA_VIOLET,
    );
    if let Some(vram) = t.gpu_vram_pct {
        draw_bar_row(
            ui,
            "GPU",
            vram,
            &format!("{vram:.0}%"),
            Rect::new(r.x, r.y + 28.0, r.w, 12.0),
            palette::ORANGE,
        );
    }
    let net_y = if t.gpu_vram_pct.is_some() { r.y + 42.0 } else { r.y + 30.0 };
    let net = format!("↓ {}   ↑ {}", fmt_speed(t.net_down_kbps), fmt_speed(t.net_up_kbps));
    ui.c.text(
        &net,
        Rect::new(r.x, net_y, r.w, 13.0),
        &TextStyle::new(9.5).color(palette::TEXT_DIM).tabular(),
    );
}

fn draw_pomodoro(ui: &mut Ui, st: &mut AppState, r: Rect) {
    let rem = st.pomodoro.remaining(st.wall);
    let frac = st.pomodoro.progress(st.wall);
    let c = Point::new(r.x + 22.0, r.y + 26.0);
    ui.c.ring(c, 18.0, 3.5, frac, palette::TRACK, Color::hex(0xFF7A59));
    ui.c.text(
        &fmt_countdown(rem),
        Rect::new(r.x + 48.0, r.y + 6.0, r.w - 82.0, 22.0),
        &TextStyle::new(18.0).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    let label = phase_name(&st.settings.pomodoro, st.pomodoro.phase);
    ui.c.text(
        label,
        Rect::new(r.x + 48.0, r.y + 28.0, r.w - 82.0, 14.0),
        &TextStyle::new(10.5).color(palette::TEXT_DIM),
    );
    let btn = Rect::new(r.right() - 28.0, r.y + 12.0, 26.0, 26.0);
    let ico = if st.pomodoro.is_running() { Icon::Pause } else { Icon::Play };
    if ui.icon_button(wid("dash.pomo.toggle"), btn, ico, palette::TEXT, 14.0).clicked {
        st.cmds.push(Command::Pomodoro(PomodoroCmd::Toggle));
    }
}

fn draw_water(ui: &mut Ui, st: &mut AppState, r: Rect) {
    let cur = today_ml(&st.store.water, &st.local);
    let goal = st.settings.water.goal_ml.max(1);
    let frac = (cur as f32 / goal as f32).clamp(0.0, 1.0);
    let main = format!("{} / {}", fmt_liters(cur), fmt_liters(goal));
    ui.c.text(
        &main,
        Rect::new(r.x, r.y + 6.0, r.w - 34.0, 22.0),
        &TextStyle::new(16.0).weight(Weight::Bold).tabular().color(palette::WATER),
    );
    let bar = Rect::new(r.x, r.y + 34.0, r.w - 36.0, 6.0);
    ui.c.fill_rrect(bar, 3.0, palette::TRACK);
    if frac > 0.0 {
        ui.c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * frac).max(6.0), bar.h), 3.0, palette::WATER);
    }
    let add = Rect::new(r.right() - 26.0, r.y + 14.0, 24.0, 24.0);
    if ui.icon_button(wid("dash.water.add"), add, Icon::Plus, palette::WATER, 14.0).clicked {
        st.cmds.push(Command::Drink);
    }
}

fn draw_calendar(ui: &mut Ui, st: &mut AppState, r: Rect, slot: usize) {
    let today = Date {
        year: st.local.year,
        month: st.local.month,
        day: st.local.day,
    };
    let resp = ui.interact(wid_n("dash.cal.open", slot as u64), r, CursorKind::Hand);
    let solar = format!("{:02}/{:02}/{}", today.day, today.month, today.year);
    ui.c.text(
        &solar,
        Rect::new(r.x, r.y + 4.0, r.w, 22.0),
        &TextStyle::new(18.0).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    if st.settings.show_lunar {
        let l = lunar::solar_to_lunar(today);
        let ltxt = format!("{} {LUNAR_SUFFIX}", lunar::format_short(l));
        ui.c.text(
            &ltxt,
            Rect::new(r.x, r.y + 27.0, r.w, 14.0),
            &TextStyle::new(11.0).color(palette::AURORA_CYAN),
        );
    }
    let count = st.store.todo.day_view(today, today).len();
    let tasks = notchneik_core::tf!("{count} task(s) today", "{count} việc hôm nay");
    ui.c.text(
        &tasks,
        Rect::new(r.x, r.y + 41.0, r.w, 13.0),
        &TextStyle::new(10.0).color(palette::TEXT_DIM),
    );
    if resp.clicked {
        st.cmds.push(Command::OpenPlanner(None));
    }
}

fn draw_discord(ui: &mut Ui, st: &mut AppState, r: Rect, slot: usize) {
    use crate::ui::PillStyle;
    let d = st.discord;
    let (dot_col, status) = if d.in_voice && d.speaking && !d.muted && !d.deafened {
        (palette::GREEN, DC_SPEAKING.get())
    } else if d.in_voice {
        (Color::hex(0x5865F2), DC_IN_VOICE.get())
    } else if d.running {
        (palette::AURORA_CYAN, DC_RUNNING.get())
    } else {
        (palette::TEXT_FAINT, DC_IDLE.get())
    };
    let dot_c = Point::new(r.x + 5.0, r.y + 10.0);
    if d.in_voice && d.speaking && !d.muted && !d.deafened {
        ui.c.fill_circle_glow(dot_c, 7.0, dot_col.with_alpha(0.32));
        ui.request_live_fps(12.0);
    }
    ui.c.fill_circle(dot_c, 3.2, dot_col);
    ui.c.text(
        status,
        Rect::new(r.x + 14.0, r.y + 1.0, (r.w - 14.0).max(20.0), 18.0),
        &TextStyle::new(11.0).weight(Weight::Semibold).color(palette::TEXT),
    );
    let gap = 6.0;
    let btn_w = (r.w - gap) / 2.0;
    let btn_y = r.y + 26.0;
    let mute_r = Rect::new(r.x, btn_y, btn_w, 22.0);
    let deaf_r = Rect::new(mute_r.right() + gap, btn_y, btn_w, 22.0);
    let mute_style = if d.muted {
        PillStyle::Primary(palette::RED)
    } else {
        PillStyle::Neutral
    };
    let deaf_style = if d.deafened {
        PillStyle::Primary(palette::RED)
    } else {
        PillStyle::Neutral
    };
    let mute_ico = if d.muted { Icon::MicOff } else { Icon::Mic };
    let deaf_ico = if d.deafened { Icon::HeadphoneOff } else { Icon::Headphones };
    let mute_lbl = if d.muted { DC_UNMUTE.get() } else { DC_MUTE.get() };
    let deaf_lbl = if d.deafened { DC_DEAFED.get() } else { DC_DEAF.get() };
    if ui
        .pill(wid_n("dash.dc.mute", slot as u64), mute_r, mute_lbl, Some(mute_ico), mute_style)
        .clicked
    {
        st.cmds.push(Command::DiscordToggleMute);
    }
    if ui
        .pill(wid_n("dash.dc.deaf", slot as u64), deaf_r, deaf_lbl, Some(deaf_ico), deaf_style)
        .clicked
    {
        st.cmds.push(Command::DiscordToggleDeafen);
    }
}

fn draw_devices(ui: &mut Ui, st: &AppState, r: Rect) {
    let mut y = r.y + 2.0;
    if let Some(pct) = st.power.percent.filter(|_| st.power.has_battery) {
        draw_bar_row(
            ui,
            "PC",
            pct as f32,
            &format!("{pct}%"),
            Rect::new(r.x, y, r.w, 12.0),
            palette::GREEN,
        );
        y += 16.0;
    }
    let list = st.devices.visible(&st.settings.devices.hidden);
    if list.is_empty() && !st.power.has_battery {
        ui.c.text(&NO_DEVICES, r, &TextStyle::new(10.5).color(palette::TEXT_DIM).center());
        return;
    }
    for d in list.into_iter().take(2) {
        if let Some(b) = d.battery {
            let short = d.name.chars().take(6).collect::<String>();
            let col = if b.percent <= st.settings.devices.low_threshold {
                palette::RED
            } else {
                palette::GREEN
            };
            draw_bar_row(
                ui,
                &short,
                b.percent as f32,
                &format!("{}%", b.percent),
                Rect::new(r.x, y, r.w, 12.0),
                col,
            );
            y += 16.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carousel_wraps_both_ways() {
        assert_eq!(cycle_index(0, -1, 7), 6);
        assert_eq!(cycle_index(6, 1, 7), 0);
        assert_eq!(cycle_index(2, 1, 7), 3);
        assert_eq!(cycle_index(0, 1, 0), 0);
    }
}
