//! Thiết bị ngoại vi không có cảm biến báo pin (chuột có dây, bàn phím cơ cắm cáp,
//! tai nghe USB hoặc đầu thu không dây chưa hỗ trợ đọc pin): chỉ lấy thông tin sẵn có
//! khi Windows liệt kê HID mà không gửi gói tin thăm dò nào.

use super::hid::HidInfo;
use notchneik_core::devices::{DeviceId, DeviceKind, DeviceReading, Link, Source, Via};
use notchneik_core::t;
use std::collections::{BTreeMap, HashSet};

/// Khóa bảo mật FIDO khai báo như bàn phím nhưng không phải thiết bị ngoại vi thông thường.
const FIDO_PAGE: u16 = 0xF1D0;
const LOGITECH: u16 = 0x046D;

/// Chỉ nhận thiết bị HID cắm cổng USB ngoài (Bluetooth do `BluetoothService` quản lý,
/// tay cầm Xbox `IG_` do `Windows.Gaming.Input` quản lý).
fn plugged_in(i: &HidInfo) -> bool {
    let id = i.instance_id.to_ascii_uppercase();
    id.starts_with("HID\\VID_") && !id.contains("IG_")
}

fn is_receiver(name: &str) -> bool {
    let n = name.to_lowercase();
    ["receiver", "dongle", "2.4g"].iter().any(|w| n.contains(w))
}

fn kind_of(all: &[&HidInfo], name: &str) -> Option<DeviceKind> {
    let at = |page, usage| {
        all.iter()
            .filter(|i| (i.collection.usage_page, i.collection.usage) == (page, usage))
            .map(|i| i.interface().unwrap_or(0))
            .min()
    };
    let (mouse, keys, headset) = (at(0x01, 0x02), at(0x01, 0x06), at(0x0B, 0x05));
    let n = name.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| n.contains(w));
    match (mouse, keys) {
        (None, None) => headset.map(|_| DeviceKind::Headset),
        (Some(_), _) if says(&["mouse"]) => Some(DeviceKind::Mouse),
        (_, Some(_)) if says(&["keyboard", "keypad"]) => Some(DeviceKind::Keyboard),
        _ if headset.is_some() || says(&["headset", "headphone"]) => Some(DeviceKind::Headset),
        (Some(m), Some(k)) if k < m => Some(DeviceKind::Keyboard),
        (Some(_), _) => Some(DeviceKind::Mouse),
        (None, Some(_)) => Some(DeviceKind::Keyboard),
    }
}

fn plain_name(kind: DeviceKind, wireless: bool) -> &'static str {
    match (kind, wireless) {
        (DeviceKind::Mouse, true) => t!("Wireless mouse", "Chuột không dây"),
        (DeviceKind::Mouse, false) => t!("Mouse", "Chuột"),
        (DeviceKind::Keyboard, true) => t!("Wireless keyboard", "Bàn phím không dây"),
        (DeviceKind::Keyboard, false) => t!("Keyboard", "Bàn phím"),
        _ => t!("Headphones", "Tai nghe"),
    }
}

/// Liệt kê các thiết bị đang cắm mà chưa có bộ đọc pin nào đảm nhận (`answered`).
pub fn round(infos: &[HidInfo], answered: &HashSet<String>) -> Vec<DeviceReading> {
    let mut by: BTreeMap<&str, Vec<&HidInfo>> = BTreeMap::new();
    for i in infos.iter().filter(|i| plugged_in(i)) {
        if let Some(g) = i.container.as_deref().filter(|g| !answered.contains(*g)) {
            by.entry(g).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for (guid, all) in by {
        if all.iter().any(|i| i.collection.usage_page == FIDO_PAGE) {
            continue;
        }
        let name = all.iter().find_map(|i| i.product.as_deref()).unwrap_or_default().trim();
        let receiver = is_receiver(name);
        let quiet = notchneik_devices::tells_who_is_there;
        let c = &all[0].collection;
        if quiet(c.vid, c.pid) || (receiver && c.vid == LOGITECH) {
            continue;
        }
        let Some(kind) = kind_of(&all, name) else { continue };
        let named = !receiver && !name.is_empty();
        out.push(DeviceReading {
            id: DeviceId::container(guid, None),
            source: Source::Present,
            name: if named {
                name.to_string()
            } else {
                plain_name(kind, receiver).to_string()
            },
            kind,
            battery: None,
            parts: Default::default(),
            asleep: false,
            link: Link {
                via: Some(if receiver { Via::Receiver } else { Via::Usb }),
                address: None,
            },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchneik_core::devices::table::Collection;

    const A: &str = "{AAAAAAAA-0000-1111-2222-333344445555}";

    fn info(usb: (u16, u16), mi: u8, usage: (u16, u16), name: &str) -> HidInfo {
        HidInfo {
            path: vec![0],
            collection: Collection {
                vid: usb.0,
                pid: usb.1,
                usage_page: usage.0,
                usage: usage.1,
                input_len: 0,
                output_len: 0,
                feature_len: 0,
            },
            instance_id: format!("HID\\VID_{:04X}&PID_{:04X}&MI_{mi:02X}\\7&0", usb.0, usb.1),
            container: Some(A.into()),
            product: (!name.is_empty()).then(|| name.to_string()),
        }
    }

    const USB: (u16, u16) = (0x1234, 0x0001);
    const MOUSE: (u16, u16) = (1, 2);
    const KEYS: (u16, u16) = (1, 6);

    fn seen(infos: &[HidInfo]) -> Vec<(DeviceKind, String, Option<Via>)> {
        let all = round(infos, &HashSet::new());
        all.into_iter().map(|r| (r.kind, r.name, r.link.via)).collect()
    }

    #[test]
    fn wired_mouse_appears_once_without_battery() {
        let infos = [info(USB, 0, MOUSE, "Example Mouse "), info(USB, 1, KEYS, "Example Mouse ")];
        let r = round(&infos, &HashSet::new());
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].name.as_str(), r[0].kind), ("Example Mouse", DeviceKind::Mouse));
        assert!(r[0].battery.is_none() && !r[0].asleep && r[0].source == Source::Present);
        assert_eq!(r[0].link.via, Some(Via::Usb));
    }

    #[test]
    fn first_interface_or_name_determines_kind() {
        let kind = |a, b, name| seen(&[info(USB, 0, a, name), info(USB, 1, b, name)])[0].0;
        assert_eq!(kind(KEYS, MOUSE, "X75"), DeviceKind::Keyboard);
        assert_eq!(kind(MOUSE, KEYS, "G3"), DeviceKind::Mouse);
        assert_eq!(kind(KEYS, MOUSE, "Example Gaming Mouse"), DeviceKind::Mouse);
        assert_eq!(seen(&[info(USB, 3, (0x0B, 5), "H1")])[0].0, DeviceKind::Headset);
        assert!(seen(&[info(USB, 3, (0x0C, 1), "Webcam")]).is_empty());
    }

    #[test]
    fn receiver_gets_wireless_fallback_name() {
        let r = seen(&[info(USB, 0, MOUSE, "2.4G Receiver")]);
        assert_eq!(r[0].2, Some(Via::Receiver));
        assert_eq!(r[0].1, plain_name(DeviceKind::Mouse, true));
    }

    #[test]
    fn answered_or_non_peripheral_devices_are_excluded() {
        let mouse = info(USB, 0, MOUSE, "Example Mouse");
        assert!(round(std::slice::from_ref(&mouse), &HashSet::from([A.to_string()])).is_empty());
        let mut inside = mouse.clone();
        inside.container = None;
        let mut bluetooth = mouse.clone();
        bluetooth.instance_id = "HID\\{00001812-0000-1000-8000-00805F9B34FB}_DEV_VID&021234".into();
        let mut pad = mouse;
        pad.instance_id = "HID\\VID_045E&PID_028E&IG_00\\8&0".into();
        assert!(seen(&[inside, bluetooth, pad]).is_empty());
        assert!(seen(&[info(USB, 0, KEYS, "Key"), info(USB, 1, (FIDO_PAGE, 1), "Key")]).is_empty());
        assert!(seen(&[info((LOGITECH, 0xC52B), 1, MOUSE, "USB Receiver")]).is_empty());
        assert!(seen(&[info((0x248A, 0x5C2F), 0, MOUSE, "")]).is_empty());
    }
}
