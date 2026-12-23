//! Bảng các mẫu và dòng thiết bị (spec 5.4): bộ sưu tập HID nào cần truy vấn,
//! gửi những byte nào và vị trí của giá trị pin trong phản hồi.
//!
//! Các byte của HyperX là thông số giao thức lấy từ Wireless Device Battery
//! Monitor và HeadsetControl (GPL): không có mã nguồn nào từ đó ở đây, chỉ có
//! dữ liệu gửi đi và byte cần đọc (xem `docs/devices/hyperx.md`).

use super::DeviceKind;

/// Một bộ sưu tập HID như khi liệt kê thiết bị. Độ dài lấy từ
/// `HidP_GetCaps`, đã bao gồm byte ID báo cáo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
}

impl Collection {
    /// Các bộ sưu tập mà Windows mở độc quyền: không bao giờ ghi vào chúng.
    pub fn is_mouse_or_keyboard(&self) -> bool {
        self.usage_page == 0x01 && matches!(self.usage, 0x02 | 0x06)
    }
}

/// Điều kiện khớp cho một hàng. `pids` rỗng = khớp theo dòng sản phẩm (mọi mẫu
/// của hãng có cấu trúc đó, do chủ sở hữu quyết định).
/// `usage_page: None` = bất kỳ trang nào của nhà sản xuất (≥ 0xFF00).
#[derive(Clone, Copy, Debug)]
pub struct Match {
    pub vid: u16,
    pub pids: &'static [u16],
    pub usage_page: Option<u16>,
    pub usage: Option<u16>,
    /// Độ dài báo cáo mà truy vấn sử dụng (output hoặc feature).
    pub len: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// Báo cáo output và phản hồi qua báo cáo input.
    Output,
    /// `HidD_SetFeature` và `HidD_GetFeature`.
    Feature,
}

/// Truy vấn chỉ đọc. `request` bắt đầu bằng ID báo cáo; ứng dụng sẽ đệm
/// thêm byte 0 cho đủ độ dài báo cáo.
#[derive(Clone, Copy, Debug)]
pub struct Query {
    pub transport: Transport,
    pub request: &'static [u8],
    /// Phản hồi hợp lệ phải bắt đầu bằng tiền tố này (các phản hồi khác bị bỏ qua).
    pub reply_prefix: &'static [u8],
}

#[derive(Clone, Copy, Debug)]
pub enum Level {
    /// Phần trăm pin nằm tại byte này.
    Percent(usize),
    /// Milivolt trên hai byte bắt đầu từ `at`; chuyển sang % theo đường cong điện áp.
    Millivolts { at: usize, big_endian: bool },
}

#[derive(Clone, Copy, Debug)]
pub enum Charge {
    None,
    /// Trong cùng phản hồi: đang sạc nếu byte `at` nằm trong `values`.
    ByteEq {
        at: usize,
        values: &'static [u8],
    },
    /// Dùng một truy vấn khác.
    Query {
        query: Query,
        at: usize,
        values: &'static [u8],
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub name: &'static str,
    pub kind: DeviceKind,
    pub matcher: Match,
    pub battery: Query,
    pub level: Level,
    pub charge: Charge,
    /// Đã kiểm chứng thực tế với thiết bị thật (nếu chưa, chỉ dựa theo nguồn tham khảo).
    pub verified: bool,
}

const HYPERX: u16 = 0x03F0;

const ALPHA2: Query = Query {
    transport: Transport::Output,
    request: &[0x50, 0x02],
    reply_prefix: &[0x51, 0x02],
};

pub static ROWS: &[Row] = &[
    Row {
        name: "HyperX Cloud Alpha 2 / Haste 2",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x08BE, 0x0AB5, 0x0D97, 0x0F98],
            usage_page: Some(0xFF13),
            usage: Some(0xFF00),
            len: Some(64),
        },
        battery: ALPHA2,
        level: Level::Percent(2),
        charge: Charge::ByteEq { at: 3, values: &[1] },
        verified: false,
    },
    Row {
        name: "HyperX Cloud III Wireless",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x05B7, 0x0C9D],
            usage_page: None,
            usage: None,
            len: Some(62),
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x66, 0x89],
            reply_prefix: &[0x66, 0x89],
        },
        level: Level::Percent(4),
        charge: Charge::Query {
            query: Query {
                transport: Transport::Output,
                request: &[0x66, 0x8A],
                reply_prefix: &[0x66, 0x8A],
            },
            at: 2,
            values: &[1],
        },
        verified: false,
    },
    Row {
        name: "HyperX Cloud III S",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x06BE, 0x02CC],
            usage_page: None,
            usage: None,
            len: None,
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x0C, 0x02, 0x03, 0x01, 0x00, 0x06],
            reply_prefix: &[0x0C, 0x02],
        },
        level: Level::Percent(6),
        charge: Charge::None,
        verified: false,
    },
    Row {
        name: "HyperX Cloud II Wireless",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x0696, 0x018B],
            usage_page: Some(0xFF90),
            usage: Some(0x0303),
            len: None,
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x06, 0xFF, 0xBB, 0x02],
            reply_prefix: &[0x06, 0xFF, 0xBB, 0x02],
        },
        level: Level::Percent(7),
        charge: Charge::Query {
            query: Query {
                transport: Transport::Output,
                request: &[0x06, 0xFF, 0xBB, 0x03],
                reply_prefix: &[0x06, 0xFF, 0xBB, 0x03],
            },
            at: 4,
            values: &[1],
        },
        verified: false,
    },
    Row {
        name: "HyperX Cloud Alpha Wireless",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x098D],
            usage_page: None,
            usage: None,
            len: None,
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x21, 0xBB, 0x0B],
            reply_prefix: &[0x21, 0xBB, 0x0B],
        },
        level: Level::Percent(3),
        charge: Charge::None,
        verified: false,
    },
    Row {
        name: "HyperX Stinger Core",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x0A93],
            usage_page: Some(0xFF00),
            usage: Some(0x0001),
            len: None,
        },
        battery: Query {
            transport: Transport::Feature,
            request: &[0xFF, 0x07, 0x00, 0xFD, 0x04, 0x0C, 0xF1, 0x02, 0x01, 0x04, 0xF0, 0x0C],
            reply_prefix: &[0xFF],
        },
        level: Level::Millivolts { at: 11, big_endian: false },
        charge: Charge::ByteEq { at: 9, values: &[5, 6] },
        verified: false,
    },
    // Dòng sản phẩm (do chủ sở hữu quyết định): mọi thiết bị HyperX có bộ sưu tập
    // 64 byte của Cloud Alpha 2 đều dùng chung giao thức này.
    Row {
        name: "HyperX",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[],
            usage_page: Some(0xFF13),
            usage: Some(0xFF00),
            len: Some(64),
        },
        battery: ALPHA2,
        level: Level::Percent(2),
        charge: Charge::ByteEq { at: 3, values: &[1] },
        verified: false,
    },
];

/// Hàng khớp với bộ sưu tập: ưu tiên hàng theo mẫu cụ thể trước hàng theo dòng
/// sản phẩm. Không bao giờ khớp bộ sưu tập chuột hoặc bàn phím.
pub fn find(c: &Collection) -> Option<&'static Row> {
    if c.is_mouse_or_keyboard() {
        return None;
    }
    let fits = |r: &&Row| fits(&r.matcher, r.battery.transport, c);
    ROWS.iter()
        .filter(|r| !r.matcher.pids.is_empty())
        .find(fits)
        .or_else(|| ROWS.iter().filter(|r| r.matcher.pids.is_empty()).find(fits))
}

fn fits(m: &Match, t: Transport, c: &Collection) -> bool {
    let pid = m.pids.is_empty() || m.pids.contains(&c.pid);
    let page = match m.usage_page {
        Some(p) => p == c.usage_page,
        None => c.usage_page >= 0xFF00,
    };
    let usage = m.usage.is_none_or(|u| u == c.usage);
    let have = match t {
        Transport::Output => c.output_len,
        Transport::Feature => c.feature_len,
    };
    // Có hoặc không tính byte ID báo cáo.
    let len = m.len.is_none_or(|l| have == l || have == l + 1);
    m.vid == c.vid && pid && page && usage && len
}

/// Lấy phần trăm từ phản hồi; `None` nếu không bắt đầu bằng tiền tố, quá ngắn
/// hoặc lớn hơn 100.
pub fn parse_level(row: &Row, reply: &[u8]) -> Option<u8> {
    if !reply.starts_with(row.battery.reply_prefix) {
        return None;
    }
    let pct = match row.level {
        Level::Percent(at) => *reply.get(at)?,
        Level::Millivolts { at, big_endian } => {
            let b = [*reply.get(at)?, *reply.get(at + 1)?];
            let mv = if big_endian { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) };
            mv_to_percent(mv)?
        }
    };
    (pct <= 100).then_some(pct)
}

/// Đang sạc nếu byte `at` thuộc `values`; `None` nếu phản hồi không đủ dài.
pub fn parse_charge(values: &[u8], at: usize, reply: &[u8]) -> Option<bool> {
    reply.get(at).map(|b| values.contains(b))
}

/// Dưới ngưỡng này, giá trị milivolt không phải pin thật (phản hồi toàn byte 0
/// khi thiết bị đang tắt).
pub const MIN_REAL_MV: u16 = 3000;

/// Gọi `percent_from_mv`, hoặc `None` nếu giá trị milivolt không hợp lệ.
pub fn mv_to_percent(mv: u16) -> Option<u8> {
    (mv >= MIN_REAL_MV).then(|| percent_from_mv(mv))
}

/// Chuyển đổi milivolt của pin lithium sang phần trăm (đường cong xả điển hình;
/// nội suy tuyến tính giữa các mốc).
pub fn percent_from_mv(mv: u16) -> u8 {
    const CURVE: [(u16, u8); 11] = [
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3500, 0),
    ];
    if mv >= CURVE[0].0 {
        return 100;
    }
    for w in CURVE.windows(2) {
        let ((hi_mv, hi_p), (lo_mv, lo_p)) = (w[0], w[1]);
        if mv >= lo_mv {
            let span = (hi_mv - lo_mv) as u32;
            let up = (mv - lo_mv) as u32 * (hi_p - lo_p) as u32;
            return lo_p + ((up + span / 2) / span) as u8;
        }
    }
    0
}

/// Chuyển giá trị từ HID usage chuẩn của pin sang phần trăm theo khoảng logic;
/// `None` nếu khoảng rỗng hoặc giá trị nằm ngoài khoảng (không xác định).
pub fn scale_battery(value: i32, logical_min: i32, logical_max: i32) -> Option<u8> {
    if logical_max <= logical_min {
        return None;
    }
    if !(logical_min..=logical_max).contains(&value) {
        return None;
    }
    let v = value - logical_min;
    let span = logical_max - logical_min;
    Some(((v as i64 * 100 + span as i64 / 2) / span as i64) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coll(vid: u16, pid: u16, page: u16, usage: u16, out: u16) -> Collection {
        Collection {
            vid,
            pid,
            usage_page: page,
            usage,
            input_len: out,
            output_len: out,
            feature_len: 0,
        }
    }

    fn alpha2() -> &'static Row {
        find(&coll(0x03F0, 0x08BE, 0xFF13, 0xFF00, 64)).unwrap()
    }

    #[test]
    fn alpha2_reply_parses() {
        let reply = [0x51, 0x02, 0x48, 0x01];
        assert_eq!(parse_level(alpha2(), &reply), Some(72));
        let Charge::ByteEq { at, values } = alpha2().charge else {
            panic!("sạc trong cùng phản hồi");
        };
        assert_eq!(parse_charge(values, at, &reply), Some(true));
    }

    #[test]
    fn wrong_prefix_is_none() {
        assert_eq!(parse_level(alpha2(), &[0x51, 0x03, 0x48]), None);
    }

    #[test]
    fn short_reply_is_none() {
        assert_eq!(parse_level(alpha2(), &[0x51, 0x02]), None);
        assert_eq!(parse_charge(&[1], 3, &[0x51, 0x02]), None);
    }

    #[test]
    fn over_100_is_none() {
        assert_eq!(parse_level(alpha2(), &[0x51, 0x02, 0xC8]), None);
    }

    #[test]
    fn millivolts_reply_parses() {
        let stinger = find(&coll(0x03F0, 0x0A93, 0xFF00, 0x0001, 0)).unwrap();
        let mut reply = [0u8; 13];
        reply[0] = 0xFF;
        reply[11..13].copy_from_slice(&3811u16.to_le_bytes());
        assert_eq!(parse_level(stinger, &reply), Some(50));
    }

    #[test]
    fn model_row_wins_over_family() {
        assert_eq!(alpha2().name, "HyperX Cloud Alpha 2 / Haste 2");
        let other = find(&coll(0x03F0, 0x9999, 0xFF13, 0xFF00, 64)).unwrap();
        assert_eq!(other.name, "HyperX");
    }

    #[test]
    fn length_counts_the_report_id_byte_or_not() {
        assert!(find(&coll(0x03F0, 0x9999, 0xFF13, 0xFF00, 65)).is_some());
        assert!(find(&coll(0x03F0, 0x9999, 0xFF13, 0xFF00, 32)).is_none());
    }

    #[test]
    fn any_page_means_vendor_page_only() {
        // Cloud III S: không chỉ định trang trong hàng, chỉ khớp trang của nhà sản xuất.
        assert!(find(&coll(0x03F0, 0x06BE, 0xFF00, 0x0001, 64)).is_some());
        assert!(find(&coll(0x03F0, 0x06BE, 0x000C, 0x0001, 64)).is_none());
    }

    #[test]
    fn unknown_collection_has_no_row() {
        assert!(find(&coll(0x1EA7, 0x0064, 0xFF00, 0x0001, 64)).is_none());
    }

    #[test]
    fn no_row_targets_mouse_or_keyboard() {
        for row in ROWS {
            assert_ne!(row.matcher.usage_page, Some(0x01), "{}", row.name);
        }
        let mouse = coll(0x03F0, 0x08BE, 0x01, 0x02, 64);
        assert!(mouse.is_mouse_or_keyboard());
        assert!(find(&mouse).is_none());
    }

    #[test]
    fn a_zeroed_millivolt_reply_is_no_reading() {
        let stinger = find(&coll(0x03F0, 0x0A93, 0xFF00, 0x0001, 0)).unwrap();
        let mut reply = [0u8; 13];
        reply[0] = 0xFF;
        assert_eq!(parse_level(stinger, &reply), None);
        assert_eq!(mv_to_percent(2900), None);
        assert_eq!(mv_to_percent(3811), Some(50));
    }

    #[test]
    fn mv_curve() {
        assert_eq!(percent_from_mv(4200), 100);
        assert_eq!(percent_from_mv(3811), 50);
        assert_eq!(percent_from_mv(3400), 0);
        assert_eq!(percent_from_mv(3835), 55);
    }

    #[test]
    fn scale_battery_maps_range() {
        assert_eq!(scale_battery(50, 0, 100), Some(50));
        assert_eq!(scale_battery(255, 0, 255), Some(100));
        assert_eq!(scale_battery(300, 0, 255), None, "ngoài phạm vi: không xác định");
        assert_eq!(scale_battery(-1, 0, 100), None);
        assert_eq!(scale_battery(5, 0, 0), None);
    }
}
