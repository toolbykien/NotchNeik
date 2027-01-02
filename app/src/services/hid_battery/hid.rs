//! Truy cập HID chỉ đọc cho pin của các thiết bị (spec thiết bị, 5.1 và 5.6):
//! liệt kê các collection, mở ở chế độ chia sẻ và thực hiện truy vấn từ bảng có giới hạn thời gian.
//!
//! File này cũng được probe (`tools/hid_probe`) include theo đường dẫn, nên chỉ
//! dùng `notchneik_core` và `windows`, không dùng gì từ `crate::`.
//!
//! Không bao giờ mở để đọc hoặc ghi một collection chuột hay bàn phím
//! (Windows giữ độc quyền): tối đa mở không quyền truy cập để yêu cầu feature report.

use notchneik_core::devices::schedule::QUERY_TIMEOUT_MS;
use notchneik_core::devices::table::{Collection, Query, Transport};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_PropertyW,
    CM_Locate_DevNodeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetPreparsedData, HidD_GetProductString, HidP_Feature, HidP_GetCaps,
    HidP_GetUsageValue, HidP_GetValueCaps, HidP_Input, GUID_DEVINTERFACE_HID, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_REPORT_TYPE,
    HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_ContainerId, DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResultEx, OVERLAPPED};

/// Container mà Windows gán cho các thành phần bên trong PC: không gom gì cả.
pub const ROOT_CONTAINER: &str = "{00000000-0000-0000-FFFF-FFFFFFFFFFFF}";

/// Một HID collection hiện có.
#[derive(Clone, Debug)]
pub struct HidInfo {
    /// Đường dẫn interface, kết thúc bằng 0.
    pub path: Vec<u16>,
    pub collection: Collection,
    pub instance_id: String,
    /// PnP container (`{guid}`), nếu không phải của chính PC.
    pub container: Option<String>,
    pub product: Option<String>,
}

impl HidInfo {
    /// Số interface USB (`MI_03` → 3), nếu có.
    #[allow(dead_code)] // được dùng bởi probe (`tools/hid_probe`)
    pub fn interface(&self) -> Option<u8> {
        let i = self.instance_id.find("MI_")?;
        u8::from_str_radix(self.instance_id.get(i + 3..i + 5)?, 16).ok()
    }
}

/// Một usage pin được khai báo trong descriptor (trang 0x06 usage 0x20, hoặc trang 0x85).
#[derive(Clone, Copy, Debug)]
pub struct BatteryCap {
    pub report_id: u8,
    pub transport: Transport,
    pub usage_page: u16,
    pub usage: u16,
    pub link_collection: u16,
    pub logical_min: i32,
    pub logical_max: i32,
}

/// Tất cả các HID collection hiện có. Các collection không mở được ngay cả khi
/// không có quyền truy cập sẽ bị bỏ qua.
pub fn enumerate() -> Vec<HidInfo> {
    let mut out = Vec::new();
    for path in interface_paths() {
        if let Some(info) = describe(path) {
            out.push(info);
        }
    }
    out
}

fn interface_paths() -> Vec<Vec<u16>> {
    let guid = GUID_DEVINTERFACE_HID;
    let mut len = 0u32;
    // SAFETY: các con trỏ hợp lệ trong suốt lời gọi.
    let r = unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &guid, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) };
    if r != CR_SUCCESS || len < 2 {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: `buf` có kích thước vừa nhận được từ lời gọi trước.
    let r = unsafe { CM_Get_Device_Interface_ListW(&guid, PCWSTR::null(), &mut buf, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) };
    if r != CR_SUCCESS {
        return Vec::new();
    }
    // Danh sách chuỗi kết thúc bằng 0, kết thúc bằng thêm một số 0 nữa.
    buf.split(|c| *c == 0)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut v = s.to_vec();
            v.push(0);
            v
        })
        .collect()
}

fn describe(path: Vec<u16>) -> Option<HidInfo> {
    let h = open_raw(&path, 0)?;
    let mut attrs = HIDD_ATTRIBUTES {
        Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // SAFETY: `h` là handle đã mở và `attrs` tồn tại trong suốt lời gọi.
    let ok = unsafe { HidD_GetAttributes(h, &mut attrs) }.as_bool();
    let caps = if ok { caps_of(h) } else { None };
    let product = if ok { product_of(h) } else { None };
    // SAFETY: handle thuộc quyền sở hữu của ta.
    let _ = unsafe { CloseHandle(h) };
    let (caps, pre) = caps?;
    // SAFETY: được yêu cầu bởi `caps_of` và không còn dùng nữa.
    unsafe { HidD_FreePreparsedData(pre) };
    let instance_id = instance_id_of(&path).unwrap_or_default();
    let container = container_of(&instance_id);
    Some(HidInfo {
        collection: Collection {
            vid: attrs.VendorID,
            pid: attrs.ProductID,
            usage_page: caps.UsagePage,
            usage: caps.Usage,
            input_len: caps.InputReportByteLength,
            output_len: caps.OutputReportByteLength,
            feature_len: caps.FeatureReportByteLength,
        },
        path,
        instance_id,
        container,
        product,
    })
}

fn open_raw(path: &[u16], access: u32) -> Option<HANDLE> {
    // SAFETY: `path` kết thúc bằng 0.
    unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            None,
        )
    }
    .ok()
    .filter(|h| !h.is_invalid())
}

/// Các capability và dữ liệu preparsed (cần phải giải phóng).
fn caps_of(h: HANDLE) -> Option<(HIDP_CAPS, PHIDP_PREPARSED_DATA)> {
    let mut pre = PHIDP_PREPARSED_DATA::default();
    // SAFETY: `h` là một HID handle đã mở.
    if !unsafe { HidD_GetPreparsedData(h, &mut pre) }.as_bool() {
        return None;
    }
    let mut caps = HIDP_CAPS::default();
    // SAFETY: `pre` hợp lệ cho đến khi được giải phóng.
    if unsafe { HidP_GetCaps(pre, &mut caps) } != HIDP_STATUS_SUCCESS {
        // SAFETY: vừa mới cấp phát.
        unsafe { HidD_FreePreparsedData(pre) };
        return None;
    }
    Some((caps, pre))
}

fn product_of(h: HANDLE) -> Option<String> {
    let mut buf = [0u16; 128];
    // SAFETY: kích thước tính theo byte.
    let ok = unsafe { HidD_GetProductString(h, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf) as u32) };
    if !ok.as_bool() {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn instance_id_of(path: &[u16]) -> Option<String> {
    let mut ty = DEVPROPTYPE::default();
    let mut buf = [0u16; 512];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: `path` kết thúc bằng 0 và bộ đệm tồn tại trong suốt lời gọi.
    let r = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut ty,
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    if r != CR_SUCCESS {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn container_of(instance_id: &str) -> Option<String> {
    if instance_id.is_empty() {
        return None;
    }
    let id: Vec<u16> = instance_id.encode_utf16().chain(Some(0)).collect();
    let mut devinst = 0u32;
    // SAFETY: `id` kết thúc bằng 0.
    if unsafe { CM_Locate_DevNodeW(&mut devinst, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
        return None;
    }
    let mut ty = DEVPROPTYPE::default();
    let mut guid = GUID::zeroed();
    let mut size = std::mem::size_of::<GUID>() as u32;
    // SAFETY: bộ đệm là một GUID 16 byte.
    let r = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            &DEVPKEY_Device_ContainerId,
            &mut ty,
            Some((&mut guid as *mut GUID).cast()),
            &mut size,
            0,
        )
    };
    if r != CR_SUCCESS {
        return None;
    }
    let s = format!("{{{guid:?}}}").to_uppercase();
    (s != ROOT_CONTAINER).then_some(s)
}

/// IOCTL của lớp HID (`hidclass.h`).
const IOCTL_HID_SET_FEATURE: u32 = 0x000B_0191;
const IOCTL_HID_GET_FEATURE: u32 = 0x000B_0192;
const IOCTL_HID_GET_INPUT_REPORT: u32 = 0x000B_01A2;

/// Những report pin nào có thể yêu cầu từ một collection: với chuột hoặc
/// bàn phím (độc quyền bởi Windows) chỉ cho phép feature report (D138).
fn cap_allowed(page: u16, usage: u16, transport: Transport) -> bool {
    let exclusive = page == 0x01 && matches!(usage, 0x02 | 0x06);
    !exclusive || transport == Transport::Feature
}

/// Một collection đang mở, kèm event cho overlapped I/O.
pub struct HidHandle {
    h: HANDLE,
    event: HANDLE,
    pre: PHIDP_PREPARSED_DATA,
    caps: HIDP_CAPS,
}

// SAFETY: các handle và dữ liệu preparsed có thể dùng từ thread khác;
// mỗi thời điểm chỉ có một thread sử dụng chúng.
unsafe impl Send for HidHandle {}

/// Mở collection ở chế độ chia sẻ. Với `zero_access`, không cần quyền truy cập (chỉ để
/// yêu cầu feature report). Collection chuột hoặc bàn phím chỉ mở theo cách này.
pub fn open(info: &HidInfo, zero_access: bool) -> Option<HidHandle> {
    if !zero_access && info.collection.is_mouse_or_keyboard() {
        return None;
    }
    let access = if zero_access { 0 } else { (GENERIC_READ | GENERIC_WRITE).0 };
    let h = open_raw(&info.path, access)?;
    let Some((caps, pre)) = caps_of(h) else {
        // SAFETY: handle thuộc quyền sở hữu của ta.
        let _ = unsafe { CloseHandle(h) };
        return None;
    };
    // SAFETY: một event không tên reset thủ công.
    let event = match unsafe { CreateEventW(None, true, false, PCWSTR::null()) } {
        Ok(e) => e,
        Err(_) => {
            // SAFETY: vừa mới mở.
            unsafe {
                HidD_FreePreparsedData(pre);
                let _ = CloseHandle(h);
            }
            return None;
        }
    };
    Some(HidHandle { h, event, pre, caps })
}

impl Drop for HidHandle {
    fn drop(&mut self) {
        // SAFETY: mọi tài nguyên đều thuộc sở hữu của ta; không còn I/O treo (được hủy
        // và chờ trong `wait`).
        unsafe {
            HidD_FreePreparsedData(self.pre);
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.h);
        }
    }
}

fn padded(bytes: &[u8], len: u16) -> Vec<u8> {
    let mut v = bytes.to_vec();
    v.resize((len as usize).max(bytes.len()), 0);
    v
}

impl HidHandle {
    /// Thực hiện một truy vấn từ bảng và trả về phản hồi bắt đầu bằng
    /// tiền tố của nó, hoặc `None` nếu quá hạn.
    pub fn query(&self, q: &Query, timeout_ms: u32) -> Option<Vec<u8>> {
        match q.transport {
            Transport::Feature => {
                let req = padded(q.request, self.caps.FeatureReportByteLength);
                self.ioctl(IOCTL_HID_SET_FEATURE, Some(&req), None, timeout_ms)?;
                let id = q.reply_prefix.first().or(q.request.first()).copied().unwrap_or(0);
                let reply = self.get_report(id, Transport::Feature)?;
                reply.starts_with(q.reply_prefix).then_some(reply)
            }
            Transport::Output => {
                let req = padded(q.request, self.caps.OutputReportByteLength);
                self.write(&req, timeout_ms)?;
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64);
                loop {
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        return None;
                    }
                    let reply = self.read(left.as_millis() as u32)?;
                    if reply.starts_with(q.reply_prefix) {
                        return Some(reply);
                    }
                }
            }
        }
    }

    /// Ghi một output report (đệm 0 cho đủ độ dài).
    pub fn write_raw(&self, buf: &[u8], timeout_ms: u32) -> Option<()> {
        self.write(&padded(buf, self.caps.OutputReportByteLength), timeout_ms)
    }

    fn write(&self, buf: &[u8], timeout_ms: u32) -> Option<()> {
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        // SAFETY: `buf` và `ov` tồn tại cho đến khi thao tác kết thúc (`wait`).
        let started = unsafe { WriteFile(self.h, Some(buf), None, Some(&mut ov)) };
        self.wait(started, &ov, timeout_ms).map(|_| ())
    }

    /// Đọc một input report (report tiếp theo gửi đến).
    pub fn read(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; self.caps.InputReportByteLength as usize];
        if buf.is_empty() {
            return None;
        }
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        // SAFETY: `buf` và `ov` tồn tại cho đến khi thao tác kết thúc (`wait`).
        let started = unsafe { ReadFile(self.h, Some(&mut buf), None, Some(&mut ov)) };
        let n = self.wait(started, &ov, timeout_ms)?;
        buf.truncate(n as usize);
        Some(buf)
    }

    /// Chờ overlapped I/O; khi hết hạn thì hủy và chờ thao tác thực sự kết thúc
    /// để không để lại bộ đệm đang được sử dụng.
    fn wait(&self, started: windows::core::Result<()>, ov: &OVERLAPPED, timeout_ms: u32) -> Option<u32> {
        use windows::Win32::Foundation::ERROR_IO_PENDING;
        if let Err(e) = started {
            if e.code() != ERROR_IO_PENDING.to_hresult() {
                return None;
            }
        }
        let mut n = 0u32;
        // SAFETY: `ov` là struct của thao tác đang chạy.
        if unsafe { GetOverlappedResultEx(self.h, ov, &mut n, timeout_ms, false) }.is_ok() {
            return Some(n);
        }
        // SAFETY: hủy và chờ kết thúc không giới hạn thời gian.
        unsafe {
            let _ = CancelIoEx(self.h, Some(ov));
            let _ = GetOverlappedResultEx(self.h, ov, &mut n, u32::MAX, false);
        }
        None
    }

    /// Các usage pin được khai báo trong descriptor.
    pub fn battery_caps(&self) -> Vec<BatteryCap> {
        let mut out = Vec::new();
        for (ty, count, transport) in [
            (HidP_Input, self.caps.NumberInputValueCaps, Transport::Output),
            (HidP_Feature, self.caps.NumberFeatureValueCaps, Transport::Feature),
        ] {
            out.extend(self.value_caps(ty, count, transport));
        }
        out
    }

    fn value_caps(&self, ty: HIDP_REPORT_TYPE, count: u16, transport: Transport) -> Vec<BatteryCap> {
        if count == 0 {
            return Vec::new();
        }
        let mut caps = vec![HIDP_VALUE_CAPS::default(); count as usize];
        let mut len = count;
        // SAFETY: `caps` có `len` phần tử.
        if unsafe { HidP_GetValueCaps(ty, caps.as_mut_ptr(), &mut len, self.pre) } != HIDP_STATUS_SUCCESS {
            return Vec::new();
        }
        caps.truncate(len as usize);
        caps.iter()
            .filter(|c| !c.IsRange.as_bool())
            .filter(|_| cap_allowed(self.caps.UsagePage, self.caps.Usage, transport))
            .filter_map(|c| {
                // SAFETY: không có dải (range), biến thể là `NotRange`.
                let usage = unsafe { c.Anonymous.NotRange.Usage };
                let battery = (c.UsagePage == 0x06 && usage == 0x20) || (c.UsagePage == 0x85 && matches!(usage, 0x64 | 0x65));
                battery.then_some(BatteryCap {
                    report_id: c.ReportID,
                    // Với `Output` ở đây nghĩa là "input report"
                    // (được yêu cầu bằng `HidD_GetInputReport`).
                    transport,
                    usage_page: c.UsagePage,
                    usage,
                    link_collection: c.LinkCollection,
                    logical_min: c.LogicalMin,
                    logical_max: c.LogicalMax,
                })
            })
            .collect()
    }

    /// Yêu cầu một report (`Feature`: feature report; `Output`: input report).
    pub fn get_report(&self, id: u8, t: Transport) -> Option<Vec<u8>> {
        let len = match t {
            Transport::Feature => self.caps.FeatureReportByteLength,
            Transport::Output => self.caps.InputReportByteLength,
        } as usize;
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        buf[0] = id;
        let code = match t {
            Transport::Feature => IOCTL_HID_GET_FEATURE,
            Transport::Output => IOCTL_HID_GET_INPUT_REPORT,
        };
        self.ioctl(code, None, Some(&mut buf), QUERY_TIMEOUT_MS)?;
        Some(buf)
    }

    /// Một `DeviceIoControl` của HID với overlapped I/O và giới hạn thời gian (các hàm
    /// `HidD_*` cho report không có timeout và thiết bị đang ngủ sẽ làm
    /// chúng bị treo). Khi yêu cầu, bộ đệm vừa làm đầu vào vừa làm đầu ra, giống
    /// cách hidapi thực hiện.
    fn ioctl(&self, code: u32, input: Option<&[u8]>, output: Option<&mut [u8]>, timeout_ms: u32) -> Option<u32> {
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        let (in_ptr, in_len, out_ptr, out_len) = match (input, output) {
            (Some(i), None) => (Some(i.as_ptr().cast()), i.len() as u32, None, 0),
            (None, Some(o)) => {
                let p = o.as_mut_ptr();
                (Some(p as *const _), o.len() as u32, Some(p.cast()), o.len() as u32)
            }
            _ => return None,
        };
        // SAFETY: các bộ đệm và `ov` tồn tại cho đến khi thao tác kết thúc (`wait`).
        let started = unsafe { DeviceIoControl(self.h, code, in_ptr, in_len, out_ptr, out_len, None, Some(&mut ov)) };
        self.wait(started, &ov, timeout_ms)
    }

    /// Giá trị của một usage pin bên trong một report đã đọc.
    pub fn usage_value(&self, cap: &BatteryCap, report: &[u8]) -> Option<i32> {
        let ty = match cap.transport {
            Transport::Feature => HidP_Feature,
            Transport::Output => HidP_Input,
        };
        let mut v = 0u32;
        // SAFETY: `report` là report cùng loại và `pre` hợp lệ.
        let r = unsafe { HidP_GetUsageValue(ty, cap.usage_page, cap.link_collection, cap.usage, &mut v, self.pre, report) };
        (r == HIDP_STATUS_SUCCESS).then_some(v as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private_bytes() -> usize {
        use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        // SAFETY: struct tồn tại trong suốt lời gọi.
        unsafe {
            let _ = K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            );
        }
        c.PrivateUsage
    }

    #[test]
    fn mouse_and_keyboard_give_only_feature_reports() {
        assert!(!cap_allowed(0x01, 0x02, Transport::Output));
        assert!(cap_allowed(0x01, 0x02, Transport::Feature));
        assert!(!cap_allowed(0x01, 0x06, Transport::Output));
        assert!(cap_allowed(0xFF00, 0x01, Transport::Output));
    }

    /// Liệt kê nhiều lần không làm tăng bộ nhớ (đọc HID thật, không
    /// ghi gì; bị bỏ qua trong test suite: `cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn enumerate_does_not_leak() {
        let _ = enumerate();
        let before = private_bytes();
        for _ in 0..300 {
            let _ = enumerate();
        }
        let grown = private_bytes().saturating_sub(before);
        assert!(grown < 512 * 1024, "tăng {grown} byte sau 300 lần liệt kê");
    }
}
