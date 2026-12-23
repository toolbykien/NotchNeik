//! Trang Pomodoro (mục 5.6 của bản thiết kế): vòng tiến trình kèm
//! biểu tượng pha, đếm ngược, pha và phiên trong chu kỳ, đặt lại,
//! cùng các nút viên thuốc Short break / phát-tạm dừng / Focus. Vẽ trên toàn bộ
//! phần thân (tiêu đề nằm phía trên). Khi đang đếm, các khung hình
//! được cấp bởi `TIMER_POMODORO`, mỗi giây một lần.

use crate::commands::{Command, PomodoroCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, CursorKind, PillStyle, Ui};
use notchneik_core::datetime::fmt_countdown;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::pomodoro::Phase;

// Chuỗi văn bản giao diện (tiếng Tây Ban Nha, D111); tên các pha lấy
// từ phần cài đặt (`Pomodoro::name`, D126).
const OF: Text = Text::new("de", "of", "trên");

/// Vòng tròn: tâm, bán kính và độ dày.
const RING_C: (f32, f32) = (90.0, 68.0);
const RING_R: f32 = 26.0;
const RING_W: f32 = 5.0;
const PHASE_ICON: f32 = 18.0;
/// Đếm ngược và pha ở bên dưới.
const COUNT: (f32, f32, f32, f32) = (136.0, 46.0, 130.0, 28.0);
const COUNT_SIZE: f32 = 26.0;
const LABEL: (f32, f32, f32, f32) = (136.0, 79.0, 130.0, 14.0);
const LABEL_SIZE: f32 = 11.5;
/// Nút − / + để chỉnh thời gian và nút đặt lại.
const MINUS_BTN: (f32, f32, f32, f32) = (272.0, 56.0, 24.0, 24.0);
const PLUS_BTN: (f32, f32, f32, f32) = (300.0, 56.0, 24.0, 24.0);
const RESET: (f32, f32, f32, f32) = (332.0, 56.0, 24.0, 24.0);
const RESET_ICON: f32 = 15.0;
/// Các nút viên thuốc.
/// Đủ rộng cho tên riêng ("Descansa la vista"); tên dài hơn sẽ
/// được cắt gọn bằng "…".
const SHORT_PILL: (f32, f32, f32, f32) = (70.0, 102.0, 110.0, 22.0);
const PLAY_PILL: (f32, f32, f32, f32) = (188.0, 102.0, 44.0, 22.0);
const FOCUS_PILL: (f32, f32, f32, f32) = (240.0, 102.0, 110.0, 22.0);

/// Màu của pha: tập trung hoặc nghỉ ngơi.
pub fn accent(phase: Phase) -> Color {
    if phase.is_break() {
        palette::BREAK
    } else {
        palette::FOCUS
    }
}

/// Vẽ trang lên `body` và xử lý đầu vào của nó.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let p = &st.pomodoro;
    let wall = st.wall;
    let color = accent(p.phase);

    let c = Point::new(body.x + RING_C.0, body.y + RING_C.1);
    ui.c.fill_circle_glow(c, RING_R + 18.0, color.with_alpha(if p.is_running() { 0.30 } else { 0.14 }));
    ui.c.ring(c, RING_R, RING_W, p.progress(wall), palette::TRACK, color);
    let icon = if p.phase.is_break() { Icon::Coffee } else { Icon::Timer };
    let half = PHASE_ICON / 2.0;
    ui.c.icon(icon, Rect::new(c.x - half, c.y - half, PHASE_ICON, PHASE_ICON), color);

    let count = TextStyle::new(COUNT_SIZE).weight(Weight::Bold).tabular();
    ui.c.text(&fmt_countdown(p.remaining(wall)), at(COUNT), &count);
    // Tên của pha (từ phần cài đặt, D126) và, khi có nghỉ dài,
    // đang ở phiên tập trung thứ mấy trong chu kỳ.
    let name = p.name(p.phase);
    let label = match (p.phase, p.cycle_position()) {
        (Phase::Focus, Some((i, n))) => format!("{name} · {i} {OF} {n}"),
        _ => name.to_string(),
    };
    ui.c.text(&label, at(LABEL), &TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM));

    let mut cmds = Vec::new();
    for (key, rect, icon, delta) in [
        ("pomodoro.minus", MINUS_BTN, Icon::Minus, -1),
        ("pomodoro.plus", PLUS_BTN, Icon::Plus, 1),
    ] {
        let br = at(rect);
        let resp = ui.interact(wid(key), br, CursorKind::Hand);
        ui.c.fill_circle(br.center(), br.h / 2.0, Color::white(if resp.hovered { 0.16 } else { 0.08 }));
        ui.c.icon(
            icon,
            Rect::from_center(br.center(), 12.0, 12.0),
            if resp.hovered { palette::TEXT } else { palette::TEXT_DIM },
        );
        if resp.clicked {
            cmds.push(PomodoroCmd::Adjust(delta));
        }
    }
    if ui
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
    // Nút viên thuốc của pha hiện tại không làm gì: đặt lại là nút kia.
    if ui
        .pill(wid("pomodoro.short"), at(SHORT_PILL), p.name(Phase::ShortBreak), None, short_style)
        .clicked
        && p.phase != Phase::ShortBreak
    {
        cmds.push(PomodoroCmd::SetPhase(Phase::ShortBreak));
    }
    let play = if p.is_running() { Icon::Pause } else { Icon::Play };
    if ui
        .pill(wid("pomodoro.play"), at(PLAY_PILL), "", Some(play), PillStyle::Primary(color))
        .clicked
    {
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
