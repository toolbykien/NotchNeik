//! Phần đầu trang dùng chung của các trang: thanh trạng thái phía trên (pin,
//! ngày và giờ), mũi tên hai bên, và bên dưới là thanh tab nổi mặc định ẩn,
//! tách rời bên dưới notch khi di chuột qua mép dưới.

use crate::activities::draw_battery_ring;
use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::PageKind;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, Ui};
use crate::winfmt;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::spring::Spring;

/// Hàng trên cùng: tâm theo chiều dọc.
const TOP_Y: f32 = 18.0;
/// Tâm ngang của thanh tab (tính bằng dp từ thân rộng 460).
const DOTS_X: f32 = 230.0;
/// Kích thước của thanh dock nổi tách bên dưới notch và các viên tab.
const DOCK_GAP: f32 = 7.0;
const DOCK_H: f32 = 30.0;
const DOCK_PAD_X: f32 = 5.0;
const PIN_GAP: f32 = 6.0;
const TAB_H: f32 = 22.0;
#[cfg(test)]
const TAB_BAR_Y: f32 = crate::pages::PAGE_H + DOCK_GAP + DOCK_H / 2.0;
const TRIGGER_H: f32 = 10.0;
const TAB_ICON_W: f32 = 26.0;
const TAB_GAP: f32 = 3.0;
const TAB_ICON_SIZE: f32 = 13.0;
const DIVIDER_W: f32 = 9.0;
const ACTIVE_MIN_W: f32 = 60.0;
const ACTIVE_MAX_W: f32 = 96.0;
const TAB_LABEL_SIZE: f32 = 10.5;
/// Lề trái tối thiểu của các vòng pin thiết bị trên thanh trạng thái.
const STATUS_LEFT_MARGIN: f32 = 20.0;
/// Chiều rộng trang làm chuẩn cho các vị trí cố định.
const BASE_W: f32 = 460.0;
/// Tâm biểu tượng pin trên trang 460 và khoảng cách tới ngày.
const BATTERY_X: f32 = 166.0;
const DATE_GAP: f32 = 17.0;
/// Ở chế độ Lời bài hát, tâm của pin: mép trái nằm ở cột chữ của Nhạc
/// (x=100), bên phải ảnh bìa (D118).
const LYRICS_BATTERY_X: f32 = 100.0 + crate::activities::RING_D / 2.0;

/// Khoảng cách giữa các vòng pin thiết bị và tới vòng của PC.
pub const DEVICE_RING_GAP: f32 = 4.0;
/// Thanh chứa tối đa hai thiết bị; phần còn lại hiển thị dạng "+N" (spec
/// thiết bị, 6.1).
pub const BAR_DEVICES: usize = 2;
/// Chiều rộng của "+N".
const MORE_W: f32 = 18.0;

/// Điểm kết thúc (bên phải) của các vòng thiết bị: ngay cạnh vòng PC, hoặc
/// tại vị trí của nó nếu PC không có pin.
pub fn device_rings_right(pc_ring: bool) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    if pc_ring {
        BATTERY_X - r - DEVICE_RING_GAP
    } else {
        BATTERY_X + r
    }
}

/// Vị trí từng vòng thiết bị (từ trái sang phải) và mục "+N" kèm số lượng.
pub struct DeviceBar {
    pub rings: Vec<Rect>,
    pub more: Option<(Rect, usize)>,
}

/// Các vòng của `count` thiết bị và "+N" cho `overflow` thiết bị thừa, kết
/// thúc tại `right` (dp từ thân). Không vượt sang trái mũi tên: những mục
/// không đủ chỗ được cộng vào "+N".
pub fn device_ring_rects(right: f32, cy: f32, count: usize, overflow: usize) -> DeviceBar {
    let d = crate::activities::RING_D;
    let min_x = STATUS_LEFT_MARGIN;
    let width = |n: usize, more: usize| {
        let rings = n as f32 * d + n.saturating_sub(1) as f32 * DEVICE_RING_GAP;
        rings + if more > 0 { MORE_W + DEVICE_RING_GAP } else { 0.0 }
    };
    let (mut n, mut more) = (count, overflow);
    while n > 0 && right - width(n, more) < min_x {
        n -= 1;
        more += 1;
    }
    let mut x = right - width(n, 0);
    let rings = (0..n)
        .map(|_| {
            let r = Rect::new(x, cy - d / 2.0, d, d);
            x += d + DEVICE_RING_GAP;
            r
        })
        .collect::<Vec<_>>();
    let left = rings.first().map_or(right, |r| r.x);
    let more = (more > 0).then(|| (Rect::new(left - DEVICE_RING_GAP - MORE_W, cy - 10.0, MORE_W, 20.0), more));
    DeviceBar { rings, more }
}

/// Vòng pin của một thiết bị: giống của PC (đỏ khi pin yếu, tia sét khi
/// đang sạc), có biểu tượng loại thiết bị bên trong; mờ đi nếu đang ngủ.
pub fn draw_device_ring(ui: &mut Ui, d: &notchneik_core::devices::Device, c: Point, threshold: u8) {
    let alpha = if d.asleep { 0.45 } else { 1.0 };
    let r = crate::activities::RING_D / 2.0;
    let charging = d.battery.and_then(|b| b.charging) == Some(true);
    let (pct, fill) = match d.battery {
        Some(b) if b.percent <= threshold && !charging => (b.percent, palette::RED),
        Some(b) => (b.percent, palette::GREEN),
        None => (0, Color::white(0.6)),
    };
    let fill = fill.with_alpha(alpha);
    ui.c.ring(c, r, 2.0, pct as f32 / 100.0, fill.with_alpha(0.28 * alpha), fill);
    let icon = if charging {
        Icon::Bolt
    } else {
        crate::activities::device_icon(d.kind)
    };
    ui.c.icon(icon, Rect::from_center(c, 8.0, 8.0), Color::white(0.95 * alpha));
}

/// Trạng thái hoạt ảnh của phần đầu trang, nằm trong `PageUiState`.
#[derive(Clone, Debug)]
pub struct HeaderUi {
    /// Chiều rộng động của mỗi viên tab (tương ứng từng trang trong `PageKind::ALL` + `Recorder`).
    tab_w: [Spring; PageKind::COUNT],
    /// 0 = dock ẩn, 1 = dock nổi hiển thị bên dưới notch.
    reveal: Spring,
    last_t: f64,
    /// Vùng bắt chuột cho thanh dock tách rời (chỉ có khi đang hiện).
    pub dock_hit: Option<Rect>,
}

impl Default for HeaderUi {
    fn default() -> Self {
        Self {
            tab_w: [Spring::smooth(TAB_ICON_W); PageKind::COUNT],
            reveal: Spring::smooth(0.0),
            last_t: 0.0,
            dock_hit: None,
        }
    }
}

impl HeaderUi {
    /// Đặt lại thanh chọn tab về trạng thái ẩn khi đóng notch.
    pub fn reset(&mut self) {
        self.reveal.snap(0.0);
        self.dock_hit = None;
        for s in &mut self.tab_w {
            s.snap(TAB_ICON_W);
        }
    }
}

/// Dải ở mép dưới của notch dùng để mở thanh dock nổi.
fn trigger_zone(body: Rect) -> Rect {
    Rect::new(body.x + 28.0, body.bottom() - TRIGGER_H, body.w - 56.0, TRIGGER_H + 2.0)
}

/// Vùng liên tục từ mép dưới notch, băng qua khoảng hở, bao phủ tới hết dock, nút quay và nút ghim.
fn dock_hover_zone(body: Rect, dock: Rect, pin: Rect, rec: Option<Rect>) -> Rect {
    let left_edge = rec.map_or(dock.x, |r| r.x.min(dock.x));
    let x = left_edge.min(body.x + 28.0) - 8.0;
    let right = dock.right().max(pin.right()).max(body.right() - 28.0) + 8.0;
    let y = body.bottom() - TRIGGER_H;
    let bottom = dock.bottom().max(pin.bottom()) + 5.0;
    Rect::new(x, y, right - x, bottom - y)
}

/// Các hình chữ nhật của thanh tab dưới (nút quay tròn bên trái, dock, viên tab, vạch chia, bánh răng và ghim).
pub struct TabBarLayout {
    pub rec: Rect,
    pub dock: Rect,
    pub tabs: Vec<Rect>,
    pub divider_x: f32,
    pub gear: Rect,
    pub pin: Rect,
}

/// Tính toán hình học căn giữa tại `(cx, cy)` cho các tab có chiều rộng `widths`,
/// theo sau là vạch chia dọc, nút Cài đặt, nút ghim tròn bên phải và nút quay tròn bên trái.
pub fn tab_bar_layout(cx: f32, cy: f32, widths: &[f32]) -> TabBarLayout {
    let tabs_w: f32 = widths.iter().sum::<f32>() + TAB_GAP * widths.len().saturating_sub(1) as f32;
    let inner_w = tabs_w + DIVIDER_W + TAB_ICON_W;
    let dock_w = inner_w + DOCK_PAD_X * 2.0;
    let dock = Rect::new(cx - dock_w / 2.0, cy - DOCK_H / 2.0, dock_w, DOCK_H);
    let rec = Rect::new(dock.x - PIN_GAP - DOCK_H, dock.y, DOCK_H, DOCK_H);
    let mut x = dock.x + DOCK_PAD_X;
    let tab_y = cy - TAB_H / 2.0;
    let mut tabs = Vec::with_capacity(widths.len());
    for &w in widths {
        tabs.push(Rect::new(x, tab_y, w, TAB_H));
        x += w + TAB_GAP;
    }
    if !widths.is_empty() {
        x -= TAB_GAP;
    }
    let divider_x = x + DIVIDER_W / 2.0;
    let gear = Rect::new(x + DIVIDER_W, tab_y, TAB_ICON_W, TAB_H);
    let pin = Rect::new(dock.right() + PIN_GAP, dock.y, DOCK_H, DOCK_H);
    TabBarLayout {
        rec,
        dock,
        tabs,
        divider_x,
        gear,
        pin,
    }
}

fn page_icon(p: PageKind) -> Icon {
    match p {
        PageKind::Music => Icon::Music,
        PageKind::Pomodoro => Icon::Timer,
        PageKind::Water => Icon::Drop,
        PageKind::Shelf => Icon::Tray,
        PageKind::Todo => Icon::ListChecks,
        PageKind::Devices => Icon::Battery,
        PageKind::Clipboard => Icon::Clipboard,
        PageKind::Dashboard => Icon::Grid,
        PageKind::Recorder => Icon::Video,
    }
}

/// Tâm x của hàng chấm cho thân có chiều rộng `body_w`.
pub fn dots_x(body_w: f32) -> f32 {
    DOTS_X + center_shift(body_w)
}

/// Độ dịch chuyển của thanh trạng thái: không dịch trên trang 420; ở chế độ
/// Lời bài hát, dịch sang cột chữ bên trái, thẳng hàng với tiêu đề
/// (nếu căn giữa theo cột sẽ đè lên ảnh bìa; D118).
pub fn status_shift(body_w: f32) -> f32 {
    if body_w > BASE_W {
        LYRICS_BATTERY_X - BATTERY_X
    } else {
        0.0
    }
}

/// Điểm bắt đầu ngoài cùng bên trái trên thanh trạng thái của trang 420:
/// "+N" hoặc vòng thiết bị đầu tiên, vòng pin PC hoặc ngày tháng.
fn status_left(pc_ring: bool, devices: Option<&DeviceBar>) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    let pc = if pc_ring { BATTERY_X - r } else { BATTERY_X + DATE_GAP };
    devices.map_or(pc, |b| b.more.map(|m| m.0.x).or(b.rings.first().map(|r| r.x)).unwrap_or(pc))
}

/// Độ dịch của thanh trạng thái khi có video trên trang Nhạc: vừa đủ để
/// không đè lên ảnh thu nhỏ, thẳng hàng với tiêu đề (D158).
fn video_shift(left: f32) -> f32 {
    (notchneik_core::music_layout::VIDEO_TEXT_X - left).max(0.0)
}

/// Độ dịch của phần căn giữa (thanh trạng thái, các chấm) trên thân rộng hơn
/// trang 420 (chế độ Lời bài hát).
fn center_shift(body_w: f32) -> f32 {
    (body_w - BASE_W) / 2.0
}

/// Vẽ thanh trạng thái phía trên (pin PC, vòng pin thiết bị, ngày và giờ).
pub fn draw_status(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let page = st.page;
    // --- thanh trạng thái
    let cy = body.y + TOP_Y;
    let lyrics = body.w > BASE_W;
    // Ở chế độ Lời bài hát không còn chỗ bên trái (do ảnh bìa).
    let bar = if lyrics { None } else { device_bar(st) };
    let video = page == PageKind::Music && st.media.as_ref().is_some_and(|m| m.is_video());
    let shift = if video && !lyrics {
        video_shift(status_left(has_pc_ring(st), bar.as_ref()))
    } else {
        status_shift(body.w)
    };
    draw_battery_ring(ui, &st.power, Point::new(body.x + shift + BATTERY_X, cy));
    if let Some(bar) = bar {
        draw_device_rings(ui, st, &bar, Point::new(body.x + shift, body.y));
    }
    let date = winfmt::date_short(&st.local);
    let time = winfmt::time_short(&st.local, st.settings.time_format);
    let date_st = TextStyle::footnote().color(palette::TEXT_DIM);
    let time_st = TextStyle::footnote().weight(Weight::Semibold).tabular();
    let dw = ui.c.measure(&date, &date_st, 200.0).0;
    let x0 = body.x + shift + BATTERY_X + DATE_GAP;
    ui.c.text(&date, Rect::new(x0, cy - 10.0, dw + 2.0, 20.0), &date_st);
    let tw = ui.c.measure(&time, &time_st, 100.0).0;
    ui.c.text(&time, Rect::new(x0 + dw + 6.0, cy - 10.0, tw + 4.0, 20.0), &time_st);

    // Hai nút mở nhanh Bảng điều khiển Âm thanh & Mạng/Tác vụ trên thanh đầu trang.
    if !lyrics {
        let has_corner_btn = page == PageKind::Devices || (page == PageKind::Music && st.media.is_some());
        let right_edge = body.right() - if has_corner_btn { 42.0 } else { 16.0 };
        let pill_w = 46.0;
        let pill_h = 20.0;
        if right_edge - pill_w >= x0 + dw + tw + 12.0 {
            let pill = Rect::new(right_edge - pill_w, cy - pill_h / 2.0, pill_w, pill_h);
            ui.c.fill_rrect(pill, pill_h / 2.0, Color::white(0.065));
            ui.c.stroke_rrect(pill.inset(0.5, 0.5), pill_h / 2.0 - 0.5, Color::white(0.11), 1.0);
            let vol_icon = if st.volume.muted || (st.volume.known && st.volume.level <= 0.001) {
                Icon::VolumeMute
            } else if st.volume.known && st.volume.level < 0.5 {
                Icon::VolumeLow
            } else {
                Icon::Volume
            };
            let s_rect = Rect::new(pill.x + 2.0, pill.y + 1.0, 20.0, 18.0);
            let n_rect = Rect::new(pill.x + 24.0, pill.y + 1.0, 20.0, 18.0);
            let s_resp = ui.interact(wid("hdr.qpanel.sound"), s_rect, CursorKind::Hand);
            if s_resp.hovered {
                ui.c.fill_rrect(s_rect, 9.0, Color::white(0.14));
            }
            let s_col = if st.volume.muted {
                palette::RED
            } else if s_resp.hovered {
                palette::AURORA_SKY
            } else {
                palette::TEXT_DIM
            };
            ui.c.icon(vol_icon, Rect::from_center(s_rect.center(), 12.5, 12.5), s_col);
            if s_resp.clicked {
                st.cmd(Command::OpenPanel(notchneik_core::panels::PanelKind::Sound));
            }

            let n_resp = ui.interact(wid("hdr.qpanel.net"), n_rect, CursorKind::Hand);
            if n_resp.hovered {
                ui.c.fill_rrect(n_rect, 9.0, Color::white(0.14));
            }
            let n_col = if n_resp.hovered { palette::AURORA_CYAN } else { palette::TEXT_DIM };
            ui.c.icon(Icon::Wifi, Rect::from_center(n_rect.center(), 12.5, 12.5), n_col);
            if n_resp.clicked {
                st.cmd(Command::OpenPanel(notchneik_core::panels::PanelKind::Network));
            }
        }
    }
}

/// Vẽ thanh tab nổi tách rời bên dưới notch (mặc định ẩn; hiện ra khi di chuột
/// qua mép dưới). Được vẽ ngoài lớp chuyển cảnh `outgoing` / `content_alpha` và
/// mặt nạ cắt thân để không bao giờ bị đóng/mở lại khi chuyển tab.
pub fn draw_dock(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let page = st.page;
    // Chỉ các trang được bật trong cài đặt (D105); nút điều khiển quay nằm tách rời bên trái.
    let pages = crate::pages::enabled_pages(&st.settings.pages);
    let label_st = TextStyle::new(TAB_LABEL_SIZE).weight(Weight::Semibold).color(palette::TEXT);
    let active_label_w = ui.c.measure(page.short_title(), &label_st, ACTIVE_MAX_W).0;
    let active_w = (active_label_w + 30.0).clamp(ACTIVE_MIN_W, ACTIVE_MAX_W);

    let now = ui.now;
    let h = &mut st.ui.header;
    let dt = if h.last_t == 0.0 {
        1.0 / 60.0
    } else {
        (now - h.last_t).clamp(0.0, 0.05) as f32
    };
    h.last_t = now;
    for (i, s) in h.tab_w.iter_mut().enumerate() {
        s.set_target(if i == page.index() { active_w } else { TAB_ICON_W });
        s.step(dt);
    }
    let widths: Vec<f32> = pages.iter().map(|p| h.tab_w[p.index()].value.max(TAB_ICON_W)).collect();
    let cx = body.x + dots_x(body.w);
    let dock_cy = body.bottom() + DOCK_GAP + DOCK_H / 2.0;
    let base_layout = tab_bar_layout(cx, dock_cy, &widths);
    let rec_slot = st.recording.active.then_some(base_layout.rec);

    let want_open = if h.reveal.value > 0.05 {
        ui.hovered(dock_hover_zone(body, base_layout.dock, base_layout.pin, rec_slot))
    } else {
        ui.hovered(trigger_zone(body))
    };
    h.reveal.set_target(if want_open { 1.0 } else { 0.0 });
    h.reveal.step(dt);
    let k = h.reveal.value.clamp(0.0, 1.0);
    h.dock_hit = (k > 0.005).then(|| dock_hover_zone(body, base_layout.dock, base_layout.pin, rec_slot));
    if !h.reveal.is_settled_eps(0.002) || h.tab_w.iter().any(|s| !s.is_settled()) {
        ui.request_anim();
    }

    // Thanh chỉ báo tinh tế ở mép dưới notch khi thanh tab đang ẩn.
    if k < 0.98 {
        let handle = Rect::from_center(Point::new(cx, body.bottom() - 4.5), 34.0, 2.5);
        ui.c.fill_rrect(handle, 1.25, Color::white(0.32 * (1.0 - k)));
    }

    if k > 0.005 {
        let slide_y = (1.0 - k) * -10.0;
        let dock = base_layout.dock.offset(0.0, slide_y);
        let tabs: Vec<Rect> = base_layout.tabs.iter().map(|r| r.offset(0.0, slide_y)).collect();
        let divider_x = base_layout.divider_x;
        let gear = base_layout.gear.offset(0.0, slide_y);
        let pin = base_layout.pin.offset(0.0, slide_y);
        let interactive = k > 0.25;
        let light = ui.c.look().light;

        // Hàm vẽ vỏ kính viên thuốc đồng bộ `.player-pill` của Music Hub.
        let draw_pill_shell = |ui: &mut Ui, r: Rect, rad: f32| {
            ui.c.fill_rrect(r.offset(0.0, 4.0), rad, Color::black(0.24 * k));
            ui.c.fill_rrect(r.offset(0.0, 1.5), rad, Color::black(0.18 * k));
            if light {
                ui.c.unthemed(|c| {
                    c.fill_rrect(r, rad, Color::rgba(1.0, 1.0, 1.0, 0.94 * k));
                    c.stroke_rrect(
                        r.inset(0.5, 0.5),
                        (rad - 0.5).max(0.0),
                        Color::rgba(0.06, 0.09, 0.16, 0.13 * k),
                        1.0,
                    );
                });
            } else {
                ui.c.unthemed(|c| {
                    c.fill_rrect_gradient(
                        r,
                        rad,
                        Color::hex(0x090C14).with_alpha(0.96 * k),
                        Color::hex(0x04060A).with_alpha(0.98 * k),
                        false,
                    );
                    c.stroke_rrect(r.inset(0.5, 0.5), (rad - 0.5).max(0.0), Color::white(0.11 * k), 1.0);
                    let inset_x = rad.min(r.w * 0.45);
                    if r.right() - inset_x > r.x + inset_x + 4.0 {
                        c.line(
                            Point::new(r.x + inset_x, r.y + 1.0),
                            Point::new(r.right() - inset_x, r.y + 1.0),
                            Color::white(0.09 * k),
                            1.0,
                        );
                    }
                });
            }
        };

        // Thân nổi dạng viên thuốc kính.
        draw_pill_shell(ui, dock, dock.h / 2.0);

        let mut go: Option<PageKind> = None;
        let mut hovered_tip: Option<(f32, &'static str)> = None;

        // Nút tròn điều khiển trình quay tách rời ở bên trái thanh dock (chỉ hiện và luôn nhấp nháy đỏ khi quay).
        if st.recording.active {
            let rec = base_layout.rec.offset(0.0, slide_y);
            let pulse = 0.35 + 0.65 * ((now * 4.2).sin() * 0.5 + 0.5) as f32;
            let rec_active = page == PageKind::Recorder;
            draw_pill_shell(ui, rec, rec.w / 2.0);
            let rec_resp = if interactive {
                ui.interact(wid("hdr.rec"), rec, CursorKind::Hand)
            } else {
                Default::default()
            };
            let fill_a = if rec_active {
                (0.28 + 0.20 * pulse) * k
            } else if rec_resp.hovered {
                (0.20 + 0.16 * pulse) * k
            } else {
                (0.10 + 0.16 * pulse) * k
            };
            ui.c.fill_circle_glow(rec.center(), rec.w * 0.72, palette::RED.with_alpha(0.18 * pulse * k));
            ui.c.fill_circle(rec.center(), (rec.w - 2.0) / 2.0, palette::RED.with_alpha(fill_a));
            ui.c.stroke_rrect(
                rec.inset(0.5, 0.5),
                (rec.w - 1.0) / 2.0,
                palette::RED.with_alpha((0.40 + 0.55 * pulse) * k),
                if rec_active { 1.4 } else { 1.0 },
            );
            let icon_col = palette::RED.with_alpha((0.55 + 0.45 * pulse) * k);
            ui.c.icon(Icon::Video, Rect::from_center(rec.center(), TAB_ICON_SIZE, TAB_ICON_SIZE), icon_col);
            if rec_resp.hovered {
                hovered_tip = Some((rec.center().x, PageKind::Recorder.title()));
            }
            if rec_resp.clicked {
                go = Some(if rec_active {
                    let back = PageKind::from_key(&st.store.last_page).unwrap_or(PageKind::Music);
                    crate::pages::next_enabled_page(back, &st.settings.pages)
                } else {
                    PageKind::Recorder
                });
            }
            ui.request_live_fps(20.0);
        }

        for (p, r) in pages.iter().zip(&tabs) {
            let active = *p == page;
            let resp = if interactive {
                ui.interact(wid_n("hdr.icon", p.index() as u64), *r, CursorKind::Hand)
            } else {
                Default::default()
            };
            if active {
                // Viên thuốc active hiệu ứng kính lỏng tối màu (dark liquid glass).
                ui.c.unthemed(|c| {
                    crate::ui::draw_dark_liquid_glass(c, *r, r.h / 2.0, k);
                    let icon_r = Rect::from_center(Point::new(r.x + 12.5, r.center().y), TAB_ICON_SIZE, TAB_ICON_SIZE);
                    c.fill_circle_glow(icon_r.center(), 9.0, Color::hex(0x38BDF8).with_alpha(0.24 * k));
                    c.icon(page_icon(*p), icon_r, Color::hex(0x38BDF8).with_alpha(k));
                    let label_alpha = (((r.w - (TAB_ICON_W + 12.0)) / 24.0).clamp(0.0, 1.0)) * k;
                    if label_alpha > 0.02 {
                        let text_r = Rect::new(r.x + 22.0, r.y, (r.w - 28.0).max(0.0), r.h);
                        c.clip(text_r);
                        c.text(
                            p.short_title(),
                            text_r,
                            &label_st.color(Color::hex(0xF8FAFC).with_alpha(label_alpha)),
                        );
                        c.unclip();
                    }
                });
            } else {
                if resp.hovered {
                    ui.c.fill_rrect(*r, r.h / 2.0, Color::white(0.115 * k));
                    hovered_tip = Some((r.center().x, p.title()));
                }
                let icon_col = if resp.hovered {
                    palette::TEXT.mul_alpha(k)
                } else {
                    palette::TEXT_DIM.mul_alpha(0.85 * k)
                };
                let icon_r = Rect::from_center(r.center(), TAB_ICON_SIZE, TAB_ICON_SIZE);
                ui.c.icon(page_icon(*p), icon_r, icon_col);
                if resp.clicked {
                    go = Some(*p);
                }
            }
        }

        // Vạch chia dọc và nút Cài đặt.
        let dy = dock.center().y;
        ui.c.line(
            Point::new(divider_x, dy - 6.5),
            Point::new(divider_x, dy + 6.5),
            Color::white(0.12 * k),
            1.0,
        );
        let gear_resp = if interactive {
            ui.interact(wid("hdr.gear"), gear, CursorKind::Hand)
        } else {
            Default::default()
        };
        if gear_resp.hovered {
            ui.c.fill_rrect(gear, gear.h / 2.0, Color::white(0.115 * k));
            hovered_tip = Some((gear.center().x, notchneik_core::t!("Settings", "Cài đặt")));
        }
        let gear_col = if gear_resp.hovered {
            palette::TEXT.mul_alpha(k)
        } else {
            palette::TEXT_DIM.mul_alpha(0.85 * k)
        };
        ui.c.icon(Icon::Gear, Rect::from_center(gear.center(), TAB_ICON_SIZE, TAB_ICON_SIZE), gear_col);
        if st.update.has_update() {
            let dot_c = Point::new(gear.center().x + 6.0, gear.center().y - 5.5);
            ui.c.unthemed(|c| {
                let halo = if light { Color::hex(0xFFFFFF) } else { Color::hex(0x05070C) };
                c.fill_circle(dot_c, 4.0, halo.with_alpha(0.96 * k));
                c.fill_circle(dot_c, 2.8, palette::GREEN.mul_alpha(k));
            });
        }
        if gear_resp.clicked {
            st.cmd(Command::OpenSettings);
        }

        // Nút ghim tròn tách rời ở bên phải thanh dock (`.ic-btn.on` khi đã ghim).
        draw_pill_shell(ui, pin, pin.w / 2.0);
        let pin_resp = if interactive {
            ui.interact(wid("hdr.pin"), pin, CursorKind::Hand)
        } else {
            Default::default()
        };
        if st.pinned {
            ui.c.unthemed(|c| {
                c.fill_circle_glow(pin.center(), pin.w * 0.72, palette::AURORA_SKY.with_alpha(0.24 * k));
                c.fill_circle(pin.center(), (pin.w - 2.0) / 2.0, palette::AURORA_SKY.with_alpha(0.20 * k));
                c.stroke_rrect(
                    pin.inset(0.5, 0.5),
                    (pin.w - 1.0) / 2.0,
                    palette::AURORA_SKY.with_alpha(0.62 * k),
                    1.0,
                );
                let pin_ico = if light { Color::hex(0x0274B3) } else { palette::AURORA_SKY };
                c.icon(
                    Icon::PinFill,
                    Rect::from_center(pin.center(), TAB_ICON_SIZE, TAB_ICON_SIZE),
                    pin_ico.mul_alpha(k),
                );
            });
        } else {
            if pin_resp.hovered {
                ui.c.fill_circle(pin.center(), (pin.w - 2.0) / 2.0, Color::white(0.115 * k));
            }
            let pin_col = if pin_resp.hovered {
                palette::TEXT.mul_alpha(k)
            } else {
                palette::TEXT_DIM.mul_alpha(0.85 * k)
            };
            ui.c.icon(Icon::Pin, Rect::from_center(pin.center(), TAB_ICON_SIZE, TAB_ICON_SIZE), pin_col);
        }
        if pin_resp.hovered {
            hovered_tip = Some((
                pin.center().x,
                if st.pinned {
                    notchneik_core::t!("Unpin notch", "Bỏ ghim")
                } else {
                    notchneik_core::t!("Pin notch", "Ghim notch")
                },
            ));
        }
        if pin_resp.clicked {
            st.cmd(Command::TogglePin);
        }
        if let (Some((tx, tip_text)), true) = (hovered_tip, k > 0.4) {
            let tip_st = TextStyle::new(TAB_LABEL_SIZE).weight(Weight::Semibold).center();
            let tw = ui.c.measure(tip_text, &tip_st, 220.0).0;
            let w = tw + 16.0;
            let h = 20.0;
            let x = (tx - w / 2.0).clamp(body.x + 8.0, (body.right() - w - 8.0).max(body.x + 8.0));
            let tip = Rect::new(x, dock.bottom() + 5.0, w, h);
            // Tooltip kiểu `.toast` của Music Hub.
            ui.c.fill_rrect(tip.offset(0.0, 2.5), h / 2.0, Color::black(0.28 * k));
            ui.c.unthemed(|c| {
                let (bg, rim, fg) = if light {
                    (
                        Color::rgba(1.0, 1.0, 1.0, 0.96 * k),
                        Color::rgba(0.06, 0.09, 0.16, 0.14 * k),
                        Color::hex(0x0F172A).with_alpha(k),
                    )
                } else {
                    (
                        Color::hex(0x070A10).with_alpha(0.97 * k),
                        Color::white(0.13 * k),
                        Color::hex(0xF8FAFC).with_alpha(k),
                    )
                };
                c.fill_rrect(tip, h / 2.0, bg);
                c.stroke_rrect(tip.inset(0.5, 0.5), (h - 1.0) / 2.0, rim, 1.0);
                c.text(tip_text, tip, &tip_st.color(fg));
            });
        }
        if let Some(p) = go {
            st.cmd(Command::SetPage(p));
        }
    }
}

/// Hình chữ nhật bao phủ cả `a` và `b`.
fn hull(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// Thanh trạng thái có hiển thị vòng pin của PC hay không.
fn has_pc_ring(st: &AppState) -> bool {
    st.power.has_battery && st.power.percent.is_some()
}

/// Các vòng thiết bị cần hiển thị trên thanh trạng thái, nếu có.
fn device_bar(st: &AppState) -> Option<DeviceBar> {
    let s = &st.settings.devices;
    if !(s.enabled && s.in_bar) {
        return None;
    }
    let (shown, rest) = st.devices.bar(&s.hidden, BAR_DEVICES);
    (!shown.is_empty()).then(|| device_ring_rects(device_rings_right(has_pc_ring(st)), TOP_Y, shown.len(), rest))
}

/// Các vòng thiết bị (spec thiết bị, 6.1) của `bar`, với gốc tại `at`;
/// nhấp vào sẽ mở trang Thiết bị nếu trang này đang bật.
fn draw_device_rings(ui: &mut Ui, st: &mut AppState, bar: &DeviceBar, at: Point) {
    let s = &st.settings.devices;
    let (shown, _) = st.devices.bar(&s.hidden, BAR_DEVICES);
    let threshold = s.low_threshold;
    let mut area: Option<Rect> = None;
    for (d, r) in shown.iter().zip(&bar.rings) {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        draw_device_ring(ui, d, r.center(), threshold);
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some((r, n)) = bar.more {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        let st_more = TextStyle::footnote().color(palette::TEXT_DIM).right().tabular();
        ui.c.text(&format!("+{n}"), r, &st_more);
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some(a) = area {
        if st.settings.pages.devices && ui.button(wid("hdr.devices"), a).clicked {
            st.cmd(Command::SetPage(PageKind::Devices));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_rings_stay_clear_of_the_left_margin() {
        let min = STATUS_LEFT_MARGIN;
        for right in [device_rings_right(true), device_rings_right(false)] {
            let bar = device_ring_rects(right, TOP_Y, 2, 3);
            assert_eq!(bar.rings.len(), 2);
            assert_eq!(bar.more.map(|m| m.1), Some(3));
            let left = bar.more.map(|m| m.0.x).unwrap_or(bar.rings[0].x);
            assert!(left >= min, "{left} < {min}");
            // Khi có nhiều thiết bị, "+N" gom các mục không đủ chỗ.
            let many = device_ring_rects(right, TOP_Y, 9, 0);
            let left = many.more.map(|m| m.0.x).unwrap_or(many.rings[0].x);
            assert!(left >= min, "{left}");
            assert_eq!(many.rings.len() + many.more.map(|m| m.1).unwrap_or(0), 9);
        }
    }

    #[test]
    fn device_rings_sit_left_of_pc_ring() {
        let bar = device_ring_rects(device_rings_right(true), TOP_Y, 2, 0);
        let last = bar.rings.last().unwrap();
        assert_eq!(last.right(), BATTERY_X - crate::activities::RING_D / 2.0 - DEVICE_RING_GAP);
        assert!(bar.more.is_none());
        // Khi PC không có pin, thiết bị cuối chiếm vị trí đó.
        let bar = device_ring_rects(device_rings_right(false), TOP_Y, 1, 0);
        assert_eq!(bar.rings[0].center().x, BATTERY_X);
    }

    #[test]
    fn the_status_bar_clears_the_video_thumbnail() {
        use notchneik_core::music_layout::{video_layout, VIDEO_TEXT_X};
        let art = video_layout(Rect::new(0.0, 0.0, 460.0, 156.0)).art;
        let more = device_ring_rects(device_rings_right(true), TOP_Y, 2, 3);
        let rings = device_ring_rects(device_rings_right(false), TOP_Y, 1, 0);
        for left in [
            status_left(true, None),
            status_left(true, Some(&more)),
            status_left(false, Some(&rings)),
        ] {
            // Phần ngoài cùng bên trái không bao giờ đè lên ảnh thu nhỏ (thẳng hàng
            // với tiêu đề nếu cần dịch chuyển, hoặc giữ nguyên nếu đã thoáng bên phải).
            let shift = video_shift(left);
            assert_eq!(left + shift, left.max(VIDEO_TEXT_X), "{left}");
            assert!(left + shift >= art.right() + 8.0);
            // Khi bật đủ mọi thứ, ngày và giờ (khoảng 120 dp ở định dạng 12 giờ)
            // vẫn nằm gọn trong chiều rộng notch.
            assert!(BATTERY_X + 17.0 + shift + 120.0 <= BASE_W - 20.0, "{shift}");
        }
        // Không có vòng thì ngày đã ở bên phải: không dịch chuyển.
        assert_eq!(video_shift(status_left(false, None)), 0.0);
    }

    #[test]
    fn dots_follow_the_body_width() {
        // Trang 460: như bình thường.
        assert_eq!(dots_x(460.0), 230.0);
        // Chế độ Lời bài hát 560: các chấm căn giữa.
        assert_eq!(dots_x(560.0), 280.0);
    }

    #[test]
    fn status_bar_moves_over_the_left_column_in_lyrics_mode() {
        use notchneik_core::geom::Rect;
        use notchneik_core::music_layout::{layout, LYRICS_SPLIT_X};
        assert_eq!(status_shift(460.0), 0.0);
        // Ở 560, thanh trạng thái (pin, ngày, giờ) nằm ở cột chữ:
        // không đè lên ảnh bìa và không vượt qua vạch chia.
        let s = status_shift(560.0);
        let l = layout(Rect::new(0.0, 0.0, 560.0, 156.0), true);
        let battery_left = BATTERY_X + s - crate::activities::RING_D / 2.0;
        assert!(
            battery_left >= l.art.right() + 8.0,
            "{battery_left} đè lên ảnh bìa ({})",
            l.art.right()
        );
        assert_eq!(battery_left, l.title.x, "thẳng hàng với tiêu đề");
        // Ngày và giờ chiếm khoảng 100 dp ("30/10/2026 16:05" ở cỡ 12 dp).
        let text_end = BATTERY_X + 17.0 + s + 100.0;
        assert!(text_end < LYRICS_SPLIT_X - 8.0, "{text_end}");
    }

    #[test]
    fn music_controls_stay_clear_of_the_tab_bar() {
        use crate::pages::PAGE_H;
        use notchneik_core::geom::Rect;
        use notchneik_core::music_layout::{layout, video_layout};
        for (w, lyrics) in [(460.0, false), (560.0, true)] {
            let body = Rect::new(0.0, 0.0, w, PAGE_H);
            let l = layout(body, lyrics);
            let zone = trigger_zone(body);
            for r in [l.prev, l.play, l.next, l.lyrics_btn, l.volume_btn] {
                let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
                assert!(apart, "{r:?} đè lên vùng dưới {zone:?} (lời bài hát: {lyrics})");
            }
        }
        let body = Rect::new(0.0, 0.0, 460.0, PAGE_H);
        let (v, zone) = (video_layout(body), trigger_zone(body));
        for r in [v.open_btn, v.lyrics_btn, v.prev, v.back, v.play, v.forward, v.next, v.volume_btn] {
            let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
            assert!(apart, "{r:?} đè lên vùng dưới {zone:?} (video)");
        }
    }

    #[test]
    fn every_page_has_its_tab_width() {
        let h = HeaderUi::default();
        assert_eq!(h.tab_w.len(), PageKind::COUNT);
        for p in PageKind::ALL {
            assert!(p.index() < h.tab_w.len(), "{p:?}");
        }
        assert!(PageKind::Recorder.index() < h.tab_w.len());
    }

    #[test]
    fn detached_tab_bar_sits_below_notch_within_canvas() {
        use crate::island::DETACHED_DOCK_ROOM;
        use crate::pages::{PAGE_H, PAGE_W};
        let body = Rect::new(0.0, 0.0, PAGE_W, PAGE_H);
        let widths = [
            ACTIVE_MAX_W,
            TAB_ICON_W,
            TAB_ICON_W,
            TAB_ICON_W,
            TAB_ICON_W,
            TAB_ICON_W,
            TAB_ICON_W,
            TAB_ICON_W,
        ];
        let bar = tab_bar_layout(dots_x(PAGE_W), TAB_BAR_Y, &widths);
        assert_eq!(bar.tabs.len(), PageKind::ALL.len());
        assert!((bar.dock.center().x - dots_x(PAGE_W)).abs() < 1e-3, "centred horizontally");
        assert!(bar.dock.y >= PAGE_H + 6.0, "detached below notch: {:?}", bar.dock);
        assert!(
            bar.dock.bottom() + 25.0 <= PAGE_H + DETACHED_DOCK_ROOM,
            "dock and hover tooltip fit inside canvas: {:?}",
            bar.dock
        );
        assert!(
            bar.dock.x >= 20.0 && bar.dock.right() <= PAGE_W - 20.0,
            "fits within PAGE_W: {:?}",
            bar.dock
        );
        let bridge = dock_hover_zone(body, bar.dock, bar.pin, Some(bar.rec));
        assert!(bridge.y < PAGE_H && bridge.bottom() >= bar.dock.bottom());
        assert!(bridge.x <= bar.rec.x && bridge.right() >= bar.dock.right());
        assert!(bar.rec.right() <= bar.dock.x - PIN_GAP + 1e-3);
        assert!((bar.rec.w - bar.rec.h).abs() < 1e-3);
        assert!(bar.rec.x >= 10.0, "rec fits within PAGE_W: {:?}", bar.rec);
        assert!(bar.pin.x >= bar.dock.right() + PIN_GAP - 1e-3);
        assert!((bar.pin.w - bar.pin.h).abs() < 1e-3);
        assert!(bar.pin.right() <= PAGE_W - 10.0, "pin fits within PAGE_W: {:?}", bar.pin);
        assert!(bridge.right() >= bar.pin.right());
        assert!(bar.divider_x > bar.tabs.last().unwrap().right());
        assert!(bar.gear.x > bar.divider_x);
        assert!(bar.gear.right() <= bar.dock.right() - DOCK_PAD_X + 1e-3);
        let small = tab_bar_layout(dots_x(PAGE_W), TAB_BAR_Y, &[ACTIVE_MIN_W, TAB_ICON_W, TAB_ICON_W]);
        assert_eq!(small.tabs.len(), 3);
        assert!(small.gear.x > small.divider_x);
    }

    #[test]
    fn every_page_has_an_icon() {
        let icons: Vec<Icon> = PageKind::ALL.iter().map(|p| page_icon(*p)).collect();
        for (i, a) in icons.iter().enumerate() {
            assert!(!icons[..i].contains(a), "icon {a:?} used twice");
        }
    }
}
