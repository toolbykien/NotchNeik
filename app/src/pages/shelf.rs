//! Trang Shelf (đặc tả Shelf 6.1 và 6.4, D82): hàng trên cùng với
//! bộ đếm (hoặc tên thẻ dưới con trỏ), Select và Clear; và
//! dải thẻ cuộn ngang bằng con lăn chuột.

use crate::commands::{Command, ShelfCmd};
use crate::gfx::{Canvas, Image, TextStyle};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui};
use notchneik_core::geom::{palette, Color, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::shelf::{drop_label, fmt_size, path_name, DropVerdict, ItemKind, PathInfo, Selection, ShelfItem};
use notchneik_core::shelf_layout::{card_rect, close_rect, max_scroll, scroll_by, thumb_rect, visible_range, STRIP, TOP_ROW, VISIBLE};

// Chuỗi văn bản giao diện.
const ONE_ITEM: Text = Text::new("1 elemento", "1 item", "1 mục");
const ITEMS: Text = Text::new("elementos", "items", "mục");
const SELECT: Text = Text::new("Elegir", "Select", "Chọn");
const CLEAR: Text = Text::new("Quitar todo", "Remove all", "Bỏ tất cả");
const SURE: Text = Text::new("¿Seguro?", "Sure?", "Chắc chắn?");
const SELECTED: Text = Text::new("elegidos", "selected", "đã chọn");
const SELECTED_ONE: Text = Text::new("elegido", "selected", "đã chọn");
const REMOVE: Text = Text::new("Quitar", "Remove", "Bỏ");
const DONE: Text = Text::new("Hecho", "Done", "Xong");
const FOLDER: Text = Text::new("Carpeta", "Folder", "Thư mục");
const MISSING: Text = Text::new("No está", "Missing", "Không thấy");
const EMPTY: Text = Text::new(
    "Suelte aquí archivos o carpetas",
    "Drop files or folders here",
    "Thả tệp hoặc thư mục vào đây",
);

/// Khoảng cách cần di chuyển con trỏ khi đang nhấn giữ thẻ để bắt đầu
/// kéo nó ra (giống kéo một công việc trong trình lập kế hoạch, D74).
const DRAG_START: f32 = 4.0;
/// Thời lượng hiệu ứng làm trống (D86).
const CLEAR_S: f64 = 0.22;
/// Khoảng cách các thẻ trồi lên khi làm trống.
const CLEAR_RISE: f32 = 10.0;
/// Thời gian Clear ở trạng thái chờ xác nhận ("Sure?") đợi cú nhấp thứ hai (D82).
const CLEAR_ARM_S: f64 = 3.0;
/// Độ mờ của thẻ có tệp không còn tồn tại.
const MISSING_ALPHA: f32 = 0.38;

const ROW_SIZE: f32 = 11.5;
const NAME_SIZE: f32 = 10.0;
const META_SIZE: f32 = 9.0;
const PILL_H: f32 = 20.0;
const PILL_GAP: f32 = 6.0;
const THUMB_RADIUS: f32 = 8.0;
const ICON_SIZE: f32 = 20.0;
const CLOSE_ICON: f32 = 8.0;
const EMPTY_ICON: f32 = 18.0;

/// Vùng thả, tính tương đối theo phần thân (D83).
const DROP_ZONE: Rect = Rect::new(30.0, 34.0, 360.0, 90.0);
const DROP_RADIUS: f32 = 14.0;
const DROP_SIZE: f32 = 12.0;

/// Màu tím của phần chọn và vùng thả.
pub const ACCENT: Color = palette::TASK_VIOLET;

/// Trạng thái tạm thời của trang.
#[derive(Debug, Default)]
pub struct ShelfUi {
    /// Độ cuộn của dải thẻ, tính bằng dp.
    pub scroll: f32,
    pub selection: Selection,
    /// Mốc thời gian cho tới khi một cú nhấp vào Clear làm trống Shelf (0: chưa kích hoạt).
    pub clear_armed_until: f64,
    /// Đang làm trống: thời điểm bắt đầu, các thẻ trước đó và độ cuộn.
    /// Shelf đã trống sẵn; phần này chỉ vẽ hiệu ứng biến mất (D86).
    pub clearing: Option<(f64, Vec<ShelfItem>, f32)>,
}

/// Tiến độ hiện tại của hiệu ứng làm trống (0..1), hoặc None khi kết thúc.
fn clear_progress(started: f64, now: f64) -> Option<f32> {
    let t = now - started;
    (t < CLEAR_S).then(|| ((t / CLEAR_S) as f32).max(0.0))
}

/// Mặt trước một thẻ: ảnh thu nhỏ hoặc biểu tượng, tên và dòng bên dưới.
fn card_face(c: &mut Canvas, card: Rect, name: &str, meta: &str, folder: bool, thumb: Option<&Image>) {
    let t = thumb_rect(card);
    c.fill_rrect(t, THUMB_RADIUS, Color::white(0.09));
    match thumb {
        Some(img) => c.image(img, t, THUMB_RADIUS),
        None => {
            let icon = if folder { Icon::Folder } else { Icon::File };
            c.icon(icon, Rect::from_center(t.center(), ICON_SIZE, ICON_SIZE), palette::TEXT_DIM);
        }
    }
    c.stroke_rrect(t.inset(0.5, 0.5), THUMB_RADIUS - 0.5, Color::white(0.12), 1.0);
    let name_r = Rect::new(card.x + 2.0, t.bottom() + 3.0, card.w - 4.0, 13.0);
    c.text(name, name_r, &TextStyle::new(NAME_SIZE).color(palette::TEXT).center());
    let meta_r = Rect::new(card.x + 2.0, name_r.bottom(), card.w - 4.0, 12.0);
    c.text(meta, meta_r, &TextStyle::new(META_SIZE).color(palette::TEXT_FAINT).center());
}

/// Nội dung dòng bên dưới một thẻ.
fn meta(item: &ShelfItem, info: Option<&PathInfo>) -> String {
    match (item.kind, info) {
        (_, Some(PathInfo::Missing)) => MISSING.to_string(),
        (ItemKind::Folder, _) | (_, Some(PathInfo::Folder)) => FOLDER.to_string(),
        (_, Some(PathInfo::File(n))) => fmt_size(*n),
        (ItemKind::File, None) => String::new(),
    }
}

fn info<'a>(st: &'a AppState, item: &ShelfItem) -> Option<&'a PathInfo> {
    st.shelf_info.get(&item.path)
}

/// Vẽ trang lên `body` và xử lý đầu vào của nó.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
    let mut cmds = Vec::new();
    let now = ui.now;

    // Những mục không còn trong Shelf sẽ bị loại khỏi vùng chọn.
    let order: Vec<u64> = st.store.shelf.items.iter().map(|i| i.id).collect();
    st.ui.shelf.selection.retain(&order);
    if st.ui.shelf.clear_armed_until != 0.0 && now > st.ui.shelf.clear_armed_until {
        st.ui.shelf.clear_armed_until = 0.0;
    }

    // Đang kéo thả tệp phía trên: chỉ hiện vùng thả, cùng kết quả sẽ
    // xảy ra khi thả (D83).
    if let Some(v) = st.drop_zone {
        draw_drop_zone(ui, at(DROP_ZONE), v);
        return;
    }

    let n = order.len();
    let strip = at(STRIP);
    // Đang làm trống: các thẻ trước đó trồi lên và mờ dần (D86).
    if let Some((started, ghosts, ghost_scroll)) = &st.ui.shelf.clearing {
        if let Some(p) = clear_progress(*started, now) {
            ui.c.clip(strip);
            for i in visible_range(ghosts.len(), *ghost_scroll) {
                let item = &ghosts[i];
                let card = card_rect(body, i, *ghost_scroll).offset(0.0, -CLEAR_RISE * p);
                let info = info(st, item);
                let folder = item.kind == ItemKind::Folder || matches!(info, Some(PathInfo::Folder));
                let thumb = st.shelf_thumbs.get(&item.path).and_then(|t| t.clone());
                let (name, meta) = (path_name(&item.path), meta(item, info));
                ui.c.with_alpha(1.0 - p, |c| card_face(c, card, &name, &meta, folder, thumb.as_ref()));
            }
            ui.c.unclip();
            ui.request_anim();
            return;
        }
        st.ui.shelf.clearing = None;
    }
    if n == 0 {
        st.ui.shelf.scroll = 0.0;
        st.ui.shelf.selection.exit();
        let content = Rect::new(strip.x, at(TOP_ROW).y, strip.w, strip.bottom() - at(TOP_ROW).y);
        let icon = Rect::new(
            content.center().x - EMPTY_ICON / 2.0,
            content.center().y - EMPTY_ICON,
            EMPTY_ICON,
            EMPTY_ICON,
        );
        ui.c.icon(Icon::Tray, icon, palette::TEXT_FAINT);
        let text = Rect::new(content.x, icon.bottom() + 4.0, content.w, 16.0);
        ui.c.text(&EMPTY, text, &TextStyle::new(ROW_SIZE).color(palette::TEXT_DIM).center());
        return;
    }

    // Con lăn chỉ cuộn khi không chứa hết tất cả; nếu vừa hết thì chuyển trang.
    if n > VISIBLE {
        let w = ui.wheel_in(strip);
        if w != 0.0 {
            st.ui.shelf.scroll = scroll_by(st.ui.shelf.scroll, w, n);
        }
    }
    st.ui.shelf.scroll = st.ui.shelf.scroll.clamp(0.0, max_scroll(n));
    let scroll = st.ui.shelf.scroll;

    // Các thẻ, được cắt gọn trong phạm vi dải thẻ.
    let mut hovered: Option<usize> = None;
    let mut close_for: Option<(u64, Rect)> = None;
    let mut want = Vec::new();
    ui.c.clip(strip);
    for i in visible_range(n, scroll) {
        let item = &st.store.shelf.items[i];
        let card = card_rect(body, i, scroll);
        let id = item.id;
        let resp = ui.interact(wid_n("shelf.card", id), card.inset(1.0, 0.0), CursorKind::Hand);
        let close = close_rect(card);
        if resp.hovered || ui.hovered(close) {
            hovered = Some(i);
            close_for = Some((id, close));
        }
        let info = info(st, item);
        let missing = matches!(info, Some(PathInfo::Missing));
        let selected = st.ui.shelf.selection.contains(id);
        if resp.hovered {
            ui.c.fill_rrect(card.inset(1.0, -1.0), 8.0, Color::white(0.06));
        }
        let alpha = if missing { MISSING_ALPHA } else { 1.0 };
        let name = path_name(&item.path);
        let meta = meta(item, info);
        let folder = item.kind == ItemKind::Folder || matches!(info, Some(PathInfo::Folder));
        // Ảnh thu nhỏ chỉ tạo cho các tệp đang hiển thị và không bị thiếu (D84).
        let thumb = if folder || missing {
            None
        } else {
            match st.shelf_thumbs.get(&item.path) {
                Some(t) => t.clone(),
                None => {
                    want.push(item.path.clone());
                    None
                }
            }
        };
        ui.c.with_alpha(alpha, |c| card_face(c, card, &name, &meta, folder, thumb.as_ref()));
        // Nhấn giữ và di chuyển 4 dp: kéo nó ra, cùng các mục khác đã chọn nếu thẻ này
        // nằm trong vùng chọn (D85). Thẻ bị thiếu không kéo ra được.
        if let Some((dx, dy)) = resp.drag {
            if dx * dx + dy * dy >= DRAG_START * DRAG_START && !missing {
                let ids = if selected {
                    order.iter().copied().filter(|i| st.ui.shelf.selection.contains(*i)).collect()
                } else {
                    vec![id]
                };
                cmds.push(Command::Shelf(ShelfCmd::DragOut(ids)));
            }
        }
        if selected {
            ui.c.stroke_rrect(thumb_rect(card).inset(-2.0, -2.0), THUMB_RADIUS + 2.0, ACCENT, 2.0);
        }
        if resp.clicked {
            let sel = &mut st.ui.shelf.selection;
            if ui.input.shift {
                sel.extend_to(id, &order);
            } else if sel.on || ui.input.ctrl {
                sel.toggle(id);
            } else if !missing {
                // Nhấp một lần sẽ mở bằng chương trình mặc định; thẻ bị thiếu không làm gì.
                cmds.push(Command::Shelf(ShelfCmd::Open(id)));
            }
        }
    }
    ui.c.unclip();
    if !want.is_empty() {
        cmds.push(Command::Shelf(ShelfCmd::WantThumbs(want)));
    }

    // Nút ✕ của thẻ dưới con trỏ, nằm ngoài vùng cắt: nhô lên phía trên.
    if let Some((id, close)) = close_for.filter(|(_, r)| r.center().x >= strip.x && r.center().x <= strip.right()) {
        let resp = ui.button(wid_n("shelf.close", id), close);
        let fill = if resp.hovered { Color::white(0.40) } else { Color::white(0.28) };
        ui.c.fill_circle(close.center(), close.w / 2.0, fill);
        ui.c.icon(
            Icon::Close,
            Rect::from_center(close.center(), CLOSE_ICON, CLOSE_ICON),
            palette::TEXT,
        );
        if resp.clicked {
            cmds.push(Command::Shelf(ShelfCmd::Remove(vec![id])));
        }
    }

    // Hàng trên cùng.
    let row = at(TOP_ROW);
    let pill_r = |ui: &mut Ui, right: f32, label: &str| {
        let w = ui.pill_width(label, false, true);
        Rect::new(right - w, row.center().y - PILL_H / 2.0, w, PILL_H)
    };
    let sel_on = st.ui.shelf.selection.on;
    let mut left = row.right();
    if sel_on {
        let done_r = pill_r(ui, left, &DONE);
        if ui.pill(wid("shelf.done"), done_r, &DONE, None, PillStyle::Primary(ACCENT)).clicked {
            st.ui.shelf.selection.exit();
        }
        let remove_r = pill_r(ui, done_r.x - PILL_GAP, &REMOVE);
        if ui.pill(wid("shelf.remove"), remove_r, &REMOVE, None, PillStyle::Utility).clicked {
            let ids = st.ui.shelf.selection.ids().to_vec();
            if !ids.is_empty() {
                cmds.push(Command::Shelf(ShelfCmd::Remove(ids)));
            }
            st.ui.shelf.selection.exit();
        }
        left = remove_r.x;
    } else {
        let armed = st.ui.shelf.clear_armed_until > 0.0;
        let clear_label = if armed { SURE } else { CLEAR };
        let clear_r = pill_r(ui, left, &clear_label);
        let style = if armed {
            PillStyle::UtilityAccent(palette::RED)
        } else {
            PillStyle::Utility
        };
        if ui.pill(wid("shelf.clear"), clear_r, &clear_label, None, style).clicked {
            if armed {
                st.ui.shelf.clear_armed_until = 0.0;
                // Làm trống ngay; trang chỉ vẽ hiệu ứng biến mất.
                st.ui.shelf.clearing = Some((now, st.store.shelf.items.clone(), scroll));
                cmds.push(Command::Shelf(ShelfCmd::Clear));
            } else {
                st.ui.shelf.clear_armed_until = now + CLEAR_ARM_S;
            }
        }
        let select_r = pill_r(ui, clear_r.x - PILL_GAP, &SELECT);
        if ui.pill(wid("shelf.select"), select_r, &SELECT, None, PillStyle::Utility).clicked {
            st.ui.shelf.selection.on = true;
        }
        left = select_r.x;
    }
    let label_r = Rect::new(row.x, row.y, (left - PILL_GAP - row.x).max(0.0), row.h);
    let (label, color) = match hovered {
        Some(i) => {
            let item = &st.store.shelf.items[i];
            let m = meta(item, info(st, item));
            let name = path_name(&item.path);
            (if m.is_empty() { name } else { format!("{name} · {m}") }, palette::TEXT)
        }
        None if sel_on => (selected_label(st.ui.shelf.selection.ids().len()), ACCENT),
        None if n == 1 => (ONE_ITEM.to_string(), palette::TEXT_DIM),
        None => (format!("{n} {ITEMS}"), palette::TEXT_DIM),
    };
    ui.c.text(&label, label_r, &TextStyle::new(ROW_SIZE).color(color));

    st.cmds.extend(cmds);
}

/// Vùng thả: màu tím nếu chứa vừa, màu cam nếu không.
fn draw_drop_zone(ui: &mut Ui, zone: Rect, v: DropVerdict) {
    let color = if matches!(v, DropVerdict::Keep(_)) {
        ACCENT
    } else {
        palette::ORANGE
    };
    ui.c.fill_rrect(zone, DROP_RADIUS, color.with_alpha(0.12));
    ui.c.stroke_rrect_gradient(
        zone,
        DROP_RADIUS,
        color.with_alpha(0.85),
        palette::AURORA_CYAN.with_alpha(0.65),
        1.5,
    );
    let icon = Rect::new(
        zone.center().x - EMPTY_ICON / 2.0,
        zone.center().y - EMPTY_ICON,
        EMPTY_ICON,
        EMPTY_ICON,
    );
    ui.c.icon(Icon::Tray, icon, color);
    if let Some(label) = drop_label(v) {
        let text = Rect::new(zone.x, icon.bottom() + 4.0, zone.w, 16.0);
        ui.c.text(&label, text, &TextStyle::new(DROP_SIZE).color(color).center());
    }
}

/// Số thẻ đang được chọn: "1 elegido", "3 elegidos".
fn selected_label(n: usize) -> String {
    if n == 1 {
        format!("1 {SELECTED_ONE}")
    } else {
        format!("{n} {SELECTED}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_selected_is_singular() {
        assert_eq!(selected_label(1), "1 elegido");
        assert_eq!(selected_label(3), "3 elegidos");
    }

    #[test]
    fn clear_progress_runs_for_220_ms() {
        assert_eq!(clear_progress(10.0, 10.0), Some(0.0));
        assert_eq!(clear_progress(10.0, 10.11), Some(0.5));
        assert_eq!(clear_progress(10.0, 10.22), None);
        assert_eq!(clear_progress(10.0, 11.0), None);
    }
}
