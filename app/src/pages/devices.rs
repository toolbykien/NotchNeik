//! Trang Thiết bị (spec thiết bị, 6.2): hiển thị thiết bị không dây (2.4 GHz,
//! Bluetooth, HID, tay cầm) xếp từ pin thấp đến cao và các thiết bị ngoại vi
//! không có cảm biến pin ở cuối. Hỗ trợ trạng thái đang ngủ, ước lượng số giờ
//! pin còn lại (`Drain`), cuộn chuột khi nhiều thiết bị và chế độ xem chi tiết
//! (kèm pin L/R/Case tai nghe và nút Kết nối / Ngắt kết nối nhanh Bluetooth Audio).

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_in, CursorKind, PillStyle, Ui};
use notchneik_core::devices::drain::round_hours;
use notchneik_core::devices::{Device, Parts, Source, Via};
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::{t, tf};

const EMPTY: Text = Text::new("No connected devices detected", "Chưa có thiết bị nào được kết nối");
const OFF: Text = Text::new(
    "Turn on battery reading in Settings > Devices",
    "Bật đọc pin trong Cài đặt > Thiết bị",
);
const RESCAN: Text = Text::new("Rescan", "Quét lại");

/// Vùng nội dung cân đối trên notch 460×156 (tránh thanh đầu trang và mép dưới mở dock).
const LEFT: f32 = 24.0;
const RIGHT: f32 = 24.0;
const TOP: f32 = 42.0;
const BODY_H: f32 = 100.0;
const ROW_H: f32 = 30.0;
const ROW_GAP: f32 = 5.0;
const COL_GAP: f32 = 10.0;
const ROWS: usize = 3;
const EMPTY_ICON: f32 = 20.0;
const TURN_S: f64 = 0.16;
const TURN_X: f32 = 10.0;
const ASLEEP_ALPHA: f32 = 0.48;

/// Bộ nội suy mượt 0..1 dùng cho chuyển cảnh giữa danh sách và màn hình chi tiết.
#[derive(Clone, Copy, Debug)]
pub struct TurnFade {
    from: f32,
    to: f32,
    t0: f64,
    dur: f64,
}

impl Default for TurnFade {
    fn default() -> Self {
        Self {
            from: 0.0,
            to: 0.0,
            t0: 0.0,
            dur: 0.0,
        }
    }
}

impl TurnFade {
    pub fn aim(&mut self, to: f32, dur: f64, now: f64) {
        if (self.to - to).abs() < 1e-4 {
            return;
        }
        self.from = self.at(now);
        self.to = to;
        self.t0 = now;
        self.dur = dur.max(0.001);
    }

    pub fn at(&self, now: f64) -> f32 {
        if self.dur <= 0.0 {
            return self.to;
        }
        let u = ((now - self.t0) / self.dur).clamp(0.0, 1.0) as f32;
        let eased = u * u * (3.0 - 2.0 * u);
        self.from + (self.to - self.from) * eased
    }

    pub fn done(&self, now: f64) -> bool {
        self.dur <= 0.0 || now - self.t0 >= self.dur
    }
}

/// Trạng thái giao diện tạm thời của trang Thiết bị (thiết bị đang xem chi tiết + cuộn danh sách).
#[derive(Clone, Debug, Default)]
pub struct DevicesUi {
    pub open: Option<Device>,
    pub turn: TurnFade,
    pub page_offset: usize,
}

impl DevicesUi {
    /// Đưa về danh sách tổng quan khi đóng/mở lại notch.
    pub fn back(&mut self) {
        *self = Self::default();
    }
}

/// "vừa mới thấy", "thấy 12 phút trước" hoặc "thấy 2 giờ trước"
/// ("seen just now", "seen 12 min ago", "seen 2 h ago").
pub fn ago_text(seen_s: f64, now_s: f64) -> String {
    let s = (now_s - seen_s).max(0.0);
    if s < 60.0 {
        t!("seen just now", "vừa mới thấy").into()
    } else if s < 3600.0 {
        let m = (s / 60.0) as u64;
        tf!("seen {m} min ago", "thấy {m} phút trước")
    } else {
        let h = (s / 3600.0) as u64;
        tf!("seen {h} h ago", "thấy {h} giờ trước")
    }
}

/// Tên đầy đủ của phương thức kết nối thiết bị.
pub fn via_text(d: &Device) -> Option<&'static str> {
    match (d.link.via, d.source) {
        (Some(Via::Receiver), _) => Some(t!("2.4 GHz receiver", "Đầu thu 2.4 GHz")),
        (Some(Via::Cable), _) => Some(t!("Wired cable", "Cắm dây")),
        (Some(Via::Usb), _) => Some("USB"),
        (Some(Via::Bluetooth), _) | (None, Source::Bluetooth) => Some("Bluetooth"),
        (None, Source::Gamepad) => Some("Xbox"),
        (None, _) => None,
    }
}

/// Nhãn ngắn gọn hiển thị trên dòng danh sách.
fn via_short(d: &Device) -> Option<&'static str> {
    match d.link.via {
        Some(Via::Receiver) => Some("2.4 GHz"),
        Some(Via::Cable) => Some(t!("Wired", "Có dây")),
        _ => via_text(d),
    }
}

fn via_icon(d: &Device) -> Icon {
    match (d.link.via, d.source) {
        (Some(Via::Bluetooth), _) | (None, Source::Bluetooth) => Icon::Bluetooth,
        (Some(Via::Receiver), _) => Icon::Wifi,
        (Some(Via::Cable), _) => Icon::Wired,
        _ => Icon::Usb,
    }
}

/// Trạng thái phụ ngắn gọn của một thiết bị trên danh sách.
#[derive(Clone, Debug, PartialEq)]
enum Note {
    Charging,
    Asleep,
    Left(u32),
    Via(&'static str),
}

impl Note {
    fn of(d: &Device, st: &AppState) -> Option<Note> {
        if d.battery.and_then(|b| b.charging) == Some(true) {
            return Some(Note::Charging);
        }
        if d.asleep {
            return Some(Note::Asleep);
        }
        if d.battery.is_none() {
            return via_short(d).map(Note::Via);
        }
        st.store.drain.hours_left(d).map(|h| Note::Left(round_hours(h)))
    }

    fn short_text(&self) -> String {
        match self {
            Note::Charging => t!("charging", "đang sạc").into(),
            Note::Asleep => t!("asleep", "đang ngủ").into(),
            Note::Left(0) => t!("<1 h left", "còn <1 giờ").into(),
            Note::Left(h) => tf!("~{h} h left", "còn ~{h} giờ"),
            Note::Via(v) => (*v).into(),
        }
    }
}

/// Chuỗi ước lượng chi tiết: "Còn khoảng 42 giờ · 2%/giờ" ("About 42 h left · 2% per hour").
pub fn lasts_text(d: &Device, st: &AppState) -> Option<String> {
    let h = round_hours(st.store.drain.hours_left(d)?);
    let rate = st.store.drain.per_hour(&d.id)?;
    let tenths = (rate * 10.0).round() as u32;
    let rate_str = if tenths < 100 && !tenths.is_multiple_of(10) {
        format!("{rate:.1}")
    } else {
        format!("{}", rate.round() as u32)
    };
    let left = match h {
        0 => t!("Under 1 h left", "Còn dưới 1 giờ").to_string(),
        h => tf!("About {h} h left", "Còn khoảng {h} giờ"),
    };
    let per_h = tf!("{rate_str}% per hour", "{rate_str}%/giờ");
    Some(format!("{left} · {per_h}"))
}

fn state_text(d: &Device, gone: bool, linking: Option<bool>) -> String {
    let state = match linking {
        Some(true) => t!("Connecting…", "Đang kết nối…"),
        Some(false) => t!("Disconnecting…", "Đang ngắt kết nối…"),
        None if gone => t!("Disconnected", "Đã ngắt kết nối"),
        None if d.asleep => t!("Sleeping", "Đang ngủ"),
        None if d.battery.and_then(|b| b.charging) == Some(true) => t!("Charging", "Đang sạc"),
        None if d.battery.is_none() => t!("Connected", "Đang kết nối"),
        None => t!("Active", "Đang hoạt động"),
    };
    match via_text(d) {
        Some(via) => format!("{state} · {via}"),
        None => state.to_string(),
    }
}

pub fn draw(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let enabled = st.settings.devices.enabled;
    let note_empty = |ui: &mut Ui, text: &str, dy: f32| {
        let cy = area.y + TOP + BODY_H / 2.0 + dy;
        let icon_r = Rect::from_center(Point::new(area.center().x, cy - 12.0), EMPTY_ICON, EMPTY_ICON);
        ui.c.icon(Icon::Battery, icon_r, palette::TEXT_FAINT);
        let r = Rect::new(area.x + LEFT, icon_r.bottom() + 4.0, area.w - LEFT - RIGHT, 18.0);
        ui.c.text(text, r, &TextStyle::new(12.0).color(palette::TEXT_DIM).center());
        r.bottom()
    };
    if !enabled {
        note_empty(ui, &OFF, 0.0);
        return;
    }

    // Nút quét lại nhỏ ở góc trên bên phải.
    let refresh_r = Rect::from_center(Point::new(area.right() - 25.0, area.y + 18.0), 22.0, 22.0);
    let rresp = ui.interact(wid("devices.rescan"), refresh_r, CursorKind::Hand);
    if rresp.hovered {
        ui.c.fill_circle(refresh_r.center(), 11.0, Color::white(0.12));
    }
    ui.c.icon(
        Icon::Reset,
        Rect::from_center(refresh_r.center(), 13.0, 13.0),
        if rresp.hovered { palette::TEXT } else { palette::TEXT_DIM },
    );
    if rresp.clicked {
        st.devices_round_s = Some(st.now);
        st.cmds.push(Command::RefreshDevices);
    }

    let list = st.devices.visible(&st.settings.devices.hidden);
    let mut du = std::mem::take(&mut st.ui.devices);
    let mut gone = false;
    if let Some(d) = &mut du.open {
        match list.iter().find(|n| n.id == d.id) {
            Some(new) => *d = new.clone(),
            // Khi vừa ngắt kết nối tai nghe Bluetooth, giữ màn hình chi tiết để có thể bấm Kết nối lại ngay.
            None if d.link.address.is_some() && !st.settings.devices.hidden.contains(&d.id.0) => gone = true,
            None => du.turn.aim(0.0, TURN_S, ui.now),
        }
    }

    let k = du.turn.at(ui.now);
    if !du.turn.done(ui.now) {
        ui.request_anim();
    }

    let body = Rect::new(area.x + LEFT, area.y + TOP, area.w - LEFT - RIGHT, BODY_H);
    match &du.open {
        Some(d) if k > 0.5 => {
            let d = d.clone();
            let a = k * 2.0 - 1.0;
            let back = faded(ui, a, TURN_X * (1.0 - a), |ui| draw_detail(ui, st, body, &d, gone));
            if back {
                du.turn.aim(0.0, TURN_S, ui.now);
                ui.request_repaint();
            }
        }
        _ => {
            if k <= 0.0 {
                du.open = None;
            }
            if list.is_empty() {
                let bottom = note_empty(ui, &EMPTY, -14.0);
                let label = RESCAN.to_string();
                let pill_w = ui.pill_width(&label, true, true).max(86.0);
                let pill_r = Rect::new(area.center().x - pill_w / 2.0, bottom + 10.0, pill_w, 22.0);
                if ui
                    .pill(wid("devices.rescan.empty"), pill_r, &label, Some(Icon::Reset), PillStyle::Utility)
                    .clicked
                {
                    st.devices_round_s = Some(st.now);
                    st.cmds.push(Command::RefreshDevices);
                }
                st.ui.devices = du;
                return;
            }
            let a = 1.0 - k * 2.0;
            let picked = faded(ui, a, -TURN_X * (1.0 - a), |ui| draw_list(ui, st, body, &list, &mut du.page_offset));
            if let Some(d) = picked {
                du.open = Some(d);
                du.turn.aim(1.0, TURN_S, ui.now);
                ui.request_repaint();
            }
        }
    }
    st.ui.devices = du;
}

fn faded<R>(ui: &mut Ui, alpha: f32, dx: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
    if alpha >= 1.0 {
        return f(ui);
    }
    let (was, at) = (ui.c.alpha(), ui.c.save_transform());
    let snap = ui.c.set_text_snap(false);
    ui.c.set_alpha(was * alpha.max(0.0));
    ui.c.translate(dx, 0.0);
    let r = f(ui);
    ui.c.restore_transform(at);
    ui.c.set_alpha(was);
    ui.c.set_text_snap(snap);
    r
}

fn draw_list(ui: &mut Ui, st: &mut AppState, body: Rect, list: &[Device], offset: &mut usize) -> Option<Device> {
    let page_cap = ROWS * 2;
    let max_offset = list.len().saturating_sub(page_cap);
    let wheel = ui.wheel_in(body);
    if wheel < -0.1 && *offset < max_offset {
        *offset = (*offset + ROWS).min(max_offset);
        ui.request_repaint();
    } else if wheel > 0.1 && *offset > 0 {
        *offset = offset.saturating_sub(ROWS);
        ui.request_repaint();
    }
    *offset = (*offset).min(max_offset);

    let slice = &list[*offset..(list.len().min(*offset + page_cap))];
    let threshold = st.settings.devices.low_threshold;
    let two_cols = slice.len() > ROWS;
    let col_w = if two_cols { (body.w - COL_GAP) / 2.0 } else { body.w };
    let visible_rows = slice.len().min(ROWS);
    let total_h = visible_rows as f32 * ROW_H + visible_rows.saturating_sub(1) as f32 * ROW_GAP;
    let start_y = body.y + ((body.h - total_h) / 2.0).max(0.0);

    let mut picked = None;
    for (i, d) in slice.iter().enumerate() {
        let (col, row) = (i / ROWS, i % ROWS);
        let x = body.x + col as f32 * (col_w + COL_GAP);
        let y = start_y + row as f32 * (ROW_H + ROW_GAP);
        let note = Note::of(d, st);
        if draw_row(ui, st, d, Rect::new(x, y, col_w, ROW_H), threshold, !two_cols, note.as_ref()) {
            picked = Some(d.clone());
        }
    }

    // Dấu chỉ trang nhỏ ở mép phải nếu có nhiều hơn 6 thiết bị.
    if list.len() > page_cap {
        let pages = list.len().div_ceil(ROWS) - 1;
        let cur = (*offset / ROWS).min(pages.saturating_sub(1));
        for p in 0..pages.max(2) {
            let py = body.center().y + (p as f32 - (pages.max(2) - 1) as f32 * 0.5) * 8.0;
            let col = if p == cur { palette::AURORA_SKY } else { Color::white(0.22) };
            ui.c.fill_circle(Point::new(body.right() + 8.0, py), 2.2, col);
        }
    }

    picked
}

fn draw_row(ui: &mut Ui, st: &mut AppState, d: &Device, r: Rect, threshold: u8, wide: bool, note: Option<&Note>) -> bool {
    let id = wid_in(wid("devices.row."), &d.id.0, 0);
    // Nếu dòng rộng và là thiết bị Bluetooth Audio đang kết nối, có nút ngắt kết nối nhanh ngay bên cạnh!
    let quick_bt_addr = if wide { d.link.address.as_deref() } else { None };
    let quick_bt_r = quick_bt_addr.map(|_| Rect::from_center(Point::new(r.right() - 86.0, r.center().y), 22.0, 22.0));
    let over_quick_bt = quick_bt_r.is_some_and(|qr| ui.hovered(qr));

    let resp = ui.interact(id, r, CursorKind::Hand);
    let dim = if d.asleep { ASLEEP_ALPHA } else { 1.0 };
    let cy = r.center().y;
    let bg = if resp.pressed && !over_quick_bt {
        Color::white(0.13)
    } else if resp.hovered {
        Color::white(0.095)
    } else {
        Color::white(0.062)
    };
    ui.c.fill_rrect(r, 11.0, bg);
    ui.c.stroke_rrect(r.inset(0.5, 0.5), 10.5, Color::white(if resp.hovered { 0.18 } else { 0.11 }), 1.0);

    let icon = crate::activities::device_icon(d.kind);
    let badge = Rect::from_center(Point::new(r.x + 17.0, cy), 22.0, 22.0);
    ui.c.fill_rrect(badge, 7.0, Color::white(0.08));
    ui.c.icon(icon, Rect::from_center(badge.center(), 13.5, 13.5), Color::white(0.92 * dim));

    let mut right_edge = r.right() - 9.0;

    if let Some(b) = d.battery {
        let charging = b.charging == Some(true);
        let pct_w = 36.0;
        let pct_text = notchneik_core::i18n::percent(b.percent);
        let pct_st = TextStyle::new(12.5)
            .weight(Weight::Semibold)
            .right()
            .tabular()
            .color(Color::white(0.96 * dim));
        ui.c.text(&pct_text, Rect::new(right_edge - pct_w, cy - 9.0, pct_w, 18.0), &pct_st);
        right_edge -= pct_w + 9.0;

        let ring_c = Point::new(right_edge - 8.5, cy);
        let fill = if b.percent <= threshold && !charging {
            palette::RED
        } else {
            palette::GREEN
        }
        .with_alpha(dim);
        let p = b.percent as f32 / 100.0;
        ui.c.ring(ring_c, 8.2, 2.4, p, fill.with_alpha(0.26 * dim), fill);
        if charging {
            ui.c.icon(Icon::Bolt, Rect::from_center(ring_c, 8.8, 8.8), Color::white(0.95));
        } else if d.asleep {
            ui.c.icon(Icon::Moon, Rect::from_center(ring_c, 8.0, 8.0), palette::TEXT_DIM);
        }
        right_edge -= 22.0;
    } else {
        // Thiết bị ngoại vi không báo pin: hiển thị huy hiệu đường kết nối (USB / 2.4 GHz / Bluetooth).
        let label = via_short(d).unwrap_or("USB");
        let st_via = TextStyle::new(11.0).weight(Weight::Medium).color(palette::TEXT_DIM);
        let lw = ui.c.measure(label, &st_via, 80.0).0;
        let chip_w = lw + 26.0;
        let chip = Rect::new(right_edge - chip_w, cy - 10.0, chip_w, 20.0);
        ui.c.fill_rrect(chip, 6.0, Color::white(0.07));
        ui.c.icon(
            via_icon(d),
            Rect::from_center(Point::new(chip.x + 10.0, cy), 11.0, 11.0),
            palette::TEXT_DIM,
        );
        ui.c.text(label, Rect::new(chip.x + 18.0, cy - 8.0, lw + 4.0, 16.0), &st_via);
        right_edge = chip.x - 6.0;
    }

    // Nút ngắt kết nối nhanh Bluetooth Audio trên dòng rộng (1 cột).
    let mut clicked_quick_bt = false;
    if let (Some(addr), Some(_qr)) = (quick_bt_addr, quick_bt_r) {
        let qr = Rect::from_center(Point::new(right_edge - 11.0, cy), 20.0, 20.0);
        let linking = st.panels.linking_state(addr, ui.now);
        let qresp = ui.interact(wid_in(id, ".bt", 0), qr, CursorKind::Hand);
        if qresp.hovered {
            ui.c.fill_circle(qr.center(), 10.0, palette::RED.with_alpha(0.22));
        }
        ui.c.icon(
            Icon::Bluetooth,
            Rect::from_center(qr.center(), 11.5, 11.5),
            if linking.is_some() {
                palette::TEXT_FAINT
            } else if qresp.hovered {
                palette::RED
            } else {
                palette::AURORA_SKY
            },
        );
        if qresp.clicked && linking.is_none() {
            st.cmds.push(Command::LinkBtDevice {
                address: addr.to_string(),
                on: false,
            });
            clicked_quick_bt = true;
        }
        right_edge -= 24.0;
    }

    // Nhãn phụ (đang ngủ / số giờ còn lại / đang sạc).
    let name_x = badge.right() + 8.0;
    if d.battery.is_some() {
        if let Some(n) = note {
            let sub = if wide && matches!(n, Note::Asleep) {
                format!("{} · {}", n.short_text(), ago_text(d.seen_s, st.now))
            } else {
                n.short_text()
            };
            let max_sub_w = if wide { 145.0 } else { 58.0 };
            let sub_st = TextStyle::new(if wide { 11.0 } else { 10.0 }).color(palette::TEXT_DIM).right();
            let sw = ui.c.measure(&sub, &sub_st, max_sub_w).0.min(max_sub_w);
            if right_edge - sw - name_x > 46.0 {
                ui.c.text(&sub, Rect::new(right_edge - sw - 2.0, cy - 8.0, sw + 2.0, 16.0), &sub_st);
                right_edge -= sw + 8.0;
            }
        }
    }

    let name_w = (right_edge - name_x).max(20.0);
    let name_st = TextStyle::new(12.5).weight(Weight::Semibold).color(Color::white(0.96 * dim));
    ui.c.text(&d.name, Rect::new(name_x, cy - 9.0, name_w, 18.0), &name_st);

    resp.clicked && !clicked_quick_bt
}

/// Màn hình chi tiết của một thiết bị: loại kết nối, phần trăm pin từng bên tai nghe,
/// ước lượng thời gian pin còn lại, nút Kết nối/Ngắt kết nối Bluetooth Audio và nút Ẩn.
fn draw_detail(ui: &mut Ui, st: &mut AppState, body: Rect, d: &Device, gone: bool) -> bool {
    ui.c.fill_rrect(body, 13.0, Color::white(0.055));
    ui.c.stroke_rrect(body.inset(0.5, 0.5), 12.5, Color::white(0.11), 1.0);

    let back_r = Rect::new(body.x + 8.0, body.y + 8.0, 26.0, 26.0);
    let mut back = ui
        .icon_button(wid("devices.detail.back"), back_r, Icon::ChevronLeft, palette::TEXT_DIM, 14.0)
        .clicked;

    let dim = if gone || d.asleep { ASLEEP_ALPHA } else { 1.0 };
    let head_cy = body.y + 26.0;
    let icon_box = Rect::from_center(Point::new(body.x + 48.0, head_cy), 28.0, 28.0);
    ui.c.fill_rrect(icon_box, 8.5, Color::white(0.08));
    ui.c.icon(
        crate::activities::device_icon(d.kind),
        Rect::from_center(icon_box.center(), 16.5, 16.5),
        Color::white(0.95 * dim),
    );

    let mut head_right = body.right() - 12.0;
    if let Some(b) = d.battery {
        let charging = b.charging == Some(true);
        let pct_text = notchneik_core::i18n::percent(b.percent);
        let pct_st = TextStyle::new(15.0)
            .weight(Weight::Bold)
            .right()
            .tabular()
            .color(Color::white(0.98 * dim));
        ui.c.text(&pct_text, Rect::new(head_right - 46.0, head_cy - 10.0, 46.0, 20.0), &pct_st);
        head_right -= 52.0;

        let ring_c = Point::new(head_right - 10.0, head_cy);
        let fill = if b.percent <= st.settings.devices.low_threshold && !charging {
            palette::RED
        } else {
            palette::GREEN
        }
        .with_alpha(dim);
        ui.c.ring(ring_c, 9.5, 2.6, b.percent as f32 / 100.0, fill.with_alpha(0.26 * dim), fill);
        if charging {
            ui.c.icon(Icon::Bolt, Rect::from_center(ring_c, 9.5, 9.5), Color::white(0.95));
        } else if d.asleep {
            ui.c.icon(Icon::Moon, Rect::from_center(ring_c, 8.8, 8.8), palette::TEXT_DIM);
        }
        head_right -= 24.0;
    }

    let address = d.link.address.as_deref();
    let linking = address
        .and_then(|a| st.panels.linking_state(a, ui.now))
        .filter(|want_on| *want_on == gone);

    let text_x = icon_box.right() + 10.0;
    let text_w = (head_right - text_x).max(40.0);
    ui.c.text(
        &d.name,
        Rect::new(text_x, head_cy - 15.0, text_w, 18.0),
        &TextStyle::new(13.5).weight(Weight::Semibold).color(palette::TEXT),
    );
    ui.c.text(
        &state_text(d, gone, linking),
        Rect::new(text_x, head_cy + 2.0, text_w, 15.0),
        &TextStyle::new(11.0).color(palette::TEXT_DIM),
    );

    // Hàng dưới: bên trái là thông tin chi tiết (L/R/Case, thời lượng pin ước tính, lần thấy cuối);
    // bên phải là nút Kết nối / Ngắt kết nối Bluetooth Audio và nút Ẩn.
    let btn_y = body.bottom() - 34.0;
    let hide_label = t!("Hide", "Ẩn");
    let hide_w = ui.pill_width(hide_label, false, true);
    let hide_r = Rect::new(body.right() - 10.0 - hide_w, btn_y, hide_w, 26.0);
    let hide_resp = ui.pill(wid("devices.detail.hide"), hide_r, hide_label, None, PillStyle::Utility);

    let mut left_limit = hide_r.x - 8.0;
    if let Some(addr) = address {
        let bt_label = if gone {
            t!("Connect", "Kết nối")
        } else {
            t!("Disconnect", "Ngắt kết nối")
        };
        let bt_w = ui.pill_width(bt_label, true, true);
        let bt_r = Rect::new(left_limit - bt_w, btn_y, bt_w, 26.0);
        let style = if linking.is_some() {
            PillStyle::Disabled
        } else if gone {
            PillStyle::Primary(palette::AURORA_SKY)
        } else {
            PillStyle::UtilityAccent(palette::RED)
        };
        if ui
            .pill(wid("devices.detail.bt"), bt_r, bt_label, Some(Icon::Bluetooth), style)
            .clicked
            && linking.is_none()
        {
            st.cmds.push(Command::LinkBtDevice {
                address: addr.to_string(),
                on: gone,
            });
        }
        left_limit = bt_r.x - 8.0;
    }

    let facts_r = Rect::new(body.x + 14.0, btn_y, (left_limit - body.x - 14.0).max(20.0), 26.0);
    let small = TextStyle::new(11.0).color(palette::TEXT_DIM);
    if hide_resp.hovered {
        ui.c.text(
            t!("Re-enable anytime in Settings", "Bật lại bất kỳ lúc nào trong Cài đặt"),
            facts_r,
            &small,
        );
    } else if !d.parts.is_empty() && !gone {
        draw_parts(ui, &d.parts, facts_r, st.settings.devices.low_threshold);
    } else if let Some(lasts) = lasts_text(d, st).filter(|_| !gone) {
        ui.c.text(&lasts, facts_r, &small);
    } else if d.battery.is_some() {
        let ago = capitalize(&ago_text(d.seen_s, st.now));
        ui.c.text(&ago, facts_r, &small);
    } else if let Some(via) = via_text(d) {
        ui.c.text(via, facts_r, &small);
    }

    if hide_resp.clicked {
        st.settings.devices.hidden.push(d.id.0.clone());
        st.cmds.push(Command::SaveSettings);
        back = true;
    }
    back
}

fn draw_parts(ui: &mut Ui, p: &Parts, r: Rect, threshold: u8) {
    let items = [(t!("L", "Trái"), p.left), (t!("R", "Phải"), p.right), (t!("Case", "Hộp"), p.case)];
    let mut x = r.x;
    for (label, val) in items.into_iter().filter_map(|(l, v)| Some((l, v?))) {
        let lb_st = TextStyle::new(11.0).color(palette::TEXT_FAINT);
        let lw = ui.c.measure(label, &lb_st, 60.0).0;
        if x + lw + 36.0 > r.right() {
            break;
        }
        ui.c.text(label, Rect::new(x, r.y, lw + 2.0, r.h), &lb_st);
        let ink = if val <= threshold { palette::RED } else { palette::TEXT };
        let val_st = TextStyle::new(11.5).weight(Weight::Semibold).tabular().color(ink);
        let val_txt = notchneik_core::i18n::percent(val);
        let vw = ui.c.measure(&val_txt, &val_st, 50.0).0;
        ui.c.text(&val_txt, Rect::new(x + lw + 4.0, r.y, vw + 2.0, r.h), &val_st);
        x += lw + vw + 12.0;
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_text_buckets() {
        assert_eq!(ago_text(100.0, 130.0), "seen just now");
        assert_eq!(ago_text(0.0, 720.0), "seen 12 min ago");
        assert_eq!(ago_text(0.0, 7200.0), "seen 2 h ago");
    }

    fn sim_device(json: &str) -> Device {
        let mut book = notchneik_core::devices::DeviceBook::default();
        match crate::sim::parse(json) {
            Some(crate::events::AppEvent::Device(r)) => book.upsert(r, 0.0),
            other => panic!("{other:?}"),
        };
        book.all().remove(0)
    }

    #[test]
    fn notes_show_via_drain_and_sleep() {
        let mut st = AppState::new(Default::default(), Default::default());
        let plain = sim_device(r#"{"device":{"id":"a","source":"present","name":"K","kind":"keyboard","via":"usb"}}"#);
        assert_eq!(Note::of(&plain, &st), Some(Note::Via("USB")));
        assert!(state_text(&plain, false, None).ends_with(" · USB"));

        let mut mouse = sim_device(r#"{"device":{"id":"b","source":"vendor","name":"M","kind":"mouse","battery":84,"via":"receiver"}}"#);
        assert_eq!(Note::of(&mouse, &st), None);
        for (i, p) in (40..=50).rev().enumerate() {
            mouse.battery.as_mut().unwrap().percent = p;
            st.store.drain.see(&mouse, i as f64 * 1800.0);
        }
        assert_eq!(Note::of(&mouse, &st), Some(Note::Left(20)));
        assert_eq!(lasts_text(&mouse, &st).unwrap(), "About 20 h left · 2% per hour");

        mouse.asleep = true;
        assert_eq!(Note::of(&mouse, &st), Some(Note::Asleep));
        assert_eq!(lasts_text(&mouse, &st), None);
    }
}
