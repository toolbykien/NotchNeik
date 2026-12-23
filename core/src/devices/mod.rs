//! Pin của các thiết bị không dây (spec `2026-11-18-baterias-dispositivos-design.md`):
//! các kiểu dữ liệu dùng chung giữa dịch vụ và UI, sổ thiết bị gộp kết quả đọc
//! của cùng một thiết bị, cảnh báo pin yếu, nhịp độ thăm dò và các giao thức.
//! Toàn bộ là logic thuần túy: dữ liệu byte được truyền vào từ `app`.

use serde::{Deserialize, Serialize};

pub mod alert;
pub mod book;
pub mod hidpp;
pub mod schedule;
pub mod table;

pub use book::DeviceBook;

/// Loại thiết bị, dùng cho biểu tượng và tên dự phòng.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Gamepad,
    Other,
}

/// Nguồn phát sinh giá trị đọc. Thứ tự các biến thể là độ ưu tiên: nếu một
/// thiết bị xuất hiện qua nhiều đường, biến thể đứng trước được ưu tiên (spec 5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// Giao thức của nhà sản xuất (bảng, HID++).
    Vendor,
    /// Mức sử dụng HID chuẩn cho pin.
    HidStandard,
    Bluetooth,
    /// `Windows.Gaming.Input` hoặc XInput.
    Gamepad,
}

/// Phần trăm pin (0..=100) và trạng thái đang sạc nếu thiết bị báo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: Option<bool>,
}

/// Định danh ổn định giữa các lần khởi động (được cài đặt lưu để ẩn thiết bị):
/// `ctr:{guid}[#khe]` nếu có PnP container; ngược lại là `hid:VVVV:PPPP[#n]`
/// hoặc `xbox:{NonRoamableId}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub String);

impl DeviceId {
    pub fn container(guid: &str, slot: Option<u8>) -> Self {
        match slot {
            Some(s) => DeviceId(format!("ctr:{guid}#{s}")),
            None => DeviceId(format!("ctr:{guid}")),
        }
    }

    pub fn hid(vid: u16, pid: u16, n: Option<u8>) -> Self {
        match n {
            Some(n) => DeviceId(format!("hid:{vid:04X}:{pid:04X}#{n}")),
            None => DeviceId(format!("hid:{vid:04X}:{pid:04X}")),
        }
    }

    pub fn xbox(non_roamable: &str) -> Self {
        DeviceId(format!("xbox:{non_roamable}"))
    }
}

/// Một kết quả đọc từ một nguồn.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceReading {
    pub id: DeviceId,
    pub source: Source,
    pub name: String,
    pub kind: DeviceKind,
    /// `None` kèm `asleep`: thiết bị không phản hồi nên giữ nguyên giá trị cũ.
    pub battery: Option<Battery>,
    pub asleep: bool,
}

/// Thông tin hiển thị của thiết bị sau khi gộp các nguồn.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub battery: Option<Battery>,
    pub asleep: bool,
    /// Thời điểm monotonic (giây) của lần đọc có pin gần nhất.
    pub seen_s: f64,
    /// Nguồn đang được ưu tiên (dùng cho danh sách trong Cài đặt).
    pub source: Source,
}
