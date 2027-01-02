//! Một lượt đọc: với mỗi HID collection, cần hỏi gì (một
//! dòng trong bảng, usage pin chuẩn hay không làm gì) và thiết bị trả lời gì.
//! Quyết định cho từng collection được lưu theo đường dẫn, nên ở các lượt
//! sau chỉ mở những collection có dữ liệu để đọc.

use super::hid::{self, BatteryCap, HidInfo};
use notchneik_core::devices::schedule::QUERY_TIMEOUT_MS;
use notchneik_core::devices::table::{find, parse_charge, parse_level, scale_battery, Charge, Row};
use notchneik_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};
use std::collections::HashMap;

enum Plan {
    Row(&'static Row),
    Standard(Vec<BatteryCap>),
    Nothing,
}

#[derive(Default)]
pub struct Reader {
    plans: HashMap<Vec<u16>, Plan>,
}

/// ID của thiết bị: PnP container của nó nếu có.
fn id_of(info: &HidInfo) -> DeviceId {
    match &info.container {
        Some(g) => DeviceId::container(g, None),
        None => DeviceId::hid(info.collection.vid, info.collection.pid, None),
    }
}

fn plan_for(info: &HidInfo) -> Plan {
    if let Some(row) = find(&info.collection) {
        return Plan::Row(row);
    }
    // Chỉ yêu cầu những gì descriptor khai báo; collection chuột hoặc
    // bàn phím được mở không quyền truy cập.
    let zero = info.collection.is_mouse_or_keyboard();
    match hid::open(info, zero).map(|h| h.battery_caps()) {
        Some(caps) if !caps.is_empty() => Plan::Standard(caps),
        _ => Plan::Nothing,
    }
}

fn read_row(info: &HidInfo, row: &Row) -> Option<Battery> {
    let h = hid::open(info, false)?;
    let reply = h.query(&row.battery, QUERY_TIMEOUT_MS)?;
    let percent = parse_level(row, &reply)?;
    let charging = match row.charge {
        Charge::None => None,
        Charge::ByteEq { at, values } => parse_charge(values, at, &reply),
        Charge::Query { query, at, values } => h.query(&query, QUERY_TIMEOUT_MS).and_then(|r| parse_charge(values, at, &r)),
    };
    Some(Battery { percent, charging })
}

fn read_standard(info: &HidInfo, caps: &[BatteryCap]) -> Option<Battery> {
    let h = hid::open(info, info.collection.is_mouse_or_keyboard())?;
    caps.iter().find_map(|cap| {
        let report = h.get_report(cap.report_id, cap.transport)?;
        let v = h.usage_value(cap, &report)?;
        let percent = scale_battery(v, cap.logical_min, cap.logical_max)?;
        Some(Battery { percent, charging: None })
    })
}

/// Loại thiết bị khi không có dòng bảng khớp: dựa theo các collection chuột hoặc bàn phím.
fn kind_of(id: &DeviceId, infos: &[HidInfo]) -> DeviceKind {
    let mut kind = DeviceKind::Other;
    for i in infos.iter().filter(|i| &id_of(i) == id) {
        match (i.collection.usage_page, i.collection.usage) {
            (0x01, 0x02) => return DeviceKind::Mouse,
            (0x01, 0x06) => kind = DeviceKind::Keyboard,
            _ => {}
        }
    }
    kind
}

impl Reader {
    /// Xóa bộ nhớ đệm kế hoạch đọc để quét lại toàn bộ thiết bị HID.
    pub fn reset(&mut self) {
        self.plans.clear();
    }

    /// Đọc mọi thiết bị có dữ liệu để đọc. Trả về một bản đọc cho mỗi
    /// thiết bị (không có pin và `asleep` nếu không phản hồi) và cho biết có thiết bị nào
    /// cần hỏi thăm không.
    pub fn round(&mut self, infos: &[HidInfo]) -> (Vec<DeviceReading>, bool) {
        self.plans.retain(|path, _| infos.iter().any(|i| &i.path == path));
        let mut out: Vec<DeviceReading> = Vec::new();
        let mut polled = false;
        for info in infos {
            let plan = self.plans.entry(info.path.clone()).or_insert_with(|| plan_for(info));
            let (battery, source, name, kind) = match plan {
                Plan::Nothing => continue,
                Plan::Row(row) => {
                    // Một dòng theo họ (family) không biết tên model: lấy từ tên sản phẩm.
                    let name = if row.matcher.pids.is_empty() {
                        info.product.clone().unwrap_or_else(|| row.name.to_string())
                    } else {
                        row.name.to_string()
                    };
                    (read_row(info, row), Source::Vendor, name, row.kind)
                }
                Plan::Standard(caps) => {
                    let id = id_of(info);
                    let name = info.product.clone().unwrap_or_default();
                    (read_standard(info, caps), Source::HidStandard, name, kind_of(&id, infos))
                }
            };
            polled = true;
            let id = id_of(info);
            match out.iter_mut().find(|r| r.id == id && r.source == source) {
                // Nhiều collection cùng thiết bị: lấy collection nào phản hồi.
                Some(r) if r.battery.is_none() && battery.is_some() => {
                    r.battery = battery;
                    r.asleep = false;
                }
                Some(_) => {}
                None => out.push(DeviceReading {
                    id,
                    source,
                    name,
                    kind,
                    battery,
                    parts: Default::default(),
                    asleep: battery.is_none(),
                    link: Default::default(),
                }),
            }
        }
        (out, polled)
    }
}
