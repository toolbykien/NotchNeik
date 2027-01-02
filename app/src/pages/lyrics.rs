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
const LOOKING: Text = Text::new("Looking for lyrics\u{2026}", "Đang tìm lời bài hát\u{2026}");
const NO_LYRICS: Text = Text::new("No lyrics for this song", "Không có lời cho bài hát này");
const INSTRUMENTAL: Text = Text::new("Instrumental", "Nhạc không lời");

/// Cỡ chữ của lời đồng bộ, lời dịch song ngữ và lời thường, cùng khoảng cách giữa các dòng.
const SYNCED_SIZE: f32 = 16.0;
const TRANS_SIZE: f32 = 11.0;
const TRANS_GAP: f32 = 2.0;
const PLAIN_SIZE: f32 = 13.0;
const SYNCED_GAP: f32 = 5.0;
const PLAIN_GAP: f32 = 2.0;
/// Giãn dòng giữa các hàng của một dòng bị tách.
const LINE_SPACING: f32 = 1.2;
/// Số pixel cuộn mỗi nấc con lăn chuột ở chế độ lời thường.
const WHEEL_STEP: f32 = 36.0;
/// Bù độ trễ lời bài hát mặc định (0 s; có thể chỉnh trong Cài đặt Nhạc & video).
pub const SYNC_LAG_S: f64 = 0.0;
/// Chiều rộng vùng mờ dần ở đầu và cuối cột (dp).
const EDGE_FADE: f32 = 14.0;

type LineWordBoxes = Vec<Vec<Rect>>;

struct LineMetrics {
    heights: Vec<f32>,
    main_sizes: Vec<(f32, f32)>,
    word_boxes: Vec<LineWordBoxes>,
}

/// Trạng thái của cột lời bài hát, nằm trong `PageUiState`.
#[derive(Clone, Debug, Default)]
pub struct LyricsUi {
    clock: LyricClock,
    /// Vị trí cuộn của lời thường (dp).
    scroll: f32,
    /// Để đặt lại đồng hồ và vị trí cuộn khi đổi bài hát.
    track_key: String,
    /// Chiều cao đã đo của từng dòng, kích thước `(w, h)` dòng chính và khung
    /// chữ nhật từng từ (hỗ trợ karaoke nhiều dòng), kèm khóa nhận diện để
    /// không đo lại trên từng khung hình 60 FPS.
    heights: Vec<f32>,
    main_sizes: Vec<(f32, f32)>,
    word_boxes: Vec<LineWordBoxes>,
    heights_key: u64,
}

pub fn effective_sync_lag(offset: i32) -> f64 {
    SYNC_LAG_S + offset as f64 * notchneik_core::settings::LYRICS_SYNC_STEP_S
}

pub fn sync_time_with_offset(t: f64, offset: i32) -> f64 {
    sync_time_with_track_offset(t, offset, 0.0)
}

pub fn sync_time_with_track_offset(t: f64, offset: i32, track_offset_s: f64) -> f64 {
    let extra = if track_offset_s.is_finite() { track_offset_s } else { 0.0 };
    (t - (effective_sync_lag(offset) + extra)).max(0.0)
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

/// Dấu vân tay của lời, kiểu chữ, cờ dịch và chiều rộng: nếu đổi thì đo lại.
fn heights_key(lyrics: &Lyrics, synced: bool, show_trans: bool, w: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    synced.hash(&mut h);
    show_trans.hash(&mut h);
    w.to_bits().hash(&mut h);
    for l in &lyrics.lines {
        l.text.hash(&mut h);
        l.words.len().hash(&mut h);
        if show_trans {
            l.translation.hash(&mut h);
        }
    }
    h.finish()
}

/// Ánh xạ danh sách từ `words` vào các phạm vi UTF-16 `(start, len)` tuần tự trong `line_text`.
pub(crate) fn word_utf16_ranges(line_text: &str, words: &[notchneik_core::lrc::LyricWord]) -> Vec<(u32, u32)> {
    let mut out = Vec::with_capacity(words.len());
    let mut byte_cursor = 0usize;
    for w in words {
        let rest = &line_text[byte_cursor..];
        let matched = if !w.text.is_empty() {
            rest.find(&w.text).map(|off| (off, w.text.len())).or_else(|| {
                let trimmed = w.text.trim();
                (!trimmed.is_empty())
                    .then(|| rest.find(trimmed).map(|off| (off, trimmed.len())))
                    .flatten()
            })
        } else {
            None
        };
        if let Some((off, len)) = matched {
            let start_b = byte_cursor + off;
            let end_b = start_b + len;
            let u16_start = line_text[..start_b].encode_utf16().count() as u32;
            let u16_len = line_text[start_b..end_b].encode_utf16().count() as u32;
            out.push((u16_start, u16_len));
            byte_cursor = end_b;
        } else {
            out.push((0, 0));
        }
    }
    out
}

/// Gộp các khung từ đã tô sáng tại thời điểm `t` thành tối đa 1 vùng clip mỗi hàng hiển thị.
pub(crate) fn word_clip_rects(words: &[notchneik_core::lrc::LyricWord], boxes: &[Vec<Rect>], t: f64) -> Vec<Rect> {
    let mut rows: Vec<Rect> = Vec::new();
    let mut push_rect = |r: Rect| {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if let Some(existing) = rows.iter_mut().find(|e| (e.y - r.y).abs() < 2.0 && (e.h - r.h).abs() < 2.0) {
            let x0 = existing.x.min(r.x);
            let y0 = existing.y.min(r.y);
            let x1 = existing.right().max(r.right());
            let y1 = existing.bottom().max(r.bottom());
            *existing = Rect::new(x0, y0, x1 - x0, y1 - y0);
        } else {
            rows.push(r);
        }
    };

    for (w, w_boxes) in words.iter().zip(boxes) {
        let wf = if w.duration_s <= 0.0 {
            if t >= w.time_s {
                1.0
            } else {
                0.0
            }
        } else if t >= w.time_s + w.duration_s {
            1.0
        } else if t > w.time_s {
            ((t - w.time_s) / w.duration_s).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if wf <= 0.005 || w_boxes.is_empty() {
            continue;
        }
        if w_boxes.len() == 1 {
            let b = w_boxes[0];
            push_rect(Rect::new(b.x, b.y, b.w * wf, b.h));
        } else {
            let total_w: f32 = w_boxes.iter().map(|b| b.w).sum();
            let mut rem = total_w * wf;
            for b in w_boxes {
                if rem <= 0.0 {
                    break;
                }
                let take = b.w.min(rem);
                push_rect(Rect::new(b.x, b.y, take, b.h));
                rem -= take;
            }
        }
    }
    rows
}

/// Chiều cao của mỗi dòng khi ngắt ở chiều rộng `w` với `style` (dòng trống tính một hàng),
/// cùng kích thước `(w, h)` dòng chính và khung chữ nhật từng từ.
fn measure_lines(ui: &mut Ui, lyrics: &Lyrics, style: &TextStyle, show_trans: bool, w: f32) -> LineMetrics {
    let one = ui.c.measure("Ag", style, w).1;
    let trans_style = TextStyle::new(TRANS_SIZE).color(palette::TEXT_DIM).wrap().line_spacing(1.15);
    let mut heights = Vec::with_capacity(lyrics.lines.len());
    let mut main_sizes = Vec::with_capacity(lyrics.lines.len());
    let mut word_boxes = Vec::with_capacity(lyrics.lines.len());
    for l in &lyrics.lines {
        if l.text.trim().is_empty() {
            heights.push(one);
            main_sizes.push((0.0, one));
            word_boxes.push(Vec::new());
        } else {
            let (mw, mh) = ui.c.measure(&l.text, style, w);
            let mut h = mh.max(one);
            if show_trans {
                if let Some(tr) = l.translation.as_deref().filter(|s| !s.trim().is_empty()) {
                    h += TRANS_GAP + ui.c.measure(tr, &trans_style, w).1.max(TRANS_SIZE);
                }
            }
            let boxes = if l.words.is_empty() {
                Vec::new()
            } else {
                let ranges = word_utf16_ranges(&l.text, &l.words);
                ui.c.measure_word_ranges(&l.text, style, w, &ranges)
            };
            heights.push(h);
            main_sizes.push((mw, mh));
            word_boxes.push(boxes);
        }
    }
    LineMetrics {
        heights,
        main_sizes,
        word_boxes,
    }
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
    .line_spacing(LINE_SPACING)
    .top();
    let show_trans = st.settings.lyrics_translation;
    let trans_style = TextStyle::new(TRANS_SIZE).color(palette::TEXT_DIM).wrap().line_spacing(1.15);
    let key = heights_key(lyrics, synced, show_trans, area.w);
    if lu.heights_key != key
        || lu.heights.len() != lyrics.lines.len()
        || lu.main_sizes.len() != lyrics.lines.len()
        || lu.word_boxes.len() != lyrics.lines.len()
    {
        let metrics = measure_lines(ui, lyrics, &style, show_trans, area.w);
        lu.heights = metrics.heights;
        lu.main_sizes = metrics.main_sizes;
        lu.word_boxes = metrics.word_boxes;
        lu.heights_key = key;
    }
    ui.c.clip(area);
    if synced {
        let pos = m.timeline.position_at(now);
        let t = sync_time_with_track_offset(
            lu.clock.tick(now, pos, m.is_playing(), m.timeline.rate),
            st.settings.lyrics_sync_offset,
            st.lyrics.track_offset_s,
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
                let (_, main_h) = lu.main_sizes[row.index];
                let main_r = Rect::new(r.x, r.y, r.w, main_h.min(r.h));
                let w_boxes = &lu.word_boxes[row.index];
                if Some(row.index) == current && !line.words.is_empty() && !w_boxes.is_empty() {
                    ui.c.text(&line.text, main_r, &style.color(palette::TEXT.with_alpha(alpha * 0.48)));
                    let clips = word_clip_rects(&line.words, w_boxes, t);
                    for cr in clips {
                        ui.c.clip(Rect::new(main_r.x + cr.x - 0.5, main_r.y + cr.y, cr.w + 1.0, cr.h));
                        ui.c.text(&line.text, main_r, &style.color(palette::TEXT.with_alpha(alpha)));
                        ui.c.unclip();
                    }
                } else {
                    ui.c.text(&line.text, main_r, &style.color(palette::TEXT.with_alpha(alpha)));
                }
                if show_trans {
                    if let Some(tr) = line.translation.as_deref().filter(|s| !s.trim().is_empty()) {
                        let tr_y = main_r.bottom() + TRANS_GAP;
                        let tr_h = (r.bottom() - tr_y).max(0.0);
                        if tr_h > 4.0 {
                            ui.c.text(
                                tr,
                                Rect::new(r.x, tr_y, r.w, tr_h),
                                &trans_style.color(palette::TEXT_DIM.with_alpha(alpha * 0.78)),
                            );
                        }
                    }
                }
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
    // Huy hiệu chuyển nguồn lời bài hát nhanh ở góc trên-phải khi bài có từ 2 nguồn lời trở lên.
    if st.lyrics.alternatives.len() > 1 && !st.lyrics.source.is_empty() {
        let badge_label = format!("{} \u{21BB}", st.lyrics.source);
        let badge_style = TextStyle::new(10.0).weight(Weight::Semibold).center();
        let (tw, _) = ui.c.measure(&badge_label, &badge_style, 120.0);
        let bw = (tw + 14.0).clamp(44.0, 108.0);
        let bh = 18.0;
        let br = Rect::new((area.right() - bw - 2.0).max(area.x), area.y + 1.0, bw, bh);
        let resp = ui.button(crate::ui::wid("lyrics.source_switch"), br);
        let bg_alpha = if resp.hovered { 0.24 } else { 0.14 };
        ui.c.fill_rrect(br, 9.0, notchneik_core::geom::Color::white(bg_alpha));
        ui.c.text(
            &badge_label,
            br,
            &badge_style.color(palette::TEXT.with_alpha(if resp.hovered { 0.96 } else { 0.78 })),
        );
        if resp.clicked {
            cmds.push(Command::CycleLyricsSource);
        }
    }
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

    #[test]
    fn word_utf16_ranges_handles_vietnamese_and_trailing_spaces() {
        use notchneik_core::lrc::LyricWord;
        let line = "Uh, áo da, kính";
        let words = vec![
            LyricWord {
                time_s: 0.0,
                duration_s: 0.4,
                text: "Uh, ".into(),
            },
            LyricWord {
                time_s: 0.4,
                duration_s: 0.4,
                text: "áo ".into(),
            },
            LyricWord {
                time_s: 0.8,
                duration_s: 0.4,
                text: "da, ".into(),
            },
            LyricWord {
                time_s: 1.2,
                duration_s: 0.4,
                text: "kính".into(),
            },
        ];
        assert_eq!(word_utf16_ranges(line, &words), vec![(0, 4), (4, 3), (7, 4), (11, 4)]);
    }

    #[test]
    fn word_clip_rects_merges_rows_for_wrapped_lines() {
        use notchneik_core::lrc::LyricWord;
        let words = vec![
            LyricWord {
                time_s: 0.0,
                duration_s: 1.0,
                text: "one ".into(),
            },
            LyricWord {
                time_s: 1.0,
                duration_s: 1.0,
                text: "two ".into(),
            },
            LyricWord {
                time_s: 2.0,
                duration_s: 1.0,
                text: "three".into(),
            },
        ];
        let boxes = vec![
            vec![Rect::new(0.0, 0.0, 40.0, 20.0)],
            vec![Rect::new(40.0, 0.0, 50.0, 20.0)],
            vec![Rect::new(0.0, 22.0, 60.0, 20.0)],
        ];
        let clips = word_clip_rects(&words, &boxes, 2.5);
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0], Rect::new(0.0, 0.0, 90.0, 20.0));
        assert_eq!(clips[1], Rect::new(0.0, 22.0, 30.0, 20.0));
    }
}
