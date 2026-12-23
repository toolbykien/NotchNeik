//! Trang Bộ nhớ tạm (spec `2026-12-21-rustyfiles-portapapeles-design.md`,
//! 3; D142): nội dung văn bản sao chép gần đây, các mục đã ghim ở trên cùng.
//! Nhấp vào một hàng để sao chép lại; biểu tượng ghim để cố định; ✕ để xóa;
//! Xóa tất cả (kích hoạt trong 3 s, giống Kệ tệp) xóa các mục chưa ghim.

use crate::commands::{ClipCmd, Command};
use crate::gfx::TextStyle;
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui};
use notchneik_core::cliphist::age_label;
use notchneik_core::geom::{palette, Color, Rect};
use notchneik_core::i18n::Text;

// Văn bản giao diện.
const EMPTY: Text = Text::new(
    "Todavía no se ha copiado nada",
    "Nothing copied yet",
    "Chưa có nội dung nào được sao chép",
);
const ONE: Text = Text::new("1 copiado", "1 copied", "1 mục");
const MANY: Text = Text::new("copiados", "copied", "mục");
const COPIED: Text = Text::new("Copiado", "Copied", "Đã sao chép");
const CLEAR: Text = Text::new("Borrar todo", "Clear all", "Xóa tất cả");
const SURE: Text = Text::new("¿Seguro?", "Sure?", "Chắc chắn?");

/// Hàng trên cùng và danh sách, tương đối theo phần thân (giống Kệ tệp).
const TOP_ROW: Rect = Rect::new(40.0, 36.0, 340.0, 18.0);
const LIST: Rect = Rect::new(40.0, 58.0, 340.0, 66.0);
const ROW_H: f32 = 22.0;
/// Số hàng vừa trong danh sách.
const VISIBLE: usize = 3;
const AGE_W: f32 = 40.0;
const BTN: f32 = 18.0;
const ICON: f32 = 11.0;
const EMPTY_ICON: f32 = 18.0;
const TEXT_SIZE: f32 = 11.5;
const AGE_SIZE: f32 = 9.5;
const PILL_H: f32 = 20.0;
/// Thời gian chờ xác nhận Xóa tất cả và thời gian hiển thị "Đã sao chép".
const CLEAR_ARM_S: f64 = 3.0;
const COPIED_S: f64 = 1.5;

/// Màu xanh của trang (giống màu nút gạt trong Cài đặt).
pub const ACCENT: Color = Color::hex(0x0A84FF);

/// Trạng thái tạm thời của trang.
#[derive(Debug, Default)]
pub struct ClipUi {
    /// Hàng đầu tiên đang hiển thị.
    pub scroll: usize,
    /// Thời điểm hết hạn xác nhận xóa khi nhấp Xóa tất cả (0: chưa kích hoạt).
    pub clear_armed_until: f64,
    /// Thời điểm hết hạn hiển thị "Đã sao chép" ở hàng trên cùng.
    pub copied_until: f64,
}

/// Hàng đầu tiên hiển thị sau khi cuộn chuột `wheel` (dương: cuộn lên) với
/// `n` hàng.
fn scrolled(scroll: usize, wheel: f32, n: usize) -> usize {
    let max = n.saturating_sub(VISIBLE);
    let to = if wheel > 0.0 { scroll.saturating_sub(1) } else { scroll + 1 };
    to.min(max)
}

/// Nội dung hiển thị ở hàng trên cùng khi chỉ đếm số lượng.
fn count_label(n: usize) -> String {
    if n == 1 {
        ONE.to_string()
    } else {
        format!("{n} {MANY}")
    }
}

/// Vẽ trang trên `body` và xử lý tương tác đầu vào.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let now = ui.now;
    let wall = st.wall as i64;
    let mut cmds = Vec::new();
    let cu = &mut st.ui.clipboard;
    if cu.clear_armed_until != 0.0 && now > cu.clear_armed_until {
        cu.clear_armed_until = 0.0;
    }

    let n = st.clips.items.len();
    let list = at(LIST);
    if n == 0 {
        cu.scroll = 0;
        let content = Rect::new(list.x, at(TOP_ROW).y, list.w, list.bottom() - at(TOP_ROW).y);
        let icon = Rect::new(
            content.center().x - EMPTY_ICON / 2.0,
            content.center().y - EMPTY_ICON,
            EMPTY_ICON,
            EMPTY_ICON,
        );
        ui.c.icon(Icon::Clipboard, icon, palette::TEXT_FAINT);
        let text = Rect::new(content.x, icon.bottom() + 4.0, content.w, 16.0);
        ui.c.text(&EMPTY, text, &TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM).center());
        return;
    }

    // Con lăn chỉ cuộn khi không hiển thị hết; nếu vừa đủ thì chuyển trang.
    if n > VISIBLE {
        let w = ui.wheel_in(list);
        if w != 0.0 {
            cu.scroll = scrolled(cu.scroll, w, n);
        }
    }
    cu.scroll = cu.scroll.min(n.saturating_sub(VISIBLE));
    let first = cu.scroll;

    for (row, clip) in st.clips.ordered().skip(first).take(VISIBLE).enumerate() {
        let r = Rect::new(list.x, list.y + row as f32 * ROW_H, list.w, ROW_H);
        let id = clip.id;
        let resp = ui.interact(wid_n("clip.row", id), r, CursorKind::Hand);
        let pin_r = Rect::new(r.x, r.center().y - BTN / 2.0, BTN, BTN);
        let close_r = Rect::new(r.right() - BTN, r.center().y - BTN / 2.0, BTN, BTN);
        let over = resp.hovered || ui.hovered(pin_r) || ui.hovered(close_r);
        if over {
            ui.c.fill_rrect(r, 8.0, Color::white(0.08));
            ui.c.stroke_rrect(r.inset(0.5, 0.5), 7.5, Color::white(0.10), 1.0);
        }
        // Nút ghim: luôn hiện với mục đã ghim, hiện khi di chuột với mục khác.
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
        let right = if over { close_r.x - 4.0 } else { r.right() };
        let age_r = Rect::new(right - AGE_W, r.y, AGE_W, r.h);
        let text_r = Rect::new(text_x, r.y, (age_r.x - 6.0 - text_x).max(0.0), r.h);
        ui.c.text(&clip.line, text_r, &TextStyle::new(TEXT_SIZE).color(palette::TEXT));
        ui.c.text(
            &age_label(wall, clip.at),
            age_r,
            &TextStyle::new(AGE_SIZE).color(palette::TEXT_FAINT).right(),
        );
        if over
            && ui
                .icon_button(wid_n("clip.close", id), close_r, Icon::Close, palette::TEXT_DIM, 8.0)
                .clicked
        {
            cmds.push(Command::Clip(ClipCmd::Remove(id)));
        } else if resp.clicked && !ui.hovered(pin_r) && !ui.hovered(close_r) {
            cmds.push(Command::Clip(ClipCmd::Copy(id)));
            st.ui.clipboard.copied_until = now + COPIED_S;
        }
    }

    // Hàng trên cùng: bộ đếm (hoặc "Đã sao chép") và nút Xóa tất cả nếu còn mục chưa ghim.
    let cu = &mut st.ui.clipboard;
    let row = at(TOP_ROW);
    let mut left = row.right();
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
        left = r.x;
    }
    let label_r = Rect::new(row.x, row.y, (left - 6.0 - row.x).max(0.0), row.h);
    if now < cu.copied_until {
        ui.c.text(&COPIED, label_r, &TextStyle::new(TEXT_SIZE).color(ACCENT));
    } else {
        ui.c.text(&count_label(n), label_r, &TextStyle::new(TEXT_SIZE).color(palette::TEXT_DIM));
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
        assert_eq!(count_label(1), "1 copiado");
        assert_eq!(count_label(4), "4 copiados");
    }
}
