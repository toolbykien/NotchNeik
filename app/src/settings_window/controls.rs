//! Bộ điều khiển NotchNeik Bento Studio: khung Bento dạng kính đồng nhất,
//! nút gạt chuyển màu aurora, thanh chọn phân đoạn trượt mượt,
//! thanh trượt dạng viên nang, bộ đếm tăng giảm và menu thả xuống.

use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::ui::{wid_n, CursorKind, Ui, WidgetId};
use notchneik_core::geom::{Color, Point, Rect};
use notchneik_core::settings_layout::step_value;
use notchneik_core::settings_theme::SettingsColors;
use std::collections::HashMap;

/// Thời lượng hoạt ảnh trượt của nút gạt và thanh chọn phân đoạn (giây).
const SLIDE_S: f32 = 0.16;
/// Độ trễ và chu kỳ lặp khi nhấn giữ bộ đếm bước (giây).
const HOLD_DELAY: f64 = 0.45;
const HOLD_EVERY: f64 = 0.08;
/// Chiều cao mỗi hàng trong menu thả xuống.
const MENU_ITEM_H: f32 = 28.0;
/// Bán kính bo góc chuẩn Music Hub (`14 dp` cho thẻ, viên thuốc `999px` cho điều khiển).
const CARD_R: f32 = 14.0;
const BTN_R: f32 = 14.0;
const BTN_H: f32 = 28.0;
/// Giữ lại để tương thích module (nút gạt kiểu mới không hiển thị chữ "Bật/Tắt").
pub const SWITCH_LABEL_W: f32 = 0.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtlKey {
    Activate,
    Prev,
    Next,
}

struct Popup {
    id: WidgetId,
    anchor: Rect,
    labels: Vec<String>,
    selected: usize,
}

#[derive(Default)]
pub struct Ctl {
    pub focus: Option<usize>,
    pub count: usize,
    pub key: Option<CtlKey>,
    pub focus_rect: Option<Rect>,
    counter: usize,
    ring: Option<(Rect, f32)>,
    anim: HashMap<WidgetId, f32>,
    dt: f32,
    last_now: Option<f64>,
    open: Option<WidgetId>,
    popup: Option<Popup>,
    picked: Option<(WidgetId, usize)>,
    hold: Option<(WidgetId, f64)>,
    size: (f32, f32),
    colors: Option<&'static SettingsColors>,
    pub preview: Option<notchneik_core::settings::Settings>,
    pub action: Option<super::SettingsAction>,
    pub num_edit: Option<(WidgetId, String)>,
}

impl Ctl {
    pub fn begin(&mut self, colors: &'static SettingsColors, now: f64, size: (f32, f32)) {
        self.colors = Some(colors);
        self.dt = self.last_now.map_or(0.0, |t| (now - t).clamp(0.0, 0.1) as f32);
        self.last_now = Some(now);
        self.size = size;
        self.counter = 0;
        self.ring = None;
        self.focus_rect = None;
        self.popup = None;
        self.preview = None;
        self.action = None;
    }

    pub fn c(&self) -> &'static SettingsColors {
        self.colors.unwrap_or(&notchneik_core::settings_theme::LIGHT)
    }

    pub fn move_focus(&mut self, back: bool) {
        self.focus = notchneik_core::settings_layout::next_focus(self.focus, self.count, back);
        self.open = None;
    }

    pub fn menu_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close_menu(&mut self) {
        self.open = None;
    }

    fn focus(&mut self, r: Rect, radius: f32) -> (bool, Option<CtlKey>) {
        let i = self.counter;
        self.counter += 1;
        if self.focus != Some(i) {
            return (false, None);
        }
        self.ring = Some((r, radius));
        self.focus_rect = Some(r);
        (true, self.key.take())
    }

    fn slide(&mut self, ui: &mut Ui, id: WidgetId, target: f32, span: f32) -> f32 {
        let pos = self.anim.entry(id).or_insert(target);
        let step = self.dt * span.max(1.0) / SLIDE_S;
        if (*pos - target).abs() <= step {
            *pos = target;
        } else {
            *pos += step * (target - *pos).signum();
            ui.request_anim();
        }
        *pos
    }

    pub fn finish(&mut self, ui: &mut Ui) {
        self.count = self.counter;
        self.key = None;
        if !ui.input.down {
            self.hold = None;
        }
        if self.focus.is_some_and(|f| f >= self.count) {
            self.focus = None;
        }
        let c = self.c();
        if let Some((r, radius)) = self.ring {
            ui.c.stroke_rrect(r.inset(-3.0, -3.0), radius + 3.0, c.selected, 2.0);
        }
        if let Some(p) = self.popup.take() {
            self.draw_popup(ui, p);
        }
    }

    fn draw_popup(&mut self, ui: &mut Ui, p: Popup) {
        let c = self.c();
        let top_bar_h = super::TOP_BAR_H;
        let all = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        if ui.interact(wid_n("set.menu.out", p.id), all, CursorKind::Arrow).clicked {
            self.open = None;
            ui.request_repaint();
            return;
        }
        let w = p.anchor.w.max(148.0);
        let h = p.labels.len() as f32 * MENU_ITEM_H + 8.0;
        let x = (p.anchor.right() - w).clamp(8.0, (self.size.0 - w - 8.0).max(8.0));
        let below = p.anchor.bottom() + 4.0;
        let y = if below + h <= self.size.1 - 8.0 {
            below
        } else {
            (p.anchor.y - 4.0 - h).max(top_bar_h + 4.0)
        };
        let menu = Rect::new(x, y, w, h);
        ui.c.fill_rrect(menu.offset(0.0, 8.0).inset(-4.0, -2.0), 16.0, Color::rgba(0.0, 0.0, 0.0, 0.18));
        ui.c.fill_rrect(menu.offset(0.0, 3.0).inset(-1.5, -1.0), 14.0, Color::rgba(0.0, 0.0, 0.0, 0.28));
        ui.c.fill_rrect(menu, 13.0, c.segment);
        ui.c.stroke_rrect(menu.inset(0.5, 0.5), 12.5, c.border, 1.0);
        for (i, label) in p.labels.iter().enumerate() {
            let r = Rect::new(menu.x + 5.0, menu.y + 4.0 + i as f32 * MENU_ITEM_H, menu.w - 10.0, MENU_ITEM_H);
            let resp = ui.interact(wid_n("set.menu.item", p.id ^ i as u64), r, CursorKind::Hand);
            let selected = i == p.selected;
            if selected {
                crate::ui::draw_dark_liquid_glass(ui.c, r, 8.0, 1.0);
                let dot = Point::new(r.x + 12.0, r.center().y);
                ui.c.fill_circle(dot, 2.5, Color::hex(0x38BDF8));
            } else if resp.hovered {
                ui.c.fill_rrect(r, 8.0, c.hover);
            }
            let weight = if selected { Weight::Semibold } else { Weight::Regular };
            let txt_col = if selected { Color::hex(0xF8FAFC) } else { c.text };
            ui.c.text(
                label,
                Rect::new(r.x + 22.0, r.y, r.w - 28.0, r.h),
                &TextStyle::new(12.0).weight(weight).color(txt_col),
            );
            if resp.clicked {
                self.picked = Some((p.id, i));
                self.open = None;
                ui.request_repaint();
            }
        }
    }
}

/// Khung gọn thống nhất bọc một nhóm hàng có đường phân cách mảnh bên trong.
pub fn card(ui: &mut Ui, group: Rect, rows: &[Rect], c: &SettingsColors) {
    card_box(ui, group, c);
    for w in rows.windows(2) {
        let y = (w[0].bottom() + w[1].y) * 0.5;
        ui.c.line(Point::new(group.x + 16.0, y), Point::new(group.right() - 16.0, y), c.separator, 1.0);
    }
}

/// Khung kính nổi đồng bộ Music Hub (`14 dp`, bóng đổ 2 lớp và highlight cạnh trên).
pub fn card_box(ui: &mut Ui, r: Rect, c: &SettingsColors) {
    let dark = c.card.luminance() < 0.5;
    if dark {
        ui.c.fill_rrect(r.offset(0.0, 4.0).inset(-1.0, 0.0), CARD_R + 1.0, Color::rgba(0.0, 0.0, 0.0, 0.22));
        ui.c.fill_rrect(r.offset(0.0, 1.5), CARD_R, Color::rgba(0.0, 0.0, 0.0, 0.20));
    } else {
        ui.c.fill_rrect(
            r.offset(0.0, 2.0).inset(-0.5, 0.0),
            CARD_R + 0.5,
            Color::rgba(0.06, 0.09, 0.16, 0.045),
        );
    }
    ui.c.fill_rrect(r, CARD_R, c.card);
    ui.c.stroke_rrect(r.inset(0.5, 0.5), CARD_R - 0.5, c.border, 1.0);
    if dark {
        ui.c.line(
            Point::new(r.x + CARD_R, r.y + 0.8),
            Point::new(r.right() - CARD_R, r.y + 0.8),
            Color::white(0.06),
            1.0,
        );
    }
}

/// Hàng gọn kèm huy hiệu biểu tượng bo `8 dp`, tiêu đề đậm vừa và phụ đề mờ.
pub fn row(ui: &mut Ui, r: Rect, icon: Option<(Icon, Color)>, title: &str, subtitle: Option<&str>, ctl_w: f32, c: &SettingsColors) -> Rect {
    let mut x = r.x + 16.0;
    if let Some((ico, col)) = icon {
        let badge = Rect::new(x, r.center().y - 13.0, 26.0, 26.0);
        ui.c.fill_rrect(badge, 8.0, col.with_alpha(0.14));
        ui.c.stroke_rrect(badge.inset(0.5, 0.5), 7.5, col.with_alpha(0.26), 1.0);
        ui.c.icon(ico, Rect::from_center(badge.center(), 13.5, 13.5), col);
        x += 26.0 + 11.0;
    }
    let right_w = ctl_w.min(r.w * 0.56);
    let text_w = (r.right() - right_w - 28.0 - x).max(40.0);
    let title_st = TextStyle::new(12.5).weight(Weight::Semibold).color(c.text);
    match subtitle {
        Some(sub) => {
            ui.c.text(title, Rect::new(x, r.y + 9.0, text_w, 17.0), &title_st);
            ui.c.text(sub, Rect::new(x, r.y + 27.0, text_w, 16.0), &TextStyle::new(11.0).color(c.text2));
        }
        None => ui.c.text(title, Rect::new(x, r.y, text_w, r.h), &title_st),
    }
    Rect::new(r.right() - right_w - 16.0, r.y, right_w, r.h)
}

/// Nút gạt dạng viên nang Aurora (`38×21 dp`).
pub fn toggle_switch(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, on: bool) -> Option<bool> {
    let c = ctl.c();
    let r = Rect::new(slot.right() - 38.0, slot.center().y - 10.5, 38.0, 21.0);
    let resp = ui.interact(id, r.inset(-4.0, -4.0), CursorKind::Hand);
    let (_, key) = ctl.focus(r, r.h / 2.0);
    let flipped = resp.clicked || key == Some(CtlKey::Activate);
    let target = if on != flipped { 1.0 } else { 0.0 };
    let t = ctl.slide(ui, id, target, 1.0);
    let dark = c.card.luminance() < 0.5;

    // Rãnh chìm khi tắt
    if t < 1.0 {
        let base = if dark {
            Color::rgba(1.0, 1.0, 1.0, 0.12)
        } else {
            Color::rgba(0.06, 0.09, 0.16, 0.10)
        };
        ui.c.fill_rrect(r, r.h / 2.0, if resp.hovered { c.hover } else { base });
        ui.c.stroke_rrect(r.inset(0.5, 0.5), r.h / 2.0 - 0.5, c.border, 1.0);
    }
    // Rãnh gradient Aurora khi bật.
    if t > 0.0 {
        ui.c.fill_rrect(r.inset(-2.0, -2.0), (r.h + 4.0) / 2.0, c.on.with_alpha(0.18 * t));
        ui.c.fill_rrect_gradient(
            r,
            r.h / 2.0,
            Color::hex(0x22D3EE).with_alpha(t),
            Color::hex(0x6366F1).with_alpha(t),
            true,
        );
    }
    // Nút tròn nổi
    let d = if resp.hovered { 16.0 } else { 15.0 };
    let kx = r.x + 3.0 + d / 2.0 + t * (r.w - 6.0 - d);
    let ky = r.center().y;
    ui.c.fill_circle(Point::new(kx, ky + 1.0), d / 2.0, Color::rgba(0.0, 0.0, 0.0, 0.24));
    ui.c.fill_circle(Point::new(kx, ky), d / 2.0, Color::hex(0xF8FAFC));
    flipped.then_some(!on)
}

pub fn slider(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, value: f32, range: (f32, f32, f32)) -> Option<f32> {
    slider_live(ui, ctl, id, slot, value, range).done
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderOut {
    pub held: Option<f32>,
    pub done: Option<f32>,
}

fn drag_outcome(held: Option<f32>, released: Option<f32>, keyed: Option<f32>, value: f32) -> SliderOut {
    SliderOut {
        held: held.filter(|_| released.is_none()),
        done: released.or(keyed).filter(|v| (v - value).abs() > f32::EPSILON),
    }
}

/// Định dạng số gọn cho ô nhập trực tiếp bên cạnh thanh trượt.
fn fmt_slider_val(v: f32, step: f32) -> String {
    if step >= 1.0 {
        format!("{:.0}", v.round())
    } else if step >= 0.1 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// Thanh trượt viên nang gọn kèm ô nhập số trực tiếp bên phải.
pub fn slider_live(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, value: f32, range: (f32, f32, f32)) -> SliderOut {
    let (min, max, step) = range;
    let c = ctl.c();
    let num_w = if slot.w >= 140.0 { 44.0 } else { 0.0 };
    let num_gap = if num_w > 0.0 { 6.0 } else { 0.0 };
    let track_slot_w = (slot.w - num_w - num_gap).max(60.0);
    let track = Rect::new(slot.x + 8.0, slot.center().y - 2.25, (track_slot_w - 16.0).max(40.0), 4.5);
    let hit = Rect::new(slot.x, slot.center().y - 13.0, track_slot_w, 26.0);
    let resp = ui.interact(id, hit, CursorKind::Hand);
    let (_, key) = ctl.focus(hit, 10.0);
    let snap = |v: f32| (((v - min) / step).round() * step + min).clamp(min, max);
    let at = |x: f32| snap(min + ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0) * (max - min));
    let held = if resp.pressed { ui.input.mouse.map(|m| at(m.x)) } else { None };
    let released = ui.input.released.filter(|(rid, _)| *rid == id).map(|(_, p)| at(p.x));
    let keyed = match key {
        Some(CtlKey::Prev) => Some(snap(value - step)),
        Some(CtlKey::Next) => Some(snap(value + step)),
        _ => None,
    };
    let shown = held.or(released).or(keyed).unwrap_or(value);
    let f = if max > min { (shown - min) / (max - min) } else { 0.0 };

    // Rãnh mảnh chìm
    ui.c.fill_rrect(track, 2.25, c.off.with_alpha(0.28));
    if min < 0.0 && max > 0.0 {
        let zero_f = (-min / (max - min)).clamp(0.0, 1.0);
        let zero_x = track.x + track.w * zero_f;
        let thumb_x = track.x + track.w * f;
        let tick = Rect::new(zero_x - 0.75, track.center().y - 5.0, 1.5, 10.0);
        ui.c.fill_rrect(tick, 0.75, c.text2.with_alpha(0.45));
        let (x0, x1) = if thumb_x >= zero_x { (zero_x, thumb_x) } else { (thumb_x, zero_x) };
        if x1 - x0 > 0.5 {
            ui.c.fill_rrect_gradient(
                Rect::new(x0, track.y, x1 - x0, track.h),
                2.25,
                notchneik_core::geom::palette::AURORA_CYAN,
                c.selected,
                true,
            );
        }
    } else if f > 0.0 {
        let fill = Rect::new(track.x, track.y, (track.w * f).max(4.5), track.h);
        ui.c.fill_rrect_gradient(fill, 2.25, notchneik_core::geom::palette::AURORA_CYAN, c.selected, true);
    }
    // Nút tròn sắc nét
    let kx = track.x + track.w * f;
    let ky = track.center().y;
    let d = if resp.hovered || resp.pressed { 15.5 } else { 14.0 };
    if resp.hovered || resp.pressed {
        ui.c.fill_circle_glow(Point::new(kx, ky), 12.0, c.selected.with_alpha(0.18));
    }
    let thumb_fill = if c.card.luminance() < 0.5 {
        Color::hex(0xE4E6EB)
    } else {
        c.segment
    };
    ui.c.fill_circle(Point::new(kx, ky + 1.0), d / 2.0, Color::rgba(0.0, 0.0, 0.0, 0.24));
    ui.c.fill_circle(Point::new(kx, ky), d / 2.0, thumb_fill);
    ui.c.stroke_circle(Point::new(kx, ky), d / 2.0 - 0.5, c.border, 1.0);
    ui.c.fill_circle(Point::new(kx, ky), 2.0, c.selected);

    if held.is_some() {
        ui.request_anim();
    }

    // Nhãn giá trị số có thể nhấp để nhập trực tiếp.
    let mut typed: Option<f32> = None;
    if num_w > 0.0 {
        let num_r = Rect::new(slot.right() - num_w, slot.center().y - 11.0, num_w, 22.0);
        let field_id = wid_n("set.slider.num", id);
        let editing_here = ctl.num_edit.as_ref().is_some_and(|(eid, _)| *eid == id);
        if editing_here {
            let look = crate::ui::FieldLook {
                bg: c.hover,
                hover: c.hover,
                focus: c.card,
                border: c.selected,
                text: c.text,
                faint: c.text2,
                selection: c.selected.with_alpha(0.3),
                caret: c.text,
            };
            if let Some((_, mut buf)) = ctl.num_edit.take() {
                let fr = ui.text_field_with(field_id, num_r, &mut buf, "", 10, &look);
                let still_focused = ui.input.focused == Some(field_id);
                if fr.submitted || !still_focused {
                    if let Ok(parsed) = buf.trim().replace(',', ".").parse::<f32>() {
                        if parsed.is_finite() {
                            typed = Some(parsed.clamp(min, max));
                        }
                    }
                } else {
                    ctl.num_edit = Some((id, buf));
                }
            }
        } else {
            let nresp = ui.interact(wid_n("set.slider.lbl", id), num_r, CursorKind::Text);
            ui.c.fill_rrect(
                num_r,
                num_r.h / 2.0,
                if nresp.hovered { c.hover } else { c.segment.with_alpha(0.55) },
            );
            ui.c.stroke_rrect(num_r.inset(0.5, 0.5), num_r.h / 2.0 - 0.5, c.border, 1.0);
            let txt = fmt_slider_val(shown, step);
            ui.c.text(
                &txt,
                num_r,
                &TextStyle::new(10.5).weight(Weight::Semibold).color(c.text).tabular().center(),
            );
            if nresp.clicked {
                ctl.num_edit = Some((id, txt));
                ui.input.focused = Some(field_id);
                ui.request_repaint();
            }
        }
    }

    if let Some(v) = typed {
        return SliderOut {
            held: None,
            done: (v - value).abs().gt(&f32::EPSILON).then_some(v),
        };
    }
    drag_outcome(held, released, keyed, value)
}

/// Thanh chọn phân đoạn ngang có hoạt ảnh trượt mượt. Tự chuyển sang `dropdown`
/// nếu nhãn vượt quá chiều rộng khả dụng ở bất kỳ ngôn ngữ nào.
pub fn segmented(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, labels: &[&str], selected: usize) -> Option<usize> {
    let n = labels.len();
    if n == 0 {
        return None;
    }
    if n > 4 {
        return dropdown(ui, ctl, id, slot, labels, selected);
    }
    let c = ctl.c();
    let st_m = TextStyle::new(11.5).weight(Weight::Semibold);
    let max_label_w = labels.iter().map(|l| ui.c.measure(l, &st_m, slot.w).0).fold(0.0, f32::max);
    let seg_w = (max_label_w + 14.0).max(42.0);
    let total_w = seg_w * n as f32 + 5.0;
    if total_w > slot.w {
        return dropdown(ui, ctl, id, slot, labels, selected);
    }
    let bar = Rect::new(slot.right() - total_w, slot.center().y - BTN_H / 2.0, total_w, BTN_H);
    let (_, key) = ctl.focus(bar, BTN_R);
    let dark = c.card.luminance() < 0.5;
    ui.c.fill_rrect(
        bar,
        BTN_R,
        if dark {
            Color::rgba(0.0, 0.0, 0.0, 0.24)
        } else {
            Color::rgba(0.06, 0.09, 0.16, 0.06)
        },
    );
    ui.c.stroke_rrect(bar.inset(0.5, 0.5), BTN_R - 0.5, c.border, 1.0);

    // Viên nang đang chọn trượt mượt
    let pos = ctl.slide(ui, id, selected as f32, n as f32);
    let active_r = Rect::new(bar.x + 2.5 + pos * seg_w, bar.y + 2.5, seg_w, bar.h - 5.0);
    let active_rad = (bar.h - 5.0) / 2.0;
    crate::ui::draw_dark_liquid_glass(ui.c, active_r, active_rad, 1.0);

    let mut out = match key {
        Some(CtlKey::Prev) if selected > 0 => Some(selected - 1),
        Some(CtlKey::Next) if selected + 1 < n => Some(selected + 1),
        _ => None,
    };
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::new(bar.x + 2.5 + i as f32 * seg_w, bar.y + 2.5, seg_w, bar.h - 5.0);
        let resp = ui.interact(wid_n("set.seg", id ^ i as u64), r, CursorKind::Hand);
        let is_sel = i == selected;
        if resp.hovered && !is_sel {
            ui.c.fill_rrect(r, active_rad, c.hover);
        }
        let col = if is_sel { Color::hex(0xF8FAFC) } else { c.text2 };
        let w = if is_sel { Weight::Semibold } else { Weight::Regular };
        ui.c.text(label, r, &TextStyle::new(11.5).weight(w).color(col).center());
        if resp.clicked {
            out = Some(i);
        }
    }
    out
}

/// Nút mở menu thả xuống dạng kính nổi.
pub fn dropdown(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, labels: &[&str], selected: usize) -> Option<usize> {
    let c = ctl.c();
    let st = TextStyle::new(12.0).weight(Weight::Medium).color(c.text);
    let label = labels.get(selected).copied().unwrap_or("");
    let max_w = slot.w.max(0.0);
    let widest = labels.iter().map(|l| ui.c.measure(l, &st, max_w).0).fold(0.0, f32::max);
    let w = (widest + 36.0).clamp(96.0_f32.min(max_w), max_w);
    let r = Rect::new(slot.right() - w, slot.center().y - BTN_H / 2.0, w, BTN_H);
    let resp = ui.interact(id, r, CursorKind::Hand);
    let (_, key) = ctl.focus(r, BTN_R);
    button_face(ui, r, resp.hovered || ctl.open == Some(id), resp.pressed, c);
    ui.c.text(label, Rect::new(r.x + 10.0, r.y, (w - 30.0).max(0.0), r.h), &st);
    ui.c.icon(
        Icon::ChevronDown,
        Rect::from_center(Point::new(r.right() - 13.0, r.center().y), 11.0, 11.0),
        c.text2,
    );
    if resp.clicked || key == Some(CtlKey::Activate) {
        ctl.open = if ctl.open == Some(id) { None } else { Some(id) };
        ui.request_repaint();
    }
    let n = labels.len();
    let mut out = match key {
        Some(CtlKey::Prev) if selected > 0 => Some(selected - 1),
        Some(CtlKey::Next) if selected + 1 < n => Some(selected + 1),
        _ => None,
    };
    if ctl.open == Some(id) {
        ctl.popup = Some(Popup {
            id,
            anchor: r,
            labels: labels.iter().map(|s| s.to_string()).collect(),
            selected,
        });
    }
    if let Some((pid, i)) = ctl.picked {
        if pid == id {
            ctl.picked = None;
            if i != selected {
                out = Some(i);
            }
        }
    }
    out
}

/// Bộ đếm bước nội tuyến gọn: `[ −  |  giá trị  |  + ]`.
pub fn stepper(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, value: u32, range: (u32, u32, u32), label: &str) -> Option<u32> {
    let c = ctl.c();
    let pill_w = slot.w.clamp(112.0, 152.0);
    let r = Rect::new(slot.right() - pill_w, slot.center().y - BTN_H / 2.0, pill_w, BTN_H);
    let (_, key) = ctl.focus(r, BTN_R);
    let dark = c.card.luminance() < 0.5;
    ui.c.fill_rrect(
        r,
        BTN_R,
        if dark {
            Color::rgba(0.0, 0.0, 0.0, 0.24)
        } else {
            Color::rgba(0.06, 0.09, 0.16, 0.06)
        },
    );
    ui.c.stroke_rrect(r.inset(0.5, 0.5), BTN_R - 0.5, c.border, 1.0);

    let mut out = match key {
        Some(CtlKey::Prev) => Some(step_value(value, false, range)),
        Some(CtlKey::Next) | Some(CtlKey::Activate) => Some(step_value(value, true, range)),
        _ => None,
    };
    let btn_sz = 22.0;
    let btns = [
        (
            Rect::new(r.x + 3.0, r.center().y - btn_sz / 2.0, btn_sz, btn_sz),
            Icon::Minus,
            false,
        ),
        (
            Rect::new(r.right() - 3.0 - btn_sz, r.center().y - btn_sz / 2.0, btn_sz, btn_sz),
            Icon::Plus,
            true,
        ),
    ];
    for (i, (br, icon, up)) in btns.into_iter().enumerate() {
        let bid = wid_n("set.step", id ^ i as u64);
        let resp = ui.interact(bid, br, CursorKind::Hand);
        let next = step_value(value, up, range);
        let can = next != value;
        let now = ui.now;
        let held_here = ctl.hold.filter(|(h, _)| *h == bid);
        let due = held_here.is_some_and(|(_, at)| now >= at);
        let just = resp.pressed && ui.input.just_pressed;
        if can && stepper_fires(just, resp.pressed, resp.clicked, held_here.is_some(), due) {
            out = Some(next);
            if resp.pressed {
                ctl.hold = Some((bid, now + if just { HOLD_DELAY } else { HOLD_EVERY }));
            }
        }
        if (resp.pressed || resp.hovered) && can {
            ui.c.fill_rrect(br, br.h / 2.0, if resp.pressed { c.selected.with_alpha(0.24) } else { c.hover });
            if resp.pressed {
                ui.request_anim();
            }
        }
        let color = if can { c.text } else { c.text2.with_alpha(0.32) };
        ui.c.icon(icon, Rect::from_center(br.center(), 11.0, 11.0), color);
    }
    let val_r = Rect::new(r.x + btn_sz + 4.0, r.y, (r.w - 2.0 * btn_sz - 8.0).max(20.0), r.h);
    ui.c.text(
        label,
        val_r,
        &TextStyle::new(12.0).weight(Weight::Semibold).color(c.text).tabular().center(),
    );
    out.filter(|v| *v != value)
}

/// Ô chọn mẫu tương tác với viền Aurora và ánh sáng nền dịu.
pub fn choice_tile(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, r: Rect, selected: bool) -> bool {
    let c = ctl.c();
    let resp = ui.interact(id, r, CursorKind::Hand);
    let (_, key) = ctl.focus(r, 12.0);
    if selected {
        ui.c.stroke_rrect(r.inset(-2.5, -2.5), 14.5, c.selected.with_alpha(0.18), 2.5);
        ui.c.stroke_rrect(r.inset(-1.5, -1.5), 13.5, c.selected, 1.8);
    } else if resp.hovered {
        ui.c.stroke_rrect(r.inset(-1.5, -1.5), 13.5, c.selected.with_alpha(0.45), 1.2);
    }
    (resp.clicked || key == Some(CtlKey::Activate)) && !selected
}

/// Nút hành động dạng viên thuốc đồng bộ `.qp-auto-btn.on` của Music Hub.
pub fn link_button(ui: &mut Ui, ctl: &mut Ctl, id: WidgetId, slot: Rect, label: &str) -> bool {
    let c = ctl.c();
    let st = TextStyle::new(12.0).weight(Weight::Semibold).color(c.selected);
    let tw = ui.c.measure(label, &st, slot.w).0;
    let w = (tw + 24.0).max(70.0).min(slot.w);
    let r = Rect::new(slot.right() - w, slot.center().y - BTN_H / 2.0, w, BTN_H);
    let resp = ui.interact(id, r, CursorKind::Hand);
    let (_, key) = ctl.focus(r, BTN_R);
    let a = if resp.pressed {
        0.32
    } else if resp.hovered {
        0.24
    } else {
        0.15
    };
    ui.c.fill_rrect(r, r.h / 2.0, c.selected.with_alpha(a));
    ui.c.stroke_rrect(
        r.inset(0.5, 0.5),
        r.h / 2.0 - 0.5,
        c.selected.with_alpha(if resp.hovered { 0.62 } else { 0.42 }),
        1.0,
    );
    ui.c.text(label, r, &st.center());
    resp.clicked || key == Some(CtlKey::Activate)
}

fn button_face(ui: &mut Ui, r: Rect, hovered: bool, pressed: bool, c: &SettingsColors) {
    let dark = c.card.luminance() < 0.5;
    let base = if dark {
        Color::rgba(0.0, 0.0, 0.0, 0.24)
    } else {
        Color::rgba(0.06, 0.09, 0.16, 0.05)
    };
    ui.c.fill_rrect(r, BTN_R, if pressed || hovered { c.hover } else { base });
    ui.c.stroke_rrect(
        r.inset(0.5, 0.5),
        BTN_R - 0.5,
        if hovered { c.selected.with_alpha(0.45) } else { c.border },
        1.0,
    );
}

fn stepper_fires(just_pressed: bool, pressed: bool, clicked: bool, fired_on_press: bool, repeat_due: bool) -> bool {
    if pressed {
        just_pressed || repeat_due
    } else {
        clicked && !fired_on_press
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_tap_still_counts_once() {
        assert!(stepper_fires(true, true, false, false, false));
        assert!(!stepper_fires(false, false, true, true, false));
        assert!(stepper_fires(false, false, true, false, false));
        assert!(!stepper_fires(false, true, false, true, false));
        assert!(stepper_fires(false, true, false, true, true));
    }

    #[test]
    fn slider_reports_while_held() {
        let out = drag_outcome(Some(0.5), None, None, 1.0);
        assert_eq!(out.held, Some(0.5));
        assert_eq!(out.done, None);
    }

    #[test]
    fn preview_ends_when_the_drag_ends() {
        let out = drag_outcome(Some(0.7), Some(0.7), None, 1.0);
        assert_eq!(out.held, None);
        assert_eq!(out.done, Some(0.7));
        let out = drag_outcome(None, Some(1.0), None, 1.0);
        assert_eq!((out.held, out.done), (None, None));
        let out = drag_outcome(None, None, Some(1.05), 1.0);
        assert_eq!((out.held, out.done), (None, Some(1.05)));
    }
}
