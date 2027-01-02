//! Điều khiển công tắc Wi-Fi / Bluetooth / Chế độ máy bay (WinRT `Radio`) và
//! danh sách mạng Wi-Fi xung quanh (Native Wi-Fi `wlanapi.dll`), bao gồm kết nối
//! mạng đã lưu, mạng mở hoặc tạo profile WPA2/WPA3 mới với mật khẩu tạm thời được xóa sạch.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notchneik_core::panels::{networks, still_there, wipe, NetworkSnapshot, RadioState as Switch, Secret, WifiNetwork};
use windows::core::{GUID, PCWSTR};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
use windows::Win32::NetworkManagement::WiFi::{
    dot11_BSS_type_infrastructure, wlan_connection_mode_discovery_unsecure, wlan_connection_mode_profile, wlan_interface_state_connected,
    WlanCloseHandle, WlanConnect, WlanDeleteProfile, WlanDisconnect, WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList,
    WlanOpenHandle, WlanRegisterNotification, WlanScan, WlanSetProfile, DOT11_AUTH_ALGORITHM, DOT11_AUTH_ALGO_80211_OPEN,
    DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA3_SAE, DOT11_SSID, L2_NOTIFICATION_DATA, WLAN_AVAILABLE_NETWORK,
    WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_PARAMETERS,
    WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WLAN_NOTIFICATION_SOURCE_ACM, WLAN_NOTIFICATION_SOURCE_NONE, WLAN_PROFILE_USER,
};

use super::{toggles, wide, Msg};

struct Wlan(HANDLE);

impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, None);
        }
    }
}

struct Seen {
    wifi: WifiNetwork,
    ssid: DOT11_SSID,
    profile: Option<String>,
    auth: DOT11_AUTH_ALGORITHM,
}

impl Wlan {
    fn open() -> Option<Self> {
        let (mut version, mut handle) = (0u32, HANDLE::default());
        (unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } == 0).then_some(Wlan(handle))
    }

    fn card(&self) -> Option<GUID> {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if unsafe { WlanEnumInterfaces(self.0, None, &mut list) } != 0 || list.is_null() {
            return None;
        }
        unsafe {
            let all: &[WLAN_INTERFACE_INFO] = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize);
            let found = all
                .iter()
                .find(|i| i.isState == wlan_interface_state_connected)
                .or(all.first())
                .map(|i| i.InterfaceGuid);
            WlanFreeMemory(list as *const c_void);
            found
        }
    }

    fn seen(&self, card: &GUID) -> Result<Vec<Seen>, u32> {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        let code = unsafe { WlanGetAvailableNetworkList(self.0, card, 0, None, &mut list) };
        if code != 0 || list.is_null() {
            return Err(code);
        }
        unsafe {
            let all: &[WLAN_AVAILABLE_NETWORK] = std::slice::from_raw_parts((*list).Network.as_ptr(), (*list).dwNumberOfItems as usize);
            let out = all.iter().map(parse_seen).collect();
            WlanFreeMemory(list as *const c_void);
            Ok(out)
        }
    }
}

struct Ear {
    wlan: HANDLE,
    heard: Box<Heard>,
}

struct Heard {
    bell: Mutex<Sender<Msg>>,
    searching: AtomicBool,
}

const SCAN_DONE: [u32; 2] = [7, 8];
const CHANGED: [u32; 4] = [10, 11, 21, 26];

unsafe extern "system" fn on_news(data: *mut L2_NOTIFICATION_DATA, heard: *mut c_void) {
    let (code, heard) = ((*data).NotificationCode, &*(heard as *const Heard));
    let done = SCAN_DONE.contains(&code);
    if done {
        heard.searching.store(false, Ordering::Relaxed);
    }
    if done || CHANGED.contains(&code) {
        if let Ok(bell) = heard.bell.lock() {
            let _ = bell.send(Msg::Look);
        }
    }
}

impl Ear {
    fn open(wlan: &Wlan, bell: Sender<Msg>) -> Option<Self> {
        let heard = Box::new(Heard {
            bell: Mutex::new(bell),
            searching: AtomicBool::new(false),
        });
        let at: *const Heard = &*heard;
        let code = unsafe {
            WlanRegisterNotification(
                wlan.0,
                WLAN_NOTIFICATION_SOURCE_ACM,
                false,
                Some(on_news),
                Some(at as *const c_void),
                None,
                None,
            )
        };
        (code == 0).then_some(Ear { wlan: wlan.0, heard })
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        unsafe {
            WlanRegisterNotification(self.wlan, WLAN_NOTIFICATION_SOURCE_NONE, false, None, None, None, None);
        }
    }
}

fn parse_seen(n: &WLAN_AVAILABLE_NETWORK) -> Seen {
    let name = &n.dot11Ssid.ucSSID[..(n.dot11Ssid.uSSIDLength as usize).min(32)];
    let end = n.strProfileName.iter().position(|c| *c == 0).unwrap_or(n.strProfileName.len());
    let profile = String::from_utf16_lossy(&n.strProfileName[..end]);
    let profile = (n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 && !profile.is_empty()).then_some(profile);
    Seen {
        wifi: WifiNetwork {
            name: String::from_utf8_lossy(name).trim_matches('\0').to_string(),
            signal: n.wlanSignalQuality.min(100) as u8,
            secured: n.bSecurityEnabled.as_bool(),
            saved: profile.is_some(),
            connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
            typed: n.bSecurityEnabled.as_bool() && home_kind(n.dot11DefaultAuthAlgorithm).is_some(),
            plain: !n.bSecurityEnabled.as_bool() && n.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_80211_OPEN,
        },
        ssid: n.dot11Ssid,
        profile,
        auth: n.dot11DefaultAuthAlgorithm,
    }
}

static BEFORE: Mutex<Option<(Instant, Vec<WifiNetwork>)>> = Mutex::new(None);
const REMEMBER: Duration = Duration::from_secs(180);
const LOOK: Duration = Duration::from_millis(350);
const SEARCH_MAX: Duration = Duration::from_secs(5);

pub struct NetController {
    ear: Option<Ear>,
    asked: Option<Instant>,
    wlan: Option<Wlan>,
    failed: Arc<Mutex<Option<String>>>,
    quick_first: bool,
}

impl NetController {
    pub(super) fn open(bell: Sender<Msg>) -> Self {
        let wlan = Wlan::open();
        let mut net = Self {
            ear: wlan.as_ref().and_then(|w| Ear::open(w, bell)),
            asked: None,
            wlan,
            failed: Arc::default(),
            quick_first: true,
        };
        net.scan();
        net
    }

    pub fn scan(&mut self) {
        let Some((w, card)) = self.wlan.as_ref().and_then(|w| Some((w, w.card()?))) else {
            return;
        };
        if let Some(e) = &self.ear {
            e.heard.searching.store(true, Ordering::Relaxed);
        }
        let ok = unsafe { WlanScan(w.0, &card, None, None, None) } == 0;
        if !ok {
            if let Some(e) = &self.ear {
                e.heard.searching.store(false, Ordering::Relaxed);
            }
        }
        self.asked = ok.then(Instant::now);
    }

    fn searching(&self) -> bool {
        let going = self.ear.as_ref().is_none_or(|e| e.heard.searching.load(Ordering::Relaxed));
        going && self.asked.is_some_and(|t| t.elapsed() < SEARCH_MAX)
    }

    pub fn soon(&self) -> Option<Duration> {
        self.searching().then_some(LOOK)
    }

    pub fn read(&mut self) -> NetworkSnapshot {
        let (wifi, bluetooth) = radios();
        let card = self.wlan.as_ref().and_then(|w| Some((w, w.card()?)));
        let mut out = NetworkSnapshot {
            wifi: wifi.or(card.is_some().then_some(Switch::On)),
            bluetooth,
            dark_mode: toggles::is_dark_mode(),
            night_light: toggles::night_light(),
            power_mode: toggles::power_mode(),
            failed_ssid: self.failed.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            ..Default::default()
        };
        if !std::mem::take(&mut self.quick_first) && bluetooth == Some(Switch::On) {
            out.devices = super::bt::read();
        }
        if out.wifi == Some(Switch::On) {
            out.searching = self.searching();
            match card.map(|(w, g)| w.seen(&g)) {
                Some(Ok(all)) => {
                    let raw: Vec<WifiNetwork> = all.into_iter().map(|s| s.wifi).collect();
                    let mut before = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
                    out.networks = match &*before {
                        Some((at, old)) if out.searching && at.elapsed() < REMEMBER => still_there(raw, old),
                        _ => networks(raw),
                    };
                    if !out.searching {
                        *before = Some((Instant::now(), out.networks.clone()));
                    }
                }
                Some(Err(code)) => out.location_denied = code == ERROR_ACCESS_DENIED.0,
                None => {}
            }
        }
        out
    }

    pub fn join_with(&self, ssid_name: &str, secret: &Secret) {
        *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let (name, secret, failed) = (ssid_name.to_string(), secret.clone(), self.failed.clone());
        let bell = self.ear.as_ref().and_then(|e| e.heard.bell.lock().ok().map(|b| b.clone()));
        let work = move || {
            if let Err(e) = try_new_profile(&name, &secret) {
                crate::pwarn!("wifi: join failed ({e})");
                *failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(name);
            }
            if let Some(b) = bell {
                let _ = b.send(Msg::Look);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("notchneik-wifi".into()).spawn(work) {
            crate::pwarn!("wifi: thread failed ({e})");
        }
    }

    pub fn leave(&self) -> Result<(), String> {
        let wlan = self.wlan.as_ref().ok_or("no Wi-Fi service")?;
        let card = wlan.card().ok_or("no Wi-Fi adapter")?;
        match unsafe { WlanDisconnect(wlan.0, &card, None) } {
            0 => Ok(()),
            code => Err(format!("WlanDisconnect: {code}")),
        }
    }

    pub fn join(&self, name: &str) -> Result<(), String> {
        *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let wlan = self.wlan.as_ref().ok_or("no Wi-Fi service")?;
        let card = wlan.card().ok_or("no Wi-Fi adapter")?;
        let all = wlan.seen(&card).map_err(|c| format!("WlanGetAvailableNetworkList: {c}"))?;
        let mine: Vec<&Seen> = all.iter().filter(|s| s.wifi.name == name).collect();
        let profile = mine.iter().find_map(|s| s.profile.as_deref()).map(wide);
        let mut ssid = mine.first().ok_or("network disappeared")?.ssid;
        if profile.is_none() && mine.iter().any(|s| s.wifi.secured) {
            return Err("network requires password".into());
        }
        let p = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: if profile.is_some() {
                wlan_connection_mode_profile
            } else {
                wlan_connection_mode_discovery_unsecure
            },
            strProfile: profile.as_ref().map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr())),
            pDot11Ssid: if profile.is_some() { std::ptr::null_mut() } else { &mut ssid },
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        match unsafe { WlanConnect(wlan.0, &card, &p, None) } {
            0 => Ok(()),
            code => Err(format!("WlanConnect: {code}")),
        }
    }
}

fn home_kind(auth: DOT11_AUTH_ALGORITHM) -> Option<&'static str> {
    match auth {
        a if a == DOT11_AUTH_ALGO_RSNA_PSK => Some("WPA2PSK"),
        a if a == DOT11_AUTH_ALGO_WPA3_SAE => Some("WPA3SAE"),
        _ => None,
    }
}

fn profile_xml(name: &str, ssid: &[u8], kind: Option<&str>, password: &str) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    };
    let hex: String = ssid.iter().map(|b| format!("{b:02X}")).collect();
    let (name, key) = (esc(name), esc(password));
    let (kind, cipher, key_xml) = match kind {
        Some(k) => (
            k,
            "AES",
            format!("<sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{key}</keyMaterial></sharedKey>"),
        ),
        None => ("open", "none", String::new()),
    };
    format!(
        "<?xml version=\"1.0\"?>\
         <WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name>\
         <SSIDConfig><SSID><hex>{hex}</hex><name>{name}</name></SSID></SSIDConfig>\
         <connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security><authEncryption><authentication>{kind}</authentication><encryption>{cipher}</encryption>\
         <useOneX>false</useOneX></authEncryption>{key_xml}</security></MSM></WLANProfile>"
    )
}

const JOIN_WAIT: Duration = Duration::from_secs(15);

fn try_new_profile(name: &str, secret: &Secret) -> Result<(), String> {
    let wlan = Wlan::open().ok_or("no Wi-Fi service")?;
    let card = wlan.card().ok_or("no Wi-Fi adapter")?;
    let all = wlan.seen(&card).map_err(|c| format!("scan failed ({c})"))?;
    let mine = || all.iter().filter(|s| s.wifi.name == name);
    if mine().any(|s| s.profile.is_some()) {
        return Err("profile already saved".into());
    }
    let home = mine().find_map(|s| Some((s, Some(home_kind(s.auth)?))));
    let open = || mine().find(|s| s.wifi.plain).map(|s| (s, None));
    let (net, kind) = home.or_else(open).ok_or("network not found")?;
    let ssid = &net.ssid.ucSSID[..(net.ssid.uSSIDLength as usize).min(32)];
    let mut xml = profile_xml(name, ssid, kind, secret.show());
    let mut xml_w = wide(&xml);
    let name_w = wide(name);
    let set = |flags: u32| unsafe {
        let mut reason = 0u32;
        WlanSetProfile(
            wlan.0,
            &card,
            flags,
            PCWSTR(xml_w.as_ptr()),
            PCWSTR::null(),
            false,
            None,
            &mut reason,
        )
    };
    let mut code = set(0);
    if code == ERROR_ACCESS_DENIED.0 {
        code = set(WLAN_PROFILE_USER);
    }
    wipe(&mut xml);
    xml_w.fill(0);
    std::hint::black_box(&xml_w);
    if code != 0 {
        return Err(format!("WlanSetProfile: {code}"));
    }
    let p = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: wlan_connection_mode_profile,
        strProfile: PCWSTR(name_w.as_ptr()),
        pDot11Ssid: std::ptr::null_mut(),
        pDesiredBssidList: std::ptr::null_mut(),
        dot11BssType: dot11_BSS_type_infrastructure,
        dwFlags: 0,
    };
    let code = unsafe { WlanConnect(wlan.0, &card, &p, None) };
    let until = Instant::now() + JOIN_WAIT;
    while code == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(700));
        if wlan
            .seen(&card)
            .is_ok_and(|all| all.iter().any(|s| s.wifi.connected && s.wifi.name == name))
        {
            return Ok(());
        }
    }
    unsafe {
        WlanDeleteProfile(wlan.0, &card, PCWSTR(name_w.as_ptr()), None);
    }
    Err(format!("connection timed out ({code})"))
}

fn all_radios() -> windows::core::Result<Vec<Radio>> {
    Ok(Radio::GetRadiosAsync()?.get()?.into_iter().collect())
}

pub(super) fn radios() -> (Option<Switch>, Option<Switch>) {
    let all = all_radios().unwrap_or_default();
    let of = |kind: RadioKind| {
        let r = all.iter().find(|r| r.Kind() == Ok(kind))?;
        Some(match r.State() {
            Ok(RadioState::On) => Switch::On,
            Ok(RadioState::Disabled) => Switch::Locked,
            _ => Switch::Off,
        })
    };
    (of(RadioKind::WiFi), of(RadioKind::Bluetooth))
}

pub fn switch_radio(wifi: bool, on: bool) -> Result<(), String> {
    let kind = if wifi { RadioKind::WiFi } else { RadioKind::Bluetooth };
    let all = all_radios().map_err(|e| e.to_string())?;
    let radio = all.iter().find(|r| r.Kind() == Ok(kind)).ok_or("radio not present")?;
    let state = if on { RadioState::On } else { RadioState::Off };
    match radio.SetStateAsync(state).and_then(|op| op.get()).map_err(|e| e.to_string())? {
        RadioAccessStatus::Allowed => Ok(()),
        s => Err(format!("RadioAccessStatus: {}", s.0)),
    }
}

static FLYING: Mutex<Vec<RadioKind>> = Mutex::new(Vec::new());

pub fn set_airplane(on: bool) -> Result<(), String> {
    let all = all_radios().map_err(|e| e.to_string())?;
    let mut before = FLYING.lock().map_err(|e| e.to_string())?;
    let which: Vec<RadioKind> = if on {
        let lit = all.iter().filter(|r| r.State() == Ok(RadioState::On));
        *before = lit.filter_map(|r| r.Kind().ok()).collect();
        before.clone()
    } else {
        let known = std::mem::take(&mut *before);
        if known.is_empty() {
            vec![RadioKind::WiFi]
        } else {
            known
        }
    };
    let want = if on { RadioState::Off } else { RadioState::On };
    let mut out = Ok(());
    for r in all.iter().filter(|r| r.Kind().is_ok_and(|k| which.contains(&k))) {
        match r.SetStateAsync(want).and_then(|op| op.get()) {
            Ok(RadioAccessStatus::Allowed) => {}
            Ok(s) => out = Err(format!("radio denied: {}", s.0)),
            Err(e) => out = Err(format!("radio error: {e}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_escaped_wpa_profile_xml() {
        let xml = profile_xml("Tom & Co", b"Tom & Co", Some("WPA3SAE"), "a<b>\"c'd&");
        assert!(xml.contains("<hex>546F6D202620436F</hex><name>Tom &amp; Co</name>"));
        assert!(xml.contains("<keyMaterial>a&lt;b&gt;&quot;c&apos;d&amp;</keyMaterial>"));
        assert!(xml.contains("<authentication>WPA3SAE</authentication>"));
    }
}
