//! Trang tạm thời điều khiển trình quay màn hình / vùng chọn (MP4): chỉ mở
//! khi người dùng nhấn nút tròn đỏ nhấp nháy bên trái thanh tab lúc đang quay,
//! cho phép Tạm dừng / Tiếp tục, Dừng & lưu hoặc Hủy bản quay cùng bộ đếm.

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, PillStyle, Ui};
use notchneik_core::geom::{palette, Point, Rect};
use notchneik_core::i18n::Text;

const STATUS_REC: Text = Text::new("Recording", "Đang quay");
const STATUS_PAUSED: Text = Text::new("Paused", "Đã tạm dừng");
const BTN_PAUSE: Text = Text::new("Pause", "Tạm dừng");
const BTN_RESUME: Text = Text::new("Resume", "Tiếp tục");
const BTN_STOP: Text = Text::new("Stop & save", "Dừng & lưu");
const BTN_CANCEL: Text = Text::new("Discard recording", "Hủy bản quay");

/// Định dạng bộ đếm thời gian quay: `MM:SS` dưới 1 giờ, `H:MM:SS` từ 1 giờ trở lên.
pub fn format_record_time(elapsed_s: u32) -> String {
    let hrs = elapsed_s / 3600;
    let mins = (elapsed_s % 3600) / 60;
    let secs = elapsed_s % 60;
    if hrs > 0 {
        format!("{hrs}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let paused = st.recording.paused;
    let pulse = if paused {
        0.9
    } else {
        0.45 + 0.55 * ((st.now * 3.8).sin() * 0.5 + 0.5) as f32
    };
    let dot_col = if paused { palette::YELLOW } else { palette::RED };

    // Khối trái: thẻ kính chứa chấm trạng thái, nhãn trạng thái, đồng hồ lớn và thông số định dạng.
    let card_r = Rect::new(body.x + 18.0, body.y + 40.0, 196.0, 88.0);
    ui.c.fill_rrect(card_r, 12.0, notchneik_core::geom::Color::white(0.055));
    ui.c.stroke_rrect(card_r.inset(0.5, 0.5), 11.5, notchneik_core::geom::Color::white(0.10), 1.0);
    let left_x = body.x + 30.0;
    let dot_c = Point::new(left_x + 5.0, body.y + 56.0);
    if !paused {
        ui.c.fill_circle_glow(dot_c, 8.5, dot_col.with_alpha(0.32 * pulse));
    }
    ui.c.fill_circle(dot_c, 4.2, dot_col.with_alpha(pulse));

    let status_text = if paused { STATUS_PAUSED.get() } else { STATUS_REC.get() };
    ui.c.text(
        status_text,
        Rect::new(left_x + 16.0, body.y + 47.0, 154.0, 18.0),
        &TextStyle::new(12.0).weight(Weight::Semibold).color(dot_col),
    );

    let timer = format_record_time(st.recording.elapsed_s);
    let timer_style = if st.recording.elapsed_s >= 3600 {
        TextStyle::new(26.0).weight(Weight::Semibold).tabular().color(palette::TEXT)
    } else {
        TextStyle::display().tabular().color(palette::TEXT)
    };
    ui.c.text(&timer, Rect::new(left_x, body.y + 66.0, 174.0, 38.0), &timer_style);

    let fps = if st.settings.capture.record_fps >= 60 { 60 } else { 30 };
    let has_audio = st.settings.capture.record_system_audio || st.settings.capture.record_mic_audio;
    let codec = if has_audio { "MP4 (H.264 + AAC)" } else { "MP4 (H.264)" };
    let subtitle = format!("{codec} · {fps} fps");
    ui.c.text(
        &subtitle,
        Rect::new(left_x, body.y + 105.0, 174.0, 16.0),
        &TextStyle::new(10.5).color(palette::TEXT_DIM),
    );

    // Khối phải: Tạm dừng/Tiếp tục, Dừng & lưu, và Hủy bản quay.
    let right_x = body.x + 224.0;
    let row1_y = body.y + 60.0;
    let pause_r = Rect::new(right_x, row1_y, 100.0, 30.0);
    let stop_r = Rect::new(pause_r.right() + 8.0, row1_y, 104.0, 30.0);
    let cancel_r = Rect::new(right_x, body.y + 98.0, 212.0, 24.0);

    let (pause_lbl, pause_ico, pause_style) = if paused {
        (BTN_RESUME.get(), Icon::Play, PillStyle::Primary(palette::GREEN))
    } else {
        (BTN_PAUSE.get(), Icon::Pause, PillStyle::Neutral)
    };
    if ui
        .pill(wid("rec.page.pause"), pause_r, pause_lbl, Some(pause_ico), pause_style)
        .clicked
    {
        st.cmds.push(Command::RecordTogglePause);
    }
    if ui
        .pill(
            wid("rec.page.stop"),
            stop_r,
            BTN_STOP.get(),
            Some(Icon::Square),
            PillStyle::Primary(palette::RED),
        )
        .clicked
    {
        st.cmds.push(Command::RecordStop);
    }
    if ui
        .pill(
            wid("rec.page.cancel"),
            cancel_r,
            BTN_CANCEL.get(),
            Some(Icon::Close),
            PillStyle::Utility,
        )
        .clicked
    {
        st.cmds.push(Command::RecordCancel);
    }

    if !paused {
        ui.request_live_fps(12.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_record_time_switches_to_hms_at_one_hour() {
        assert_eq!(format_record_time(0), "00:00");
        assert_eq!(format_record_time(65), "01:05");
        assert_eq!(format_record_time(3599), "59:59");
        assert_eq!(format_record_time(3600), "1:00:00");
        assert_eq!(format_record_time(3912), "1:05:12");
    }
}
