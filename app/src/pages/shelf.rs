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
const ONE_ITEM: Text = Text::new("1 item", "1 mục");
const ITEMS: Text = Text::new("items", "mục");
const SELECT: Text = Text::new("Select", "Chọn");
const SELECT_ALL: Text = Text::new("Select all", "Chọn tất cả");
const DESELECT_ALL: Text = Text::new("Deselect", "Bỏ chọn");
const CLEAR: Text = Text::new("Remove all", "Bỏ tất cả");
const SURE: Text = Text::new("Sure?", "Chắc chắn?");
const SELECTED: Text = Text::new("selected", "đã chọn");
const SELECTED_ONE: Text = Text::new("selected", "đã chọn");
const REMOVE: Text = Text::new("Remove", "Bỏ");
const DONE: Text = Text::new("Done", "Xong");
const FOLDER: Text = Text::new("Folder", "Thư mục");
const MISSING: Text = Text::new("Missing", "Không thấy");
const EMPTY: Text = Text::new("Drop files or folders here", "Thả tệp hoặc thư mục vào đây");
const LAN_HINT: Text = Text::new("Scan on phone (same Wi-Fi)", "Quét bằng điện thoại (cùng Wi-Fi)");
const LAN_COPIED: Text = Text::new("Copied", "Đã sao chép");
const LAN_STOP: Text = Text::new("Stop", "Dừng");
const LAN_IDLE_NOTE: Text = Text::new(
    "LAN Drop auto-disconnects after 10m of inactivity",
    "LAN Drop sẽ tự động ngắt kết nối sau 10p nếu không hoạt động",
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
const NAME_SIZE: f32 = 10.5;
const META_SIZE: f32 = 9.0;
const PILL_H: f32 = 20.0;
const PILL_GAP: f32 = 6.0;
const THUMB_RADIUS: f32 = 11.0;
const ICON_SIZE: f32 = 22.0;
const CLOSE_ICON: f32 = 8.0;
const EMPTY_ICON: f32 = 20.0;

/// Vùng thả, tính tương đối theo phần thân (D83).
const DROP_ZONE: Rect = Rect::new(24.0, 40.0, 412.0, 102.0);
const DROP_RADIUS: f32 = 14.0;
const DROP_SIZE: f32 = 12.0;

/// Màu xanh bầu trời đồng bộ với màu nhấn Music Hub.
pub const ACCENT: Color = palette::AURORA_SKY;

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
    let name_r = Rect::new(card.x + 2.0, t.bottom() + 3.0, card.w - 4.0, 14.0);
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

    // Chế độ LAN Drop bằng mã QR ngay trong Shelf.
    if let Some(ld) = st.landrop.as_ref().cloned() {
        draw_landrop_panel(ui, at(TOP_ROW), at(STRIP), &ld, st.store.shelf.items.len(), now, &mut cmds);
        st.cmds.extend(cmds);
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
        let row = at(TOP_ROW);
        let qr_w = ui.pill_width("LAN QR", false, true);
        let qr_r = Rect::new(row.right() - qr_w, row.center().y - PILL_H / 2.0, qr_w, PILL_H);
        if ui
            .pill(
                wid("shelf.lan.empty"),
                qr_r,
                "LAN QR",
                None,
                PillStyle::UtilityAccent(palette::AURORA_SKY),
            )
            .clicked
        {
            cmds.push(Command::Shelf(ShelfCmd::ToggleLanDrop));
        }
        let content = Rect::new(strip.x, row.bottom(), strip.w, strip.bottom() - row.bottom());
        let icon = Rect::new(
            content.center().x - EMPTY_ICON / 2.0,
            content.center().y - EMPTY_ICON + 4.0,
            EMPTY_ICON,
            EMPTY_ICON,
        );
        ui.c.icon(Icon::Tray, icon, palette::TEXT_FAINT);
        let text = Rect::new(content.x, icon.bottom() + 4.0, content.w, 16.0);
        ui.c.text(&EMPTY, text, &TextStyle::new(ROW_SIZE).color(palette::TEXT_DIM).center());
        st.cmds.extend(cmds);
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
            ui.c.fill_rrect(card.inset(1.0, 0.0), 10.0, Color::white(0.08));
            ui.c.stroke_rrect(card.inset(1.5, 0.5), 9.5, Color::white(0.12), 1.0);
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
        let all_selected = st.ui.shelf.selection.is_all_selected(&order);
        let all_label = if all_selected { DESELECT_ALL } else { SELECT_ALL };
        let all_r = pill_r(ui, remove_r.x - PILL_GAP, &all_label);
        if ui
            .pill(wid("shelf.select_all"), all_r, &all_label, None, PillStyle::Utility)
            .clicked
        {
            if all_selected {
                st.ui.shelf.selection.clear_selection();
            } else {
                st.ui.shelf.selection.select_all(&order);
            }
        }
        left = all_r.x;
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
        let qr_r = pill_r(ui, select_r.x - PILL_GAP, "LAN QR");
        if ui
            .pill(
                wid("shelf.lan"),
                qr_r,
                "LAN QR",
                None,
                PillStyle::UtilityAccent(palette::AURORA_SKY),
            )
            .clicked
        {
            cmds.push(Command::Shelf(ShelfCmd::ToggleLanDrop));
        }
        left = qr_r.x;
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

/// Hiển thị bảng LAN Drop với mã QR sắc nét trên nền trắng để điện thoại quét dễ dàng.
fn draw_landrop_panel(
    ui: &mut Ui,
    row: Rect,
    strip: Rect,
    ld: &crate::state::LanDropUi,
    shared_count: usize,
    now: f64,
    cmds: &mut Vec<Command>,
) {
    let stop_label = LAN_STOP.to_string();
    let stop_w = ui.pill_width(&stop_label, false, true);
    let stop_r = Rect::new(row.right() - stop_w, row.center().y - PILL_H / 2.0, stop_w, PILL_H);
    if ui
        .pill(
            wid("shelf.lan.stop"),
            stop_r,
            &stop_label,
            None,
            PillStyle::UtilityAccent(palette::RED),
        )
        .clicked
    {
        cmds.push(Command::Shelf(ShelfCmd::ToggleLanDrop));
    }
    let title_r = Rect::new(row.x, row.y, (stop_r.x - PILL_GAP - row.x).max(0.0), row.h);
    ui.c.text("LAN Drop", title_r, &TextStyle::new(ROW_SIZE).color(palette::AURORA_CYAN));

    // Khung mã QR nền trắng + vùng đệm trắng 2 mô-đun xung quanh.
    let qr_card = Rect::new(strip.x + 2.0, strip.y + 1.0, 72.0, 72.0);
    ui.c.fill_rrect(qr_card, 6.0, Color::hex(0xFFFFFF));
    let n = ld.qr.size();
    let quiet = 2usize;
    let total = (n + quiet * 2) as f32;
    let cell = (qr_card.w - 4.0) / total;
    let ox = qr_card.x + 2.0 + quiet as f32 * cell;
    let oy = qr_card.y + 2.0 + quiet as f32 * cell;
    let black = Color::hex(0x000000);
    for y in 0..n {
        for x in 0..n {
            if ld.qr.get(x, y) {
                ui.c.fill_rect(
                    Rect::new(ox + x as f32 * cell, oy + y as f32 * cell, cell + 0.25, cell + 0.25),
                    black,
                );
            }
        }
    }

    let info_x = qr_card.right() + 14.0;
    let info_w = (strip.right() - info_x).max(0.0);
    let hint_r = Rect::new(info_x, qr_card.y, info_w, 13.0);
    ui.c.text(&LAN_HINT, hint_r, &TextStyle::new(10.0).color(palette::TEXT));

    let url_r = Rect::new(info_x, hint_r.bottom() + 2.0, info_w, 20.0);
    let url_resp = ui.interact(wid("shelf.lan.url"), url_r, CursorKind::Hand);
    let url_bg = if url_resp.hovered { Color::white(0.14) } else { Color::white(0.08) };
    ui.c.fill_rrect(url_r, 6.0, url_bg);
    ui.c.stroke_rrect(url_r.inset(0.5, 0.5), 5.5, palette::AURORA_CYAN.with_alpha(0.35), 1.0);
    let url_text = if now < ld.copied_until {
        LAN_COPIED.to_string()
    } else {
        ld.url.clone()
    };
    ui.c.text(&url_text, url_r.inset(8.0, 0.0), &TextStyle::new(10.5).color(palette::AURORA_CYAN));
    if url_resp.clicked {
        cmds.push(Command::Shelf(ShelfCmd::CopyLanUrl));
    }

    let share_text = landrop_sharing_label(shared_count);
    let share_r = Rect::new(info_x, url_r.bottom() + 3.0, info_w, 12.0);
    ui.c.text(&share_text, share_r, &TextStyle::new(9.5).color(palette::TEXT_DIM));

    let mut next_y = share_r.bottom() + 2.0;
    if ld.received > 0 {
        let recent = !ld.last_received_name.is_empty() && now >= ld.last_received_at && now - ld.last_received_at < 5.0;
        if recent {
            ui.request_live_fps(2.0);
        }
        let rx_r = Rect::new(info_x, next_y, info_w, 13.0);
        let icon_r = Rect::new(rx_r.x, rx_r.center().y - 5.0, 10.0, 10.0);
        ui.c.icon(Icon::CheckCircle, icon_r, palette::GREEN);
        let rx_text = if recent {
            notchneik_core::tf!("Received from phone: {}", "Đã nhận từ điện thoại: {}", ld.last_received_name)
        } else if ld.received == 1 {
            notchneik_core::t!("Received 1 file from phone", "Đã nhận 1 tệp từ điện thoại").to_string()
        } else {
            notchneik_core::tf!("Received {} files from phone", "Đã nhận {} tệp từ điện thoại", ld.received)
        };
        ui.c.text(
            &rx_text,
            Rect::new(icon_r.right() + 4.0, rx_r.y, (rx_r.w - 14.0).max(0.0), rx_r.h),
            &TextStyle::new(9.5).color(palette::GREEN),
        );
        next_y = rx_r.bottom() + 1.0;
    }

    let idle_r = Rect::new(info_x, next_y, info_w, 12.0);
    ui.c.text(&LAN_IDLE_NOTE, idle_r, &TextStyle::new(8.8).color(palette::TEXT_FAINT));
}

fn landrop_sharing_label(count: usize) -> String {
    if count == 1 {
        notchneik_core::t!("Sharing 1 item from Shelf", "Đang chia sẻ 1 mục từ Kệ tệp").to_string()
    } else {
        notchneik_core::tf!("Sharing {count} items from Shelf", "Đang chia sẻ {count} mục từ Kệ tệp")
    }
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
        assert_eq!(selected_label(1), "1 selected");
        assert_eq!(selected_label(3), "3 selected");
    }

    #[test]
    fn clear_progress_runs_for_220_ms() {
        assert_eq!(clear_progress(10.0, 10.0), Some(0.0));
        assert_eq!(clear_progress(10.0, 10.11), Some(0.5));
        assert_eq!(clear_progress(10.0, 10.22), None);
        assert_eq!(clear_progress(10.0, 11.0), None);
    }
}
