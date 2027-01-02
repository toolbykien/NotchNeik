//! Logitech HID++ trong service (spec thiết bị, 5.4; D138): các
//! vendor collection 0xFF00 của Logitech (ngắn, usage 1; dài, usage 2),
//! giao thức pin của từng khe (slot) và cách đọc. Các bản tin là những bản tin
//! trong `core::devices::hidpp`.

use super::hid::{self, HidHandle, HidInfo};
use notchneik_core::devices::hidpp::{
    self, Reply, FN_NAME_CHUNK, FN_NAME_COUNT, FN_NAME_TYPE, FN_STATUS, FN_UNIFIED_STATUS, FN_VOLTAGE, F_BATTERY_STATUS, F_DEVICE_NAME,
    F_UNIFIED, F_VOLTAGE, REG_BATTERY_MILEAGE, REG_BATTERY_STATUS,
};
use notchneik_core::devices::schedule::QUERY_TIMEOUT_MS;
use notchneik_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Link, Source, Via};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const LOGITECH: u16 = 0x046D;
/// Chỉ số của thiết bị kết nối trực tiếp (hoặc của chính receiver).
const DIRECT: u8 = 0xFF;
/// Lỗi HID++ 1.0 "subid không hợp lệ": thiết bị tồn tại và là bản 1.0.
const ERR_INVALID_SUBID: u8 = 0x01;

/// Câu trả lời từ root cho câu hỏi "feature nằm ở đâu?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    Found(u8),
    Absent,
    Hidpp10,
    NoDevice,
}

/// Giao thức pin của một khe (slot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotProto {
    Unified(u8),
    Status(u8),
    Voltage(u8),
    Hidpp10,
    None,
}

/// Thử 0x1004, rồi 0x1000 và 0x1001; lỗi HID++ 1.0 cho biết
/// đó là thiết bị cũ, còn không phản hồi hoặc "không kết nối" nghĩa là không có ai.
pub fn choose(mut probe: impl FnMut(u16) -> Probe) -> SlotProto {
    match probe(F_UNIFIED) {
        Probe::Found(i) => return SlotProto::Unified(i),
        Probe::Hidpp10 => return SlotProto::Hidpp10,
        Probe::NoDevice => return SlotProto::None,
        Probe::Absent => {}
    }
    if let Probe::Found(i) = probe(F_BATTERY_STATUS) {
        return SlotProto::Status(i);
    }
    if let Probe::Found(i) = probe(F_VOLTAGE) {
        return SlotProto::Voltage(i);
    }
    SlotProto::None
}

#[derive(Clone)]
struct Slot {
    proto: SlotProto,
    name: String,
    kind: DeviceKind,
}

/// Thông tin đã ghi nhận từ mỗi collection ngắn (theo đường dẫn) và từng khe (slot).
#[derive(Default)]
pub struct Logitech {
    known: HashMap<Vec<u16>, HashMap<u8, Slot>>,
}

fn same_interface(a: &HidInfo, b: &HidInfo) -> bool {
    let base = |s: &str| s.split("&COL").next().unwrap_or(s).to_uppercase();
    base(&a.instance_id) == base(&b.instance_id)
}

struct HidppLink {
    short: HidHandle,
    long: Option<HidHandle>,
}

impl HidppLink {
    /// Gửi `req` và chờ phản hồi (`hidpp::is_reply_to`) qua collection ngắn
    /// hoặc dài.
    fn exchange(&self, req: &[u8; 7]) -> Option<Vec<u8>> {
        self.short.write_raw(req, QUERY_TIMEOUT_MS)?;
        let deadline = Instant::now() + Duration::from_millis(QUERY_TIMEOUT_MS as u64);
        while Instant::now() < deadline {
            for h in std::iter::once(&self.short).chain(self.long.as_ref()) {
                if let Some(r) = h.read(25) {
                    if hidpp::is_reply_to(req, &r) {
                        return Some(r);
                    }
                }
            }
        }
        None
    }

    fn probe(&self, dev: u8, feature: u16) -> Probe {
        let r = self.exchange(&hidpp::get_feature(dev, feature));
        let Some(r) = r else { return Probe::NoDevice };
        match hidpp::parse(&r) {
            Reply::Answer { params, .. } => hidpp::feature_index(params).map_or(Probe::Absent, Probe::Found),
            Reply::Error { hidpp10: true, .. } if r.get(5) == Some(&ERR_INVALID_SUBID) => Probe::Hidpp10,
            Reply::Error { hidpp10: false, .. } => Probe::Absent,
            _ => Probe::NoDevice,
        }
    }

    fn call(&self, dev: u8, index: u8, func: u8, params: &[u8]) -> Option<Vec<u8>> {
        let r = self.exchange(&hidpp::request(dev, index, func, params))?;
        Some(r[4..].to_vec())
    }

    fn register(&self, dev: u8, reg: u8) -> Option<Vec<u8>> {
        let r = self.exchange(&hidpp::hidpp10_get_register(dev, reg))?;
        Some(r[4..].to_vec())
    }

    fn battery(&self, dev: u8, proto: SlotProto) -> Option<Battery> {
        match proto {
            SlotProto::Unified(i) => hidpp::unified(&self.call(dev, i, FN_UNIFIED_STATUS, &[])?),
            SlotProto::Status(i) => hidpp::status(&self.call(dev, i, FN_STATUS, &[])?),
            SlotProto::Voltage(i) => hidpp::voltage(&self.call(dev, i, FN_VOLTAGE, &[])?),
            SlotProto::Hidpp10 => self
                .register(dev, REG_BATTERY_MILEAGE)
                .and_then(|p| hidpp::hidpp10_battery(REG_BATTERY_MILEAGE, &p))
                .or_else(|| {
                    let p = self.register(dev, REG_BATTERY_STATUS)?;
                    hidpp::hidpp10_battery(REG_BATTERY_STATUS, &p)
                }),
            SlotProto::None => None,
        }
    }

    /// Tên và loại thiết bị (0x0005), nếu thiết bị có cung cấp.
    fn name_and_kind(&self, dev: u8) -> (String, DeviceKind) {
        let Probe::Found(i) = self.probe(dev, F_DEVICE_NAME) else {
            return (String::new(), DeviceKind::Other);
        };
        let kind = self
            .call(dev, i, FN_NAME_TYPE, &[])
            .and_then(|p| p.first().copied())
            .map_or(DeviceKind::Other, hidpp::device_kind);
        let len = self.call(dev, i, FN_NAME_COUNT, &[]).and_then(|p| p.first().copied()).unwrap_or(0) as usize;
        let mut name = Vec::with_capacity(len);
        while name.len() < len.min(64) {
            let Some(chunk) = self.call(dev, i, FN_NAME_CHUNK, &[name.len() as u8]) else {
                break;
            };
            let take = (len - name.len()).min(chunk.len());
            if take == 0 {
                break;
            }
            name.extend_from_slice(&chunk[..take]);
        }
        (String::from_utf8_lossy(&name).trim().to_string(), kind)
    }
}

impl Logitech {
    /// Xóa bộ nhớ đệm các khe (slot) để dò lại toàn bộ thiết bị Logitech.
    pub fn reset(&mut self) {
        self.known.clear();
    }

    /// Một lượt đọc cho mỗi khe có giao thức pin, và cho biết có khe nào đã đọc không.
    pub fn round(&mut self, infos: &[HidInfo]) -> (Vec<DeviceReading>, bool) {
        let is = |i: &HidInfo, usage: u16| {
            let c = &i.collection;
            c.vid == LOGITECH && c.usage_page == 0xFF00 && c.usage == usage
        };
        self.known.retain(|path, _| infos.iter().any(|i| &i.path == path));
        let mut out = Vec::new();
        let mut has_receiver = false;
        for short in infos.iter().filter(|i| is(i, 0x0001)) {
            let long = infos.iter().find(|i| is(i, 0x0002) && same_interface(i, short));
            let Some(sh) = hid::open(short, false) else { continue };
            let link = HidppLink {
                short: sh,
                long: long.and_then(|l| hid::open(l, false)),
            };
            let slots = self.known.entry(short.path.clone()).or_default();
            // 0xFF: nếu phản hồi kiểu HID++ 1.0 thì là receiver và các
            // thiết bị nằm ở khe 1 đến 6.
            let direct = slots
                .entry(DIRECT)
                .or_insert_with(|| Slot {
                    proto: choose(|f| link.probe(DIRECT, f)),
                    name: String::new(),
                    kind: DeviceKind::Other,
                })
                .proto;
            let devs: Vec<u8> = if direct == SlotProto::Hidpp10 {
                has_receiver = true;
                (1..=6).collect()
            } else {
                vec![DIRECT]
            };
            for dev in devs {
                let slot = match slots.get(&dev) {
                    Some(s) if s.proto != SlotProto::None => s.clone(),
                    _ => {
                        // Khe trống sẽ được kiểm tra lại ở mỗi lượt.
                        let proto = choose(|f| link.probe(dev, f));
                        if proto == SlotProto::None {
                            slots.insert(
                                dev,
                                Slot {
                                    proto,
                                    name: String::new(),
                                    kind: DeviceKind::Other,
                                },
                            );
                            continue;
                        }
                        let (name, kind) = link.name_and_kind(dev);
                        let s = Slot { proto, name, kind };
                        slots.insert(dev, s.clone());
                        s
                    }
                };
                let battery = link.battery(dev, slot.proto);
                let id = match &short.container {
                    Some(g) => DeviceId::container(g, Some(dev)),
                    None => DeviceId::hid(short.collection.vid, short.collection.pid, Some(dev)),
                };
                let name = if slot.name.is_empty() {
                    short.product.clone().unwrap_or_else(|| "Logitech".into())
                } else {
                    slot.name.clone()
                };
                out.push(DeviceReading {
                    id,
                    source: Source::Vendor,
                    name,
                    kind: slot.kind,
                    battery,
                    parts: Default::default(),
                    asleep: battery.is_none(),
                    link: Link {
                        via: Some(if has_receiver { Via::Receiver } else { Via::Usb }),
                        address: None,
                    },
                });
            }
        }
        let polled = !out.is_empty() || has_receiver;
        (out, polled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_in_order() {
        let answers = |m: &'static [(u16, Probe)]| move |f: u16| m.iter().find(|(k, _)| *k == f).map_or(Probe::Absent, |(_, p)| *p);
        assert_eq!(choose(answers(&[(F_UNIFIED, Probe::Found(6))])), SlotProto::Unified(6));
        assert_eq!(choose(answers(&[(F_BATTERY_STATUS, Probe::Found(4))])), SlotProto::Status(4));
        assert_eq!(choose(answers(&[(F_VOLTAGE, Probe::Found(5))])), SlotProto::Voltage(5));
        assert_eq!(choose(answers(&[(F_UNIFIED, Probe::Hidpp10)])), SlotProto::Hidpp10);
        assert_eq!(choose(answers(&[(F_UNIFIED, Probe::NoDevice)])), SlotProto::None);
        assert_eq!(choose(answers(&[])), SlotProto::None);
    }
}
