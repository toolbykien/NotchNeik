//! Trang Bộ hẹn giờ đa năng (mở rộng từ Pomodoro, mục 5.6 bản thiết kế):
//! tích hợp 3 chế độ trên cùng một trang 460×156 dp:
//! 1. **Tập trung (Pomodoro)**: chu kỳ tập trung / nghỉ ngắn / nghỉ dài.
//! 2. **Hẹn giờ (Timer 1–180 phút)**: đếm ngược tự do, cuộn chuột chọn phút, dải chọn nhanh & báo lại +1 phút.
//! 3. **Bấm giờ (Stopwatch)**: bấm giờ độ chính xác 1/10 giây.
//!
//! Cả ba chế độ có thể chạy độc lập và hiển thị đếm song song trên thanh Notch đóng.

use crate::commands::{ClockCmd, Command, PomodoroCmd};
use crate::gfx::{Align, TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui};
use notchneik_core::datetime::fmt_countdown;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::pomodoro::{Phase, RunState};
use notchneik_core::spring::Spring;
use notchneik_core::stopclock::{fmt_elapsed, fmt_tenth, Choice, PRESETS};

const OF: Text = Text::new("of", "trên");
const TAB_FOCUS: Text = Text::new("Focus", "Tập trung");
const TAB_TIMER: Text = Text::new("Timer", "Hẹn giờ");
const TAB_WATCH: Text = Text::new("Stopwatch", "Bấm giờ");
const UNIT_MIN: Text = Text::new("min", "phút");
const TIMER_HINT: Text = Text::new("Scroll or pick minutes", "Cuộn chuột hoặc chọn số phút");
const TIMER_RUNNING: Text = Text::new("Counting down", "Đang đếm ngược");
const TIMER_PAUSED: Text = Text::new("Paused", "Đang tạm dừng");
const TIMER_RANG: Text = Text::new("Time's up!", "Đã hết giờ!");
const WATCH_READY: Text = Text::new("Ready to measure", "Sẵn sàng bấm giờ");
const WATCH_RUNNING: Text = Text::new("Stopwatch running", "Đang bấm giờ");
const OK_TEXT: Text = Text::new("OK", "Đặt lại");

/// Thanh chuyển 3 chế độ nằm ngay dưới thanh trạng thái.
const TAB_Y: f32 = 34.0;
const TAB_W: f32 = 46.0;
const TAB_H: f32 = 20.0;
const TAB_ICON: f32 = 13.0;
const PAGE_CENTER: f32 = super::PAGE_W / 2.0;

/// Vòng tròn tiến trình: tâm, bán kính và độ dày.
const RING_C: (f32, f32) = (84.0, 84.0);
const RING_R: f32 = 25.5;
const RING_W: f32 = 5.0;
const PHASE_ICON: f32 = 18.0;

/// Đếm ngược / bấm giờ và nhãn phụ bên cạnh vòng tròn.
const COUNT: (f32, f32, f32, f32) = (128.0, 58.0, 166.0, 32.0);
const COUNT_SIZE: f32 = 29.0;
const LABEL: (f32, f32, f32, f32) = (128.0, 91.0, 174.0, 15.0);
const LABEL_SIZE: f32 = 11.5;

/// Nút − / + chỉnh phút và nút đặt lại.
const MINUS_BTN: (f32, f32, f32, f32) = (306.0, 70.0, 26.0, 26.0);
const PLUS_BTN: (f32, f32, f32, f32) = (338.0, 70.0, 26.0, 26.0);
const RESET: (f32, f32, f32, f32) = (376.0, 70.0, 26.0, 26.0);
const RESET_ICON: f32 = 15.0;

/// Hàng nút viên thuốc phía dưới (y = 116..140, cách xa vùng mở dock y >= 146).
const SHORT_PILL: (f32, f32, f32, f32) = (58.0, 116.0, 134.0, 24.0);
pub const PLAY_PILL: (f32, f32, f32, f32) = (202.0, 116.0, 56.0, 24.0);
const FOCUS_PILL: (f32, f32, f32, f32) = (268.0, 116.0, 134.0, 24.0);

/// Dải chọn nhanh thời lượng cho chế độ Hẹn giờ (1, 5, 10, 15, 30 phút) và nút Bắt đầu bên phải.
const STRIP: (f32, f32, f32, f32) = (64.0, 116.0, 250.0, 24.0);
const STRIP_UNIT: f32 = 40.0;
const TIMER_IDLE_PLAY: (f32, f32, f32, f32) = (324.0, 116.0, 72.0, 24.0);
const SNOOZE_PILL: (f32, f32, f32, f32) = (132.0, 116.0, 92.0, 24.0);
const RANG_OK_PILL: (f32, f32, f32, f32) = (236.0, 116.0, 92.0, 24.0);

/// Trạng thái chuyển động mượt của thanh chọn chế độ.
#[derive(Clone, Debug)]
pub struct ClocksUi {
    tab: Spring,
    last_t: f64,
}

impl Default for ClocksUi {
    fn default() -> Self {
        Self {
            tab: Spring::smooth(0.0),
            last_t: 0.0,
        }
    }
}

/// Màu nhấn của pha Pomodoro.
pub fn accent(phase: Phase) -> Color {
    if phase.is_break() {
        palette::BREAK
    } else {
        palette::FOCUS
    }
}

/// Màu nhấn của từng chế độ hẹn giờ.
pub fn choice_accent(choice: Choice, phase: Phase) -> Color {
    match choice {
        Choice::Focus => accent(phase),
        Choice::Timer => palette::AURORA_VIOLET,
        Choice::Stopwatch => palette::AURORA_CYAN,
    }
}

/// Biểu tượng đại diện cho từng chế độ hẹn giờ.
pub fn choice_icon(choice: Choice, phase: Phase) -> Icon {
    match choice {
        Choice::Focus if phase.is_break() => Icon::Coffee,
        Choice::Focus => Icon::Target,
        Choice::Timer => Icon::Hourglass,
        Choice::Stopwatch => Icon::Timer,
    }
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    draw_mode_tabs(ui, st, body);
    match st.clocks.chosen {
        Choice::Focus => draw_focus(ui, st, body),
        Choice::Timer => draw_timer(ui, st, body),
        Choice::Stopwatch => draw_stopwatch(ui, st, body),
    }
}

fn draw_mode_tabs(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let now = ui.now;
    let dt = if st.ui.clocks.last_t == 0.0 {
        1.0 / 60.0
    } else {
        (now - st.ui.clocks.last_t).clamp(0.0, 0.05) as f32
    };
    st.ui.clocks.last_t = now;

    let chosen_idx = st.clocks.chosen.index() as f32;
    st.ui.clocks.tab.set_target(chosen_idx);
    st.ui.clocks.tab.step(dt);
    if !st.ui.clocks.tab.is_settled_eps(0.002) {
        ui.request_anim();
    }
    let t = st.ui.clocks.tab.value.clamp(0.0, 2.0);

    let all = Rect::new(body.x + PAGE_CENTER - 1.5 * TAB_W, body.y + TAB_Y, 3.0 * TAB_W, TAB_H);
    let spot = |i: f32| Rect::new(all.x + i * TAB_W, all.y, TAB_W, TAB_H);
    let items = [
        (
            Choice::Focus,
            Icon::Target,
            &TAB_FOCUS,
            accent(st.pomodoro.phase),
            st.pomodoro.is_running(),
        ),
        (
            Choice::Timer,
            Icon::Hourglass,
            &TAB_TIMER,
            palette::AURORA_VIOLET,
            st.clocks.timer.is_running() || st.clocks.timer.rang(),
        ),
        (
            Choice::Stopwatch,
            Icon::Timer,
            &TAB_WATCH,
            palette::AURORA_CYAN,
            st.clocks.watch.is_running(),
        ),
    ];

    ui.c.fill_rrect(all, TAB_H / 2.0, palette::SURFACE);
    ui.c.stroke_rrect(all.inset(0.5, 0.5), TAB_H / 2.0 - 0.5, Color::white(0.10), 1.0);

    let lo = (t.floor() as usize).min(2);
    let hi = (t.ceil() as usize).min(2);
    let hi_col = Color::lerp(items[lo].3, items[hi].3, t.fract());
    let pill_r = spot(t).inset(1.5, 1.5);
    ui.c.fill_rrect(pill_r, (TAB_H - 3.0) / 2.0, hi_col.with_alpha(0.24));
    ui.c.stroke_rrect(pill_r, (TAB_H - 3.0) / 2.0, hi_col.with_alpha(0.45), 1.0);

    let mut hovered_name: Option<(&str, Color)> = None;
    for (i, (choice, icon, label, own_col, running)) in items.into_iter().enumerate() {
        let r = spot(i as f32);
        let resp = ui.interact(wid_n("clocks.tab", i as u64), r, CursorKind::Hand);
        if resp.clicked && st.clocks.chosen != choice {
            st.cmds.push(Command::Clock(ClockCmd::Choose(choice)));
        }
        if resp.hovered && st.clocks.chosen != choice {
            hovered_name = Some((label, own_col));
        }
        let on = (1.0 - (t - i as f32).abs()).max(0.0);
        let base_col = if resp.hovered { palette::TEXT } else { palette::TEXT_DIM };
        let ico_col = Color::lerp(base_col, own_col, on);
        ui.c.icon(icon, Rect::from_center(r.center(), TAB_ICON, TAB_ICON), ico_col);
        if running && st.clocks.chosen != choice {
            ui.c.fill_circle(Point::new(r.right() - 8.0, r.y + 6.0), 2.3, own_col);
        }
    }

    if let Some((name, col)) = hovered_name {
        let tip_r = Rect::new(all.right() + 8.0, all.y, 110.0, TAB_H);
        ui.c.text(name, tip_r, &TextStyle::new(10.5).weight(Weight::Semibold).color(col));
    }
}

fn draw_ring_and_circle_btn(ui: &mut Ui, key: &str, br: Rect, icon: Icon) -> bool {
    let resp = ui.interact(wid(key), br, CursorKind::Hand);
    ui.c.fill_circle(br.center(), br.h / 2.0, Color::white(if resp.hovered { 0.14 } else { 0.075 }));
    ui.c.stroke_circle(
        br.center(),
        br.h / 2.0 - 0.5,
        Color::white(if resp.hovered { 0.22 } else { 0.12 }),
        1.0,
    );
    ui.c.icon(
        icon,
        Rect::from_center(br.center(), 13.0, 13.0),
        if resp.hovered { palette::TEXT } else { palette::TEXT_DIM },
    );
    resp.clicked
}

fn draw_progress_ring(ui: &mut Ui, body: Rect, progress: f32, color: Color, icon: Icon, active: bool) {
    let c = Point::new(body.x + RING_C.0, body.y + RING_C.1);
    ui.c.fill_circle_glow(c, RING_R + 16.0, color.with_alpha(if active { 0.30 } else { 0.14 }));
    ui.c.ring(c, RING_R, RING_W, progress, palette::TRACK, color);
    ui.c.icon(icon, Rect::from_center(c, PHASE_ICON, PHASE_ICON), color);
}

fn draw_focus(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let p = &st.pomodoro;
    let wall = st.wall;
    let color = accent(p.phase);
    let icon = if p.phase.is_break() { Icon::Coffee } else { Icon::Target };

    draw_progress_ring(ui, body, p.progress(wall), color, icon, p.is_running());

    let count_st = TextStyle::new(COUNT_SIZE).weight(Weight::Bold).tabular();
    ui.c.text(&fmt_countdown(p.remaining(wall)), at(COUNT), &count_st);

    let name = p.name(p.phase);
    let label = match (p.phase, p.cycle_position()) {
        (Phase::Focus, Some((i, n))) => format!("{name} · {i} {OF} {n}"),
        _ => name.to_string(),
    };
    ui.c.text(&label, at(LABEL), &TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM));

    let mut cmds = Vec::new();
    if draw_ring_and_circle_btn(ui, "pomodoro.minus", at(MINUS_BTN), Icon::Minus) {
        cmds.push(PomodoroCmd::Adjust(-1));
    }
    if draw_ring_and_circle_btn(ui, "pomodoro.plus", at(PLUS_BTN), Icon::Plus) {
        cmds.push(PomodoroCmd::Adjust(1));
    }
    if p.run != RunState::Idle
        && ui
            .icon_button(wid("pomodoro.reset"), at(RESET), Icon::Reset, palette::TEXT_DIM, RESET_ICON)
            .clicked
    {
        cmds.push(PomodoroCmd::Reset);
    }

    let short_style = if p.phase.is_break() {
        PillStyle::Primary(palette::BREAK)
    } else {
        PillStyle::Neutral
    };
    if ui
        .pill(wid("pomodoro.short"), at(SHORT_PILL), p.name(Phase::ShortBreak), None, short_style)
        .clicked
        && p.phase != Phase::ShortBreak
    {
        cmds.push(PomodoroCmd::SetPhase(Phase::ShortBreak));
    }
    let play = if p.is_running() { Icon::Pause } else { Icon::Play };
    if p.is_running() {
        let pr = at(PLAY_PILL);
        ui.c.fill_circle_glow(pr.center(), pr.w * 0.62, color.with_alpha(0.24));
    }
    if ui.pill(wid("pomodoro.play"), at(PLAY_PILL), "", Some(play), PillStyle::Cta).clicked {
        cmds.push(PomodoroCmd::Toggle);
    }
    let focus_style = if p.phase.is_break() {
        PillStyle::Neutral
    } else {
        PillStyle::Primary(palette::FOCUS)
    };
    let focus_name = p.name(Phase::Focus).to_string();
    if ui
        .pill(wid("pomodoro.focus"), at(FOCUS_PILL), &focus_name, None, focus_style)
        .clicked
        && p.phase != Phase::Focus
    {
        cmds.push(PomodoroCmd::SetPhase(Phase::Focus));
    }
    st.cmds.extend(cmds.into_iter().map(Command::Pomodoro));
}

fn draw_timer(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let t = &st.clocks.timer;
    let color = palette::AURORA_VIOLET;
    let (running, free, rang, minutes) = (t.is_running(), t.can_set(), t.rang(), t.minutes());
    let icon = if rang { Icon::Bell } else { Icon::Hourglass };
    let ring_col = if rang { palette::ORANGE } else { color };

    draw_progress_ring(ui, body, t.progress(st.wall), ring_col, icon, running || rang);

    let count_r = at(COUNT);
    let count_st = TextStyle::new(COUNT_SIZE).weight(Weight::Bold).tabular();
    ui.c.text(&fmt_countdown(t.remaining(st.wall)), count_r, &count_st);

    let sub = if rang {
        TIMER_RANG.to_string()
    } else if running {
        format!("{TIMER_RUNNING} · {minutes} {UNIT_MIN}")
    } else if t.is_paused() {
        format!("{TIMER_PAUSED} · {minutes} {UNIT_MIN}")
    } else {
        TIMER_HINT.to_string()
    };
    let sub_col = if rang { palette::ORANGE } else { palette::TEXT_DIM };
    ui.c.text(&sub, at(LABEL), &TextStyle::new(LABEL_SIZE).color(sub_col));

    let mut cmds = Vec::new();
    if free && !rang {
        if draw_ring_and_circle_btn(ui, "clocks.timer.minus", at(MINUS_BTN), Icon::Minus) {
            cmds.push(ClockCmd::SetMinutes(minutes.saturating_sub(1)));
        }
        if draw_ring_and_circle_btn(ui, "clocks.timer.plus", at(PLUS_BTN), Icon::Plus) {
            cmds.push(ClockCmd::SetMinutes(minutes + 1));
        }
        let wheel = ui.wheel_in(Rect::new(body.x + 40.0, body.y + 54.0, 270.0, 56.0));
        if wheel != 0.0 {
            cmds.push(ClockCmd::Turn(wheel));
        }
    }
    if (!free || rang)
        && ui
            .icon_button(wid("clocks.timer.reset"), at(RESET), Icon::Reset, palette::TEXT_DIM, RESET_ICON)
            .clicked
    {
        cmds.push(ClockCmd::ResetTimer);
    }

    if rang {
        let more_lbl = notchneik_core::tf!("+{} min", "+{} phút", 1);
        if ui
            .pill(wid("clocks.timer.snooze"), at(SNOOZE_PILL), &more_lbl, None, PillStyle::Neutral)
            .clicked
        {
            cmds.push(ClockCmd::Snooze(1));
        }
        if ui
            .pill(
                wid("clocks.timer.ok"),
                at(RANG_OK_PILL),
                &OK_TEXT,
                None,
                PillStyle::Primary(palette::ORANGE),
            )
            .clicked
        {
            cmds.push(ClockCmd::ResetTimer);
        }
    } else if free {
        if let Some(m) = draw_preset_strip(ui, at(STRIP), minutes, color) {
            cmds.push(ClockCmd::SetMinutes(m));
        }
        if ui
            .pill(wid("clocks.timer.start"), at(TIMER_IDLE_PLAY), "", Some(Icon::Play), PillStyle::Cta)
            .clicked
        {
            cmds.push(ClockCmd::ToggleTimer);
        }
    } else {
        let play = if running { Icon::Pause } else { Icon::Play };
        if running {
            let pr = at(PLAY_PILL);
            ui.c.fill_circle_glow(pr.center(), pr.w * 0.62, color.with_alpha(0.24));
        }
        if ui
            .pill(wid("clocks.timer.play"), at(PLAY_PILL), "", Some(play), PillStyle::Cta)
            .clicked
        {
            cmds.push(ClockCmd::ToggleTimer);
        }
    }
    st.cmds.extend(cmds.into_iter().map(Command::Clock));
}

fn draw_preset_strip(ui: &mut Ui, r: Rect, minutes: u32, color: Color) -> Option<u32> {
    ui.c.fill_rrect(r, r.h / 2.0, palette::SURFACE);
    ui.c.stroke_rrect(r.inset(0.5, 0.5), r.h / 2.0 - 0.5, Color::white(0.10), 1.0);
    let cell_w = (r.w - STRIP_UNIT) / PRESETS.len() as f32;
    let mut picked = None;
    let txt_st = TextStyle::footnote().weight(Weight::Semibold).center().tabular();
    for (i, m) in PRESETS.into_iter().enumerate() {
        let cell = Rect::new(r.x + i as f32 * cell_w, r.y, cell_w, r.h);
        let resp = ui.interact(wid_n("clocks.preset", m as u64), cell, CursorKind::Hand);
        let active = m == minutes;
        if active {
            let hi = cell.inset(1.5, 1.5);
            ui.c.fill_rrect(hi, (r.h - 3.0) / 2.0, color.with_alpha(0.26));
            ui.c.stroke_rrect(hi, (r.h - 3.0) / 2.0, color.with_alpha(0.50), 1.0);
        } else if resp.hovered {
            ui.c.fill_rrect(cell.inset(1.5, 1.5), (r.h - 3.0) / 2.0, Color::white(0.08));
        }
        let fg = if active {
            color
        } else if resp.hovered {
            palette::TEXT
        } else {
            palette::TEXT_DIM
        };
        ui.c.text(&m.to_string(), cell, &txt_st.color(fg));
        if resp.clicked {
            picked = Some(m);
        }
    }
    let unit_r = Rect::new(r.right() - STRIP_UNIT, r.y, STRIP_UNIT - 4.0, r.h);
    ui.c.text(&UNIT_MIN, unit_r, &TextStyle::new(11.0).color(palette::TEXT_DIM).center());
    picked
}

fn draw_stopwatch(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let w = &st.clocks.watch;
    let color = palette::AURORA_CYAN;
    let elapsed = w.elapsed(st.wall);
    let running = w.is_running();

    draw_progress_ring(ui, body, ((elapsed % 60.0) / 60.0) as f32, color, Icon::Timer, running);

    let main = fmt_elapsed(elapsed);
    let count_r = at(COUNT);
    let count_st = TextStyle::new(COUNT_SIZE).weight(Weight::Bold).tabular();
    ui.c.text(&main, count_r, &count_st);
    if elapsed > 0.0 {
        let mw = ui.c.measure(&main, &count_st, count_r.w).0;
        let tenth_r = Rect::new(count_r.x + mw + 2.0, count_r.y + 5.0, 44.0, count_r.h - 5.0);
        ui.c.text(
            &fmt_tenth(elapsed),
            tenth_r,
            &TextStyle::new(20.0)
                .weight(Weight::Semibold)
                .align(Align::Left)
                .tabular()
                .color(palette::TEXT_DIM),
        );
        if w.moves(st.wall) {
            ui.request_live_fps(10.0);
        }
    }

    let sub = if running {
        &WATCH_RUNNING
    } else if w.is_paused() {
        &TIMER_PAUSED
    } else {
        &WATCH_READY
    };
    ui.c.text(sub, at(LABEL), &TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM));

    let mut cmds = Vec::new();
    if elapsed > 0.0
        && ui
            .icon_button(wid("clocks.watch.reset"), at(RESET), Icon::Reset, palette::TEXT_DIM, RESET_ICON)
            .clicked
    {
        cmds.push(ClockCmd::ResetWatch);
    }
    let play = if running { Icon::Pause } else { Icon::Play };
    if running {
        let pr = at(PLAY_PILL);
        ui.c.fill_circle_glow(pr.center(), pr.w * 0.62, color.with_alpha(0.24));
    }
    if ui
        .pill(wid("clocks.watch.play"), at(PLAY_PILL), "", Some(play), PillStyle::Cta)
        .clicked
    {
        cmds.push(ClockCmd::ToggleWatch);
    }
    st.cmds.extend(cmds.into_iter().map(Command::Clock));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_controls_stay_clear_of_dock_trigger_zone() {
        let trigger_y = super::super::PAGE_H - 10.0;
        for r in [SHORT_PILL, PLAY_PILL, FOCUS_PILL, STRIP, TIMER_IDLE_PLAY, SNOOZE_PILL, RANG_OK_PILL] {
            assert!(r.1 + r.3 <= trigger_y, "{r:?} overlaps dock trigger zone at {trigger_y}");
        }
        assert_eq!(PLAY_PILL.0 + PLAY_PILL.2 / 2.0, PAGE_CENTER);
        assert_eq!(PAGE_CENTER - STRIP.0, (TIMER_IDLE_PLAY.0 + TIMER_IDLE_PLAY.2) - PAGE_CENTER);
    }
}
