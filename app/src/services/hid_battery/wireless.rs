//! Bộ đọc pin thiết bị không dây 2.4 GHz / có dây dựa trên BatTray (`notchneik-devices`):
//! hỗ trợ chuột, bàn phím, tai nghe, tay cầm và UPS từ Razer, ASUS, SteelSeries,
//! Corsair, HyperX, Keychron, 8BitDo, GameSir, Sony DualSense/DualShock, Glorious,
//! Pulsar, Lamzu, Endgame Gear, Attack Shark, Ajazz, VXE/ATK, MCHOSE, Aula, Royal Kludge...
//! Chạy tuần tự trên luồng `notchneik-hidbat` để không tranh chấp phản hồi HID.

use super::hid::{HidInfo, ROOT_CONTAINER};
use notchneik_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Link, Parts, Source, Via};
use notchneik_core::t;
use notchneik_devices::{Connection, Extra, Kind, Part, Poller, Reading};
use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub struct Wireless {
    poller: Poller,
}

/// Kết quả đọc của một lượt quét BatTray.
#[derive(Default)]
pub struct Found {
    pub readings: Vec<DeviceReading>,
    /// Mã Vendor ID của các tay cầm đã được BatTray đọc pin trực tiếp.
    pub pad_makers: Vec<u16>,
}

impl Wireless {
    /// `stop` ngắt sớm lượt quét khi thoát; `wake` gọi khi thiết bị tự phát tín hiệu thức dậy.
    pub fn new(stop: Arc<AtomicBool>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let mut poller = Poller::new(stop, Extra::default());
        poller.on_wake(wake);
        Self { poller }
    }

    /// Cho biết có đầu thu nào không tự báo sự kiện kết nối chuột/phím và trạng thái hiện diện.
    pub fn all_here(&self) -> Option<bool> {
        self.poller.all_here()
    }

    /// Hỏi riêng các đầu thu im lặng: trả về `true` nếu trạng thái hiện diện vừa thay đổi.
    pub fn changed(&mut self) -> bool {
        self.poller.changed()
    }

    /// Chạy một lượt đọc, bỏ qua các container đã được bộ đọc Logitech HID++ xử lý (`done`).
    pub fn round(&mut self, done: &[DeviceReading]) -> Found {
        let leave: HashSet<String> = done.iter().filter_map(|r| r.id.guid()).map(unbraced).collect();
        let mut found = Found::default();
        for r in self.poller.poll(&leave) {
            if let (Kind::Gamepad, Some((maker, _))) = (r.kind, r.usb) {
                found.pad_makers.push(maker);
            }
            found.readings.push(translate(r));
        }
        found
    }
}

impl Found {
    /// Kiểm tra xem thiết bị của collection `info` đã được BatTray đọc trong lượt này chưa.
    pub fn covers(&self, info: &HidInfo) -> bool {
        let id = match &info.container {
            Some(g) => return self.readings.iter().any(|r| r.id.guid() == Some(g)),
            None => DeviceId::hid(info.collection.vid, info.collection.pid, None),
        };
        self.readings.iter().any(|r| r.id == id)
    }
}

fn braced(guid: &str) -> String {
    format!("{{{guid}}}").to_uppercase()
}

fn unbraced(guid: &str) -> String {
    guid.trim_matches(['{', '}']).to_lowercase()
}

fn id_of(r: &Reading) -> DeviceId {
    let guid = r.container.as_deref().map(braced).filter(|g| g != ROOT_CONTAINER);
    match (guid, r.slot.as_deref(), r.usb) {
        (Some(g), Some("hs"), _) => DeviceId::container(&g, Some(0xFF)),
        (Some(g), Some(slot), _) => DeviceId::sibling(&g, slot),
        (Some(g), None, _) => DeviceId::container(&g, None),
        (None, slot, Some((vid, pid))) => DeviceId::hid(vid, pid, slot.and_then(|s| s.parse().ok())),
        (None, ..) => DeviceId(r.id.clone()),
    }
}

fn translate(r: Reading) -> DeviceReading {
    let level = |p: Option<Part>| p.map(|p| p.percent).filter(|p| *p <= 100);
    // Khi đang ngủ, để `None` để `DeviceBook` bảo toàn mức pin và thời điểm thấy gần nhất.
    let percent = r.percent.filter(|p| *p <= 100 && !r.sleeping);
    DeviceReading {
        id: id_of(&r),
        source: Source::Vendor,
        kind: match r.kind {
            Kind::Mouse => DeviceKind::Mouse,
            Kind::Keyboard => DeviceKind::Keyboard,
            Kind::Headset => DeviceKind::Headset,
            Kind::Gamepad => DeviceKind::Gamepad,
            Kind::Speaker | Kind::Ups | Kind::Other => DeviceKind::Other,
        },
        battery: percent.map(|percent| Battery {
            percent,
            charging: r.charging,
        }),
        parts: if percent.is_some() {
            Parts {
                left: level(r.left),
                right: level(r.right),
                case: level(r.case),
            }
        } else {
            Parts::default()
        },
        asleep: r.sleeping,
        link: Link {
            via: Some(match r.connection {
                Connection::Radio => Via::Receiver,
                Connection::Bluetooth => Via::Bluetooth,
                Connection::Cable => Via::Cable,
            }),
            address: None,
        },
        name: match r.name.as_str() {
            notchneik_devices::UNNAMED_MOUSE => t!("Wireless mouse", "Chuột không dây").to_string(),
            _ => r.name,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchneik_core::devices::table::Collection;

    const GUID: &str = "0a1b2c3d-0000-1111-2222-333344445555";
    const BRACED: &str = "{0A1B2C3D-0000-1111-2222-333344445555}";

    fn mouse(container: Option<&str>, slot: Option<&str>) -> Reading {
        Reading {
            id: "hid:00000000000000ff".into(),
            container: container.map(Into::into),
            slot: slot.map(Into::into),
            usb: Some((0x1532, 0x00C1)),
            name: "Mouse".into(),
            kind: Kind::Mouse,
            connection: Connection::Radio,
            percent: Some(55),
            charging: Some(false),
            sleeping: false,
            left: None,
            right: None,
            case: None,
        }
    }

    #[test]
    fn device_ids_match_other_readers() {
        let id = |c, s| id_of(&mouse(c, s)).0;
        assert_eq!(id(Some(GUID), None), format!("ctr:{BRACED}"));
        assert_eq!(id(Some(GUID), Some("2")), DeviceId::container(BRACED, Some(2)).0);
        assert_eq!(id(Some(GUID), Some("hs")), DeviceId::container(BRACED, Some(255)).0);
        assert_eq!(id(Some(GUID), Some("kb")), format!("ctr:{BRACED}#kb"));
        assert_eq!(id(None, None), "hid:1532:00C1");
        let inside = unbraced(ROOT_CONTAINER);
        assert_eq!(id(Some(&inside), None), "hid:1532:00C1");
        assert_eq!(unbraced(BRACED), GUID);
    }

    #[test]
    fn asleep_leaves_old_level_to_book() {
        let mut r = mouse(Some(GUID), None);
        r.sleeping = true;
        let r = translate(r);
        assert!(r.asleep && r.battery.is_none());
        let mut wrong = mouse(Some(GUID), None);
        wrong.percent = Some(255);
        assert_eq!(translate(wrong).battery, None);
    }

    #[test]
    fn covers_already_read_collections() {
        let info = |container: Option<&str>, pid| HidInfo {
            path: vec![0],
            collection: Collection {
                vid: 0x1532,
                pid,
                usage_page: 0xFF00,
                usage: 1,
                input_len: 0,
                output_len: 0,
                feature_len: 0,
            },
            instance_id: String::new(),
            container: container.map(Into::into),
            product: None,
        };
        let found = Found {
            readings: vec![translate(mouse(Some(GUID), Some("1"))), translate(mouse(None, None))],
            pad_makers: Vec::new(),
        };
        assert!(found.covers(&info(Some(BRACED), 1)));
        assert!(!found.covers(&info(Some("{OTHER}"), 0xC1)));
        assert!(found.covers(&info(None, 0xC1)));
        assert!(!found.covers(&info(None, 0xC2)));
    }
}
