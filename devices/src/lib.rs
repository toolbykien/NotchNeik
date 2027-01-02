//! The battery of wireless mice, keyboards, headsets, controllers and UPSs, read from
//! the devices themselves.
//!
//! Almost everything here is BatTray by MertBak, <https://github.com/MertBak/battray>,
//! version 2.22.0, commit 79d359074db457733da8447898922a7eab877c66, under the MIT
//! licence:
//!
//! > Copyright (c) 2026 MertBak
//!
//! The full text is in `tools/third_party_extra.txt` and `THIRD-PARTY-LICENSES.txt`.
//! The files keep their names, their code and their English comments so that later
//! versions can be merged; what differs is marked "Brimsy:". `lib.rs` and
//! `diagnostics.rs` are Brimsy's.
//!
//! Left out on purpose:
//! - asking devices BatTray does not know (its probe of unknown devices, and what its
//!   Razer, ASUS, SteelSeries and CompX readers send to products they do not list);
//! - switching off an idle Bluetooth controller, making a PlayStation controller send its
//!   full reports, and waking an AJAZZ mouse;
//! - Phone Link, profiles written by the user, history and time left, the laptop's own
//!   battery, XInput, the reports for an issue, settings, tray, updates and network.
//!
//! So a reader only writes to vendors, products and usage pages it knows, and only
//! what asks for the battery, the state of the link or the name.

#[cfg(windows)]
mod diagnostics;
#[cfg(windows)]
mod hid_util;
#[cfg(windows)]
#[allow(dead_code)] // BatTray's window uses more of it than Brimsy does.
mod model;
#[cfg(windows)]
mod providers;

#[cfg(windows)]
pub use poller::{Extra, Poller};
/// How a mouse is called when its receiver does not say the model.
#[cfg(windows)]
pub use providers::xctech::UNNAMED as UNNAMED_MOUSE;
/// Whether that receiver is asked if its mouse is there: silent, it stands alone.
#[cfg(windows)]
pub use providers::xctech::is_receiver as tells_who_is_there;

/// What a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Keyboard,
    Headset,
    Gamepad,
    Speaker,
    Ups,
    Other,
}

/// How a device is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    /// Through its own receiver.
    Radio,
    Bluetooth,
    Cable,
}

/// One earbud, or the case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub percent: u8,
    pub charging: bool,
}

/// One device in one look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The same for as long as the device stays on the same receiver or port.
    pub id: String,
    /// The PnP container Windows gives the physical device, `xxxxxxxx-xxxx-…`.
    pub container: Option<String>,
    /// Which device of the container it is, when a receiver serves several.
    pub slot: Option<String>,
    /// USB vendor and product.
    pub usb: Option<(u16, u16)>,
    pub name: String,
    pub kind: Kind,
    pub connection: Connection,
    /// While `sleeping`, the last level it told, if any.
    pub percent: Option<u8>,
    /// `None` when the device does not say.
    pub charging: Option<bool>,
    pub sleeping: bool,
    pub left: Option<Part>,
    pub right: Option<Part>,
    pub case: Option<Part>,
}

#[cfg(windows)]
mod poller {
    use super::{Connection, Kind, Part, Reading};
    use crate::hid_util::{self, HidDeviceEntry};
    use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};
    use crate::providers::DevicePoller;
    use std::collections::HashSet;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    /// What can be read besides the makers' own protocols. All off by default: a program
    /// that already reads them would talk to a device twice.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Extra {
        /// The battery usage of the HID standard.
        pub standard_hid: bool,
        /// Windows' own level of Bluetooth devices, and the GATT battery service. Without
        /// it only earbuds that tell left, right and case apart are read.
        pub bluetooth: bool,
    }

    /// Reads all supported devices, one after the other. Make it on the thread that
    /// polls, which must not be the window's: a device that does not answer takes time.
    pub struct Poller {
        devices: DevicePoller,
        extra: Extra,
    }

    impl Poller {
        /// `stop` ends a look that is under way, within some 50 ms.
        pub fn new(stop: Arc<AtomicBool>, extra: Extra) -> Self {
            hid_util::set_poll_stop(stop);
            Self {
                devices: DevicePoller::new(),
                extra,
            }
        }

        /// Calls `wake`, on a thread of its own, when a mouse or keyboard that announces
        /// it wakes up, falls asleep or tells a new level. Those threads exist only while
        /// such a device is there, and sleep until it says something.
        pub fn on_wake(&mut self, wake: impl Fn() + Send + Sync + 'static) {
            self.devices.watch_events(Arc::new(move |_| wake()));
        }

        /// One look at everything. Devices of the containers in `leave` are not touched;
        /// they are written as in [`Reading::container`]. Empty when it was stopped.
        pub fn poll(&mut self, leave: &HashSet<String>) -> Vec<Reading> {
            let mut hid = hid_util::enumerate_hid_devices();
            // Also those in `leave`: whoever reads them wants to know when they wake up.
            self.devices.watch(&hid);
            hid.retain(|d| d.container_id.as_ref().is_none_or(|c| !leave.contains(c)));
            let devices = self
                .devices
                .poll(&hid, self.extra.standard_hid, self.extra.bluetooth);
            devices.into_iter().map(|d| reading(d, &hid)).collect()
        }

        /// Whether there is a receiver that does not tell when its mouse comes or goes,
        /// and if so whether each had its mouse at the last look.
        pub fn all_here(&self) -> Option<bool> {
            crate::providers::xctech::all_here()
        }

        /// Asks only those receivers, some milliseconds: true when it is worth a look.
        pub fn changed(&mut self) -> bool {
            crate::providers::xctech::changed()
        }
    }

    /// `hid:<hash of the container or path>[:slot]`, or another id without a slot.
    fn split_id(id: &str) -> (Option<u64>, Option<&str>) {
        let Some(rest) = id.strip_prefix("hid:") else {
            return (None, None);
        };
        let (hash, slot) = match rest.split_once(':') {
            Some((hash, slot)) => (hash, Some(slot)),
            None => (rest, None),
        };
        (u64::from_str_radix(hash, 16).ok(), slot)
    }

    fn reading(d: DeviceBattery, hid: &[HidDeviceEntry]) -> Reading {
        let (hash, slot) = split_id(&d.id);
        // A mouse on its cable can carry the id of its receiver: the id decides.
        let entry = hash.and_then(|hash| {
            hid.iter()
                .find(|e| hid_util::physical_id_hash(e.physical_key()) == hash)
        });
        let part = |p: Option<(u8, bool)>| p.map(|(percent, charging)| Part { percent, charging });
        let parts = d.battery_parts.unwrap_or_default();
        Reading {
            container: entry
                .map(|e| e.container_id.clone())
                .unwrap_or_else(|| d.container_id.clone()),
            slot: slot.map(str::to_owned),
            usb: entry.map(|e| (e.vid, e.pid)),
            kind: match d.kind {
                DeviceKind::Mouse => Kind::Mouse,
                DeviceKind::Keyboard => Kind::Keyboard,
                DeviceKind::Headset => Kind::Headset,
                DeviceKind::Gamepad => Kind::Gamepad,
                DeviceKind::Speaker => Kind::Speaker,
                DeviceKind::Ups => Kind::Ups,
                DeviceKind::Phone | DeviceKind::Bluetooth | DeviceKind::Laptop => Kind::Other,
            },
            connection: match d.connection {
                ConnectionType::Wireless24G => Connection::Radio,
                ConnectionType::Bluetooth | ConnectionType::PhoneLink => Connection::Bluetooth,
                ConnectionType::Usb | ConnectionType::Internal => Connection::Cable,
            },
            percent: d.percent,
            charging: match d.status {
                ChargeStatus::Charging => Some(true),
                ChargeStatus::Discharging | ChargeStatus::Full => Some(false),
                _ => None,
            },
            sleeping: d.is_inactive(),
            left: part(parts.left),
            right: part(parts.right),
            case: part(parts.case),
            id: d.id,
            name: d.name,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::Instant;

        fn entry(container: &str, pid: u16) -> HidDeviceEntry {
            HidDeviceEntry {
                path: vec![0],
                path_str: String::new(),
                vid: 0x1532,
                pid,
                usage_page: 1,
                usage: 2,
                input_len: 0,
                output_len: 0,
                feature_len: 91,
                product: String::new(),
                container_id: Some(container.into()),
            }
        }

        fn device(id: String, container: &str, status: ChargeStatus) -> DeviceBattery {
            DeviceBattery {
                id,
                name: "Mouse".into(),
                kind: DeviceKind::Mouse,
                connection: ConnectionType::Usb,
                percent: Some(60),
                status,
                container_id: Some(container.into()),
                eta_minutes: None,
                since_charge_mins: None,
                history_points: Vec::new(),
                battery_parts: None,
                last_seen: Instant::now(),
            }
        }

        #[test]
        fn an_id_tells_the_device_and_its_slot() {
            assert_eq!(split_id("hid:00000000000000ff"), (Some(255), None));
            assert_eq!(split_id("hid:00000000000000ff:3"), (Some(255), Some("3")));
            assert_eq!(split_id("hid:00000000000000ff:kb"), (Some(255), Some("kb")));
            assert_eq!(split_id("bt:somewhere"), (None, None));
        }

        #[test]
        fn a_mouse_on_its_cable_keeps_the_place_of_its_receiver() {
            let hid = [entry("receiver", 0xC1), entry("cable", 0xC0)];
            let id = format!("hid:{:016x}", hid_util::physical_id_hash("receiver"));
            let r = reading(device(id, "cable", ChargeStatus::Charging), &hid);
            assert_eq!(r.container.as_deref(), Some("receiver"));
            assert_eq!(r.usb, Some((0x1532, 0xC1)));
            assert_eq!((r.charging, r.sleeping), (Some(true), false));
        }

        #[test]
        fn full_and_asleep_are_not_charging() {
            let r = |status| reading(device("bt:a".into(), "a", status), &[]);
            assert_eq!(r(ChargeStatus::Full).charging, Some(false));
            assert_eq!(r(ChargeStatus::Unknown).charging, None);
            let asleep = r(ChargeStatus::Sleeping);
            assert!(asleep.sleeping && asleep.charging.is_none());
            assert_eq!(asleep.container.as_deref(), Some("a"));
        }
    }
}
