//! Cột lời bài hát của chế độ Lời bài hát (mục 5.6 của thiết kế): dòng hiện
//! tại lớn và trắng ở giữa, các dòng khác nhỏ và mờ hơn, cuộn liên tục theo
//! nhịp bài hát (`LyricClock`), nhấp vào một dòng để tua tới đó; lời chưa
//! đồng bộ đọc bằng con lăn chuột. Một dòng quá dài sẽ tách thành nhiều hàng (D117).

use crate::commands::{Command, MediaCmd};
use crate::gfx::{TextStyle, Weight};
use crate::state::{AppState, LyricsStatus};
use crate::ui::{wid_n, Ui};
use notchneik_core::geom::{palette, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::lrc::Lyrics;
use notchneik_core::lyrics_layout::{content_height, offsets, rows, synced_view};
use notchneik_core::timeline::LyricClock;

// Văn bản giao diện (D111).
const LOOKING: Text = Text::new(
    "Buscando la letra\u{2026}",
    "Looking for lyrics\u{2026}",
    "Đang tìm lời bài hát\u{2026}",
);
const NO_LYRICS: Text = Text::new(
    "No hay letra para esta canción",
    "No lyrics for this song",
    "Không có lời cho bài hát này",
);
const INSTRUMENTAL: Text = Text::new("Instrumental", "Instrumental", "Nhạc không lời");

/// Cỡ chữ của lời đồng bộ và lời thường, cùng khoảng cách giữa các dòng.
const SYNCED_SIZE: f32 = 16.0;
const PLAIN_SIZE: f32 = 13.0;
const SYNCED_GAP: f32 = 5.0;
const PLAIN_GAP: f32 = 2.0;
/// Giãn dòng giữa các hàng của một dòng bị tách.
const LINE_SPACING: f32 = 1.2;
/// Số pixel cuộn mỗi nấc con lăn chuột ở chế độ lời thường.
const WHEEL_STEP: f32 = 36.0;
/// Bù độ trễ (GSMTC thường đi trước âm thanh nghe được khoảng ~500 ms).
pub const SYNC_LAG_S: f64 = 0.65;
/// Chiều rộng vùng mờ dần ở đầu và cuối cột (dp).
const EDGE_FADE: f32 = 14.0;

/// Trạng thái của cột lời bài hát, nằm trong `PageUiState`.
#[derive(Clone, Debug, Default)]
pub struct LyricsUi {
    clock: LyricClock,
    /// Vị trí cuộn của lời thường (dp).
    scroll: f32,
    /// Để đặt lại đồng hồ và vị trí cuộn khi đổi bài hát.
    track_key: String,
    /// Chiều cao đã đo của từng dòng, kèm khóa nhận diện lời, kiểu chữ và chiều rộng.
    heights: Vec<f32>,
    heights_key: u64,
}

pub fn effective_sync_lag(offset: i32) -> f64 {
    SYNC_LAG_S + offset as f64 * notchneik_core::settings::LYRICS_SYNC_STEP_S
}

pub fn sync_time_with_offset(t: f64, offset: i32) -> f64 {
    (t - effective_sync_lag(offset)).max(0.0)
}

#[cfg(test)]
pub fn sync_time(t: f64) -> f64 {
    sync_time_with_offset(t, 0)
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn edge_fade(y: f32, viewport_h: f32) -> f32 {
    let dist = y.min(viewport_h - y);
    smoothstep(dist / EDGE_FADE)
}

/// Dấu vân tay của lời, kiểu chữ và chiều rộng: nếu đổi thì đo lại.
fn heights_key(lyrics: &Lyrics, synced: bool, w: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    synced.hash(&mut h);
    w.to_bits().hash(&mut h);
    for l in &lyrics.lines {
        l.text.hash(&mut h);
    }
    h.finish()
}

/// Chiều cao của mỗi dòng khi ngắt ở chiều rộng `w` với `style` (dòng trống tính một hàng).
fn measure_lines(ui: &mut Ui, lyrics: &Lyrics, style: &TextStyle, w: f32) -> Vec<f32> {
    let one = ui.c.measure("Ag", style, w).1;
    lyrics
        .lines
        .iter()
        .map(|l| {
            if l.text.trim().is_empty() {
                one
            } else {
                ui.c.measure(&l.text, style, w).1.max(one)
            }
        })
        .collect()
}

/// Vẽ cột lời bài hát trong `area` và xử lý tương tác đầu vào.
pub fn draw(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let now = ui.now;
    let Some(m) = st.media.as_ref() else { return };
    let lu = &mut st.ui.lyrics;
    if lu.track_key != m.track_key {
        lu.track_key = m.track_key.clone();
        lu.clock.reset();
        lu.scroll = 0.0;
    }
    let msg_style = TextStyle::footnote().color(palette::TEXT_DIM).center();
    let message = match &st.lyrics.status {
        LyricsStatus::Found => None,
        LyricsStatus::Loading => Some(LOOKING),
        LyricsStatus::Instrumental => Some(INSTRUMENTAL),
        LyricsStatus::Idle | LyricsStatus::NotFound | LyricsStatus::Error(_) => Some(NO_LYRICS),
    };
    let Some(lyrics) = st.lyrics.lyrics.as_ref().filter(|_| message.is_none()) else {
        ui.c.text(&message.unwrap_or(NO_LYRICS), area, &msg_style);
        return;
    };
    if lyrics.is_empty() {
        ui.c.text(&NO_LYRICS, area, &msg_style);
        return;
    }
    let mut cmds = Vec::new();
    let synced = synced_view(lyrics.synced, m.timeline.has_duration());
    let style = if synced {
        TextStyle::new(SYNCED_SIZE).weight(Weight::Bold)
    } else {
        TextStyle::new(PLAIN_SIZE).color(palette::TEXT)
    }
    .wrap()
    .line_spacing(LINE_SPACING);
    let key = heights_key(lyrics, synced, area.w);
    if lu.heights_key != key || lu.heights.len() != lyrics.lines.len() {
        lu.heights = measure_lines(ui, lyrics, &style, area.w);
        lu.heights_key = key;
    }
    ui.c.clip(area);
    if synced {
        let pos = m.timeline.position_at(now);
        let t = sync_time_with_offset(
            lu.clock.tick(now, pos, m.is_playing(), m.timeline.rate),
            st.settings.lyrics_sync_offset,
        );
        let current = lyrics.line_index_at(t);
        let progress = current.map_or(0.0, |i| lyrics.line_progress(i, t));
        let prev_snap = ui.c.set_text_snap(false);
        for row in rows(&lu.heights, current, progress, area.h, SYNCED_GAP) {
            let line = &lyrics.lines[row.index];
            let cy = area.y + row.y;
            let r = Rect::new(area.x, cy - row.h / 2.0, area.w, row.h);
            let alpha = row.alpha * edge_fade(row.y, area.h);
            if !line.text.trim().is_empty() && alpha > 0.01 {
                let saved = ui.c.save_transform();
                ui.c.scale_about(Point::new(area.x, cy), row.scale);
                ui.c.text(&line.text, r, &style.color(palette::TEXT.with_alpha(alpha)));
                ui.c.restore_transform(saved);
            }
            let (y0, y1) = (r.y.max(area.y), r.bottom().min(area.bottom()));
            let hit = Rect::new(r.x, y0, r.w, y1 - y0);
            if hit.h > 4.0 && ui.button(wid_n("lyrics.row", row.index as u64), hit).clicked {
                cmds.push(Command::Media(MediaCmd::Seek(line.time_s)));
            }
        }
        ui.c.set_text_snap(prev_snap);
        if m.is_playing() {
            ui.request_live_fps(60.0);
        }
    } else {
        let max_scroll = (content_height(&lu.heights, PLAIN_GAP) - area.h).max(0.0);
        // Con lăn chỉ cuộn khi lời không vừa khung; nếu vừa thì chuyển trang
        // như ở phần còn lại của notch.
        if max_scroll > 0.0 {
            let wheel = ui.wheel_in(area);
            if wheel != 0.0 {
                lu.scroll = (lu.scroll - wheel * WHEEL_STEP).clamp(0.0, max_scroll);
            }
        }
        lu.scroll = lu.scroll.min(max_scroll);
        for ((line, top), h) in lyrics.lines.iter().zip(offsets(&lu.heights, PLAIN_GAP)).zip(&lu.heights) {
            let y = area.y + top - lu.scroll;
            if y + h < area.y || y > area.bottom() || line.text.trim().is_empty() {
                continue;
            }
            ui.c.text(&line.text, Rect::new(area.x, y, area.w, *h), &style);
        }
    }
    ui.c.unclip();
    st.cmds.extend(cmds);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_time_compensates_audio_lag_and_clamps_to_zero() {
        assert_eq!(sync_time(0.0), 0.0);
        assert_eq!(sync_time(SYNC_LAG_S * 0.5), 0.0);
        assert!((sync_time(1.0) - (1.0 - SYNC_LAG_S)).abs() < 1e-9);
    }

    #[test]
    fn sync_time_with_offset_shifts_lag_in_tenths() {
        assert!((effective_sync_lag(0) - SYNC_LAG_S).abs() < 1e-9);
        assert!((effective_sync_lag(5) - (SYNC_LAG_S + 0.5)).abs() < 1e-9);
        assert!((effective_sync_lag(-20) - (SYNC_LAG_S - 2.0)).abs() < 1e-9);
        assert!((effective_sync_lag(20) - (SYNC_LAG_S + 2.0)).abs() < 1e-9);
        assert!((sync_time_with_offset(5.0, 5) - (5.0 - (SYNC_LAG_S + 0.5))).abs() < 1e-9);
        assert!((sync_time_with_offset(5.0, -5) - (5.0 - (SYNC_LAG_S - 0.5))).abs() < 1e-9);
        assert_eq!(sync_time_with_offset(0.1, 20), 0.0);
    }

    #[test]
    fn edge_fade_is_zero_outside_and_one_in_center() {
        let h = 108.0;
        assert_eq!(edge_fade(-5.0, h), 0.0);
        assert_eq!(edge_fade(0.0, h), 0.0);
        assert_eq!(edge_fade(h, h), 0.0);
        assert_eq!(edge_fade(h + 5.0, h), 0.0);
        assert_eq!(edge_fade(h * 0.5, h), 1.0);
        let mid_fade = edge_fade(EDGE_FADE * 0.5, h);
        assert!(mid_fade > 0.0 && mid_fade < 1.0);
        assert!((mid_fade - edge_fade(h - EDGE_FADE * 0.5, h)).abs() < 1e-6);
    }
}
