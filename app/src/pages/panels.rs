//! Bảng điều khiển nhanh (Quick Control Panels) trượt mở trực tiếp trên thanh Notch:
//! - **Âm thanh (`PanelKind::Sound`)**: thẻ Đầu ra (loa/tai nghe + âm lượng tổng),
//!   thẻ Đầu vào (micro + âm lượng thu) và thẻ Bộ trộn âm lượng từng ứng dụng.
//! - **Mạng & Tác vụ (`PanelKind::Network`)**: 5 nút bật/tắt nhanh (Wi-Fi, Bluetooth,
//!   Ánh sáng đêm, Chế độ tối, Máy bay), Chế độ nguồn và thẻ danh sách Wi-Fi / Bluetooth.

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::platform::shell::SettingsUri;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui};
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::panels::{
    wipe, AudioEndpoint, AudioGear, BtDevice, NetworkSnapshot, PanelAction, PanelKind, PowerMode, RadioState, Secret, SoundSnapshot,
    WifiJoinWay, WifiNetwork,
};

pub const PANEL_W: f32 = 480.0;

const SIDE: f32 = 18.0;
const TOP_H: f32 = 44.0;
const FOOT_H: f32 = 38.0;
const CARD_R: f32 = 12.0;
const CARD_PAD_X: f32 = 12.0;
const CARD_GAP: f32 = 8.0;
const ROW_H: f32 = 30.0;
const EP_HEAD_H: f32 = 24.0;
const EP_ITEM_H: f32 = 26.0;
const SLIDER_ROW_H: f32 = 28.0;
const MAX_APPS: usize = 4;
const MAX_ENDPOINTS: usize = 4;
const MAX_NET_ROWS: usize = 4;

const TAB_SOUND: Text = Text::new("Sound", "Âm thanh");
const TAB_NET: Text = Text::new("Network & Toggles", "Mạng & Tác vụ");
const SOUND_SETTINGS: Text = Text::new("Sound settings", "Cài đặt âm thanh");
const WIFI_SETTINGS: Text = Text::new("Wi-Fi settings", "Cài đặt Wi-Fi");
const BT_SETTINGS: Text = Text::new("Bluetooth settings", "Cài đặt Bluetooth");
const OUTPUT_LABEL: Text = Text::new("Output", "Đầu ra");
const INPUT_LABEL: Text = Text::new("Input", "Đầu vào");
const APP_MIXER_TITLE: Text = Text::new("App volume mixer", "Âm lượng từng ứng dụng");
const NO_ACTIVE_APPS: Text = Text::new("No apps playing audio right now", "Chưa có ứng dụng nào đang phát âm thanh");
const LOADING: Text = Text::new("Reading system state…", "Đang đọc trạng thái hệ thống…");
const SWITCH_HINT: Text = Text::new("Click device to switch", "Nhấn tên thiết bị để chuyển");

const TILE_WIFI: Text = Text::new("Wi-Fi", "Wi-Fi");
const TILE_BT: Text = Text::new("Bluetooth", "Bluetooth");
const TILE_NIGHT: Text = Text::new("Night light", "Ánh sáng đêm");
const TILE_DARK: Text = Text::new("Dark mode", "Chế độ tối");
const TILE_PLANE: Text = Text::new("Airplane", "Máy bay");

const MODE_SAVER: Text = Text::new("Battery saver", "Tiết kiệm");
const MODE_BALANCED: Text = Text::new("Balanced", "Cân bằng");
const MODE_FAST: Text = Text::new("Best performance", "Hiệu năng");

const SUB_WIFI_LIST: Text = Text::new("Wi-Fi networks", "Mạng Wi-Fi");
const SUB_BT_LIST: Text = Text::new("Bluetooth devices", "Thiết bị Bluetooth");
const WIFI_OFF_TEXT: Text = Text::new("Wi-Fi is turned off", "Wi-Fi đang tắt");
const BT_OFF_TEXT: Text = Text::new("Bluetooth is turned off", "Bluetooth đang tắt");
const LOCATION_DENIED: Text = Text::new(
    "Turn on Location permission in Windows to list Wi-Fi networks",
    "Cần bật quyền Vị trí trong Windows để xem danh sách Wi-Fi",
);
const SCANNING: Text = Text::new("Scanning…", "Đang quét…");
const NO_WIFI_FOUND: Text = Text::new("No Wi-Fi networks in range", "Không tìm thấy mạng Wi-Fi xung quanh");
const NO_BT_FOUND: Text = Text::new("No paired Bluetooth devices", "Chưa có thiết bị Bluetooth ghép đôi");
const CONNECTED_TEXT: Text = Text::new("Connected", "Đã kết nối");
const SAVED_TEXT: Text = Text::new("Saved", "Đã lưu");
const PAIRED_TEXT: Text = Text::new("Paired", "Đã ghép đôi");
const CONNECT_BTN: Text = Text::new("Connect", "Kết nối");
const DISCONNECT_BTN: Text = Text::new("Disconnect", "Ngắt");
const CANCEL_BTN: Text = Text::new("Cancel", "Hủy");
const PW_PLACEHOLDER: Text = Text::new("Enter Wi-Fi password (8+ chars)…", "Nhập mật khẩu Wi-Fi (từ 8 ký tự)…");
const PW_FAILED: Text = Text::new("Could not connect with that password", "Không thể kết nối với mật khẩu vừa nhập");

const APP_COLORS: [Color; 5] = [
    palette::AURORA_SKY,
    palette::AURORA_CYAN,
    palette::AURORA_VIOLET,
    palette::BREAK,
    palette::ORANGE,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointPicker {
    Output,
    Input,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetSubTab {
    #[default]
    Wifi,
    Bluetooth,
}

/// Trạng thái giao diện tạm thời của Quick Control Panels.
#[derive(Debug, Default)]
pub struct PanelsUi {
    pub picker: Option<EndpointPicker>,
    pub app_scroll: usize,
    pub net_tab: NetSubTab,
    pub net_scroll: usize,
    pub typing_ssid: Option<String>,
    pub secret: Secret,
    pub reveal_pw: bool,
}

impl PanelsUi {
    pub fn clear_secret(&mut self) {
        wipe(self.secret.typing());
        self.typing_ssid = None;
        self.reveal_pw = false;
    }

    pub fn reset_on_close(&mut self) {
        self.clear_secret();
        self.picker = None;
    }
}

/// Tính chiều cao động (dp) của Notch cho Panel `kind`.
pub fn height(kind: PanelKind, st: &AppState) -> f32 {
    let body_h = match kind {
        PanelKind::Sound => sound_body_h(st.panels.sound.as_ref(), &st.ui.panels),
        PanelKind::Network => network_body_h(st.panels.network.as_ref(), &st.ui.panels),
    };
    (TOP_H + body_h + FOOT_H + 8.0).clamp(240.0, st.planner_size.1)
}

fn device_card_h(count: usize, expanded: bool) -> f32 {
    let extra = if expanded && count > 1 {
        4.0 + (count.min(MAX_ENDPOINTS) - 1) as f32 * EP_ITEM_H
    } else {
        0.0
    };
    6.0 + EP_HEAD_H + extra + 2.0 + SLIDER_ROW_H + 6.0
}

fn sound_body_h(snap: Option<&SoundSnapshot>, ui_st: &PanelsUi) -> f32 {
    let Some(s) = snap else {
        return 66.0 + 48.0;
    };
    let out_exp = ui_st.picker == Some(EndpointPicker::Output);
    let mut h = device_card_h(s.outputs.len(), out_exp);
    if s.mic.is_some() {
        let in_exp = ui_st.picker == Some(EndpointPicker::Input);
        h += CARD_GAP + device_card_h(s.inputs.len(), in_exp);
    }
    if ui_st.picker.is_none() {
        let rows = s.apps.len().clamp(1, MAX_APPS);
        h += CARD_GAP + 34.0 + rows as f32 * ROW_H + 6.0;
    }
    h
}

fn network_body_h(snap: Option<&NetworkSnapshot>, ui_st: &PanelsUi) -> f32 {
    let tiles_h = 52.0;
    let power_h = if snap.is_some_and(|n| n.power_mode.is_some()) {
        CARD_GAP + 30.0
    } else {
        0.0
    };
    let list_inner = if ui_st.typing_ssid.is_some() {
        86.0
    } else {
        MAX_NET_ROWS as f32 * ROW_H
    };
    let list_card_h = 38.0 + list_inner + 8.0;
    tiles_h + power_h + CARD_GAP + list_card_h
}

fn draw_glass_card(ui: &mut Ui, r: Rect, tint: Option<Color>) {
    let fill = match tint {
        Some(c) => Color::lerp(Color::white(0.05), c.with_alpha(0.08), 0.35),
        None => Color::white(0.048),
    };
    ui.c.fill_rrect(r, CARD_R, fill);
    ui.c.stroke_rrect(r.inset(0.5, 0.5), CARD_R - 0.5, Color::white(0.095), 1.0);
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect, kind: PanelKind) {
    // Quầng sáng nền Aurora nhẹ, cân đối theo trục giữa.
    ui.c.push_rrect_mask(body, 32.0);
    let (glow_a, glow_b) = match kind {
        PanelKind::Sound => (palette::AURORA_SKY, palette::AURORA_VIOLET),
        PanelKind::Network => (palette::AURORA_CYAN, palette::AURORA_SKY),
    };
    ui.c.fill_circle_glow(Point::new(body.x + 110.0, body.y + 34.0), 180.0, glow_a.with_alpha(0.075));
    ui.c.fill_circle_glow(
        Point::new(body.right() - 100.0, body.bottom() - 40.0),
        170.0,
        glow_b.with_alpha(0.055),
    );
    ui.c.pop_shape_mask();

    draw_top_bar(ui, st, body, kind);

    let area = Rect::new(
        body.x + SIDE,
        body.y + TOP_H,
        body.w - 2.0 * SIDE,
        (body.h - TOP_H - FOOT_H - 6.0).max(80.0),
    );
    match kind {
        PanelKind::Sound => draw_sound(ui, st, area),
        PanelKind::Network => draw_network(ui, st, area),
    }

    draw_footer(ui, st, body, kind);
}

fn draw_top_bar(ui: &mut Ui, st: &mut AppState, body: Rect, kind: PanelKind) {
    let cy = body.y + TOP_H * 0.5;

    // Viên thuốc chuyển nhanh giữa 2 Panel căn chính giữa.
    let seg_w = 264.0;
    let seg_h = 28.0;
    let seg = Rect::from_center(Point::new(body.center().x, cy), seg_w, seg_h);
    ui.c.fill_rrect(seg, seg_h / 2.0, Color::white(0.06));
    ui.c.stroke_rrect(seg.inset(0.5, 0.5), seg_h / 2.0 - 0.5, Color::white(0.11), 1.0);

    let half = seg_w / 2.0;
    for (idx, (k, icon, label, accent)) in [
        (PanelKind::Sound, Icon::Volume, &TAB_SOUND, palette::AURORA_SKY),
        (PanelKind::Network, Icon::Wifi, &TAB_NET, palette::AURORA_CYAN),
    ]
    .into_iter()
    .enumerate()
    {
        let cell = Rect::new(seg.x + idx as f32 * half, seg.y, half, seg.h);
        let active = k == kind;
        let resp = ui.interact(wid_n("qpanel.tab", idx as u64), cell, CursorKind::Hand);
        if active {
            let hi = cell.inset(2.0, 2.0);
            ui.c.fill_rrect(hi, (seg_h - 4.0) / 2.0, accent.with_alpha(0.22));
            ui.c.stroke_rrect(hi, (seg_h - 4.0) / 2.0, accent.with_alpha(0.45), 1.0);
        } else if resp.hovered {
            ui.c.fill_rrect(cell.inset(2.0, 2.0), (seg_h - 4.0) / 2.0, Color::white(0.08));
        }
        let col = if active {
            accent
        } else if resp.hovered {
            palette::TEXT
        } else {
            palette::TEXT_DIM
        };
        let txt_st = TextStyle::new(11.5).weight(Weight::Semibold).color(col);
        let tw = ui.c.measure(label, &txt_st, cell.w - 24.0).0;
        let total = 13.0 + 5.0 + tw;
        let x0 = cell.x + (cell.w - total) / 2.0;
        ui.c.icon(icon, Rect::new(x0, cell.center().y - 6.5, 13.0, 13.0), col);
        ui.c.text(label, Rect::new(x0 + 18.0, cell.y, tw + 4.0, cell.h), &txt_st);
        if resp.clicked && !active {
            st.cmd(Command::OpenPanel(k));
        }
    }

    // Một nút đóng gọn gàng ở góc phải (tránh lặp nút `<` và `×`).
    let close_r = Rect::from_center(Point::new(body.right() - SIDE - 12.0, cy), 24.0, 24.0);
    if ui
        .icon_button(wid("qpanel.close"), close_r, Icon::Close, palette::TEXT_DIM, 12.5)
        .clicked
    {
        st.cmd(Command::ClosePanel);
    }
}

fn draw_footer(ui: &mut Ui, st: &mut AppState, body: Rect, kind: PanelKind) {
    let y = body.bottom() - FOOT_H;
    let cy = y + FOOT_H * 0.5;
    ui.c.line(
        Point::new(body.x + SIDE, y + 1.0),
        Point::new(body.right() - SIDE, y + 1.0),
        Color::white(0.07),
        1.0,
    );

    let (label, uri): (&str, SettingsUri) = match kind {
        PanelKind::Sound => (&SOUND_SETTINGS, SettingsUri::Sound),
        PanelKind::Network => match st.ui.panels.net_tab {
            NetSubTab::Wifi => (&WIFI_SETTINGS, SettingsUri::Wifi),
            NetSubTab::Bluetooth => (&BT_SETTINGS, SettingsUri::Bluetooth),
        },
    };
    let pw = ui.pill_width(label, true, true);
    let pill_r = Rect::new(body.right() - SIDE - pw, cy - 12.0, pw, 24.0);
    if ui
        .pill(wid("qpanel.winset"), pill_r, label, Some(Icon::Open), PillStyle::Utility)
        .clicked
    {
        st.cmd(Command::OpenSettingsUri(uri));
    }

    // Gợi ý nhỏ bên trái khi có thể chuyển nhanh thiết bị đầu ra/đầu vào.
    if kind == PanelKind::Sound {
        if let Some(s) = st.panels.sound.as_ref() {
            if s.outputs.len() > 1 || s.inputs.len() > 1 {
                ui.c.text(
                    &SWITCH_HINT,
                    Rect::new(body.x + SIDE + 2.0, cy - 8.0, (pill_r.x - body.x - SIDE - 10.0).max(40.0), 16.0),
                    &TextStyle::new(10.5).color(palette::TEXT_FAINT),
                );
            }
        }
    }
}

fn draw_slider(ui: &mut Ui, id: u64, r: Rect, level: f32, color: Color) -> Option<f32> {
    let pct_w = 36.0;
    let bar = Rect::new(r.x, r.center().y - 3.0, (r.w - pct_w - 10.0).max(40.0), 6.0);
    let scrub = ui.progress_bar(id, bar, level, color, true);
    let shown = scrub.held.or(scrub.released).unwrap_or(level).clamp(0.0, 1.0);
    let pct = notchneik_core::i18n::percent((shown * 100.0).round() as u8);
    ui.c.text(
        &pct,
        Rect::new(r.right() - pct_w, r.y, pct_w, r.h),
        &TextStyle::new(11.5)
            .weight(Weight::Medium)
            .color(palette::TEXT_DIM)
            .tabular()
            .right(),
    );
    scrub.held.or(scrub.released).filter(|v| (*v - level).abs() > 0.004)
}

fn gear_icon(g: AudioGear) -> Icon {
    match g {
        AudioGear::Speaker => Icon::Volume,
        AudioGear::Headphones => Icon::Headphones,
        AudioGear::Screen => Icon::Monitor,
        AudioGear::Mic => Icon::Mic,
    }
}

// ------------------------------------------------------------------ Sound Panel

fn draw_sound(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let v = st.volume;
    let muted = v.muted || v.level <= 0.001;
    let vol_icon = if muted {
        Icon::VolumeMute
    } else if v.level < 0.5 {
        Icon::VolumeLow
    } else {
        Icon::Volume
    };
    let snap = st.panels.sound.clone();

    // 1. Thẻ Đầu ra (Loa / Tai nghe + thanh âm lượng tổng).
    let out_list = snap.as_ref().map(|s| s.outputs.as_slice()).unwrap_or(&[]);
    let out_exp = st.ui.panels.picker == Some(EndpointPicker::Output);
    let out_card_h = device_card_h(out_list.len(), out_exp);
    let mut y = area.y;
    let out_card = Rect::new(area.x, y, area.w, out_card_h);
    draw_glass_card(ui, out_card, Some(palette::AURORA_SKY));

    let inner_x = out_card.x + CARD_PAD_X;
    let inner_w = out_card.w - 2.0 * CARD_PAD_X;
    let ep_end_y = draw_device_card_header(
        ui,
        st,
        out_list,
        EndpointPicker::Output,
        Rect::new(inner_x, out_card.y + 6.0, inner_w, out_card_h),
        palette::AURORA_SKY,
        &OUTPUT_LABEL,
        Icon::Volume,
    );
    let slider_y = ep_end_y + 2.0;
    let mute_btn = Rect::from_center(Point::new(inner_x + 12.0, slider_y + SLIDER_ROW_H * 0.5), 24.0, 24.0);
    let mute_col = if v.muted { palette::RED } else { palette::AURORA_SKY };
    if ui.icon_button(wid("qsound.mute"), mute_btn, vol_icon, mute_col, 15.0).clicked && v.known {
        st.cmd(Command::SetMute(!v.muted));
    }
    let bar_r = Rect::new(inner_x + 32.0, slider_y, inner_w - 32.0, SLIDER_ROW_H);
    let vol_col = if v.muted { Color::white(0.32) } else { palette::AURORA_SKY };
    if let Some(level) = draw_slider(ui, wid("qsound.master"), bar_r, v.level, vol_col).filter(|_| v.known) {
        st.cmd(Command::SetVolume(level));
    }
    y = out_card.bottom() + CARD_GAP;

    let Some(snap) = snap else {
        ui.c.text(
            &LOADING,
            Rect::new(area.x, y + 8.0, area.w, 24.0),
            &TextStyle::new(11.5).color(palette::TEXT_DIM).center(),
        );
        return;
    };

    // 2. Thẻ Đầu vào / Micro (cùng ngôn ngữ thiết kế, dùng Aurora Violet dịu mắt thay vì đỏ báo lỗi).
    if let Some(mic) = snap.mic {
        let in_exp = st.ui.panels.picker == Some(EndpointPicker::Input);
        let in_card_h = device_card_h(snap.inputs.len(), in_exp);
        let in_card = Rect::new(area.x, y, area.w, in_card_h);
        draw_glass_card(ui, in_card, Some(palette::AURORA_VIOLET));

        let ep_end_y = draw_device_card_header(
            ui,
            st,
            &snap.inputs,
            EndpointPicker::Input,
            Rect::new(inner_x, in_card.y + 6.0, inner_w, in_card_h),
            palette::AURORA_VIOLET,
            &INPUT_LABEL,
            Icon::Mic,
        );
        let slider_y = ep_end_y + 2.0;
        let mic_btn = Rect::from_center(Point::new(inner_x + 12.0, slider_y + SLIDER_ROW_H * 0.5), 24.0, 24.0);
        let (m_icon, m_ink) = if mic.muted {
            (Icon::MicOff, palette::RED)
        } else {
            (Icon::Mic, palette::AURORA_VIOLET)
        };
        if ui.icon_button(wid("qsound.mic.mute"), mic_btn, m_icon, m_ink, 15.0).clicked {
            st.cmd(Command::Panel(PanelAction::SetMicMute(!mic.muted)));
        }
        let mic_bar = Rect::new(inner_x + 32.0, slider_y, inner_w - 32.0, SLIDER_ROW_H);
        let mic_col = if mic.muted { Color::white(0.32) } else { palette::AURORA_VIOLET };
        if let Some(level) = draw_slider(ui, wid("qsound.mic.level"), mic_bar, mic.level, mic_col) {
            st.cmd(Command::Panel(PanelAction::SetMicLevel(level)));
        }
        y = in_card.bottom() + CARD_GAP;
    }

    if st.ui.panels.picker.is_some() {
        return;
    }

    // 3. Thẻ Bộ trộn âm lượng từng ứng dụng.
    let vis_rows = snap.apps.len().clamp(1, MAX_APPS);
    let apps_card_h = 34.0 + vis_rows as f32 * ROW_H + 6.0;
    let apps_card = Rect::new(area.x, y, area.w, apps_card_h);
    draw_glass_card(ui, apps_card, None);

    let head_r = Rect::new(inner_x, apps_card.y + 7.0, inner_w, 18.0);
    ui.c.text(
        &APP_MIXER_TITLE,
        head_r,
        &TextStyle::new(10.5).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );
    if !snap.apps.is_empty() {
        let cnt = snap.apps.len().to_string();
        let pill_w = (cnt.len() as f32 * 7.0 + 12.0).max(20.0);
        let pill_r = Rect::new(head_r.right() - pill_w, head_r.center().y - 8.0, pill_w, 16.0);
        ui.c.fill_rrect(pill_r, 8.0, Color::white(0.08));
        ui.c.text(
            &cnt,
            pill_r,
            &TextStyle::new(10.0).weight(Weight::Semibold).color(palette::TEXT_DIM).center(),
        );
    }
    let div_y = apps_card.y + 30.0;
    ui.c.line(
        Point::new(inner_x, div_y),
        Point::new(inner_x + inner_w, div_y),
        Color::white(0.065),
        1.0,
    );

    let list_y = div_y + 4.0;
    if snap.apps.is_empty() {
        ui.c.text(
            &NO_ACTIVE_APPS,
            Rect::new(inner_x, list_y, inner_w, ROW_H),
            &TextStyle::new(11.5).color(palette::TEXT_FAINT).center(),
        );
        return;
    }

    let list_r = Rect::new(inner_x, list_y, inner_w, vis_rows as f32 * ROW_H);
    let max_scroll = snap.apps.len().saturating_sub(MAX_APPS);
    let wheel = ui.wheel_in(list_r);
    if wheel < 0.0 {
        st.ui.panels.app_scroll = (st.ui.panels.app_scroll + 1).min(max_scroll);
    } else if wheel > 0.0 {
        st.ui.panels.app_scroll = st.ui.panels.app_scroll.saturating_sub(1);
    }
    st.ui.panels.app_scroll = st.ui.panels.app_scroll.min(max_scroll);

    for (vis_idx, (idx, app)) in snap
        .apps
        .iter()
        .enumerate()
        .skip(st.ui.panels.app_scroll)
        .take(MAX_APPS)
        .enumerate()
    {
        let row_r = Rect::new(inner_x, list_y + vis_idx as f32 * ROW_H, inner_w, ROW_H);
        let col = APP_COLORS[idx % APP_COLORS.len()];
        let btn_r = Rect::from_center(Point::new(row_r.x + 12.0, row_r.center().y), 22.0, 22.0);
        let (ico, ink) = if app.muted {
            (Icon::VolumeMute, palette::RED)
        } else {
            (Icon::Volume, col)
        };
        if ui
            .icon_button(wid_n("qsound.app.mute", wid(&app.name)), btn_r, ico, ink, 13.5)
            .clicked
        {
            st.cmd(Command::Panel(PanelAction::SetAppMute(app.name.clone(), !app.muted)));
        }
        let name_r = Rect::new(row_r.x + 32.0, row_r.y, 122.0, ROW_H);
        let name_col = if app.muted { palette::TEXT_DIM } else { palette::TEXT };
        ui.c.text(&app.name, name_r, &TextStyle::new(12.0).weight(Weight::Medium).color(name_col));
        let slider_r = Rect::new(name_r.right() + 8.0, row_r.y, row_r.right() - name_r.right() - 8.0, ROW_H);
        let shown_lv = if app.muted { 0.0 } else { app.level };
        let bar_col = if app.muted { Color::white(0.30) } else { col };
        if let Some(lv) = draw_slider(ui, wid_n("qsound.app.vol", wid(&app.name)), slider_r, shown_lv, bar_col) {
            st.cmd(Command::Panel(PanelAction::SetAppVolume(app.name.clone(), lv)));
        }
    }
}

/// Vẽ phần đầu của thẻ Đầu ra / Đầu vào: nhãn ngắn + tên thiết bị hiện tại + danh sách xổ xuống khi mở.
#[allow(clippy::too_many_arguments)]
fn draw_device_card_header(
    ui: &mut Ui,
    st: &mut AppState,
    list: &[AudioEndpoint],
    which: EndpointPicker,
    avail: Rect,
    accent: Color,
    label: &str,
    fallback_icon: Icon,
) -> f32 {
    let head_r = Rect::new(avail.x, avail.y, avail.w, EP_HEAD_H);
    let can_click = list.len() > 1;
    let expanded = st.ui.panels.picker == Some(which) && can_click;

    if list.is_empty() {
        ui.c.icon(
            fallback_icon,
            Rect::from_center(Point::new(head_r.x + 12.0, head_r.center().y), 13.0, 13.0),
            palette::TEXT_DIM,
        );
        ui.c.text(
            label,
            Rect::new(head_r.x + 32.0, head_r.y, head_r.w - 32.0, EP_HEAD_H),
            &TextStyle::new(11.5).weight(Weight::Semibold).color(palette::TEXT_DIM),
        );
        return head_r.bottom();
    }

    let cur = list.iter().find(|e| e.current).unwrap_or(&list[0]);
    let head_id = wid(match which {
        EndpointPicker::Output => "qsound.out.head",
        EndpointPicker::Input => "qsound.in.head",
    });
    let resp = if can_click {
        ui.interact(head_id, head_r, CursorKind::Hand)
    } else {
        Default::default()
    };
    if resp.hovered || expanded {
        ui.c.fill_rrect(head_r, 7.0, Color::white(if expanded { 0.08 } else { 0.06 }));
    }

    // Nhãn vai trò gọn (Đầu ra / Đầu vào) dạng pill mờ bên trái.
    let tag_st = TextStyle::new(10.0).weight(Weight::Semibold).color(accent);
    let tag_w = (ui.c.measure(label, &tag_st, 72.0).0 + 12.0).max(46.0);
    let tag_r = Rect::new(head_r.x, head_r.center().y - 9.0, tag_w, 18.0);
    ui.c.fill_rrect(tag_r, 6.0, accent.with_alpha(0.15));
    ui.c.text(label, tag_r, &tag_st.center());

    let (what, card_name) = cur.split_name();
    let display = if card_name.is_empty() {
        what.to_string()
    } else {
        format!("{what} · {card_name}")
    };
    let chev_w = if can_click { 22.0 } else { 4.0 };
    let name_x = tag_r.right() + 8.0;
    ui.c.text(
        &display,
        Rect::new(name_x, head_r.y, (head_r.right() - name_x - chev_w).max(40.0), EP_HEAD_H),
        &TextStyle::new(11.5).weight(Weight::Semibold).color(palette::TEXT),
    );
    if can_click {
        let chev = if expanded { Icon::ChevronUp } else { Icon::ChevronDown };
        ui.c.icon(
            chev,
            Rect::from_center(Point::new(head_r.right() - 10.0, head_r.center().y), 12.5, 12.5),
            if resp.hovered { palette::TEXT } else { palette::TEXT_DIM },
        );
    }
    if resp.clicked {
        st.ui.panels.picker = if expanded { None } else { Some(which) };
    }

    let mut y = head_r.bottom();
    if expanded {
        y += 3.0;
        ui.c.line(Point::new(avail.x, y), Point::new(avail.right(), y), Color::white(0.07), 1.0);
        y += 1.0;
        for ep in list.iter().filter(|e| !e.current).take(MAX_ENDPOINTS.saturating_sub(1)) {
            let row_r = Rect::new(avail.x, y, avail.w, EP_ITEM_H);
            let id = wid_n(
                match which {
                    EndpointPicker::Output => "qsound.out.opt",
                    EndpointPicker::Input => "qsound.in.opt",
                },
                wid(&ep.id),
            );
            let opt = ui.interact(id, row_r, CursorKind::Hand);
            if opt.hovered {
                ui.c.fill_rrect(row_r.inset(0.0, 1.0), 6.0, Color::white(0.08));
            }
            ui.c.icon(
                gear_icon(ep.gear),
                Rect::from_center(Point::new(row_r.x + 12.0, row_r.center().y), 13.0, 13.0),
                if opt.hovered { accent } else { palette::TEXT_DIM },
            );
            let (w, c) = ep.split_name();
            let text = if c.is_empty() { w.to_string() } else { format!("{w} · {c}") };
            ui.c.text(
                &text,
                Rect::new(row_r.x + 30.0, row_r.y, (row_r.w - 34.0).max(40.0), EP_ITEM_H),
                &TextStyle::new(11.5).color(if opt.hovered { palette::TEXT } else { palette::TEXT_DIM }),
            );
            if opt.clicked {
                st.ui.panels.picker = None;
                let act = match which {
                    EndpointPicker::Output => PanelAction::SetOutput(ep.id.clone()),
                    EndpointPicker::Input => PanelAction::SetInput(ep.id.clone()),
                };
                st.cmd(Command::Panel(act));
            }
            y += EP_ITEM_H;
        }
    }
    y
}

// ------------------------------------------------------------------ Network & Quick Toggles Panel

fn draw_network(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let snap = st.panels.network.clone().unwrap_or_default();
    let mut y = area.y;

    // 1. Hàng 5 ô Quick Toggles: Wi-Fi, Bluetooth, Night Light, Dark Mode, Airplane.
    let tile_h = 52.0;
    let gap = 6.0;
    let wifi_on = snap.wifi == Some(RadioState::On);
    let bt_on = snap.bluetooth == Some(RadioState::On);
    let night_on = snap.night_light == Some(true);
    let dark_on = snap.dark_mode;
    let plane_on = snap.airplane() == Some(true);

    type QuickTile<'a> = (Icon, &'a str, bool, bool, Color, Option<PanelAction>);
    let tiles: [QuickTile<'_>; 5] = [
        (
            if wifi_on { Icon::Wifi } else { Icon::WifiOff },
            &TILE_WIFI,
            wifi_on,
            snap.wifi.is_some_and(|r| r != RadioState::Locked),
            palette::AURORA_SKY,
            Some(PanelAction::SetWifi(!wifi_on)),
        ),
        (
            Icon::Bluetooth,
            &TILE_BT,
            bt_on,
            snap.bluetooth.is_some_and(|r| r != RadioState::Locked),
            palette::AURORA_VIOLET,
            Some(PanelAction::SetBluetooth(!bt_on)),
        ),
        (
            Icon::Sunset,
            &TILE_NIGHT,
            night_on,
            true,
            palette::ORANGE,
            Some(PanelAction::SetNightLight(!night_on)),
        ),
        (
            Icon::Contrast,
            &TILE_DARK,
            dark_on,
            true,
            palette::AURORA_INDIGO,
            Some(PanelAction::SetDarkMode(!dark_on)),
        ),
        (
            Icon::Plane,
            &TILE_PLANE,
            plane_on,
            snap.airplane().is_some(),
            palette::AURORA_CYAN,
            Some(PanelAction::SetAirplane(!plane_on)),
        ),
    ];

    let tile_w = (area.w - gap * (tiles.len() as f32 - 1.0)) / tiles.len() as f32;
    for (i, (icon, label, lit, enabled, col, act)) in tiles.into_iter().enumerate() {
        let tr = Rect::new(area.x + i as f32 * (tile_w + gap), y, tile_w, tile_h);
        let resp = if enabled {
            ui.interact(wid_n("qnet.tile", i as u64), tr, CursorKind::Hand)
        } else {
            Default::default()
        };
        let (bg, rim, ico_col, txt_col) = if !enabled {
            (Color::white(0.035), Color::white(0.06), palette::DISABLED, palette::DISABLED)
        } else if lit {
            (
                col.with_alpha(if resp.hovered { 0.28 } else { 0.20 }),
                col.with_alpha(0.48),
                col,
                palette::TEXT,
            )
        } else {
            (
                Color::white(if resp.hovered { 0.10 } else { 0.055 }),
                Color::white(if resp.hovered { 0.16 } else { 0.095 }),
                palette::TEXT_DIM,
                palette::TEXT_DIM,
            )
        };
        ui.c.fill_rrect(tr, CARD_R, bg);
        ui.c.stroke_rrect(tr.inset(0.5, 0.5), CARD_R - 0.5, rim, 1.0);
        ui.c.icon(icon, Rect::from_center(Point::new(tr.center().x, tr.y + 18.0), 16.0, 16.0), ico_col);
        ui.c.text(
            label,
            Rect::new(tr.x + 2.0, tr.y + 31.0, tr.w - 4.0, 16.0),
            &TextStyle::new(10.0).weight(Weight::Semibold).color(txt_col).center(),
        );
        if resp.clicked {
            if i == 0 {
                st.ui.panels.net_tab = NetSubTab::Wifi;
            } else if i == 1 {
                st.ui.panels.net_tab = NetSubTab::Bluetooth;
            }
            if let Some(a) = act {
                st.cmd(Command::Panel(a));
            }
        }
    }
    y += tile_h + CARD_GAP;

    // 2. Thanh chọn Chế độ nguồn (Power Mode).
    if let Some(cur_mode) = snap.power_mode {
        let pm_r = Rect::new(area.x, y, area.w, 30.0);
        ui.c.fill_rrect(pm_r, 10.0, Color::white(0.05));
        ui.c.stroke_rrect(pm_r.inset(0.5, 0.5), 9.5, Color::white(0.095), 1.0);
        let cw = pm_r.w / 3.0;
        for (i, (m, ico, lbl, col)) in [
            (PowerMode::Saver, Icon::Leaf, &MODE_SAVER, palette::GREEN),
            (PowerMode::Balanced, Icon::Scales, &MODE_BALANCED, palette::AURORA_SKY),
            (PowerMode::Fast, Icon::Bolt, &MODE_FAST, palette::ORANGE),
        ]
        .into_iter()
        .enumerate()
        {
            let cell = Rect::new(pm_r.x + i as f32 * cw, pm_r.y, cw, pm_r.h);
            let active = m == cur_mode;
            let resp = ui.interact(wid_n("qnet.pmode", i as u64), cell, CursorKind::Hand);
            if active {
                let hi = cell.inset(2.0, 2.0);
                ui.c.fill_rrect(hi, 8.0, col.with_alpha(0.22));
                ui.c.stroke_rrect(hi, 8.0, col.with_alpha(0.45), 1.0);
            } else if resp.hovered {
                ui.c.fill_rrect(cell.inset(2.0, 2.0), 8.0, Color::white(0.07));
            }
            let fg = if active {
                col
            } else if resp.hovered {
                palette::TEXT
            } else {
                palette::TEXT_DIM
            };
            let st_lbl = TextStyle::new(10.5).weight(Weight::Semibold).color(fg);
            let tw = ui.c.measure(lbl, &st_lbl, cell.w - 22.0).0;
            let x0 = cell.x + (cell.w - (12.0 + 5.0 + tw)) / 2.0;
            ui.c.icon(ico, Rect::new(x0, cell.center().y - 6.0, 12.0, 12.0), fg);
            ui.c.text(lbl, Rect::new(x0 + 17.0, cell.y, tw + 4.0, cell.h), &st_lbl);
            if resp.clicked && !active {
                st.cmd(Command::Panel(PanelAction::SetPowerMode(m)));
            }
        }
        y += 30.0 + CARD_GAP;
    }

    // 3. Thẻ kính chứa danh sách Mạng Wi-Fi / Thiết bị Bluetooth.
    let list_card = Rect::new(area.x, y, area.w, (area.bottom() - y).max(80.0));
    draw_glass_card(ui, list_card, None);

    let inner_x = list_card.x + CARD_PAD_X;
    let inner_w = list_card.w - 2.0 * CARD_PAD_X;
    let sub_y = list_card.y + 6.0;
    let sub_h = 24.0;
    let mut sx = inner_x;
    for (idx, (sub, label)) in [(NetSubTab::Wifi, &SUB_WIFI_LIST), (NetSubTab::Bluetooth, &SUB_BT_LIST)]
        .into_iter()
        .enumerate()
    {
        let active = st.ui.panels.net_tab == sub;
        let pw = ui.pill_width(label, false, true);
        let pr = Rect::new(sx, sub_y, pw, sub_h);
        let style = if active {
            PillStyle::Primary(palette::AURORA_SKY)
        } else {
            PillStyle::Utility
        };
        if ui.pill(wid_n("qnet.sub", idx as u64), pr, label, None, style).clicked && !active {
            st.ui.panels.net_tab = sub;
            st.ui.panels.net_scroll = 0;
            st.ui.panels.clear_secret();
        }
        sx += pw + 6.0;
    }

    if st.ui.panels.net_tab == NetSubTab::Wifi && wifi_on {
        if snap.searching {
            ui.c.text(
                &SCANNING,
                Rect::new(inner_x + inner_w - 110.0, sub_y, 82.0, sub_h),
                &TextStyle::new(10.5).color(palette::TEXT_DIM).right(),
            );
        }
        let scan_r = Rect::from_center(Point::new(inner_x + inner_w - 12.0, sub_y + sub_h * 0.5), 22.0, 22.0);
        if ui
            .icon_button(wid("qnet.scan"), scan_r, Icon::Reset, palette::TEXT_DIM, 12.5)
            .clicked
        {
            st.cmd(Command::Panel(PanelAction::ScanWifi));
        }
    }

    let div_y = sub_y + sub_h + 6.0;
    ui.c.line(
        Point::new(inner_x, div_y),
        Point::new(inner_x + inner_w, div_y),
        Color::white(0.065),
        1.0,
    );

    let list_r = Rect::new(inner_x, div_y + 4.0, inner_w, (list_card.bottom() - div_y - 10.0).max(40.0));
    match st.ui.panels.net_tab {
        NetSubTab::Wifi => draw_wifi_section(ui, st, &snap, list_r, wifi_on),
        NetSubTab::Bluetooth => draw_bt_section(ui, st, &snap.devices, list_r, bt_on),
    }
}

fn draw_wifi_bars(ui: &mut Ui, at: Point, bars: u8, col: Color) {
    for i in 0..4u8 {
        let h = 4.0 + 2.6 * i as f32;
        let c = if i < bars { col } else { Color::white(0.20) };
        ui.c.fill_rrect(Rect::new(at.x + 4.0 * i as f32, at.y - h, 2.6, h), 1.3, c);
    }
}

fn draw_wifi_section(ui: &mut Ui, st: &mut AppState, snap: &NetworkSnapshot, r: Rect, wifi_on: bool) {
    if !wifi_on {
        ui.c.text(&WIFI_OFF_TEXT, r, &TextStyle::new(11.5).color(palette::TEXT_DIM).center());
        return;
    }
    if let Some(ssid) = st.ui.panels.typing_ssid.clone() {
        draw_wifi_password_form(ui, st, &ssid, snap.failed_ssid.as_deref() == Some(ssid.as_str()), r);
        return;
    }
    if snap.location_denied {
        ui.c.text(&LOCATION_DENIED, r, &TextStyle::new(11.0).color(palette::ORANGE).center());
        return;
    }
    if snap.networks.is_empty() {
        let msg: &str = if snap.searching { &SCANNING } else { &NO_WIFI_FOUND };
        ui.c.text(msg, r, &TextStyle::new(11.5).color(palette::TEXT_DIM).center());
        return;
    }

    let max_scroll = snap.networks.len().saturating_sub(MAX_NET_ROWS);
    let wheel = ui.wheel_in(r);
    if wheel < 0.0 {
        st.ui.panels.net_scroll = (st.ui.panels.net_scroll + 1).min(max_scroll);
    } else if wheel > 0.0 {
        st.ui.panels.net_scroll = st.ui.panels.net_scroll.saturating_sub(1);
    }
    st.ui.panels.net_scroll = st.ui.panels.net_scroll.min(max_scroll);

    for (vis_idx, net) in snap.networks.iter().skip(st.ui.panels.net_scroll).take(MAX_NET_ROWS).enumerate() {
        draw_wifi_row(ui, st, net, Rect::new(r.x, r.y + vis_idx as f32 * ROW_H, r.w, ROW_H));
    }
}

fn draw_wifi_row(ui: &mut Ui, st: &mut AppState, net: &WifiNetwork, r: Rect) {
    let id = wid_n("qnet.wifi", wid(&net.name));
    let resp = ui.interact(id, r, CursorKind::Hand);
    let card = r.inset(0.0, 1.5);
    if net.connected {
        ui.c.fill_rrect(card, 7.0, palette::AURORA_SKY.with_alpha(if resp.hovered { 0.18 } else { 0.11 }));
        ui.c.stroke_rrect(card, 7.0, palette::AURORA_SKY.with_alpha(0.30), 1.0);
    } else if resp.hovered {
        ui.c.fill_rrect(card, 7.0, Color::white(0.07));
    }

    let bar_col = if net.connected { palette::AURORA_SKY } else { palette::TEXT };
    draw_wifi_bars(ui, Point::new(r.x + 6.0, r.center().y + 6.0), net.bars(), bar_col);

    let status_w = 92.0;
    let name_r = Rect::new(r.x + 28.0, r.y, (r.w - 34.0 - status_w).max(60.0), r.h);
    ui.c.text(
        &net.name,
        name_r,
        &TextStyle::new(12.0)
            .weight(if net.connected { Weight::Semibold } else { Weight::Regular })
            .color(palette::TEXT),
    );

    let (tag, tag_col): (&str, Color) = if net.connected {
        if resp.hovered {
            (&DISCONNECT_BTN, palette::ORANGE)
        } else {
            (&CONNECTED_TEXT, palette::GREEN)
        }
    } else if resp.hovered {
        (&CONNECT_BTN, palette::AURORA_SKY)
    } else if net.saved {
        (&SAVED_TEXT, palette::TEXT_DIM)
    } else {
        ("", palette::TEXT_FAINT)
    };
    if !tag.is_empty() {
        ui.c.text(
            tag,
            Rect::new(r.right() - status_w - 6.0, r.y, status_w, r.h),
            &TextStyle::new(11.0).weight(Weight::Medium).color(tag_col).right(),
        );
    }

    if resp.clicked {
        if net.connected {
            st.cmd(Command::Panel(PanelAction::LeaveWifi));
        } else {
            match net.join_way() {
                WifiJoinWay::Direct => st.cmd(Command::Panel(PanelAction::JoinWifi(net.name.clone()))),
                WifiJoinWay::Password => {
                    st.ui.panels.clear_secret();
                    st.ui.panels.typing_ssid = Some(net.name.clone());
                }
                WifiJoinWay::SystemSettings => st.cmd(Command::OpenSettingsUri(SettingsUri::Wifi)),
            }
        }
    }
}

fn draw_wifi_password_form(ui: &mut Ui, st: &mut AppState, ssid: &str, failed: bool, r: Rect) {
    ui.c.text(
        ssid,
        Rect::new(r.x, r.y + 2.0, r.w - 70.0, 20.0),
        &TextStyle::new(12.0).weight(Weight::Semibold).color(palette::TEXT),
    );
    let cancel_w = ui.pill_width(&CANCEL_BTN, false, true);
    let cancel_r = Rect::new(r.right() - cancel_w, r.y, cancel_w, 22.0);
    let mut cancel = ui
        .pill(wid("qnet.pw.cancel"), cancel_r, &CANCEL_BTN, None, PillStyle::Utility)
        .clicked;

    let connect_w = ui.pill_width(&CONNECT_BTN, false, true);
    let field_r = Rect::new(r.x, r.y + 28.0, (r.w - connect_w - 8.0).max(120.0), 28.0);
    let mut secret = std::mem::take(&mut st.ui.panels.secret);
    let f_resp = ui.text_field(wid("qnet.pw.field"), field_r, secret.typing(), &PW_PLACEHOLDER, 63);
    cancel |= f_resp.cancelled;

    let fits = secret.fits();
    let go_r = Rect::new(r.right() - connect_w, field_r.y, connect_w, 28.0);
    let go_style = if fits {
        PillStyle::Primary(palette::AURORA_SKY)
    } else {
        PillStyle::Disabled
    };
    let submit = (ui.pill(wid("qnet.pw.go"), go_r, &CONNECT_BTN, None, go_style).clicked || f_resp.submitted) && fits;

    if failed && secret.show().is_empty() {
        ui.c.text(
            &PW_FAILED,
            Rect::new(r.x + 2.0, field_r.bottom() + 4.0, r.w - 4.0, 16.0),
            &TextStyle::new(11.0).color(palette::ORANGE),
        );
    }

    if submit {
        st.cmd(Command::Panel(PanelAction::JoinWifiWith {
            ssid: ssid.to_string(),
            secret,
        }));
        st.ui.panels.clear_secret();
        ui.blur();
    } else if cancel {
        st.ui.panels.clear_secret();
        ui.blur();
    } else {
        st.ui.panels.secret = secret;
    }
}

fn draw_bt_section(ui: &mut Ui, st: &mut AppState, devices: &[BtDevice], r: Rect, bt_on: bool) {
    if !bt_on {
        ui.c.text(&BT_OFF_TEXT, r, &TextStyle::new(11.5).color(palette::TEXT_DIM).center());
        return;
    }
    if devices.is_empty() {
        ui.c.text(&NO_BT_FOUND, r, &TextStyle::new(11.5).color(palette::TEXT_DIM).center());
        return;
    }

    let max_scroll = devices.len().saturating_sub(MAX_NET_ROWS);
    let wheel = ui.wheel_in(r);
    if wheel < 0.0 {
        st.ui.panels.net_scroll = (st.ui.panels.net_scroll + 1).min(max_scroll);
    } else if wheel > 0.0 {
        st.ui.panels.net_scroll = st.ui.panels.net_scroll.saturating_sub(1);
    }
    st.ui.panels.net_scroll = st.ui.panels.net_scroll.min(max_scroll);

    for (vis_idx, d) in devices.iter().skip(st.ui.panels.net_scroll).take(MAX_NET_ROWS).enumerate() {
        let row_r = Rect::new(r.x, r.y + vis_idx as f32 * ROW_H, r.w, ROW_H);
        let id = wid_n("qnet.bt", wid(&format!("{}{}", d.address, d.name)));
        let resp = if d.audio {
            ui.interact(id, row_r, CursorKind::Hand)
        } else {
            Default::default()
        };
        let card = row_r.inset(0.0, 1.5);
        if d.connected {
            ui.c.fill_rrect(card, 7.0, palette::AURORA_VIOLET.with_alpha(if resp.hovered { 0.18 } else { 0.11 }));
            ui.c.stroke_rrect(card, 7.0, palette::AURORA_VIOLET.with_alpha(0.30), 1.0);
        } else if resp.hovered {
            ui.c.fill_rrect(card, 7.0, Color::white(0.07));
        }

        let icon = if d.audio { Icon::Headphones } else { Icon::Bluetooth };
        let ic_col = if d.connected { palette::AURORA_VIOLET } else { palette::TEXT_DIM };
        ui.c.icon(
            icon,
            Rect::from_center(Point::new(row_r.x + 12.0, row_r.center().y), 14.5, 14.5),
            ic_col,
        );

        let bat_w = if d.battery.is_some() { 40.0 } else { 0.0 };
        let status_w = 86.0;
        ui.c.text(
            &d.name,
            Rect::new(row_r.x + 30.0, row_r.y, (row_r.w - 36.0 - bat_w - status_w).max(60.0), row_r.h),
            &TextStyle::new(12.0)
                .weight(if d.connected { Weight::Semibold } else { Weight::Regular })
                .color(palette::TEXT),
        );

        if let Some(pct) = d.battery {
            let bcol = if pct <= 20 { palette::RED } else { palette::TEXT_DIM };
            ui.c.text(
                &notchneik_core::i18n::percent(pct),
                Rect::new(row_r.right() - status_w - bat_w - 6.0, row_r.y, bat_w, row_r.h),
                &TextStyle::new(11.0).color(bcol).tabular().right(),
            );
        }

        let linking = st.panels.linking_state(&d.address, ui.now);
        let (st_txt, st_col): (&str, Color) = match (linking, d.connected) {
            (Some(true), _) => (notchneik_core::t!("Connecting…", "Đang kết nối…"), palette::AURORA_SKY),
            (Some(false), _) => (notchneik_core::t!("Disconnecting…", "Đang ngắt…"), palette::ORANGE),
            (None, true) if d.audio && resp.hovered => (&DISCONNECT_BTN, palette::ORANGE),
            (None, false) if d.audio && resp.hovered => (&CONNECT_BTN, palette::AURORA_SKY),
            (None, true) => (&CONNECTED_TEXT, palette::GREEN),
            (None, false) => (&PAIRED_TEXT, palette::TEXT_FAINT),
        };
        ui.c.text(
            st_txt,
            Rect::new(row_r.right() - status_w - 6.0, row_r.y, status_w, row_r.h),
            &TextStyle::new(11.0).weight(Weight::Medium).color(st_col).right(),
        );

        if resp.clicked && d.audio && linking.is_none() && !d.address.is_empty() {
            let target_on = !d.connected;
            st.panels.mark_linking(d.address.clone(), target_on, ui.now);
            st.cmd(Command::Panel(PanelAction::LinkBtAudio {
                address: d.address.clone(),
                on: target_on,
            }));
        }
    }
}
