//! Sổ thiết bị: lưu giá trị đọc gần nhất từ mỗi nguồn cho từng thiết bị và
//! quyết định thông tin hiển thị (spec 5.2): ưu tiên nguồn đang thức có pin có
//! độ ưu tiên cao nhất; nếu không có thì chọn nguồn đang ngủ có pin; cuối cùng
//! là thiết bị ngoại vi không có cảm biến pin (`Source::Present`).

use super::{Device, DeviceId, DeviceReading, Link, Source};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct DeviceBook {
    entries: BTreeMap<DeviceId, BTreeMap<Source, (DeviceReading, f64)>>,
}

impl DeviceBook {
    /// `true` nếu thông tin hiển thị thay đổi (tên, %, các phần tai nghe, trạng thái sạc, đang ngủ).
    pub fn upsert(&mut self, mut r: DeviceReading, now_s: f64) -> bool {
        let before = self.get(&r.id).map(|d| shown(&d));
        let sources = self.entries.entry(r.id.clone()).or_default();
        let mut seen = now_s;
        if r.battery.is_none() {
            // Không phản hồi: giữ lại giá trị gần nhất của nguồn đó.
            if let Some((old, old_seen)) = sources.get(&r.source) {
                if old.battery.is_some() {
                    r.battery = old.battery;
                    r.parts = old.parts;
                    seen = *old_seen;
                }
            }
        }
        sources.insert(r.source, (r.clone(), seen));
        before != self.get(&r.id).map(|d| shown(&d))
    }

    /// Xóa dữ liệu đọc của nguồn đó; thiết bị bị xóa nếu không còn nguồn nào.
    pub fn gone(&mut self, id: &DeviceId, source: Source) -> bool {
        let Some(sources) = self.entries.get_mut(id) else {
            return false;
        };
        let removed = sources.remove(&source).is_some();
        if sources.is_empty() {
            self.entries.remove(id);
        }
        removed
    }

    pub fn get(&self, id: &DeviceId) -> Option<Device> {
        let sources = self.entries.get(id)?;
        // BTreeMap theo Source: thứ tự chính là mức độ ưu tiên.
        let (best, seen_s) = sources
            .values()
            .find(|(r, _)| r.battery.is_some() && !r.asleep)
            .or_else(|| sources.values().find(|(r, _)| r.battery.is_some()))
            .or_else(|| sources.values().next())?;
        let name = sources
            .values()
            .map(|(r, _)| r.name.as_str())
            .find(|n| !n.is_empty())
            .unwrap_or_default()
            .to_string();
        let link = Link {
            via: best.link.via,
            address: sources.values().find_map(|(r, _)| r.link.address.clone()),
        };
        Some(Device {
            id: id.clone(),
            name,
            kind: best.kind,
            battery: best.battery,
            parts: best.parts,
            asleep: best.asleep,
            seen_s: *seen_s,
            source: best.source,
            link,
        })
    }

    /// Các thiết bị không bị ẩn, xếp từ pin thấp đến cao; thiết bị không báo pin ở cuối.
    pub fn visible(&self, hidden: &[String]) -> Vec<Device> {
        let mut v: Vec<Device> = self
            .entries
            .keys()
            .filter(|id| !hidden.contains(&id.0))
            .filter_map(|id| self.get(id))
            .collect();
        v.sort_by_key(|d| (d.battery.is_none(), d.battery.map(|b| b.percent)));
        v
    }

    /// Lấy `max` thiết bị có pin đầu tiên từ `visible` và số lượng thiết bị có pin còn dư ("+N").
    pub fn bar(&self, hidden: &[String], max: usize) -> (Vec<Device>, usize) {
        let mut v = self.visible(hidden);
        v.retain(|d| d.battery.is_some());
        let rest = v.len().saturating_sub(max);
        v.truncate(max);
        (v, rest)
    }

    /// Xóa toàn bộ trạng thái (khi tắt tính năng).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Tất cả thiết bị, gồm cả thiết bị ẩn, xếp theo tên (cho danh sách Cài đặt).
    pub fn all(&self) -> Vec<Device> {
        let mut v: Vec<Device> = self.entries.keys().filter_map(|id| self.get(id)).collect();
        v.sort_by_key(|a| a.name.to_lowercase());
        v
    }
}

/// Phần thông tin hiển thị của thiết bị: chỉ đổi khi các trường này đổi, không theo thời gian.
fn shown(d: &Device) -> (String, super::DeviceKind, Option<super::Battery>, super::Parts, bool, super::Link) {
    (d.name.clone(), d.kind, d.battery, d.parts, d.asleep, d.link.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Battery, DeviceKind, Parts};

    fn reading(id: &str, source: Source, pct: Option<u8>) -> DeviceReading {
        DeviceReading {
            id: DeviceId(id.into()),
            source,
            name: format!("{id}-{source:?}"),
            kind: DeviceKind::Mouse,
            battery: pct.map(|p| Battery {
                percent: p,
                charging: None,
            }),
            parts: Default::default(),
            asleep: false,
            link: Default::default(),
        }
    }

    fn pcts(v: &[Device]) -> Vec<Option<u8>> {
        v.iter().map(|d| d.battery.map(|b| b.percent)).collect()
    }

    #[test]
    fn merges_two_sources_by_container() {
        let mut b = DeviceBook::default();
        let id = DeviceId::container("g", None);
        b.upsert(reading(&id.0, Source::Bluetooth, Some(70)), 1.0);
        b.upsert(reading(&id.0, Source::Vendor, Some(72)), 2.0);
        let v = b.visible(&[]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].battery.unwrap().percent, 72);
        assert_eq!(v[0].source, Source::Vendor);
    }

    #[test]
    fn higher_priority_without_battery_does_not_hide_lower_one() {
        let mut b = DeviceBook::default();
        b.upsert(reading("ctr:g", Source::Vendor, None), 1.0);
        b.upsert(reading("ctr:g", Source::Bluetooth, Some(33)), 1.0);
        assert_eq!(b.get(&DeviceId("ctr:g".into())).unwrap().battery.unwrap().percent, 33);
    }

    #[test]
    fn asleep_keeps_last_battery() {
        let mut b = DeviceBook::default();
        b.upsert(reading("ctr:g", Source::Vendor, Some(40)), 5.0);
        let mut asleep = reading("ctr:g", Source::Vendor, None);
        asleep.asleep = true;
        assert!(b.upsert(asleep, 9.0));
        let d = b.get(&DeviceId("ctr:g".into())).unwrap();
        assert_eq!(d.battery.unwrap().percent, 40);
        assert!(d.asleep);
        assert_eq!(d.seen_s, 5.0);
    }

    #[test]
    fn each_earbud_is_kept_while_they_sleep() {
        let mut b = DeviceBook::default();
        let mut buds = reading("ctr:g", Source::Vendor, Some(40));
        buds.parts = Parts {
            left: Some(40),
            right: Some(70),
            case: None,
        };
        assert!(b.upsert(buds.clone(), 1.0));
        buds.parts.right = Some(69);
        assert!(b.upsert(buds.clone(), 2.0));
        let mut asleep = reading("ctr:g", Source::Vendor, None);
        asleep.asleep = true;
        b.upsert(asleep, 3.0);
        assert_eq!(b.get(&buds.id).unwrap().parts, buds.parts);
        b.upsert(reading("ctr:g", Source::Bluetooth, Some(60)), 4.0);
        assert_eq!(b.get(&buds.id).unwrap().parts, Parts::default());
    }

    #[test]
    fn an_awake_reading_beats_an_old_asleep_one() {
        let mut b = DeviceBook::default();
        b.upsert(reading("ctr:g", Source::Vendor, Some(80)), 1.0);
        let mut asleep = reading("ctr:g", Source::Vendor, None);
        asleep.asleep = true;
        b.upsert(asleep, 2.0);
        b.upsert(reading("ctr:g", Source::Bluetooth, Some(40)), 3.0);
        let d = b.get(&DeviceId("ctr:g".into())).unwrap();
        assert_eq!(d.battery.unwrap().percent, 40);
        assert!(!d.asleep);
        assert_eq!(d.source, Source::Bluetooth);
    }

    #[test]
    fn clear_forgets_everything() {
        let mut b = DeviceBook::default();
        b.upsert(reading("ctr:g", Source::Vendor, Some(80)), 1.0);
        b.clear();
        assert!(b.all().is_empty());
    }

    #[test]
    fn same_value_is_not_a_change() {
        let mut b = DeviceBook::default();
        assert!(b.upsert(reading("ctr:g", Source::Vendor, Some(40)), 1.0));
        assert!(!b.upsert(reading("ctr:g", Source::Vendor, Some(40)), 2.0));
        assert!(b.upsert(reading("ctr:g", Source::Vendor, Some(39)), 3.0));
    }

    #[test]
    fn bar_takes_two_lowest_with_battery_and_counts_rest() {
        let mut b = DeviceBook::default();
        b.upsert(reading("a", Source::Vendor, Some(80)), 1.0);
        b.upsert(reading("b", Source::Vendor, Some(10)), 1.0);
        b.upsert(reading("c", Source::Vendor, Some(50)), 1.0);
        b.upsert(reading("d", Source::Present, None), 1.0);
        assert_eq!(pcts(&b.visible(&[])), vec![Some(10), Some(50), Some(80), None]);
        let (shown, rest) = b.bar(&[], 2);
        assert_eq!(pcts(&shown), vec![Some(10), Some(50)]);
        assert_eq!(rest, 1);
    }

    #[test]
    fn hidden_are_left_out() {
        let mut b = DeviceBook::default();
        b.upsert(reading("ctr:g", Source::Vendor, Some(10)), 1.0);
        b.upsert(reading("ctr:h", Source::Vendor, Some(20)), 1.0);
        let hidden = vec!["ctr:g".to_string()];
        assert_eq!(b.visible(&hidden).len(), 1);
        assert_eq!(b.bar(&hidden, 2), (b.visible(&hidden), 0));
        assert_eq!(b.all().len(), 2);
    }

    #[test]
    fn gone_removes_only_that_source() {
        let mut b = DeviceBook::default();
        let id = DeviceId("ctr:g".into());
        b.upsert(reading(&id.0, Source::Bluetooth, Some(60)), 1.0);
        b.upsert(reading(&id.0, Source::Vendor, Some(62)), 1.0);
        assert!(b.gone(&id, Source::Vendor));
        assert_eq!(b.get(&id).unwrap().battery.unwrap().percent, 60);
        assert!(b.gone(&id, Source::Bluetooth));
        assert_eq!(b.get(&id), None);
        assert!(!b.gone(&id, Source::Bluetooth));
    }

    #[test]
    fn name_comes_from_the_best_source_that_has_one() {
        let mut b = DeviceBook::default();
        let mut v = reading("ctr:g", Source::Vendor, Some(5));
        v.name = String::new();
        b.upsert(v, 1.0);
        let mut bt = reading("ctr:g", Source::Bluetooth, Some(6));
        bt.name = "Cascos".into();
        b.upsert(bt, 1.0);
        assert_eq!(b.get(&DeviceId("ctr:g".into())).unwrap().name, "Cascos");
    }

    #[test]
    fn ids_are_stable() {
        assert_eq!(DeviceId::container("{AB}", Some(2)).0, "ctr:{AB}#2");
        assert_eq!(DeviceId::hid(0x046D, 0xC52B, None).0, "hid:046D:C52B");
        assert_eq!(DeviceId::hid(0x046D, 0xC52B, Some(1)).0, "hid:046D:C52B#1");
        assert_eq!(DeviceId::xbox("X1").0, "xbox:X1");
        assert_eq!(DeviceId::sibling("{AB}", "kb").0, "ctr:{AB}#kb");
        for id in [DeviceId::container("{AB}", None), DeviceId::container("{AB}", Some(2))] {
            assert_eq!(id.guid(), Some("{AB}"));
        }
        assert_eq!(DeviceId::xbox("X1").guid(), None);
    }
}
