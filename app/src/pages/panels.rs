//! Bảng điều khiển nhanh (Quick Control Panels) trượt mở trực tiếp trên thanh Notch:
//! - **Âm thanh (`PanelKind::Sound`)**: âm lượng tổng, chuyển nhanh loa/tai nghe, micro và Per-app Volume Mixer.
//! - **Mạng & Tác vụ (`PanelKind::Network`)**: Wi-Fi, Bluetooth, Ánh sáng đêm, Chế độ tối, Máy bay, Chế độ nguồn,
//!   danh sách mạng Wi-Fi (kèm nhập mật khẩu WPA2/WPA3) và kết nối nhanh tai nghe Bluetooth.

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

const SIDE: f32 = 20.0;
const TOP_H: f32 = 44.0;
const FOOT_H: f32 = 36.0;
const ROW_H: f32 = 30.0;
const MAX_APPS: usize = 4;
const MAX_ENDPOINTS: usize = 4;
const MAX_NET_ROWS: usize = 4;

const BACK_TIP: Text = Text::new("Back", "Quay lại");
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
    palette::TASK_CORAL,
    palette::BREAK,
    palette::AURORA_VIOLET,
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
    (TOP_H + body_h + FOOT_H + 12.0).clamp(240.0, st.planner_size.1)
}

fn sound_body_h(snap: Option<&SoundSnapshot>, ui_st: &PanelsUi) -> f32 {
    let Some(s) = snap else {
        return ROW_H + 72.0;
    };
    let out_rows = match ui_st.picker {
        Some(EndpointPicker::Output) if s.outputs.len() > 1 => s.outputs.len().min(MAX_ENDPOINTS),
        _ => s.outputs.len().min(1),
    };
    let mic_h = if s.mic.is_some() {
        let in_rows = match ui_st.picker {
            Some(EndpointPicker::Input) if s.inputs.len() > 1 => s.inputs.len().min(MAX_ENDPOINTS),
            _ => s.inputs.len().min(1),
        };
        10.0 + (1 + in_rows) as f32 * ROW_H
    } else {
        0.0
    };
    let apps_h = if ui_st.picker.is_some() {
        0.0
    } else {
        let rows = s.apps.len().clamp(1, MAX_APPS);
        28.0 + rows as f32 * ROW_H
    };
    ROW_H + out_rows as f32 * ROW_H + mic_h + apps_h
}

fn network_body_h(snap: Option<&NetworkSnapshot>, ui_st: &PanelsUi) -> f32 {
    let tiles_h = 54.0;
    let power_h = if snap.is_some_and(|n| n.power_mode.is_some()) { 36.0 } else { 0.0 };
    let sub_header_h = 34.0;
    let list_h = if ui_st.typing_ssid.is_some() {
        86.0
    } else {
        MAX_NET_ROWS as f32 * ROW_H
    };
    tiles_h + power_h + sub_header_h + list_h + 12.0
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect, kind: PanelKind) {
    // Quầng sáng nền Aurora nhẹ.
    ui.c.push_rrect_mask(body, 32.0);
    let glow_col = match kind {
        PanelKind::Sound => palette::AURORA_SKY,
        PanelKind::Network => palette::AURORA_CYAN,
    };
    ui.c.fill_circle_glow(Point::new(body.x + 90.0, body.y + 30.0), 190.0, glow_col.with_alpha(0.08));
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
    let cy = body.y + 22.0;
    let back_r = Rect::from_center(Point::new(body.x + SIDE + 13.0, cy), 26.0, 26.0);
    let back_resp = ui.icon_button(wid("qpanel.back"), back_r, Icon::ChevronLeft, palette::TEXT_DIM, 15.0);
    if back_resp.clicked {
        st.cmd(Command::ClosePanel);
    }
    if back_resp.hovered {
        ui.c.text(
            &BACK_TIP,
            Rect::new(back_r.right() + 4.0, cy - 8.0, 70.0, 16.0),
            &TextStyle::new(11.0).color(palette::TEXT_DIM),
        );
    }

    // Viên thuốc chuyển nhanh giữa 2 Panel ở chính giữa.
    let seg_w = 248.0;
    let seg_h = 26.0;
    let seg = Rect::from_center(Point::new(body.center().x, cy), seg_w, seg_h);
    ui.c.fill_rrect(seg, seg_h / 2.0, palette::SURFACE);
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
            let hi = cell.inset(1.5, 1.5);
            ui.c.fill_rrect(hi, (seg_h - 3.0) / 2.0, accent.with_alpha(0.24));
            ui.c.stroke_rrect(hi, (seg_h - 3.0) / 2.0, accent.with_alpha(0.48), 1.0);
        } else if resp.hovered {
            ui.c.fill_rrect(cell.inset(1.5, 1.5), (seg_h - 3.0) / 2.0, Color::white(0.08));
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

    let close_r = Rect::from_center(Point::new(body.right() - SIDE - 13.0, cy), 26.0, 26.0);
    if ui
        .icon_button(wid("qpanel.close"), close_r, Icon::Close, palette::TEXT_DIM, 13.0)
        .clicked
    {
        st.cmd(Command::ClosePanel);
    }
}

fn draw_footer(ui: &mut Ui, st: &mut AppState, body: Rect, kind: PanelKind) {
    let y = body.bottom() - FOOT_H;
    ui.c.line(
        Point::new(body.x + SIDE, y),
        Point::new(body.right() - SIDE, y),
        Color::white(0.08),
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
    let pill_r = Rect::new(body.right() - SIDE - pw, y + 6.0, pw, 24.0);
    if ui
        .pill(wid("qpanel.winset"), pill_r, label, Some(Icon::Open), PillStyle::Utility)
        .clicked
    {
        st.cmd(Command::OpenSettingsUri(uri));
    }
}

fn draw_slider(ui: &mut Ui, id: u64, r: Rect, level: f32, color: Color) -> Option<f32> {
    let pct_w = 38.0;
    let bar = Rect::new(r.x, r.center().y - 2.5, (r.w - pct_w - 8.0).max(40.0), 5.0);
    let scrub = ui.progress_bar(id, bar, level, color, true);
    let shown = scrub.held.or(scrub.released).unwrap_or(level).clamp(0.0, 1.0);
    let pct = notchneik_core::i18n::percent((shown * 100.0).round() as u8);
    ui.c.text(
        &pct,
        Rect::new(r.right() - pct_w, r.y, pct_w, r.h),
        &TextStyle::new(11.5).color(palette::TEXT_DIM).tabular().right(),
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
    let mut y = area.y;
    let mute_btn = Rect::from_center(Point::new(area.x + 13.0, y + ROW_H / 2.0), 26.0, 26.0);
    let mute_col = if v.muted { palette::RED } else { palette::TEXT };
    if ui.icon_button(wid("qsound.mute"), mute_btn, vol_icon, mute_col, 16.0).clicked && v.known {
        st.cmd(Command::SetMute(!v.muted));
    }
    let bar_r = Rect::new(area.x + 36.0, y, area.w - 36.0, ROW_H);
    let vol_col = if v.muted { Color::white(0.35) } else { palette::AURORA_SKY };
    if let Some(level) = draw_slider(ui, wid("qsound.master"), bar_r, v.level, vol_col).filter(|_| v.known) {
        st.cmd(Command::SetVolume(level));
    }
    y += ROW_H;

    let Some(snap) = st.panels.sound.clone() else {
        ui.c.text(
            &LOADING,
            Rect::new(area.x, y + 16.0, area.w, 24.0),
            &TextStyle::new(12.0).color(palette::TEXT_DIM).center(),
        );
        return;
    };

    // Thiết bị đầu ra (Loa / Tai nghe).
    y = draw_endpoint_selector(
        ui,
        st,
        &snap.outputs,
        EndpointPicker::Output,
        Rect::new(area.x, y, area.w, area.bottom() - y),
        palette::AURORA_SKY,
        &OUTPUT_LABEL,
    );

    // Micro & thiết bị đầu vào.
    if let Some(mic) = snap.mic {
        y += 8.0;
        let mic_btn = Rect::from_center(Point::new(area.x + 13.0, y + ROW_H / 2.0), 26.0, 26.0);
        let (m_icon, m_ink) = if mic.muted {
            (Icon::MicOff, palette::RED)
        } else {
            (Icon::Mic, palette::TEXT)
        };
        if ui.icon_button(wid("qsound.mic.mute"), mic_btn, m_icon, m_ink, 16.0).clicked {
            st.cmd(Command::Panel(PanelAction::SetMicMute(!mic.muted)));
        }
        let mic_bar = Rect::new(area.x + 36.0, y, area.w - 36.0, ROW_H);
        let mic_col = if mic.muted { Color::white(0.35) } else { palette::TASK_CORAL };
        if let Some(level) = draw_slider(ui, wid("qsound.mic.level"), mic_bar, mic.level, mic_col) {
            st.cmd(Command::Panel(PanelAction::SetMicLevel(level)));
        }
        y += ROW_H;

        y = draw_endpoint_selector(
            ui,
            st,
            &snap.inputs,
            EndpointPicker::Input,
            Rect::new(area.x, y, area.w, area.bottom() - y),
            palette::TASK_CORAL,
            &INPUT_LABEL,
        );
    }

    if st.ui.panels.picker.is_some() {
        return;
    }

    // Bộ trộn âm lượng từng ứng dụng.
    y += 8.0;
    ui.c.line(Point::new(area.x, y), Point::new(area.right(), y), Color::white(0.08), 1.0);
    y += 4.0;
    ui.c.text(
        &APP_MIXER_TITLE,
        Rect::new(area.x, y, area.w, 16.0),
        &TextStyle::new(10.5).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );
    y += 18.0;

    if snap.apps.is_empty() {
        ui.c.text(
            &NO_ACTIVE_APPS,
            Rect::new(area.x, y, area.w, ROW_H),
            &TextStyle::new(11.5).color(palette::TEXT_FAINT).center(),
        );
        return;
    }

    let list_r = Rect::new(area.x, y, area.w, (snap.apps.len().min(MAX_APPS)) as f32 * ROW_H);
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
        let row_r = Rect::new(area.x, y + vis_idx as f32 * ROW_H, area.w, ROW_H);
        let col = APP_COLORS[idx % APP_COLORS.len()];
        let btn_r = Rect::from_center(Point::new(row_r.x + 13.0, row_r.center().y), 24.0, 24.0);
        let (ico, ink) = if app.muted {
            (Icon::VolumeMute, palette::RED)
        } else {
            (Icon::Volume, col)
        };
        if ui
            .icon_button(wid_n("qsound.app.mute", wid(&app.name)), btn_r, ico, ink, 14.0)
            .clicked
        {
            st.cmd(Command::Panel(PanelAction::SetAppMute(app.name.clone(), !app.muted)));
        }
        let name_r = Rect::new(row_r.x + 32.0, row_r.y, 126.0, ROW_H);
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

fn draw_endpoint_selector(
    ui: &mut Ui,
    st: &mut AppState,
    list: &[AudioEndpoint],
    which: EndpointPicker,
    avail: Rect,
    accent: Color,
    prefix: &str,
) -> f32 {
    if list.is_empty() {
        return avail.y;
    }
    let expanded = st.ui.panels.picker == Some(which) && list.len() > 1;
    let ordered: Vec<&AudioEndpoint> = if expanded {
        let mut v: Vec<&AudioEndpoint> = list.iter().filter(|e| e.current).collect();
        v.extend(list.iter().filter(|e| !e.current));
        v.into_iter().take(MAX_ENDPOINTS).collect()
    } else {
        let cur = list.iter().find(|e| e.current).unwrap_or(&list[0]);
        vec![cur]
    };

    let mut y = avail.y;
    for (i, ep) in ordered.iter().enumerate() {
        let row_r = Rect::new(avail.x, y, avail.w, ROW_H);
        let id = wid_n(
            match which {
                EndpointPicker::Output => "qsound.out",
                EndpointPicker::Input => "qsound.in",
            },
            wid(&ep.id),
        );
        let can_click = list.len() > 1;
        let resp = if can_click {
            ui.interact(id, row_r, CursorKind::Hand)
        } else {
            Default::default()
        };
        let card = row_r.inset(0.0, 1.5);
        if ep.current {
            ui.c.fill_rrect(card, 8.0, accent.with_alpha(if resp.hovered { 0.20 } else { 0.13 }));
            ui.c.stroke_rrect(card, 8.0, accent.with_alpha(0.32), 1.0);
        } else if resp.hovered {
            ui.c.fill_rrect(card, 8.0, Color::white(0.08));
        }
        let ic_c = Point::new(row_r.x + 14.0, row_r.center().y);
        ui.c.icon(
            gear_icon(ep.gear),
            Rect::from_center(ic_c, 14.0, 14.0),
            if ep.current { accent } else { palette::TEXT_DIM },
        );
        let (what, card_name) = ep.split_name();
        let display = if card_name.is_empty() {
            format!("{prefix}: {what}")
        } else {
            format!("{what} · {card_name}")
        };
        let chev_w = if can_click && i == 0 { 22.0 } else { 8.0 };
        ui.c.text(
            &display,
            Rect::new(row_r.x + 30.0, row_r.y, (row_r.w - 34.0 - chev_w).max(40.0), ROW_H),
            &TextStyle::new(11.5)
                .weight(if ep.current { Weight::Semibold } else { Weight::Regular })
                .color(if ep.current { palette::TEXT } else { palette::TEXT_DIM }),
        );
        if can_click && i == 0 {
            let chev = if expanded { Icon::ChevronUp } else { Icon::ChevronDown };
            ui.c.icon(
                chev,
                Rect::from_center(Point::new(row_r.right() - 12.0, row_r.center().y), 13.0, 13.0),
                palette::TEXT_DIM,
            );
        }
        if resp.clicked {
            if expanded {
                st.ui.panels.picker = None;
                if !ep.current {
                    let act = match which {
                        EndpointPicker::Output => PanelAction::SetOutput(ep.id.clone()),
                        EndpointPicker::Input => PanelAction::SetInput(ep.id.clone()),
                    };
                    st.cmd(Command::Panel(act));
                }
            } else {
                st.ui.panels.picker = Some(which);
            }
        }
        y += ROW_H;
    }
    y
}

// ------------------------------------------------------------------ Network & Quick Toggles Panel

fn draw_network(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let snap = st.panels.network.clone().unwrap_or_default();
    let mut y = area.y;

    // 1. Hàng 5 ô Quick Toggles: Wi-Fi, Bluetooth, Night Light, Dark Mode, Airplane.
    let tile_h = 48.0;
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
            (Color::white(0.04), Color::white(0.06), palette::DISABLED, palette::DISABLED)
        } else if lit {
            (
                col.with_alpha(if resp.hovered { 0.30 } else { 0.22 }),
                col.with_alpha(0.52),
                col,
                palette::TEXT,
            )
        } else {
            (
                Color::white(if resp.hovered { 0.11 } else { 0.065 }),
                Color::white(if resp.hovered { 0.18 } else { 0.10 }),
                palette::TEXT_DIM,
                palette::TEXT_DIM,
            )
        };
        ui.c.fill_rrect(tr, 11.0, bg);
        ui.c.stroke_rrect(tr.inset(0.5, 0.5), 10.5, rim, 1.0);
        ui.c.icon(icon, Rect::from_center(Point::new(tr.center().x, tr.y + 16.0), 16.0, 16.0), ico_col);
        ui.c.text(
            label,
            Rect::new(tr.x + 2.0, tr.y + 28.0, tr.w - 4.0, 16.0),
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
    y += tile_h + 8.0;

    // 2. Thanh chọn Chế độ nguồn (Power Mode).
    if let Some(cur_mode) = snap.power_mode {
        let pm_r = Rect::new(area.x, y, area.w, 28.0);
        ui.c.fill_rrect(pm_r, 9.0, palette::SURFACE);
        ui.c.stroke_rrect(pm_r.inset(0.5, 0.5), 8.5, Color::white(0.10), 1.0);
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
                let hi = cell.inset(1.5, 1.5);
                ui.c.fill_rrect(hi, 7.5, col.with_alpha(0.24));
                ui.c.stroke_rrect(hi, 7.5, col.with_alpha(0.45), 1.0);
            } else if resp.hovered {
                ui.c.fill_rrect(cell.inset(1.5, 1.5), 7.5, Color::white(0.07));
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
        y += 36.0;
    }

    // 3. Thanh chuyển danh sách Mạng Wi-Fi / Thiết bị Bluetooth + nút Quét lại.
    let sub_h = 26.0;
    let sub_y = y;
    let mut sx = area.x;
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
                Rect::new(area.right() - 116.0, sub_y, 88.0, sub_h),
                &TextStyle::new(10.5).color(palette::TEXT_DIM).right(),
            );
        }
        let scan_r = Rect::from_center(Point::new(area.right() - 13.0, sub_y + sub_h / 2.0), 24.0, 24.0);
        if ui
            .icon_button(wid("qnet.scan"), scan_r, Icon::Reset, palette::TEXT_DIM, 13.0)
            .clicked
        {
            st.cmd(Command::Panel(PanelAction::ScanWifi));
        }
    }
    y += sub_h + 6.0;

    // 4. Danh sách chi tiết hoặc khung nhập mật khẩu Wi-Fi.
    let list_r = Rect::new(area.x, y, area.w, (area.bottom() - y).max(40.0));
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
        ui.c.text(&WIFI_OFF_TEXT, r, &TextStyle::new(12.0).color(palette::TEXT_DIM).center());
        return;
    }
    if let Some(ssid) = st.ui.panels.typing_ssid.clone() {
        draw_wifi_password_form(ui, st, &ssid, snap.failed_ssid.as_deref() == Some(ssid.as_str()), r);
        return;
    }
    if snap.location_denied {
        ui.c.text(&LOCATION_DENIED, r, &TextStyle::new(11.5).color(palette::ORANGE).center());
        return;
    }
    if snap.networks.is_empty() {
        let msg: &str = if snap.searching { &SCANNING } else { &NO_WIFI_FOUND };
        ui.c.text(msg, r, &TextStyle::new(12.0).color(palette::TEXT_DIM).center());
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
        ui.c.fill_rrect(card, 8.0, palette::AURORA_SKY.with_alpha(if resp.hovered { 0.20 } else { 0.13 }));
        ui.c.stroke_rrect(card, 8.0, palette::AURORA_SKY.with_alpha(0.35), 1.0);
    } else if resp.hovered {
        ui.c.fill_rrect(card, 8.0, Color::white(0.08));
    }

    let bar_col = if net.connected { palette::AURORA_SKY } else { palette::TEXT };
    draw_wifi_bars(ui, Point::new(r.x + 8.0, r.center().y + 6.0), net.bars(), bar_col);

    let status_w = 96.0;
    let name_r = Rect::new(r.x + 30.0, r.y, (r.w - 38.0 - status_w).max(60.0), r.h);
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
        Rect::new(r.x, r.y, r.w - 70.0, 20.0),
        &TextStyle::new(12.5).weight(Weight::Semibold).color(palette::TEXT),
    );
    let cancel_w = ui.pill_width(&CANCEL_BTN, false, true);
    let cancel_r = Rect::new(r.right() - cancel_w, r.y - 2.0, cancel_w, 22.0);
    let mut cancel = ui
        .pill(wid("qnet.pw.cancel"), cancel_r, &CANCEL_BTN, None, PillStyle::Utility)
        .clicked;

    let connect_w = ui.pill_width(&CONNECT_BTN, false, true);
    let field_r = Rect::new(r.x, r.y + 24.0, (r.w - connect_w - 8.0).max(120.0), 28.0);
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
        ui.c.text(&BT_OFF_TEXT, r, &TextStyle::new(12.0).color(palette::TEXT_DIM).center());
        return;
    }
    if devices.is_empty() {
        ui.c.text(&NO_BT_FOUND, r, &TextStyle::new(12.0).color(palette::TEXT_DIM).center());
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
            ui.c.fill_rrect(card, 8.0, palette::AURORA_VIOLET.with_alpha(if resp.hovered { 0.20 } else { 0.13 }));
            ui.c.stroke_rrect(card, 8.0, palette::AURORA_VIOLET.with_alpha(0.35), 1.0);
        } else if resp.hovered {
            ui.c.fill_rrect(card, 8.0, Color::white(0.08));
        }

        let icon = if d.audio { Icon::Headphones } else { Icon::Bluetooth };
        let ic_col = if d.connected { palette::AURORA_VIOLET } else { palette::TEXT_DIM };
        ui.c.icon(
            icon,
            Rect::from_center(Point::new(row_r.x + 14.0, row_r.center().y), 15.0, 15.0),
            ic_col,
        );

        let bat_w = if d.battery.is_some() { 40.0 } else { 0.0 };
        let status_w = 88.0;
        ui.c.text(
            &d.name,
            Rect::new(row_r.x + 32.0, row_r.y, (row_r.w - 38.0 - bat_w - status_w).max(60.0), row_r.h),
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
