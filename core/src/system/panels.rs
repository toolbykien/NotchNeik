//! Mô hình dữ liệu và thuật toán gộp cho Bảng điều khiển nhanh (Quick Control Panels):
//! - **Panel Âm thanh**: thiết bị phát/thu mặc định, âm lượng micro và bộ trộn âm lượng từng ứng dụng.
//! - **Panel Mạng & Tác vụ nhanh**: Wi-Fi, Bluetooth, Ánh sáng đêm, Chế độ tối, Chế độ máy bay và Chế độ nguồn.

use serde::{Deserialize, Serialize};

/// Hai bảng điều khiển nhanh mở trực tiếp bên trong thanh Notch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PanelKind {
    Sound,
    Network,
}

/// Trạng thái phần cứng phát sóng (Wi-Fi / Bluetooth).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum RadioState {
    On,
    Off,
    /// Bị khóa bởi nút cứng / BIOS hoặc quyền hệ thống.
    Locked,
}

/// Chế độ nguồn hiệu năng của Windows (`powrprof.dll` overlay scheme).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum PowerMode {
    Saver,
    Balanced,
    Fast,
}

impl PowerMode {
    pub const ALL: [PowerMode; 3] = [PowerMode::Saver, PowerMode::Balanced, PowerMode::Fast];
}

/// Phân loại thiết bị âm thanh để hiển thị biểu tượng phù hợp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum AudioGear {
    #[default]
    Speaker,
    Headphones,
    Screen,
    Mic,
}

/// Một đầu ra âm thanh (loa/tai nghe/màn hình) hoặc đầu vào (micro).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AudioEndpoint {
    pub id: String,
    pub name: String,
    pub current: bool,
    pub gear: AudioGear,
}

impl AudioEndpoint {
    /// Tách tên ngắn và tên card âm thanh từ chuỗi kiểu `"Speakers (2- Realtek Audio)"`.
    pub fn split_name(&self) -> (&str, &str) {
        let Some((what, who)) = self.name.split_once(" (").filter(|n| !n.0.is_empty()) else {
            return (&self.name, "");
        };
        let who = who.strip_suffix(')').unwrap_or(who);
        let bare = who.trim_start_matches(|c: char| c.is_ascii_digit());
        (what, bare.strip_prefix("- ").filter(|_| bare.len() < who.len()).unwrap_or(who))
    }
}

/// Trạng thái micro mặc định hiện tại.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct MicInfo {
    pub level: f32,
    pub muted: bool,
}

/// Một chương trình đang có phiên âm thanh hoạt động trong Windows Audio Mixer.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AppSession {
    pub name: String,
    pub level: f32,
    pub muted: bool,
    pub path: String,
}

/// Gộp nhiều phiên âm thanh cùng tên ứng dụng thành một dòng duy nhất (lấy mức âm lượng cao nhất).
pub fn mixer(raw: Vec<AppSession>) -> Vec<AppSession> {
    let mut out: Vec<AppSession> = Vec::new();
    for p in raw {
        if p.name.trim().is_empty() {
            continue;
        }
        match out.iter_mut().find(|o| o.name == p.name) {
            Some(o) => {
                o.level = o.level.max(p.level);
                o.muted &= p.muted;
            }
            None => out.push(p),
        }
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

/// Dữ liệu tổng hợp của Panel Âm thanh.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SoundSnapshot {
    pub outputs: Vec<AudioEndpoint>,
    pub inputs: Vec<AudioEndpoint>,
    pub mic: Option<MicInfo>,
    pub apps: Vec<AppSession>,
}

/// Một mạng Wi-Fi quét được xung quanh.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct WifiNetwork {
    pub name: String,
    pub signal: u8,
    pub secured: bool,
    pub saved: bool,
    pub connected: bool,
    /// Mạng cá nhân WPA2/WPA3 có thể nhập mật khẩu trực tiếp.
    pub typed: bool,
    pub plain: bool,
}

/// Cách thức kết nối khi nhấp vào một mạng Wi-Fi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WifiJoinWay {
    Direct,
    Password,
    SystemSettings,
}

impl WifiNetwork {
    /// Số vạch sóng từ 1 đến 4.
    pub fn bars(&self) -> u8 {
        self.signal.min(100).div_ceil(25).max(1)
    }

    pub fn join_way(&self) -> WifiJoinWay {
        if self.saved || !self.secured {
            WifiJoinWay::Direct
        } else if self.typed {
            WifiJoinWay::Password
        } else {
            WifiJoinWay::SystemSettings
        }
    }
}

/// Gộp các BSSID/băng tần trùng tên SSID, ưu tiên mạng đang kết nối → đã lưu → sóng mạnh.
pub fn networks(raw: Vec<WifiNetwork>) -> Vec<WifiNetwork> {
    let mut out: Vec<WifiNetwork> = Vec::new();
    for w in raw {
        if w.name.trim().is_empty() {
            continue;
        }
        match out.iter_mut().find(|o| o.name == w.name) {
            Some(o) => {
                o.signal = o.signal.max(w.signal);
                o.secured |= w.secured;
                o.saved |= w.saved;
                o.connected |= w.connected;
                o.typed |= w.typed;
                o.plain &= w.plain;
            }
            None => out.push(w),
        }
    }
    out.sort_by(|a, b| {
        (b.connected, b.saved, b.bars())
            .cmp(&(a.connected, a.saved, a.bars()))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Giữ lại danh sách mạng vừa thấy trước đó trong lúc card Wi-Fi đang quét lại.
pub fn still_there(mut now: Vec<WifiNetwork>, before: &[WifiNetwork]) -> Vec<WifiNetwork> {
    let gone: Vec<WifiNetwork> = before
        .iter()
        .filter(|b| !now.iter().any(|n| n.name == b.name))
        .map(|b| WifiNetwork {
            connected: false,
            ..b.clone()
        })
        .collect();
    now.extend(gone);
    networks(now)
}

/// Thiết bị Bluetooth đã ghép đôi hiển thị trong Panel Mạng & Bluetooth.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct BtDevice {
    pub address: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    pub audio: bool,
}

/// Gộp bản ghi Classic + BLE cùng địa chỉ MAC, xếp thiết bị đang kết nối lên đầu.
pub fn bt_devices(raw: Vec<BtDevice>) -> Vec<BtDevice> {
    let mut out: Vec<BtDevice> = Vec::new();
    for d in raw {
        let same = |o: &&mut BtDevice| {
            if d.address.is_empty() {
                o.address.is_empty() && o.name == d.name
            } else {
                o.address == d.address
            }
        };
        match out.iter_mut().find(same) {
            Some(o) => {
                o.connected |= d.connected;
                o.audio |= d.audio;
                o.battery = o.battery.or(d.battery);
                if d.name.chars().count() > o.name.chars().count() {
                    o.name = d.name;
                }
            }
            None => out.push(d),
        }
    }
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

/// Mật khẩu Wi-Fi tạm thời: không in ra `Debug` và tự ghi đè `0` khi giải phóng bộ nhớ.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn show(&self) -> &str {
        &self.0
    }

    pub fn typing(&mut self) -> &mut String {
        &mut self.0
    }

    pub fn fits(&self) -> bool {
        (8..=63).contains(&self.0.chars().count())
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Ghi đè chuỗi nhạy cảm bằng byte `0` trước khi giải phóng.
pub fn wipe(s: &mut String) {
    let n = s.len();
    s.clear();
    s.extend(std::iter::repeat_n('\0', n));
    std::hint::black_box(&*s);
    s.clear();
}

/// Dữ liệu tổng hợp của Panel Mạng & Tác vụ nhanh.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct NetworkSnapshot {
    pub wifi: Option<RadioState>,
    pub bluetooth: Option<RadioState>,
    pub dark_mode: bool,
    pub night_light: Option<bool>,
    pub power_mode: Option<PowerMode>,
    pub searching: bool,
    pub location_denied: bool,
    pub failed_ssid: Option<String>,
    pub networks: Vec<WifiNetwork>,
    pub devices: Vec<BtDevice>,
}

impl NetworkSnapshot {
    /// Trạng thái Chế độ máy bay: `Some(true)` khi mọi radio có thể bật/tắt đều đang tắt.
    pub fn airplane(&self) -> Option<bool> {
        let all = [self.wifi, self.bluetooth];
        let mut usable = all.iter().flatten().filter(|r| **r != RadioState::Locked).peekable();
        usable.peek()?;
        Some(usable.all(|r| *r == RadioState::Off))
    }
}

/// Bản chụp gửi từ `PanelService` về luồng giao diện.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelSnapshot {
    Sound(SoundSnapshot),
    Network(NetworkSnapshot),
}

/// Kho dữ liệu lưu đệm của các Quick Panel trên `AppState`.
#[derive(Clone, Debug, Default)]
pub struct PanelsData {
    pub sound: Option<SoundSnapshot>,
    pub network: Option<NetworkSnapshot>,
    /// Các địa chỉ Bluetooth đang chờ kết nối/ngắt kết nối `(address, target_on, started_mono)`.
    pub linking: Vec<(String, bool, f64)>,
}

impl PanelsData {
    pub fn apply(&mut self, snap: PanelSnapshot) {
        match snap {
            PanelSnapshot::Sound(s) => self.sound = Some(s),
            PanelSnapshot::Network(n) => {
                self.linking
                    .retain(|(addr, want, _)| n.devices.iter().find(|d| d.address == *addr).is_none_or(|d| d.connected != *want));
                self.network = Some(n);
            }
        }
    }

    pub fn mark_linking(&mut self, address: String, on: bool, now: f64) {
        self.linking.retain(|(a, _, _)| *a != address);
        self.linking.push((address, on, now));
    }

    pub fn linking_state(&self, address: &str, now: f64) -> Option<bool> {
        self.linking
            .iter()
            .find(|(a, _, t0)| a == address && now - *t0 < 10.0)
            .map(|(_, on, _)| *on)
    }
}

/// Các tác vụ người dùng yêu cầu trên Quick Control Panels.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelAction {
    SetOutput(String),
    SetInput(String),
    SetMicLevel(f32),
    SetMicMute(bool),
    SetAppVolume(String, f32),
    SetAppMute(String, bool),
    SetWifi(bool),
    SetBluetooth(bool),
    SetAirplane(bool),
    SetDarkMode(bool),
    SetNightLight(bool),
    SetPowerMode(PowerMode),
    ScanWifi,
    JoinWifi(String),
    JoinWifiWith { ssid: String, secret: Secret },
    LeaveWifi,
    LinkBtAudio { address: String, on: bool },
}

/// Rút gọn hàng đợi thao tác liên tiếp (ví dụ kéo thanh trượt âm lượng ứng dụng hoặc micro)
/// để chỉ thực thi giá trị mới nhất của cùng một điều khiển.
pub fn coalesce_actions(all: Vec<PanelAction>) -> Vec<PanelAction> {
    let same_target = |a: &PanelAction, b: &PanelAction| match (a, b) {
        (PanelAction::SetMicLevel(_), PanelAction::SetMicLevel(_))
        | (PanelAction::SetMicMute(_), PanelAction::SetMicMute(_))
        | (PanelAction::SetOutput(_), PanelAction::SetOutput(_))
        | (PanelAction::SetInput(_), PanelAction::SetInput(_))
        | (PanelAction::SetWifi(_), PanelAction::SetWifi(_))
        | (PanelAction::SetBluetooth(_), PanelAction::SetBluetooth(_))
        | (PanelAction::SetAirplane(_), PanelAction::SetAirplane(_))
        | (PanelAction::SetDarkMode(_), PanelAction::SetDarkMode(_))
        | (PanelAction::SetNightLight(_), PanelAction::SetNightLight(_))
        | (PanelAction::SetPowerMode(_), PanelAction::SetPowerMode(_))
        | (PanelAction::ScanWifi, PanelAction::ScanWifi) => true,
        (PanelAction::SetAppVolume(x, _), PanelAction::SetAppVolume(y, _))
        | (PanelAction::SetAppMute(x, _), PanelAction::SetAppMute(y, _)) => x == y,
        _ => false,
    };
    let mut out: Vec<PanelAction> = Vec::with_capacity(all.len());
    for act in all {
        if let Some(pos) = out.iter().position(|old| same_target(old, &act)) {
            out.remove(pos);
        }
        out.push(act);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixer_merges_duplicate_processes_by_max_volume() {
        let m = mixer(vec![
            AppSession {
                name: "Chrome".into(),
                level: 0.4,
                muted: true,
                path: String::new(),
            },
            AppSession {
                name: "Chrome".into(),
                level: 0.8,
                muted: false,
                path: String::new(),
            },
        ]);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].level, m[0].muted), (0.8, false));
    }

    #[test]
    fn networks_deduplicates_and_orders_connected_first() {
        let list = networks(vec![
            WifiNetwork {
                name: "Cafe".into(),
                signal: 90,
                ..Default::default()
            },
            WifiNetwork {
                name: "Home".into(),
                signal: 40,
                connected: true,
                ..Default::default()
            },
            WifiNetwork {
                name: "Home".into(),
                signal: 85,
                saved: true,
                ..Default::default()
            },
        ]);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].name.as_str(), list[0].signal, list[0].saved), ("Home", 85, true));
    }

    #[test]
    fn coalesce_keeps_only_latest_slider_value_per_app() {
        let out = coalesce_actions(vec![
            PanelAction::SetAppVolume("Spotify".into(), 0.2),
            PanelAction::SetMicLevel(0.3),
            PanelAction::SetAppVolume("Spotify".into(), 0.7),
            PanelAction::SetAppVolume("Chrome".into(), 0.5),
            PanelAction::SetMicLevel(0.9),
        ]);
        assert_eq!(
            out,
            vec![
                PanelAction::SetAppVolume("Spotify".into(), 0.7),
                PanelAction::SetAppVolume("Chrome".into(), 0.5),
                PanelAction::SetMicLevel(0.9),
            ]
        );
    }

    #[test]
    fn secret_never_prints_password_in_debug() {
        let mut s = Secret::default();
        s.typing().push_str("supersecret123");
        assert!(s.fits());
        assert!(!format!("{s:?}").contains("supersecret"));
    }
}
