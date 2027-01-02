//! Các mục của cửa sổ cài đặt được tổ chức theo từng nhóm chức năng.

use super::controls::{
    card, card_box, choice_tile, dropdown, link_button, row, segmented, slider, stepper, toggle_switch, Ctl, SWITCH_LABEL_W,
};
use super::Section;
use notchneik_core::geom::{Color, Rect};
use notchneik_core::i18n::{choice_index, from_choice, Lang, Text};
use notchneik_core::pomodoro::{phase_name, Phase, Preset};
use notchneik_core::settings::{
    choose_monitor, DateFormat, DefaultPage, HoverOpen, MonitorChoice, NotchShape, RightClick, Settings, Style, TimeFormat,
    MASCOT_AFTER_OPTIONS, PHASE_NAME_MAX,
};
use notchneik_core::settings_layout::{fit_monitors, water_hour_ranges, RowKind};
use notchneik_core::t;

mod appearance;
mod capture;
mod general;
mod glass_controls;
mod pages;
mod productivity;

pub(in crate::settings_window) use productivity::{calendar_new_field, forget_calendar_input};

use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::ui::{wid, wid_n, CursorKind, FieldLook, Ui};
use crate::window::Display;
use notchneik_core::geom::{palette, Point};

/// Độ rộng vùng điều khiển bên phải ở các hàng gọn.
const SWITCH_W: f32 = 40.0 + SWITCH_LABEL_W;
const STEPPER_W: f32 = 152.0;
const SEGMENTED_W: f32 = 260.0;
const SLIDER_W: f32 = 176.0;
const FIELD_W: f32 = 176.0;
const MOVE_W: f32 = 50.0;
/// Chiều cao khu vực xem trước.
const MONITORS_H: f32 = 88.0;
const STYLE_H: f32 = 76.0;
/// Khoảng đệm trên bên trong khung nội dung cuộn (bên dưới thanh tiêu đề dính).
const TOP: f32 = 14.0;
/// Khoảng đệm ngang bên trong vùng nội dung căn giữa.
const BENTO_PAD: f32 = 16.0;
/// Khoảng cách dọc giữa các thẻ.
const BENTO_GAP: f32 = 12.0;

struct Panel {
    x: f32,
    w: f32,
    y: f32,
    after_card: bool,
}

impl Panel {
    /// Khung gọn thống nhất chứa các hàng xếp chồng ngăn bằng đường mảnh.
    fn card(&mut self, ui: &mut Ui, ctl: &Ctl, rows: &[RowKind]) -> Vec<Rect> {
        let mut y = self.y;
        let x = self.x + BENTO_PAD;
        let w = self.w - 2.0 * BENTO_PAD;
        let mut rects = Vec::with_capacity(rows.len());
        for kind in rows {
            let h = match kind {
                RowKind::Plain => 42.0,
                RowKind::TwoLine => 54.0,
            };
            rects.push(Rect::new(x, y, w, h));
            y += h;
        }
        let group = Rect::new(x, self.y, w, (y - self.y).max(42.0));
        card(ui, group, &rects, ctl.c());
        self.y = group.bottom() + BENTO_GAP;
        self.after_card = true;
        rects
    }

    /// Hai thẻ gọn bằng nhau nằm cạnh nhau trên cùng một hàng.
    fn bento_pair(&mut self, ui: &mut Ui, ctl: &Ctl, h: f32) -> (Rect, Rect) {
        let gap = 10.0;
        let total_w = self.w - 2.0 * BENTO_PAD;
        let cw = (total_w - gap) / 2.0;
        let l = Rect::new(self.x + BENTO_PAD, self.y, cw, h);
        let r = Rect::new(l.right() + gap, self.y, cw, h);
        card_box(ui, l, ctl.c());
        card_box(ui, r, ctl.c());
        self.y += h + BENTO_GAP;
        self.after_card = true;
        (l, r)
    }

    /// Khung kính chiều cao tự do (Sân khấu màn hình, Bộ sưu tập kiểu, Giới thiệu).
    fn free_card(&mut self, ui: &mut Ui, ctl: &Ctl, h: f32) -> Rect {
        let r = Rect::new(self.x + BENTO_PAD, self.y, self.w - 2.0 * BENTO_PAD, h);
        card_box(ui, r, ctl.c());
        self.y = r.bottom() + BENTO_GAP;
        self.after_card = true;
        r
    }

    /// Tiêu đề mục chữ nhỏ kèm thanh dọc sáng màu Aurora.
    fn header(&mut self, ui: &mut Ui, ctl: &Ctl, text: &str) {
        let c = ctl.c();
        if self.after_card {
            self.y += 4.0;
        }
        let bar = Rect::new(self.x + BENTO_PAD + 3.0, self.y + 2.0, 3.0, 11.0);
        ui.c.fill_circle_glow(bar.center(), 7.0, c.selected.with_alpha(0.28));
        ui.c.fill_rrect(bar, 1.5, c.selected);
        let st = TextStyle::new(11.0).weight(Weight::Bold).color(c.text2);
        ui.c.text(
            &text.to_uppercase(),
            Rect::new(self.x + BENTO_PAD + 13.0, self.y, self.w - 2.0 * BENTO_PAD - 16.0, 15.0),
            &st,
        );
        self.y += 22.0;
        self.after_card = false;
    }

    fn note(&mut self, ui: &mut Ui, ctl: &Ctl, text: &str) {
        let st = TextStyle::new(11.5).color(ctl.c().text2).wrap().top();
        let w = self.w - 2.0 * BENTO_PAD - 6.0;
        let h = ui.c.measure(text, &st, w).1;
        if self.after_card {
            self.y -= BENTO_GAP - 6.0;
        }
        ui.c.text(text, Rect::new(self.x + BENTO_PAD + 3.0, self.y, w, h + 2.0), &st);
        self.y += h + BENTO_GAP;
        self.after_card = false;
    }
}

/// Trạng thái hiển thị và cuộn nội bộ của thẻ Thông tin phiên bản.
#[derive(Clone, Debug, Default)]
pub struct ReleaseNotesView {
    pub selected: usize,
    pub scroll: f32,
    pub body_rect: Option<Rect>,
    pub content_h: f32,
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &mut Ui,
    ctl: &mut Ctl,
    area: Rect,
    scroll: f32,
    section: Section,
    settings: &Settings,
    displays: &[Display],
    devices: &[notchneik_core::devices::Device],
    update: &notchneik_core::updater::UpdateStatus,
    release_notes: &notchneik_core::updater::ReleaseNotesState,
    release_view: &mut ReleaseNotesView,
    ocr_download: &Option<crate::services::ocr::OcrDownloadProgress>,
    capture_helper_state: crate::services::capture_helper::CaptureHelperState,
    recording_hotkey: &mut Option<u8>,
) -> (Option<Settings>, f32) {
    let mut s = settings.clone();
    let mut p = Panel {
        x: area.x,
        w: area.w,
        y: area.y + TOP - scroll,
        after_card: false,
    };
    match section {
        Section::General => general::general(ui, ctl, &mut p, &mut s),
        Section::Appearance => appearance::appearance(ui, ctl, &mut p, &mut s, displays),
        Section::Widgets => pages::widgets_section(ui, ctl, &mut p, &mut s),
        Section::Notices => pages::notices(ui, ctl, &mut p, &mut s),
        Section::Devices => pages::devices_section(ui, ctl, &mut p, &mut s, devices),
        Section::Mascot => pages::mascot(ui, ctl, &mut p, &mut s),
        Section::Music => productivity::music(ui, ctl, &mut p, &mut s),
        Section::Pomodoro => productivity::pomodoro(ui, ctl, &mut p, &mut s),
        Section::Water => productivity::water(ui, ctl, &mut p, &mut s),
        Section::Todo => productivity::todo(ui, ctl, &mut p, &mut s),
        Section::Capture => capture::capture_section(ui, ctl, &mut p, &mut s, ocr_download, capture_helper_state, recording_hotkey),
        Section::About => general::about(ui, ctl, &mut p, update, release_notes, release_view),
    }
    let content_h = p.y - (area.y - scroll) - BENTO_GAP + 24.0;
    ((s != *settings).then_some(s), content_h)
}

/// Một hàng có công tắc giúp thay đổi `value`.
#[allow(clippy::too_many_arguments)]
fn switch_row(
    ui: &mut Ui,
    ctl: &mut Ctl,
    r: Rect,
    key: &str,
    icon: Option<(Icon, Color)>,
    title: &str,
    subtitle: Option<&str>,
    value: &mut bool,
) {
    let slot = row(ui, r, icon, title, subtitle, SWITCH_W, ctl.c());
    if let Some(v) = toggle_switch(ui, ctl, wid(key), slot, *value) {
        *value = v;
    }
}

/// Một hàng có bộ đếm bước − +.
#[allow(clippy::too_many_arguments)]
fn stepper_row(ui: &mut Ui, ctl: &mut Ctl, r: Rect, key: &str, title: &str, value: &mut u32, range: (u32, u32, u32), label: &str) {
    let slot = row(ui, r, None, title, None, STEPPER_W, ctl.c());
    if let Some(v) = stepper(ui, ctl, wid(key), slot, *value, range, label) {
        *value = v;
    }
}

/// Màu sắc của ô nhập văn bản trong Cài đặt theo chủ đề hiện tại (D126).
fn field_look(ctl: &Ctl) -> FieldLook {
    let c = ctl.c();
    FieldLook {
        bg: c.hover,
        hover: c.hover,
        focus: c.card,
        border: c.selected,
        text: c.text,
        faint: c.text2,
        selection: c.selected.with_alpha(0.3),
        caret: c.text,
    }
}
