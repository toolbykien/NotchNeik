//! Liệt kê thiết bị Bluetooth đã ghép đôi, đọc mức pin và kết nối / ngắt kết nối
//! nhanh tai nghe hoặc loa Bluetooth thông qua `IKsControl::KsProperty` trên driver
//! âm thanh Bluetooth của Windows.
//!
//! Hàm [`link_soon`] cũng được trang Thiết bị (Devices) sử dụng để ngắt kết nối nhanh
//! tai nghe Bluetooth mà không chặn luồng UI.

use notchneik_core::panels::{bt_devices, BtDevice};
use windows::core::{Interface, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiCreateDeviceInfoList, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    SetupDiGetDevicePropertyW, SetupDiOpenDeviceInfoW, DIGCF_PRESENT, GUID_DEVCLASS_BLUETOOTH, GUID_DEVCLASS_SYSTEM, HDEVINFO,
    SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{DEVPROPKEY, DEVPROPTYPE, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_GUID};
use windows::Win32::Media::Audio::{
    eAll, eCapture, IDeviceTopology, IMMDevice, IMMEndpoint, DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_UNPLUGGED,
};
use windows::Win32::Media::KernelStreaming::{IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_TYPE_GET};
use windows::Win32::System::Com::CLSCTX_ALL;

use super::sound::{enumerator, id_of, owned};
use super::wide;

fn is_hex12(s: &[u8]) -> bool {
    s.len() == 12 && s.iter().all(u8::is_ascii_hexdigit)
}

/// Trích xuất địa chỉ MAC 12 ký tự hex từ ID WinRT (kết thúc bằng `-aa:bb:cc:dd:ee:ff`).
pub fn address_of(id: &str) -> Option<String> {
    let tail = id.rsplit('-').next()?;
    let hex: String = tail.chars().filter(|c| *c != ':').collect();
    (tail.len() == 17 && is_hex12(hex.as_bytes())).then(|| hex.to_ascii_uppercase())
}

/// Trích xuất địa chỉ MAC 12 ký tự hex từ Device Instance ID hoặc Audio Filter ID (`DEV_...` hoặc `&...`).
pub fn address_in(id: &str) -> Option<String> {
    let b = id.as_bytes();
    let mut found = None;
    for i in 0..b.len().saturating_sub(11) {
        if !is_hex12(&b[i..i + 12]) || b.get(i + 12).is_some_and(u8::is_ascii_alphanumeric) {
            continue;
        }
        let before = &b[..i];
        if before.last() == Some(&b'&') || (i >= 4 && before[i - 4..].eq_ignore_ascii_case(b"dev_")) {
            found = Some(id[i..i + 12].to_ascii_uppercase());
        }
    }
    found
}

/// Đọc danh sách thiết bị Bluetooth đã ghép đôi kèm trạng thái âm thanh và pin.
pub fn read() -> Vec<BtDevice> {
    let ends: Vec<End> = walk().into_iter().map(|(e, _)| e).collect();
    let bats = batteries();
    let mut raw = found(true);
    raw.extend(found(false));
    let mut out = bt_devices(raw);
    for d in out.iter_mut().filter(|d| !d.address.is_empty()) {
        d.battery = bats.iter().find(|(a, _)| *a == d.address).map(|b| b.1);
        if let Some(playing) = sound_of(&d.address, &ends) {
            d.audio = true;
            d.connected &= playing;
        }
    }
    bt_devices(out)
}

/// Tra cứu địa chỉ MAC âm thanh Bluetooth theo PnP Container GUID `{...}` (dùng cho trang Thiết bị).
pub fn audio_address_by_container(container_guid: &str) -> Option<(String, bool)> {
    let ends: Vec<End> = walk().into_iter().map(|(e, _)| e).collect();
    let norm = container_guid.trim_matches(['{', '}']).to_ascii_uppercase();
    for e in &ends {
        let Some(bytes) = e.container else { continue };
        let g = GUID::from_values(
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            u16::from_le_bytes([bytes[4], bytes[5]]),
            u16::from_le_bytes([bytes[6], bytes[7]]),
            [bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]],
        );
        let gs = format!("{g:?}").trim_matches(['{', '}']).to_ascii_uppercase();
        if gs == norm {
            if let Some(addr) = owner(e, &ends) {
                let connected = sound_of(addr, &ends).unwrap_or(false);
                return Some((addr.to_string(), connected));
            }
        }
    }
    None
}

fn found(paired: bool) -> Vec<BtDevice> {
    let on = BluetoothConnectionStatus::Connected;
    let selectors: [windows::core::Result<HSTRING>; 2] = if paired {
        [
            BluetoothDevice::GetDeviceSelectorFromPairingState(true),
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
        ]
    } else {
        [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(on),
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(on),
        ]
    };
    let mut out = Vec::new();
    for sel in selectors.into_iter().flatten() {
        let Ok(all) = DeviceInformation::FindAllAsyncAqsFilter(&sel).and_then(|op| op.get()) else {
            continue;
        };
        for d in all {
            let name = d.Name().map(|n| n.to_string()).unwrap_or_default();
            if name.trim().is_empty() {
                continue;
            }
            let address = d.Id().ok().and_then(|id| address_of(&id.to_string())).unwrap_or_default();
            out.push(BtDevice {
                address,
                name,
                connected: !paired,
                ..Default::default()
            });
        }
    }
    out
}

struct DevInfo(HDEVINFO);

impl Drop for DevInfo {
    fn drop(&mut self) {
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

fn blank() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA {
        cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    }
}

const PROP_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};

const PROP_CONTAINER: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c),
    pid: 2,
};

fn batteries() -> Vec<(String, u8)> {
    let mut out: Vec<(String, u8)> = Vec::new();
    for class in [GUID_DEVCLASS_BLUETOOTH, GUID_DEVCLASS_SYSTEM] {
        unsafe {
            let Ok(set) = SetupDiGetClassDevsW(Some(&class), PCWSTR::null(), None, DIGCF_PRESENT) else {
                continue;
            };
            let set = DevInfo(set);
            for index in 0.. {
                let mut dev = blank();
                if SetupDiEnumDeviceInfo(set.0, index, &mut dev).is_err() {
                    break;
                }
                let (mut kind, mut level) = (DEVPROPTYPE::default(), [0u8; 1]);
                let read = SetupDiGetDevicePropertyW(set.0, &dev, &PROP_BATTERY, &mut kind, Some(&mut level), None, 0);
                let mut id = [0u16; 512];
                if read.is_err() || kind != DEVPROP_TYPE_BYTE || SetupDiGetDeviceInstanceIdW(set.0, &dev, Some(&mut id), None).is_err() {
                    continue;
                }
                let end = id.iter().position(|c| *c == 0).unwrap_or(id.len());
                if let Some(address) = address_in(&String::from_utf16_lossy(&id[..end])) {
                    if !out.iter().any(|(a, _)| *a == address) {
                        out.push((address, level[0].min(100)));
                    }
                }
            }
        }
    }
    out
}

const A2DP: &str = "0000110b";

#[derive(Clone, Debug, Default)]
struct End {
    address: Option<String>,
    filter: String,
    capture: bool,
    active: bool,
    container: Option<[u8; 16]>,
}

fn owner<'a>(end: &'a End, all: &'a [End]) -> Option<&'a str> {
    end.address.as_deref().or_else(|| {
        let c = end.container?;
        all.iter().filter(|o| o.container == Some(c)).find_map(|o| o.address.as_deref())
    })
}

fn sound_of(address: &str, all: &[End]) -> Option<bool> {
    let mine: Vec<&End> = all.iter().filter(|e| owner(e, all) == Some(address)).collect();
    let playing = mine.iter().any(|e| e.active && (e.capture || e.filter.contains(A2DP)));
    (!mine.is_empty()).then_some(playing)
}

unsafe fn container_of(endpoint: &str) -> Option<[u8; 16]> {
    let set = DevInfo(SetupDiCreateDeviceInfoList(None, None).ok()?);
    let node = wide(&format!(r"SWD\MMDEVAPI\{endpoint}"));
    let mut dev = blank();
    SetupDiOpenDeviceInfoW(set.0, PCWSTR(node.as_ptr()), None, 0, Some(&mut dev)).ok()?;
    let (mut kind, mut id) = (DEVPROPTYPE::default(), [0u8; 16]);
    SetupDiGetDevicePropertyW(set.0, &dev, &PROP_CONTAINER, &mut kind, Some(&mut id), None, 0).ok()?;
    (kind == DEVPROP_TYPE_GUID).then_some(id)
}

fn walk() -> Vec<(End, windows::core::Result<IMMDevice>)> {
    let mut out = Vec::new();
    let Ok(all) = enumerator() else { return out };
    unsafe {
        let states = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
        let Ok(list) = all.EnumAudioEndpoints(eAll, states) else {
            return out;
        };
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(endpoint) = list.Item(i) else { continue };
            let filter = endpoint
                .Activate::<IDeviceTopology>(CLSCTX_ALL, None)
                .and_then(|t| t.GetConnector(0))
                .and_then(|c| c.GetDeviceIdConnectedTo());
            let Ok(PWSTR(raw)) = filter else { continue };
            let id = owned(PWSTR(raw));
            if !id.to_ascii_lowercase().contains("bth") {
                continue;
            }
            let device = all.GetDevice(&HSTRING::from(id.as_str()));
            let end = End {
                address: address_in(&id),
                capture: endpoint
                    .cast::<IMMEndpoint>()
                    .and_then(|e| e.GetDataFlow())
                    .is_ok_and(|f| f == eCapture),
                active: endpoint.GetState().is_ok_and(|s| s == DEVICE_STATE_ACTIVE),
                filter: id.to_ascii_lowercase(),
                container: container_of(&id_of(&endpoint)),
            };
            out.push((end, device));
        }
    }
    out
}

const BT_AUDIO: GUID = GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d);
const KS_RECONNECT: u32 = 0;
const KS_DISCONNECT: u32 = 1;

/// Kết nối hoặc ngắt kết nối thiết bị âm thanh Bluetooth trên một luồng MTA ngắn (không chặn UI).
pub fn link_soon(address: String, on: bool, done_cb: Option<Box<dyn FnOnce() + Send>>) {
    let spawned = std::thread::Builder::new().name("notchneik-btlink".into()).spawn(move || {
        let _com = crate::services::http::MtaGuard::new();
        if let Err(e) = link(&address, on) {
            crate::pwarn!("bt-audio: {e}");
        }
        if let Some(cb) = done_cb {
            cb();
        }
    });
    if let Err(e) = spawned {
        crate::pwarn!("bt-audio: failed to spawn thread ({e})");
    }
}

/// Yêu cầu driver âm thanh Bluetooth kết nối (`on = true`) hoặc ngắt kết nối (`on = false`).
pub fn link(address: &str, on: bool) -> Result<(), String> {
    let request = KSIDENTIFIER {
        Anonymous: KSIDENTIFIER_0 {
            Anonymous: KSIDENTIFIER_0_0 {
                Set: BT_AUDIO,
                Id: if on { KS_RECONNECT } else { KS_DISCONNECT },
                Flags: KSPROPERTY_TYPE_GET,
            },
        },
    };
    let (ends, filters): (Vec<End>, Vec<_>) = walk().into_iter().unzip();
    let mut asked: Vec<&str> = Vec::new();
    let (mut taken, mut refused) = (0, None);
    for (end, filter) in ends.iter().zip(filters) {
        if owner(end, &ends) != Some(address) || asked.contains(&end.filter.as_str()) {
            continue;
        }
        asked.push(&end.filter);
        let mut returned = 0u32;
        let done = filter.and_then(|f| unsafe {
            let control = f.Activate::<IKsControl>(CLSCTX_ALL, None)?;
            control.KsProperty(
                &request,
                std::mem::size_of::<KSIDENTIFIER>() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
            )
        });
        match done {
            Ok(()) => taken += 1,
            Err(e) => refused = Some(format!("Bluetooth audio KsProperty: {:#010x}", e.code().0)),
        }
    }
    match taken {
        0 => Err(refused.unwrap_or_else(|| "Bluetooth device has no audio endpoints".into())),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_mac_addresses_from_winrt_and_instance_ids() {
        let winrt = "BluetoothLE#BluetoothLE00:1a:7d:da:71:13-f0:0d:ca:fe:00:01";
        assert_eq!(address_of(winrt).as_deref(), Some("F00DCAFE0001"));
        assert_eq!(address_of("Bluetooth#Bluetooth00:1a:7d:da:71:13"), None);
        assert_eq!(address_in(r"BTHLE\DEV_f00dcafe0001\8&2a3b4c5d&0").as_deref(), Some("F00DCAFE0001"));
        let classic = r"BTHENUM\{0000110B-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0D58\7&1EBF1D05&0&94DB56ABCDEF_C00000000";
        assert_eq!(address_in(classic).as_deref(), Some("94DB56ABCDEF"));
    }
}
