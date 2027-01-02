// From BatTray by MertBak (MIT): src/providers/power.rs, commit 79d359074db457733da8447898922a7eab877c66.
// What differs from upstream is marked "Brimsy:".

use std::collections::HashSet;
use std::time::Instant;

use crate::hid_util::{HidDeviceEntry, HidHandle};
use crate::model::{ChargeStatus, ConnectionType, DeviceBattery, DeviceKind};

/// Parse standard USB HID Power Device Class (`UsagePage 0x0084`) battery feature reports.
pub(crate) fn parse_ups_feature_reply(report_id: u8, buf: &[u8]) -> Option<(u8, ChargeStatus)> {
    if buf.len() < 2 || buf.iter().all(|&b| b == 0) {
        return None;
    }
    let pct = if buf[0] == report_id {
        *buf.get(1)?
    } else {
        buf[0]
    };
    if pct > 100 {
        return None;
    }
    let status = if buf.len() >= 3 {
        let flags = buf[2];
        if (flags & 0x04) != 0 {
            ChargeStatus::Discharging
        } else if (flags & 0x01) != 0 {
            if pct >= 100 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        } else if pct >= 100 {
            ChargeStatus::Full
        } else {
            ChargeStatus::Discharging
        }
    } else if pct >= 100 {
        ChargeStatus::Full
    } else {
        ChargeStatus::Discharging
    };
    Some((pct, status))
}

// Brimsy: the laptop's own battery is read elsewhere; only the UPS part is here.
pub fn poll_power(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery> {
    let mut out = Vec::new();

    let mut seen_ups: HashSet<&str> = HashSet::new();
    for entry in hid_devices {
        if entry.usage_page != 0x0084 || entry.feature_len < 2 {
            continue;
        }
        if seen_ups.contains(entry.physical_key()) {
            continue;
        }
        let Some(handle) = HidHandle::open_feature(&entry.path) else {
            continue;
        };
        let len = (entry.feature_len as usize).clamp(2, 65);
        for &report_id in &[0x0Cu8, 0x08u8, 0x0Du8] {
            let mut buf = vec![0u8; len];
            buf[0] = report_id;
            if handle.get_feature(&mut buf)
                && let Some((pct, status)) = parse_ups_feature_reply(report_id, &buf)
            {
                let name = if entry.product.trim().is_empty() {
                    "USB UPS".to_string()
                } else {
                    entry.product.trim().to_string()
                };
                seen_ups.insert(entry.physical_key());
                out.push(DeviceBattery {
                    id: entry.stable_id(format!("ups:{:04x}:{:04x}", entry.vid, entry.pid)),
                    name,
                    kind: DeviceKind::Ups,
                    connection: ConnectionType::Usb,
                    percent: Some(pct),
                    status,
                    container_id: entry.container_id.clone(),
                    eta_minutes: None,
                    since_charge_mins: None,
                    battery_parts: None,
                    history_points: Vec::new(),
                    last_seen: Instant::now(),
                });
                break;
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usb_ups_hid_feature_report() {
        assert_eq!(
            parse_ups_feature_reply(0x0C, &[0x0C, 92, 0x01]),
            Some((92, ChargeStatus::Charging))
        );
        assert_eq!(
            parse_ups_feature_reply(0x0C, &[0x0C, 78, 0x04]),
            Some((78, ChargeStatus::Discharging))
        );
        assert_eq!(parse_ups_feature_reply(0x0C, &[0x0C, 255, 0x00]), None);
    }
}
