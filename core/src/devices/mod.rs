//! Pin và trạng thái kết nối của thiết bị ngoại vi:
//! các kiểu dữ liệu dùng chung giữa dịch vụ và UI, sổ thiết bị gộp kết quả đọc
//! của cùng một thiết bị, ước lượng thời lượng pin (`Drain`), cảnh báo pin yếu,
//! nhịp độ thăm dò và các giao thức. Toàn bộ là logic thuần túy.

use serde::{Deserialize, Serialize};

pub mod alert;
pub mod book;
pub mod drain;
pub mod hidpp;
pub mod schedule;
pub mod table;

pub use book::DeviceBook;
pub use drain::Drain;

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
    /// Giao thức riêng của hãng (bảng HID, HID++, bộ đọc 2.4GHz BatTray).
    Vendor,
    /// Mức sử dụng HID chuẩn cho pin.
    HidStandard,
    Bluetooth,
    /// `Windows.Gaming.Input` hoặc XInput.
    Gamepad,
    /// Chỉ biết thiết bị đang kết nối nhưng không có cảm biến pin (vd. chuột/phím có dây).
    Present,
}

/// Phần trăm pin (0..=100) và trạng thái đang sạc nếu thiết bị báo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: Option<bool>,
}

/// Phần trăm pin riêng của tai trái, tai phải và hộp sạc nếu thiết bị báo tách rời.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
}

impl Parts {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Định danh ổn định giữa các lần khởi động (được cài đặt lưu để ẩn thiết bị):
/// `ctr:{guid}[#khe]` nếu có PnP container; ngược lại là `hid:VVVV:PPPP[#n]`
/// hoặc `xbox:{NonRoamableId}`. Hai thiết bị dùng chung một receiver phân biệt
/// bằng hậu tố tên (`ctr:{guid}#kb`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub String);

impl DeviceId {
    pub fn container(guid: &str, slot: Option<u8>) -> Self {
        match slot {
            Some(s) => DeviceId(format!("ctr:{guid}#{s}")),
            None => DeviceId(format!("ctr:{guid}")),
        }
    }

    /// Thiết bị anh em `name` trên cùng một PnP container.
    pub fn sibling(guid: &str, name: &str) -> Self {
        DeviceId(format!("ctr:{guid}#{name}"))
    }

    /// PnP container GUID (bỏ hậu tố khe nếu có).
    pub fn guid(&self) -> Option<&str> {
        self.0.strip_prefix("ctr:")?.split('#').next()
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

/// Phương thức kết nối vật lý tới máy tính.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// Qua đầu thu không dây 2.4 GHz (dongle / receiver).
    Receiver,
    Bluetooth,
    Cable,
    /// Cắm cổng USB (chưa phân biệt cáp trực tiếp hay receiver).
    Usb,
}

/// Thông tin đường kết nối và địa chỉ điều khiển (nếu có).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub via: Option<Via>,
    /// Địa chỉ MAC Bluetooth Audio để kết nối / ngắt kết nối nhanh từ trang Thiết bị.
    pub address: Option<String>,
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
    pub parts: Parts,
    pub asleep: bool,
    pub link: Link,
}

/// Thông tin hiển thị của thiết bị sau khi gộp các nguồn.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub battery: Option<Battery>,
    pub parts: Parts,
    pub asleep: bool,
    /// Thời điểm monotonic (giây) của lần đọc có pin gần nhất.
    pub seen_s: f64,
    /// Nguồn đang được ưu tiên (dùng cho danh sách trong Cài đặt).
    pub source: Source,
    pub link: Link,
}
