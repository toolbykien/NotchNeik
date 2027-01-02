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
const LUNAR_SUFFIX: Text = Text::new("Lunar", "Âm lịch");
const HOANG_DAO: Text = Text::new("Auspicious", "Ngày Hoàng Đạo");
const DETAILS_BTN: Text = Text::new("Details", "Chi tiết");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniWidget {
    Weather,
    Telemetry,
    Pomodoro,
    Water,
    Calendar,
    Devices,
}

impl MiniWidget {
    pub const ALL: [MiniWidget; 6] = [
        MiniWidget::Weather,
        MiniWidget::Telemetry,
        MiniWidget::Pomodoro,
        MiniWidget::Water,
        MiniWidget::Calendar,
        MiniWidget::Devices,
    ];

    fn title(self) -> &'static str {
        match self {
            MiniWidget::Weather => WEATHER_TITLE.get(),
            MiniWidget::Telemetry => TELEMETRY_TITLE.get(),
            MiniWidget::Pomodoro => POMO_TITLE.get(),
            MiniWidget::Water => WATER_TITLE.get(),
            MiniWidget::Calendar => CAL_TITLE.get(),
            MiniWidget::Devices => DEV_TITLE.get(),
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
    let len = MiniWidget::ALL.len();

    for (slot, rect) in [(0usize, left_r), (1usize, right_r)] {
        let cur = if slot == 0 {
            &mut st.ui.dashboard.left
        } else {
            &mut st.ui.dashboard.right
        };
        let idx = *cur % len;
        *cur = idx;
        let kind = MiniWidget::ALL[idx];

        ui.c.fill_rrect(rect, 15.0, Color::white(0.065));
        ui.c.stroke_rrect(rect.inset(0.5, 0.5), 14.5, Color::white(0.12), 1.0);
        if !ui.c.look().light {
            ui.c.line(
                Point::new(rect.x + 15.0, rect.y + 1.0),
                Point::new(rect.right() - 15.0, rect.y + 1.0),
                Color::white(0.08),
                1.0,
            );
        }

        // Header mini: icon trong huy hiệu bo góc + tiêu đề + nút < > xoay vòng carousel.
        let (ico, col) = kind.icon();
        let badge = Rect::new(rect.x + 9.0, rect.y + 6.0, 18.0, 18.0);
        ui.c.fill_rrect(badge, 5.5, col.with_alpha(0.16));
        ui.c.stroke_rrect(badge.inset(0.5, 0.5), 5.0, col.with_alpha(0.26), 0.8);
        ui.c.icon(ico, Rect::from_center(badge.center(), 11.0, 11.0), col);
        ui.c.text(
            kind.title(),
            Rect::new(badge.right() + 6.0, rect.y + 6.0, rect.w - 78.0, 18.0),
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

        let inner = Rect::new(rect.x + 10.0, rect.y + 27.0, rect.w - 20.0, (rect.h - 34.0).max(20.0));
        match kind {
            MiniWidget::Weather => draw_weather(ui, st, inner, slot),
            MiniWidget::Telemetry => draw_telemetry(ui, st, inner, slot),
            MiniWidget::Pomodoro => draw_pomodoro(ui, st, inner),
            MiniWidget::Water => draw_water(ui, st, inner),
            MiniWidget::Calendar => draw_calendar(ui, st, inner, slot),
            MiniWidget::Devices => draw_devices(ui, st, inner),
        }

        // Chỉ báo vị trí carousel dạng viên thuốc giống `.h-dot.active` của Music Hub.
        let dot_gap = 4.0;
        let dot_w = 3.5;
        let active_w = 12.0;
        let dot_h = 3.0;
        let total_w = active_w + (len - 1) as f32 * dot_w + (len - 1) as f32 * dot_gap;
        let mut dx = rect.center().x - total_w / 2.0;
        let dy = rect.bottom() - 7.0;
        for i in 0..len {
            let active = i == idx;
            let w = if active { active_w } else { dot_w };
            ui.c.fill_rrect(
                Rect::new(dx, dy, w, dot_h),
                dot_h / 2.0,
                if active { col } else { Color::white(0.24) },
            );
            dx += w + dot_gap;
        }
    }
}

fn draw_weather(ui: &mut Ui, st: &mut AppState, r: Rect, slot: usize) {
    // Đăng ký vùng nhấp của cả thẻ trước, các nút thao tác đăng ký sau để nằm trên cùng.
    let card_resp = ui.interact(wid_n("dash.wx.open", slot as u64), r, CursorKind::Hand);
    let btn_y = if st.weather.is_some() { r.y + 35.0 } else { r.bottom() - 20.0 };
    let refresh_r = Rect::new(r.right() - 18.0, btn_y, 18.0, 18.0);
    let detail_w = 54.0;
    let detail_r = Rect::new(refresh_r.x - detail_w - 4.0, btn_y, detail_w, 18.0);

    let detail_resp = ui.interact(wid_n("dash.wx.detail", slot as u64), detail_r, CursorKind::Hand);
    let detail_bg = if detail_resp.hovered {
        palette::AURORA_SKY.with_alpha(0.28)
    } else {
        palette::AURORA_SKY.with_alpha(0.16)
    };
    ui.c.fill_rrect(detail_r, 9.0, detail_bg);
    ui.c.text(
        &DETAILS_BTN,
        detail_r,
        &TextStyle::new(9.5).weight(Weight::Semibold).color(palette::AURORA_SKY).center(),
    );

    let refresh_clicked = ui
        .icon_button(
            wid_n("dash.wx.refresh", slot as u64),
            refresh_r,
            Icon::Reset,
            palette::TEXT_DIM,
            11.0,
        )
        .clicked;

    let Some(w) = st.weather.as_ref() else {
        ui.c.text(&LOADING, r, &TextStyle::new(11.5).color(palette::TEXT_DIM).center());
        if refresh_clicked {
            st.cmds.push(Command::RefreshWeather);
        } else if detail_resp.clicked || card_resp.clicked {
            st.cmds.push(Command::OpenWeather);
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
        Rect::new(r.x, r.y + 37.0, (detail_r.x - r.x - 6.0).max(40.0), 14.0),
        &TextStyle::new(10.5).color(palette::TEXT_DIM),
    );
    if refresh_clicked {
        st.cmds.push(Command::RefreshWeather);
    } else if detail_resp.clicked || card_resp.clicked {
        st.cmds.push(Command::OpenWeather);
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

fn draw_telemetry(ui: &mut Ui, st: &mut AppState, r: Rect, slot: usize) {
    use notchneik_core::panels::PanelKind;
    let card_resp = ui.interact(wid_n("dash.sys.open", slot as u64), r, CursorKind::Hand);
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
    let net_y = if t.gpu_vram_pct.is_some() { r.y + 41.0 } else { r.y + 32.0 };
    let snd_r = Rect::new(r.right() - 38.0, net_y - 2.0, 17.0, 17.0);
    let net_r = Rect::new(r.right() - 18.0, net_y - 2.0, 17.0, 17.0);
    let snd_clicked = ui
        .icon_button(wid_n("dash.sys.snd", slot as u64), snd_r, Icon::Volume, palette::AURORA_SKY, 11.5)
        .clicked;
    let net_clicked = ui
        .icon_button(wid_n("dash.sys.net", slot as u64), net_r, Icon::Wifi, palette::AURORA_CYAN, 11.5)
        .clicked;
    let net = format!("↓ {}  ↑ {}", fmt_speed(t.net_down_kbps), fmt_speed(t.net_up_kbps));
    ui.c.text(
        &net,
        Rect::new(r.x, net_y, (snd_r.x - r.x - 4.0).max(40.0), 13.0),
        &TextStyle::new(9.5).color(palette::TEXT_DIM).tabular(),
    );
    if snd_clicked {
        st.cmds.push(Command::OpenPanel(PanelKind::Sound));
    } else if net_clicked || card_resp.clicked {
        st.cmds.push(Command::OpenPanel(PanelKind::Network));
    }
}

fn draw_pomodoro(ui: &mut Ui, st: &mut AppState, r: Rect) {
    use crate::commands::ClockCmd;
    use notchneik_core::stopclock::{fmt_elapsed, Choice};

    // Ưu tiên hiển thị bộ đếm đang chạy (Pomodoro → Timer → Stopwatch).
    let mode = if st.pomodoro.is_running() {
        Choice::Focus
    } else if st.clocks.timer.is_running() || st.clocks.timer.rang() {
        Choice::Timer
    } else if st.clocks.watch.is_running() {
        Choice::Stopwatch
    } else {
        st.clocks.chosen
    };

    let (frac, main_txt, sub_txt, col, running) = match mode {
        Choice::Focus => (
            st.pomodoro.progress(st.wall),
            fmt_countdown(st.pomodoro.remaining(st.wall)),
            phase_name(&st.settings.pomodoro, st.pomodoro.phase).to_string(),
            crate::pages::pomodoro::accent(st.pomodoro.phase),
            st.pomodoro.is_running(),
        ),
        Choice::Timer => (
            st.clocks.timer.progress(st.wall),
            fmt_countdown(st.clocks.timer.remaining(st.wall)),
            notchneik_core::tf!("Timer · {} min", "Hẹn giờ · {} phút", st.clocks.timer.minutes()),
            palette::AURORA_VIOLET,
            st.clocks.timer.is_running(),
        ),
        Choice::Stopwatch => {
            let el = st.clocks.watch.elapsed(st.wall);
            if st.clocks.watch.moves(st.wall) {
                ui.request_live_fps(2.0);
            }
            (
                ((el % 60.0) / 60.0) as f32,
                fmt_elapsed(el),
                notchneik_core::t!("Stopwatch", "Bấm giờ").to_string(),
                palette::AURORA_CYAN,
                st.clocks.watch.is_running(),
            )
        }
    };

    let c = Point::new(r.x + 22.0, r.y + 26.0);
    ui.c.ring(c, 18.0, 3.5, frac, palette::TRACK, col);
    ui.c.text(
        &main_txt,
        Rect::new(r.x + 48.0, r.y + 6.0, r.w - 82.0, 22.0),
        &TextStyle::new(18.0).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    ui.c.text(
        &sub_txt,
        Rect::new(r.x + 48.0, r.y + 28.0, r.w - 82.0, 14.0),
        &TextStyle::new(10.5).color(palette::TEXT_DIM),
    );
    let btn = Rect::new(r.right() - 28.0, r.y + 12.0, 26.0, 26.0);
    let ico = if running { Icon::Pause } else { Icon::Play };
    if ui.icon_button(wid("dash.pomo.toggle"), btn, ico, palette::TEXT, 14.0).clicked {
        match mode {
            Choice::Focus => st.cmds.push(Command::Pomodoro(PomodoroCmd::Toggle)),
            Choice::Timer => st.cmds.push(Command::Clock(ClockCmd::ToggleTimer)),
            Choice::Stopwatch => st.cmds.push(Command::Clock(ClockCmd::ToggleWatch)),
        }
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
    if st.settings.lunar_dashboard {
        let l = lunar::solar_to_lunar(today);
        let ltxt = if lunar::is_hoang_dao(today, l) {
            format!("{} {LUNAR_SUFFIX} · {HOANG_DAO}", lunar::format_short(l))
        } else {
            format!("{} {LUNAR_SUFFIX}", lunar::format_short(l))
        };
        ui.c.text(
            &ltxt,
            Rect::new(r.x, r.y + 27.0, r.w, 14.0),
            &TextStyle::new(11.0).color(palette::AURORA_CYAN),
        );
    }
    let line_y = if st.settings.lunar_dashboard { r.y + 41.0 } else { r.y + 30.0 };
    let (_, cal_events) = crate::services::calendars::snapshot();
    let now_min = u16::from(st.local.hour) * 60 + u16::from(st.local.minute);
    if let Some(ev) = crate::services::calendars::upcoming_for_dashboard(&cal_events, today, now_min) {
        let prefix = if ev.day == today {
            ev.time
                .map(notchneik_core::todo::fmt_time)
                .unwrap_or_else(|| notchneik_core::t!("Today", "Hôm nay").to_string())
        } else {
            match ev.time {
                Some(m) => notchneik_core::tf!("Tmr {}", "Mai {}", notchneik_core::todo::fmt_time(m)),
                None => notchneik_core::t!("Tomorrow", "Ngày mai").to_string(),
            }
        };
        let ev_line = format!("{prefix} · {}", ev.title);
        ui.c.text(
            &ev_line,
            Rect::new(r.x, line_y, r.w, 13.0),
            &TextStyle::new(10.0).weight(Weight::Medium).color(palette::AURORA_SKY),
        );
    } else {
        let (done, total) = st.store.todo.counter(today);
        let tasks = notchneik_core::tf!("{done}/{total} tasks completed", "{done}/{total} công việc đã hoàn thành");
        ui.c.text(
            &tasks,
            Rect::new(r.x, line_y, r.w, 13.0),
            &TextStyle::new(10.0).color(palette::TEXT_DIM),
        );
    }
    if resp.clicked {
        st.cmds.push(Command::OpenPlanner(None));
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
        assert_eq!(MiniWidget::ALL.len(), 6);
        assert_eq!(cycle_index(0, -1, 6), 5);
        assert_eq!(cycle_index(5, 1, 6), 0);
        assert_eq!(cycle_index(2, 1, 6), 3);
        assert_eq!(cycle_index(0, 1, 0), 0);
    }
}
