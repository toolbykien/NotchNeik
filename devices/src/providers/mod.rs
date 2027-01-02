// From BatTray by MertBak (MIT): src/providers/mod.rs, commit 79d359074db457733da8447898922a7eab877c66.
// What differs from upstream is marked "Brimsy:".

pub mod asus;
pub mod bluetooth;
pub mod community;
pub mod compx;
pub mod controllers;
pub mod corsair;
pub mod galaxy_buds;
pub mod hyperx;
pub mod logitech;
pub mod meetion;
mod nothing_ear;
pub mod oem;
pub mod power;
pub mod razer;
mod rfcomm;
pub mod sonix;
pub mod sony;
mod sony_headphones;
pub mod standard_hid;
pub mod steelseries;
pub mod vendor_gamepads;
pub mod wake_events;
pub mod xctech; // Brimsy: not upstream.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use crate::hid_util::{HidDeviceEntry, physical_id_hash, poll_stopped};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

/// Normalize a device name so wired USB and 2.4 GHz wireless dongle interfaces of the
/// same physical hardware (e.g. Razer Viper V3 Pro `00C0` + `00C1`) merge cleanly into one card.
fn normalize_device_name(name: &str) -> String {
    let mut s = name.trim().to_ascii_lowercase();
    for suffix in [
        " hyperpolling wireless dongle",
        " wireless dongle",
        " wireless receiver",
        " 4k dongle",
        " 8k dongle",
        " dongle",
        " receiver",
        " (wired)",
        " (wireless)",
        " (2.4g)",
        " 2.4g",
        " wired",
        " usb",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    s
}

fn device_priority(d: &DeviceBattery) -> (u8, u8, u8, u8) {
    let awake = u8::from(!d.is_inactive());
    let active_charge = u8::from(matches!(
        d.status,
        ChargeStatus::Charging | ChargeStatus::Full
    ));
    let has_pct = u8::from(d.percent.is_some());
    let wired = u8::from(d.connection == ConnectionType::Usb);
    (awake, active_charge, has_pct, wired)
}

fn merge_readings(first: DeviceBattery, second: DeviceBattery) -> DeviceBattery {
    let detail = |dev: &DeviceBattery| {
        !dev.is_inactive()
            && dev
                .battery_parts
                .and_then(|parts| parts.lowest_earbud())
                .is_some()
    };
    let (mut chosen, alternative) = if (detail(&second), device_priority(&second))
        > (detail(&first), device_priority(&first))
    {
        (second, first)
    } else {
        (first, second)
    };
    if !chosen.is_inactive()
        && !alternative.is_inactive()
        && let Some(other) = alternative.battery_parts
    {
        let parts = chosen.battery_parts.get_or_insert_with(Default::default);
        parts.left = parts.left.or(other.left);
        parts.right = parts.right.or(other.right);
        parts.case = parts.case.or(other.case);
    }
    if detail(&chosen)
        && let Some((percent, charging)) =
            chosen.battery_parts.and_then(|parts| parts.lowest_earbud())
    {
        chosen.percent = Some(percent);
        chosen.status = match (charging, percent, chosen.status) {
            (true, 100, _) => ChargeStatus::Full,
            (true, _, _) => ChargeStatus::Charging,
            (false, _, ChargeStatus::Unknown) => ChargeStatus::Unknown,
            _ => ChargeStatus::Discharging,
        };
    }
    chosen
}

fn deduplicate_physical_devices(devices: Vec<DeviceBattery>) -> Vec<DeviceBattery> {
    let mut by_id = HashMap::<String, DeviceBattery>::new();
    for dev in devices {
        if let Some(same) = by_id.get_mut(&dev.id) {
            *same = merge_readings(same.clone(), dev);
        } else {
            by_id.insert(dev.id.clone(), dev);
        }
    }
    by_id.into_values().collect()
}

/// Hide an asleep 2.4 GHz receiver slot (no live reading) when the same physical
/// multi-host device (e.g. Easy-Switch MX Keys S) is actively connected over Bluetooth.
fn drop_sleeping_dongle_duplicates_of_active_bt(devices: &mut Vec<DeviceBattery>) {
    let active_bt: Vec<(DeviceKind, String)> = devices
        .iter()
        .filter(|d| d.connection == ConnectionType::Bluetooth && !d.is_inactive())
        .map(|d| (d.kind, normalize_device_name(&d.name)))
        .filter(|(_, name)| !name.is_empty())
        .collect();
    if active_bt.is_empty() {
        return;
    }
    devices.retain(|d| {
        if !(d.connection == ConnectionType::Wireless24G
            && d.status == ChargeStatus::Sleeping
            && d.percent.is_none())
        {
            return true;
        }
        let dongle_name = normalize_device_name(&d.name);
        if dongle_name.is_empty() {
            return true;
        }
        !active_bt.iter().any(|(bt_kind, bt_name)| {
            let kind_ok = *bt_kind == d.kind || *bt_kind == DeviceKind::Bluetooth;
            let exact = *bt_name == dongle_name;
            let truncated = dongle_name.len() >= 10 && bt_name.starts_with(dongle_name.as_str());
            kind_ok && (exact || truncated)
        })
    });
}

fn prefer_live_sc900_connection(devices: &mut Vec<DeviceBattery>, scan_start: std::time::Instant) {
    if !devices
        .iter()
        .any(|dev| dev.name == oem::SC900_NAME && dev.connection == ConnectionType::Wireless24G)
    {
        return;
    }
    let alternate = devices.iter().any(|dev| {
        matches!(
            dev.connection,
            ConnectionType::Usb | ConnectionType::Bluetooth
        ) && dev.percent.is_some()
            && !dev.is_inactive()
            && dev
                .name
                .to_ascii_lowercase()
                .replace(' ', "")
                .contains("sc900pro")
    });
    if alternate {
        devices.retain(|dev| {
            !(dev.name == oem::SC900_NAME
                && dev.connection == ConnectionType::Wireless24G
                && (dev.last_seen < scan_start || dev.status == ChargeStatus::Sleeping))
        });
    }
}

// Brimsy: upstream also looks in its history on disk. Here the last level lives only as
// long as the program.
fn apply_sleep_cache(dev: &mut DeviceBattery, last_known: &mut HashMap<String, DeviceBattery>) {
    if dev.percent.is_some() {
        last_known.insert(dev.id.clone(), dev.clone());
    } else if dev.status == ChargeStatus::Sleeping
        && let Some(prev) = last_known.get(&dev.id)
        && prev.last_seen.elapsed() < Duration::from_secs(24 * 3600)
    {
        dev.percent = prev.percent;
    }
}

fn assign_physical_ids(devices: &mut [DeviceBattery]) -> Vec<(String, String)> {
    let mut legacy_ids = Vec::new();
    for dev in devices {
        let id = if let Some((legacy, instance)) = dev.id.split_once('@') {
            let id =
                if legacy.starts_with("logitech:") && dev.connection != ConnectionType::Bluetooth {
                    let slot = legacy.rsplit(':').next().unwrap_or(legacy);
                    format!("hid:{instance}:{slot}")
                } else if legacy == "asus:kb:1ace" {
                    format!("hid:{instance}:kb")
                } else {
                    format!("hid:{instance}")
                };
            legacy_ids.push((legacy.to_string(), id.clone()));
            id
        } else if let Some(container) = &dev.container_id
            && dev.id.starts_with("bt:")
        {
            let id = format!("hid:{:016x}", physical_id_hash(container));
            legacy_ids.push((dev.id.clone(), id.clone()));
            id
        } else {
            continue;
        };
        dev.id = id;
    }
    legacy_ids.sort_unstable();
    legacy_ids.dedup();
    legacy_ids
}

pub(crate) fn paused_hid(blocked: &HashSet<&str>, key: &str) -> bool {
    if blocked.is_empty() {
        return false;
    }
    let id = format!("hid:{:016x}", physical_id_hash(key));
    blocked.contains(id.as_str())
        || blocked.contains(format!("{id}:255").as_str())
        || blocked.contains(format!("{id}:hs").as_str())
}

/// Stateful poller that merges all providers, deduplicates by ContainerId and physical device identity,
/// and preserves the last known battery percentage for temporarily sleeping wireless devices.
// Brimsy: without pausing devices, switching providers off, history and time left.
pub struct DevicePoller {
    last_known: HashMap<String, DeviceBattery>,
    viper_v3_pro: razer::ViperV3ProIdentity,
    logitech: logitech::LogitechCache,
    stinger2: hyperx::Stinger2Cache,
    watchers: wake_events::Watchers,
    notify: Option<Arc<wake_events::Notify>>,
}

fn poll_provider(poll: impl FnOnce() -> Vec<DeviceBattery>) -> Vec<DeviceBattery> {
    if poll_stopped() {
        return Vec::new();
    }
    poll()
}

impl DevicePoller {
    pub fn new() -> Self {
        Self {
            last_known: HashMap::new(),
            viper_v3_pro: razer::ViperV3ProIdentity::default(),
            logitech: logitech::LogitechCache::default(),
            stinger2: hyperx::Stinger2Cache::default(),
            watchers: wake_events::Watchers::default(),
            notify: None,
        }
    }

    pub fn watch_events(&mut self, notify: Arc<wake_events::Notify>) {
        self.notify = Some(notify);
    }

    /// Brimsy: listens to the devices that announce themselves, apart from the poll.
    pub fn watch(&mut self, hid_devices: &[HidDeviceEntry]) {
        if let Some(notify) = &self.notify {
            let inventory = hid_devices
                .iter()
                .filter(|d| wake_events::supported(d))
                .cloned()
                .collect();
            self.watchers.reconcile(inventory, Arc::clone(notify));
        }
    }

    pub fn poll(
        &mut self,
        hid_devices: &[HidDeviceEntry],
        standard: bool,
        bluetooth_levels: bool,
    ) -> Vec<DeviceBattery> {
        let scan_start = std::time::Instant::now();
        let blocked = &HashSet::new();
        self.stinger2.retain_connected(hid_devices);
        self.viper_v3_pro.retain_connected(hid_devices);
        let mut devices = Vec::new();
        // Specific HID hardware providers first (richer telemetry: charging state, DualSense BT report, etc.)
        devices.extend(poll_provider(|| {
            razer::poll_razer(hid_devices, &mut self.viper_v3_pro)
        }));
        devices.extend(poll_provider(|| asus::poll_asus(hid_devices, blocked)));
        devices.extend(poll_provider(|| oem::poll(hid_devices, &self.watchers)));
        devices.extend(poll_provider(|| sonix::poll(hid_devices)));
        devices.extend(poll_provider(|| compx::poll_compx(hid_devices)));
        devices.extend(poll_provider(|| steelseries::poll_steelseries(hid_devices)));
        devices.extend(poll_provider(|| corsair::poll_corsair(hid_devices)));
        devices.extend(poll_provider(|| {
            hyperx::poll_hyperx(hid_devices, &mut self.stinger2)
        }));
        devices.extend(poll_provider(|| sony::poll_sony(hid_devices)));
        devices.extend(poll_provider(|| {
            logitech::poll_logitech_cached(hid_devices, blocked, &mut self.logitech)
        }));
        devices.extend(poll_provider(|| meetion::poll_meetion(hid_devices)));
        devices.extend(poll_provider(|| xctech::poll(hid_devices)));
        devices.extend(poll_provider(|| community::poll_community(hid_devices)));
        devices.extend(poll_provider(|| power::poll_power(hid_devices)));
        devices.extend(poll_provider(|| vendor_gamepads::poll(hid_devices)));
        devices.extend(poll_provider(|| controllers::poll_controllers(hid_devices)));
        devices.extend(
            poll_provider(|| bluetooth::poll_bluetooth(blocked, !bluetooth_levels))
                .into_iter()
                .filter(|dev| dev.status != ChargeStatus::Disconnected),
        );
        if standard {
            let found = poll_provider(|| standard_hid::poll(hid_devices, &devices));
            devices.extend(found);
        }
        if poll_stopped() {
            return Vec::new();
        }
        let _ = self.viper_v3_pro.reconcile(&mut devices);
        let _ = assign_physical_ids(&mut devices);
        devices = deduplicate_physical_devices(devices);
        prefer_live_sc900_connection(&mut devices, scan_start);
        drop_sleeping_dongle_duplicates_of_active_bt(&mut devices);
        for dev in &mut devices {
            apply_sleep_cache(dev, &mut self.last_known);
        }

        // Sort deterministically: Mouse -> Headset -> Gamepad -> Keyboard -> Speaker -> Phone -> Bluetooth, then by name
        devices.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        devices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn paused_placeholder(id: &str, name: &str) -> DeviceBattery {
        DeviceBattery {
            id: id.into(),
            name: name.into(),
            kind: DeviceKind::Bluetooth,
            connection: ConnectionType::Internal,
            percent: None,
            status: ChargeStatus::Paused,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        }
    }

    #[test]
    fn drops_sleeping_dongle_duplicate_when_bluetooth_is_active() {
        let make = |id: &str,
                    name: &str,
                    kind: DeviceKind,
                    connection: ConnectionType,
                    percent: Option<u8>,
                    status: ChargeStatus| DeviceBattery {
            id: id.into(),
            name: name.into(),
            kind,
            connection,
            percent,
            status,
            container_id: None,
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: Vec::new(),
            last_seen: Instant::now(),
        };
        let mut devices = vec![
            make(
                "bt:mxkeys",
                "MX Keys S",
                DeviceKind::Keyboard,
                ConnectionType::Bluetooth,
                Some(80),
                ChargeStatus::Discharging,
            ),
            make(
                "hid:rx:1",
                "MX Keys S",
                DeviceKind::Keyboard,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            make(
                "hid:rx:2",
                "G915 X",
                DeviceKind::Keyboard,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            make(
                "hid:m1",
                "Superlight",
                DeviceKind::Mouse,
                ConnectionType::Wireless24G,
                Some(70),
                ChargeStatus::Discharging,
            ),
            make(
                "hid:m2",
                "Superlight",
                DeviceKind::Mouse,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            // Truncated Bolt name (13 bytes) matches full active BT name.
            make(
                "hid:bolt:trunc",
                "MX Anywhere 3",
                DeviceKind::Mouse,
                ConnectionType::Wireless24G,
                None,
                ChargeStatus::Sleeping,
            ),
            make(
                "bt:anywhere",
                "MX Anywhere 3S",
                DeviceKind::Bluetooth,
                ConnectionType::Bluetooth,
                Some(70),
                ChargeStatus::Discharging,
            ),
        ];
        drop_sleeping_dongle_duplicates_of_active_bt(&mut devices);
        let ids: Vec<&str> = devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["bt:mxkeys", "hid:rx:2", "hid:m1", "hid:m2", "bt:anywhere"]
        );
    }

    #[test]
    fn normalizes_dongle_suffixes() {
        assert_eq!(
            normalize_device_name("Razer Viper V2 Pro Wireless Dongle"),
            normalize_device_name("Razer Viper V2 Pro")
        );
    }

    #[test]
    fn a_sleeping_device_keeps_its_last_level() {
        let mut last_known = HashMap::new();
        let mut awake = test_device(
            "one",
            "c",
            ConnectionType::Wireless24G,
            ChargeStatus::Discharging,
        );
        let mut asleep = DeviceBattery {
            percent: None,
            status: ChargeStatus::Sleeping,
            ..awake.clone()
        };
        apply_sleep_cache(&mut asleep, &mut last_known);
        assert_eq!(asleep.percent, None);
        apply_sleep_cache(&mut awake, &mut last_known);
        apply_sleep_cache(&mut asleep, &mut last_known);
        assert_eq!(asleep.percent, Some(63));
    }

    fn test_device(
        id: &str,
        container: &str,
        connection: ConnectionType,
        status: ChargeStatus,
    ) -> DeviceBattery {
        DeviceBattery {
            id: id.into(),
            name: "Same model".into(),
            kind: DeviceKind::Mouse,
            connection,
            status,
            percent: Some(63),
            container_id: Some(container.into()),
            eta_minutes: None,
            since_charge_mins: None,
            battery_parts: None,
            history_points: vec![],
            last_seen: Instant::now(),
        }
    }

    #[test]
    fn sc900_cached_receiver_yields_to_live_usb_and_bluetooth() {
        let mut radio = test_device(
            "radio",
            "rx",
            ConnectionType::Wireless24G,
            ChargeStatus::Discharging,
        );
        radio.name = oem::SC900_NAME.into();
        let next = radio.last_seen + Duration::from_secs(180);
        for (connection, name) in [
            (ConnectionType::Usb, oem::SC900_NAME),
            (ConnectionType::Bluetooth, "SC900PRO"),
        ] {
            let mut alt = test_device("alt", "alternate", connection, ChargeStatus::Charging);
            alt.name = name.into();
            let mut devices = vec![radio.clone(), alt.clone()];
            prefer_live_sc900_connection(&mut devices, next);
            assert_eq!(devices.len(), 1);
            assert_eq!(devices[0].id, "alt");
            alt.name = "Different mouse".into();
            let mut devices = vec![radio.clone(), alt];
            prefer_live_sc900_connection(&mut devices, next);
            assert_eq!(devices.len(), 2);
        }
    }

    #[test]
    fn same_model_different_containers_are_not_merged() {
        let mut observed = vec![
            test_device(
                "mouse:radio@abc",
                "one",
                ConnectionType::Wireless24G,
                ChargeStatus::Sleeping,
            ),
            test_device(
                "mouse:radio@def",
                "two",
                ConnectionType::Wireless24G,
                ChargeStatus::Discharging,
            ),
            test_device(
                "mouse:wired@123",
                "three",
                ConnectionType::Usb,
                ChargeStatus::Charging,
            ),
        ];
        let _ = assign_physical_ids(&mut observed);
        assert_eq!(deduplicate_physical_devices(observed).len(), 3);
    }

    #[test]
    fn shared_container_keeps_identity_through_transport_changes() {
        let mut wireless = vec![test_device(
            "mouse:radio@abc",
            "one",
            ConnectionType::Wireless24G,
            ChargeStatus::Discharging,
        )];
        let mut wired = vec![test_device(
            "mouse:wired@abc",
            "one",
            ConnectionType::Usb,
            ChargeStatus::Charging,
        )];
        assert_eq!(
            assign_physical_ids(&mut wireless),
            vec![("mouse:radio".into(), "hid:abc".into())]
        );
        assert_eq!(
            assign_physical_ids(&mut wired),
            vec![("mouse:wired".into(), "hid:abc".into())]
        );
        assert_eq!(wireless[0].id, wired[0].id);
        wireless.extend(wired);
        let observed = deduplicate_physical_devices(wireless);
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].status, ChargeStatus::Charging);
    }

    #[test]
    fn same_model_without_container_ids_stays_separate() {
        let mut radio = test_device(
            "radio",
            "unknown",
            ConnectionType::Wireless24G,
            ChargeStatus::Sleeping,
        );
        let mut wired = test_device(
            "wired",
            "unknown",
            ConnectionType::Usb,
            ChargeStatus::Charging,
        );
        radio.container_id = None;
        wired.container_id = None;
        assert_eq!(deduplicate_physical_devices(vec![radio, wired]).len(), 2);
    }

    #[test]
    fn logitech_bluetooth_uses_the_same_identity_as_windows_battery_data() {
        let key = "test-container";
        let direct = test_device(
            &format!("logitech:b378:255@{:016x}", physical_id_hash(key)),
            key,
            ConnectionType::Bluetooth,
            ChargeStatus::Discharging,
        );
        let generic = test_device(
            "bt:test-container",
            key,
            ConnectionType::Bluetooth,
            ChargeStatus::Discharging,
        );
        let mut devices = vec![direct, generic];
        assign_physical_ids(&mut devices);
        assert_eq!(deduplicate_physical_devices(devices).len(), 1);
    }

    #[test]
    fn case_only_telemetry_survives_merging_with_a_generic_reading() {
        let generic = test_device(
            "shared",
            "shared",
            ConnectionType::Bluetooth,
            ChargeStatus::Unknown,
        );
        let mut case_only = generic.clone();
        case_only.battery_parts = Some(crate::model::BatteryParts {
            case: Some((42, false)),
            ..Default::default()
        });
        let merged = merge_readings(generic, case_only);
        assert_eq!(merged.percent, Some(63));
        assert_eq!(
            merged.battery_parts.and_then(|parts| parts.case),
            Some((42, false))
        );
    }

    #[test]
    fn detailed_battery_source_supplies_both_parts_and_summary() {
        let mut detailed = test_device(
            "one",
            "shared",
            ConnectionType::Bluetooth,
            ChargeStatus::Unknown,
        );
        detailed.percent = Some(80);
        detailed.battery_parts = Some(crate::model::BatteryParts {
            left: Some((30, false)),
            right: Some((70, false)),
            case: None,
        });
        let generic = test_device("one", "shared", ConnectionType::Usb, ChargeStatus::Charging);
        let merged = merge_readings(generic, detailed);
        assert_eq!(merged.percent, Some(30));
        assert!(merged.battery_parts.is_some());
    }

    #[test]
    fn pause_blocks_only_the_selected_physical_device_or_logitech_slot() {
        let key = "receiver A";
        let receiver = format!("hid:{:016x}", physical_id_hash(key));
        let blocked = HashSet::from([receiver.as_str()]);
        assert!(paused_hid(&blocked, key));
        assert!(!paused_hid(&blocked, "receiver B"));
        let slot = format!("{receiver}:4");
        assert!(!paused_hid(&HashSet::from([slot.as_str()]), key));
        let direct = format!("{receiver}:255");
        assert!(paused_hid(&HashSet::from([direct.as_str()]), key));
    }
    use crate::model::BatteryParts;

    #[test]
    fn audit_complementary_earbud_reports_keep_both_sides() {
        let mut left = paused_placeholder("hid:buds", "Earbuds");
        left.status = ChargeStatus::Discharging;
        left.battery_parts = Some(BatteryParts {
            left: Some((80, false)),
            ..Default::default()
        });
        left.percent = Some(80);
        let mut right = left.clone();
        right.battery_parts = Some(BatteryParts {
            right: Some((12, false)),
            ..Default::default()
        });
        right.percent = Some(12);
        let merged = merge_readings(left, right);
        assert_eq!(
            merged.battery_parts.and_then(|parts| parts.right),
            Some((12, false)),
            "the weaker earbud and its low-battery condition are lost"
        );
        assert_eq!(merged.percent, Some(12));
    }

    #[test]
    fn asus_omni_mouse_and_keyboard_keep_distinct_physical_ids() {
        let mut mouse = paused_placeholder("asus:1ace@deadbeefdeadbeef", "ROG Mouse");
        mouse.connection = ConnectionType::Wireless24G;
        mouse.status = ChargeStatus::Discharging;
        mouse.percent = Some(77);
        mouse.container_id = Some("omni-cid".into());

        let mut kb = paused_placeholder("asus:kb:1ace@deadbeefdeadbeef", "ROG Keyboard");
        kb.kind = DeviceKind::Keyboard;
        kb.connection = ConnectionType::Wireless24G;
        kb.status = ChargeStatus::Discharging;
        kb.percent = Some(55);
        kb.container_id = Some("omni-cid".into());

        let mut devices = vec![mouse, kb];
        assign_physical_ids(&mut devices);
        let deduped = deduplicate_physical_devices(devices);
        assert_eq!(deduped.len(), 2);
        let ids: HashSet<&str> = deduped.iter().map(|d| d.id.as_str()).collect();
        assert!(ids.contains("hid:deadbeefdeadbeef"));
        assert!(ids.contains("hid:deadbeefdeadbeef:kb"));

        let mut standalone_kb = paused_placeholder("asus:kb:1a85@cafebabecafebabe", "ROG Azoth");
        standalone_kb.kind = DeviceKind::Keyboard;
        standalone_kb.connection = ConnectionType::Wireless24G;
        standalone_kb.status = ChargeStatus::Discharging;
        standalone_kb.percent = Some(80);
        let mut standalone = vec![standalone_kb];
        assign_physical_ids(&mut standalone);
        assert_eq!(standalone[0].id, "hid:cafebabecafebabe");

        let omni_kb_paused = format!("hid:{:016x}:kb", physical_id_hash("omni-cid"));
        assert!(!paused_hid(
            &HashSet::from([omni_kb_paused.as_str()]),
            "omni-cid"
        ));
    }
}
