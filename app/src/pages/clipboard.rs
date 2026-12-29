//! Trang Bộ nhớ tạm & Ghi chú nhanh: lịch sử sao chép kèm ghim, ảnh và kéo-thả.
//! 3; D142): chuyển đổi giữa lịch sử sao chép gần đây và ghi chú nhanh / bookmark.
//! Nhấp vào hàng bộ nhớ tạm để sao chép lại; nhấp vào ghi chú để sao chép hoặc mở link.

use crate::commands::{ClipCmd, Command, NoteCmd};
use crate::gfx::TextStyle;
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui};
use notchneik_core::cliphist::age_label;
use notchneik_core::geom::{palette, Color, Rect};
use notchneik_core::i18n::Text;

// Văn bản giao diện (đủ 3 ngôn ngữ).
const TAB_CLIP: Text = Text::new("Clipboard", "Nhớ tạm");
const TAB_NOTES: Text = Text::new("Notes", "Ghi chú");
const EMPTY: Text = Text::new("Nothing copied yet", "Chưa có nội dung nào được sao chép");
const NOTES_EMPTY: Text = Text::new("Add a quick note or link", "Thêm ghi chú nhanh hoặc liên kết");
const NOTE_PLACEHOLDER: Text = Text::new("Note or https:// link...", "Ghi chú hoặc link https://...");
const ONE: Text = Text::new("1 copied", "1 mục");
const MANY: Text = Text::new("copied", "mục");
const NOTES_ONE: Text = Text::new("1 note", "1 ghi chú");
const NOTES_MANY: Text = Text::new("notes", "ghi chú");
const COPIED: Text = Text::new("Copied", "Đã sao chép");
const IMG_LABEL: Text = Text::new("Image", "Ảnh");
const CLEAR: Text = Text::new("Clear all", "Xóa tất cả");
const SURE: Text = Text::new("Sure?", "Chắc chắn?");

/// Khoảng cách kéo chuột (dp) để kích hoạt kéo-thả OLE ra ứng dụng khác.
const DRAG_START: f32 = 4.0;
/// Kích thước thumbnail ảnh nhỏ trên mỗi hàng lịch sử.
const THUMB_W: f32 = 30.0;
const THUMB_H: f32 = 19.0;

/// Hàng trên cùng và danh sách, tương đối theo phần thân 460×156 (lề đối xứng 24 dp).
const TOP_ROW: Rect = Rect::new(24.0, 38.0, 412.0, 22.0);
const LIST: Rect = Rect::new(24.0, 64.0, 412.0, 78.0);
const NOTE_INPUT_ROW: Rect = Rect::new(24.0, 64.0, 412.0, 24.0);
const NOTE_LIST: Rect = Rect::new(24.0, 91.0, 412.0, 51.0);
const ROW_H: f32 = 25.0;
const ROW_GAP: f32 = 1.5;
const NOTE_ROW_GAP: f32 = 1.0;
/// Số hàng vừa trong danh sách lịch sử và ghi chú.
const VISIBLE: usize = 3;
const NOTES_VISIBLE: usize = 2;
const AGE_W: f32 = 40.0;
const COPIED_W: f32 = 84.0;
const BTN: f32 = 18.0;
const ICON: f32 = 11.0;
const EMPTY_ICON: f32 = 20.0;
const TEXT_SIZE: f32 = 11.5;
const AGE_SIZE: f32 = 9.5;
const PILL_H: f32 = 22.0;
const ADD_W: f32 = 26.0;
/// Thời gian chờ xác nhận Xóa tất cả và thời lượng nháy xanh khi sao chép.
const CLEAR_ARM_S: f64 = 3.0;
const COPIED_S: f64 = 1.25;

/// Màu xanh của trang (giống màu nút gạt trong Cài đặt).
pub const ACCENT: Color = Color::hex(0x0A84FF);

/// Chế độ con của trang: Lịch sử sao chép hoặc Ghi chú nhanh & Bookmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipTab {
    #[default]
    History,
    Notes,
}

/// Trạng thái tạm thời của trang.
#[derive(Debug, Default)]
pub struct ClipUi {
    /// Chế độ đang chọn.
    pub tab: ClipTab,
    /// Hàng đầu tiên đang hiển thị ở lịch sử sao chép.
    pub scroll: usize,
    /// Thời điểm hết hạn xác nhận xóa khi nhấp Xóa tất cả (0: chưa kích hoạt).
    pub clear_armed_until: f64,
    /// Id mục bộ nhớ tạm vừa sao chép và thời điểm bắt đầu hiệu ứng nháy xanh.
    pub copied_row: Option<(u64, f64)>,
    /// Nội dung nháp đang gõ ở ô thêm ghi chú.
    pub note_draft: String,
    /// Hàng đầu tiên đang hiển thị ở danh sách ghi chú.
    pub note_scroll: usize,
    /// Id ghi chú vừa sao chép và thời điểm bắt đầu hiệu ứng nháy xanh.
    pub note_copied: Option<(u64, f64)>,
}

/// Cường độ hiệu ứng nháy xanh (0..=1) cho dòng vừa sao chép, hoặc `None` khi đã hết.
fn copy_flash(started_at: f64, now: f64) -> Option<f32> {
    let dt = now - started_at;
    if !(0.0..COPIED_S).contains(&dt) {
        return None;
    }
    let fade_start = COPIED_S * 0.58;
    let k = if dt < fade_start {
        1.0
    } else {
        1.0 - ((dt - fade_start) / (COPIED_S - fade_start)) as f32
    };
    Some(k.clamp(0.0, 1.0))
}

/// Hàng đầu tiên hiển thị sau khi cuộn chuột `wheel` (dương: cuộn lên) với `n` hàng và số dòng `visible`.
fn scrolled_with(scroll: usize, wheel: f32, n: usize, visible: usize) -> usize {
    let max = n.saturating_sub(visible);
    let to = if wheel > 0.0 { scroll.saturating_sub(1) } else { scroll + 1 };
    to.min(max)
}

#[cfg(test)]
fn scrolled(scroll: usize, wheel: f32, n: usize) -> usize {
    scrolled_with(scroll, wheel, n, VISIBLE)
}

/// Nội dung hiển thị ở hàng trên cùng khi chỉ đếm số lượng bộ nhớ tạm.
fn count_label(n: usize) -> String {
    if n == 1 {
        ONE.to_string()
    } else {
        format!("{n} {MANY}")
    }
}

/// Nội dung hiển thị ở hàng trên cùng khi đếm ghi chú.
fn notes_count_label(n: usize) -> String {
    if n == 1 {
        NOTES_ONE.to_string()
    } else {
        format!("{n} {NOTES_MANY}")
    }
}

/// Vẽ thanh chuyển đổi chế độ `[ Nhớ tạm | Ghi chú ]` ở đầu hàng trên cùng.
fn draw_mode_tabs(ui: &mut Ui, cu: &mut ClipUi, row: Rect) -> f32 {
    let clip_label = TAB_CLIP.to_string();
    let note_label = TAB_NOTES.to_string();
    let clip_w = ui.pill_width(&clip_label, false, true).max(58.0);
    let note_w = ui.pill_width(&note_label, false, true).max(54.0);
    let seg_r = Rect::new(row.x, row.center().y - PILL_H / 2.0, clip_w + note_w + 4.0, PILL_H);
    ui.c.fill_rrect(seg_r, PILL_H / 2.0, Color::white(0.065));
    ui.c.stroke_rrect(seg_r.inset(0.5, 0.5), PILL_H / 2.0 - 0.5, Color::white(0.12), 1.0);

    let r1 = Rect::new(seg_r.x + 2.0, seg_r.y + 2.0, clip_w, PILL_H - 4.0);
    let r2 = Rect::new(r1.right(), seg_r.y + 2.0, note_w, PILL_H - 4.0);

    let resp1 = ui.interact(wid("clip.tab.history"), r1, CursorKind::Hand);
    let resp2 = ui.interact(wid("clip.tab.notes"), r2, CursorKind::Hand);
    let light = ui.c.look().light;
    let (chip_on_bg, chip_on_fg) = if light {
        (Color::hex(0x0F172A), Color::hex(0xFFFFFF))
    } else {
        (Color::hex(0xF8FAFC), Color::hex(0x080B12))
    };

    if cu.tab == ClipTab::History {
        ui.c.unthemed(|c| c.fill_rrect(r1, r1.h / 2.0, chip_on_bg));
    } else if resp1.hovered {
        ui.c.fill_rrect(r1, r1.h / 2.0, Color::white(0.10));
    }
    if cu.tab == ClipTab::Notes {
        ui.c.unthemed(|c| c.fill_rrect(r2, r2.h / 2.0, chip_on_bg));
    } else if resp2.hovered {
        ui.c.fill_rrect(r2, r2.h / 2.0, Color::white(0.10));
    }

    ui.c.unthemed(|c| {
        let fg1 = if cu.tab == ClipTab::History {
            chip_on_fg
        } else if light {
            Color::rgba(0.06, 0.09, 0.16, 0.62)
        } else {
            Color::white(0.66)
        };
        let fg2 = if cu.tab == ClipTab::Notes {
            chip_on_fg
        } else if light {
            Color::rgba(0.06, 0.09, 0.16, 0.62)
        } else {
            Color::white(0.66)
        };
        let w1 = if cu.tab == ClipTab::History {
            crate::gfx::Weight::Semibold
        } else {
            crate::gfx::Weight::Regular
        };
        let w2 = if cu.tab == ClipTab::Notes {
            crate::gfx::Weight::Semibold
        } else {
            crate::gfx::Weight::Regular
        };
        c.text(&clip_label, r1, &TextStyle::new(10.0).weight(w1).color(fg1).center());
        c.text(&note_label, r2, &TextStyle::new(10.0).weight(w2).color(fg2).center());
    });

    if resp1.clicked {
        cu.tab = ClipTab::History;
    } else if resp2.clicked {
        cu.tab = ClipTab::Notes;
    }
    seg_r.right() + 8.0
}

/// Vẽ trang trên `body` và xử lý tương tác đầu vào.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let row = at(TOP_ROW);
    let after_tabs_x = draw_mode_tabs(ui, &mut st.ui.clipboard, row);

    match st.ui.clipboard.tab {
        ClipTab::History => draw_history(ui, st, body, row, after_tabs_x),
        ClipTab::Notes => draw_notes(ui, st, body, row, after_tabs_x),
    }
}

fn draw_history(ui: &mut Ui, st: &mut AppState, body: Rect, row: Rect, after_tabs_x: f32) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let now = ui.now;
    let wall = st.wall as i64;
    let mut cmds = Vec::new();
    let cu = &mut st.ui.clipboard;
    if cu.clear_armed_until != 0.0 && now > cu.clear_armed_until {
        cu.clear_armed_until = 0.0;
    }
    if cu.copied_row.is_some_and(|(_, at)| copy_flash(at, now).is_none()) {
        cu.copied_row = None;
    }
    let copied_row = cu.copied_row;

    let n = st.clips.items.len();
    let list = at(LIST);
    if n == 0 {
        cu.scroll = 0;
        let icon = Rect::new(
            list.center().x - EMPTY_ICON / 2.0,
            list.center().y - EMPTY_ICON,
            EMPTY_ICON,
            EMPTY_ICON,
        );
        ui.c.icon(Icon::Clipboard, icon, palette::TEXT_FAINT);
        let text = Rect::new(list.x, icon.bottom() + 4.0, list.w, 16.0);
        ui.c.text(&EMPTY, text, &TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM).center());
        return;
    }

    if n > VISIBLE {
        let w = ui.wheel_in(list);
        if w != 0.0 {
            cu.scroll = scrolled_with(cu.scroll, w, n, VISIBLE);
        }
    }
    cu.scroll = cu.scroll.min(n.saturating_sub(VISIBLE));
    let first = cu.scroll;

    for (row_i, clip) in st.clips.ordered().skip(first).take(VISIBLE).enumerate() {
        let r = Rect::new(list.x, list.y + row_i as f32 * (ROW_H + ROW_GAP), list.w, ROW_H);
        let id = clip.id;
        let resp = ui.interact(wid_n("clip.row", id), r, CursorKind::Hand);
        let pin_r = Rect::new(r.x + 4.0, r.center().y - BTN / 2.0, BTN, BTN);
        let close_r = Rect::new(r.right() - BTN - 4.0, r.center().y - BTN / 2.0, BTN, BTN);
        let over = resp.hovered || ui.hovered(pin_r) || ui.hovered(close_r);
        let flash = copied_row.filter(|(cid, _)| *cid == id).and_then(|(_, at)| copy_flash(at, now));
        if let Some(k) = flash {
            ui.c.fill_rrect(r, 10.0, palette::GREEN.with_alpha(0.18 * k));
            ui.c.stroke_rrect(r.inset(0.5, 0.5), 9.5, palette::GREEN.with_alpha(0.55 * k), 1.0);
            ui.request_anim();
        } else if over {
            ui.c.fill_rrect(r, 10.0, Color::white(0.09));
            ui.c.stroke_rrect(r.inset(0.5, 0.5), 9.5, Color::white(0.12), 1.0);
        }
        if clip.pinned || over {
            let (icon, color) = if clip.pinned {
                (Icon::PinFill, ACCENT)
            } else {
                (Icon::Pin, palette::TEXT_DIM)
            };
            if ui.icon_button(wid_n("clip.pin", id), pin_r, icon, color, ICON).clicked {
                cmds.push(Command::Clip(ClipCmd::Pin(id, !clip.pinned)));
            }
        }
        let text_x = pin_r.right() + 4.0;
        let right = if over && flash.is_none() {
            close_r.x - 4.0
        } else {
            r.right() - 8.0
        };
        let meta_w = if flash.is_some() { COPIED_W } else { AGE_W };
        let age_r = Rect::new(right - meta_w, r.y, meta_w, r.h);
        if let Some(meta) = clip.image {
            let thumb_r = Rect::new(text_x, r.center().y - THUMB_H / 2.0, THUMB_W, THUMB_H);
            match st.clip_images.get(&id) {
                Some(img) => ui.c.image(&img.thumb, thumb_r, 4.0),
                None => {
                    ui.c.fill_rrect(thumb_r, 4.0, palette::SURFACE);
                    ui.c.icon(Icon::Monitor, Rect::from_center(thumb_r.center(), 10.0, 10.0), palette::TEXT_FAINT);
                }
            }
            ui.c.stroke_rrect(thumb_r.inset(0.5, 0.5), 3.5, Color::white(0.18), 1.0);
            let label_x = thumb_r.right() + 6.0;
            let text_r = Rect::new(label_x, r.y, (age_r.x - 6.0 - label_x).max(0.0), r.h);
            let label = format!("{} · {}×{}", IMG_LABEL, meta.width, meta.height);
            ui.c.text(&label, text_r, &TextStyle::new(TEXT_SIZE).color(palette::TEXT));
        } else {
            let text_r = Rect::new(text_x, r.y, (age_r.x - 6.0 - text_x).max(0.0), r.h);
            ui.c.text(&clip.line, text_r, &TextStyle::new(TEXT_SIZE).color(palette::TEXT));
        }
        if let Some(k) = flash {
            ui.c.text(
                &format!("✓ {COPIED}"),
                age_r,
                &TextStyle::new(AGE_SIZE).color(palette::GREEN.with_alpha(0.35 + 0.65 * k)).right(),
            );
        } else {
            ui.c.text(
                &age_label(wall, clip.at),
                age_r,
                &TextStyle::new(AGE_SIZE).color(palette::TEXT_FAINT).right(),
            );
        }
        if let Some((dx, dy)) = resp.drag {
            if dx * dx + dy * dy >= DRAG_START * DRAG_START {
                cmds.push(Command::Clip(ClipCmd::DragOut(id)));
            }
        }
        let on_btn = ui.hovered(pin_r) || (flash.is_none() && ui.hovered(close_r));
        if over
            && flash.is_none()
            && ui
                .icon_button(wid_n("clip.close", id), close_r, Icon::Close, palette::TEXT_DIM, 8.0)
                .clicked
        {
            cmds.push(Command::Clip(ClipCmd::Remove(id)));
        } else if resp.clicked && !on_btn {
            cmds.push(Command::Clip(ClipCmd::Copy(id)));
            st.ui.clipboard.copied_row = Some((id, now));
        }
    }

    let cu = &mut st.ui.clipboard;
    let mut right_limit = row.right();
    if st.clips.items.iter().any(|c| !c.pinned) {
        let armed = cu.clear_armed_until > 0.0;
        let label = if armed { SURE } else { CLEAR };
        let w = ui.pill_width(&label, false, true);
        let r = Rect::new(row.right() - w, row.center().y - PILL_H / 2.0, w, PILL_H);
        let style = if armed {
            PillStyle::UtilityAccent(palette::RED)
        } else {
            PillStyle::Utility
        };
        if ui.pill(wid("clip.clear"), r, &label, None, style).clicked {
            if armed {
                cu.clear_armed_until = 0.0;
                cu.scroll = 0;
                cmds.push(Command::Clip(ClipCmd::Clear));
            } else {
                cu.clear_armed_until = now + CLEAR_ARM_S;
            }
        }
        right_limit = r.x - 6.0;
    }
    let label_r = Rect::new(after_tabs_x, row.y, (right_limit - after_tabs_x).max(0.0), row.h);
    ui.c.text(&count_label(n), label_r, &TextStyle::new(10.5).color(palette::TEXT_DIM).right());

    st.cmds.extend(cmds);
}

fn draw_notes(ui: &mut Ui, st: &mut AppState, body: Rect, row: Rect, after_tabs_x: f32) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let now = ui.now;
    let mut cmds = Vec::new();
    let cu = &mut st.ui.clipboard;
    if cu.note_copied.is_some_and(|(_, at)| copy_flash(at, now).is_none()) {
        cu.note_copied = None;
    }

    // Bộ đếm ghi chú ở bên phải thanh chuyển chế độ.
    let n = st.store.notes.items.len();
    let info_r = Rect::new(after_tabs_x, row.y, (row.right() - after_tabs_x).max(0.0), row.h);
    if n > 0 {
        ui.c.text(
            &notes_count_label(n),
            info_r,
            &TextStyle::new(10.5).color(palette::TEXT_DIM).right(),
        );
    }

    // Hàng nhập ghi chú nhanh hoặc dán link.
    let input_row = at(NOTE_INPUT_ROW);
    let field_r = Rect::new(input_row.x, input_row.y, input_row.w - ADD_W - 5.0, input_row.h);
    let add_r = Rect::new(field_r.right() + 5.0, input_row.y, ADD_W, input_row.h);
    let placeholder = NOTE_PLACEHOLDER.to_string();
    let resp = ui.text_field(
        wid("note.input"),
        field_r,
        &mut cu.note_draft,
        &placeholder,
        notchneik_core::notes::MAX_NOTE_CHARS,
    );
    let can_add = !cu.note_draft.trim().is_empty();
    let add_style = if can_add {
        PillStyle::Primary(palette::AURORA_CYAN)
    } else {
        PillStyle::Utility
    };
    let add_clicked = ui.pill(wid("note.add"), add_r, "", Some(Icon::Plus), add_style).clicked;
    if (resp.submitted || add_clicked) && can_add {
        let text = std::mem::take(&mut cu.note_draft);
        cmds.push(Command::Note(NoteCmd::Add(text)));
        cu.note_scroll = 0;
    }

    let list = at(NOTE_LIST);
    if n == 0 {
        cu.note_scroll = 0;
        let text = Rect::new(list.x, list.center().y - 8.0, list.w, 16.0);
        ui.c.text(&NOTES_EMPTY, text, &TextStyle::new(10.5).color(palette::TEXT_FAINT).center());
        st.cmds.extend(cmds);
        return;
    }

    if n > NOTES_VISIBLE {
        let w = ui.wheel_in(list);
        if w != 0.0 {
            cu.note_scroll = scrolled_with(cu.note_scroll, w, n, NOTES_VISIBLE);
        }
    }
    cu.note_scroll = cu.note_scroll.min(n.saturating_sub(NOTES_VISIBLE));
    let first = cu.note_scroll;

    let note_copied = cu.note_copied;
    let ordered: Vec<_> = st
        .store
        .notes
        .ordered()
        .into_iter()
        .skip(first)
        .take(NOTES_VISIBLE)
        .cloned()
        .collect();
    for (row_i, item) in ordered.iter().enumerate() {
        let r = Rect::new(list.x, list.y + row_i as f32 * (ROW_H + NOTE_ROW_GAP), list.w, ROW_H);
        let id = item.id;
        let is_url = item.is_url();
        let row_resp = ui.interact(wid_n("note.row", id), r, CursorKind::Hand);
        let pin_r = Rect::new(r.x + 4.0, r.center().y - BTN / 2.0, BTN, BTN);
        let close_r = Rect::new(r.right() - BTN - 4.0, r.center().y - BTN / 2.0, BTN, BTN);
        let copy_r = Rect::new(close_r.x - BTN - 2.0, r.center().y - BTN / 2.0, BTN, BTN);
        let over = row_resp.hovered || ui.hovered(pin_r) || ui.hovered(close_r) || (is_url && ui.hovered(copy_r));
        let flash = note_copied.filter(|(nid, _)| *nid == id).and_then(|(_, at)| copy_flash(at, now));

        if let Some(k) = flash {
            ui.c.fill_rrect(r, 10.0, palette::GREEN.with_alpha(0.18 * k));
            ui.c.stroke_rrect(r.inset(0.5, 0.5), 9.5, palette::GREEN.with_alpha(0.55 * k), 1.0);
            ui.request_anim();
        } else if over {
            ui.c.fill_rrect(r, 10.0, Color::white(0.09));
            ui.c.stroke_rrect(r.inset(0.5, 0.5), 9.5, Color::white(0.12), 1.0);
        } else if is_url {
            ui.c.fill_rrect(r, 10.0, palette::AURORA_SKY.with_alpha(0.07));
        }

        // Nút ghim bên trái.
        if item.pinned || over {
            let (icon, color) = if item.pinned {
                (Icon::PinFill, palette::AURORA_CYAN)
            } else {
                (Icon::Pin, palette::TEXT_DIM)
            };
            if ui.icon_button(wid_n("note.pin", id), pin_r, icon, color, ICON).clicked {
                cmds.push(Command::Note(NoteCmd::TogglePin(id)));
            }
        } else if is_url {
            ui.c.icon(
                Icon::Open,
                Rect::from_center(pin_r.center(), 10.0, 10.0),
                palette::AURORA_CYAN.with_alpha(0.8),
            );
        }

        let text_x = pin_r.right() + 4.0;
        let right = if let Some(k) = flash {
            let badge_r = Rect::new(r.right() - 8.0 - COPIED_W, r.y, COPIED_W, r.h);
            ui.c.text(
                &format!("✓ {COPIED}"),
                badge_r,
                &TextStyle::new(AGE_SIZE).color(palette::GREEN.with_alpha(0.35 + 0.65 * k)).right(),
            );
            badge_r.x - 6.0
        } else if over {
            if is_url {
                copy_r.x - 4.0
            } else {
                close_r.x - 4.0
            }
        } else {
            r.right() - 8.0
        };
        let text_r = Rect::new(text_x, r.y, (right - text_x).max(0.0), r.h);
        let tc = if is_url { palette::AURORA_CYAN } else { palette::TEXT };
        let one_line = item.text.replace(['\r', '\n'], " ");
        ui.c.text(&one_line, text_r, &TextStyle::new(TEXT_SIZE).color(tc));

        let mut action_hit = false;
        if over && flash.is_none() {
            if is_url
                && ui
                    .icon_button(wid_n("note.copy", id), copy_r, Icon::Copy, palette::TEXT_DIM, 10.0)
                    .clicked
            {
                cmds.push(Command::Note(NoteCmd::Copy(item.text.clone())));
                st.ui.clipboard.note_copied = Some((id, now));
                action_hit = true;
            }
            if ui
                .icon_button(wid_n("note.close", id), close_r, Icon::Close, palette::TEXT_DIM, 8.0)
                .clicked
            {
                cmds.push(Command::Note(NoteCmd::Remove(id)));
                action_hit = true;
            }
        }
        if let Some((dx, dy)) = row_resp.drag {
            if dx * dx + dy * dy >= DRAG_START * DRAG_START {
                cmds.push(Command::Note(NoteCmd::DragOut(item.text.clone())));
            }
        }
        let on_btn = ui.hovered(pin_r) || (flash.is_none() && (ui.hovered(close_r) || (is_url && ui.hovered(copy_r))));
        if row_resp.clicked && !action_hit && !on_btn {
            if is_url {
                cmds.push(Command::Note(NoteCmd::OpenUrl(item.text.clone())));
            } else {
                cmds.push(Command::Note(NoteCmd::Copy(item.text.clone())));
                st.ui.clipboard.note_copied = Some((id, now));
            }
        }
    }

    st.cmds.extend(cmds);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_moves_one_row_and_stays_inside() {
        assert_eq!(scrolled(0, -1.0, 10), 1);
        assert_eq!(scrolled(1, 1.0, 10), 0);
        assert_eq!(scrolled(0, 1.0, 10), 0, "không vượt quá đầu");
        assert_eq!(scrolled(7, -1.0, 10), 7, "không vượt quá cuối: 10 - 3");
        assert_eq!(scrolled(0, -1.0, 2), 0, "vừa đủ tất cả");
    }

    #[test]
    fn the_count_is_singular_for_one() {
        assert_eq!(count_label(1), "1 copied");
        assert_eq!(count_label(4), "4 copied");
    }
}
