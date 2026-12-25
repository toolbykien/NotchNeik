//! Tạo cửa sổ, chọn màn hình và đồng hồ khung hình bám theo vblank.
// Những phần chưa dùng tới sẽ được các kế hoạch tiếp theo sử dụng (Nhạc, Shelf, cài đặt).
#![allow(dead_code)]

use crate::clock;
use crate::events::{SendHwnd, WM_APP_FRAME};
use notchneik_core::frametime::{period_for_hz, VsyncTimeline, OFF_RHYTHM_LIMIT};
use notchneik_core::settings::{choose_monitor, MonitorChoice};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, DEVMODEW, DISPLAY_DEVICEW,
    ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ISLAND_CLASS: PCWSTR = w!("NotchNeik.Island");
pub const HELPER_CLASS: PCWSTR = w!("NotchNeik.Helper");
pub const VISUAL_CLASS: PCWSTR = w!("NotchNeik.Visual");
/// Cửa sổ cài đặt (D106).
pub const SETTINGS_CLASS: PCWSTR = w!("NotchNeik.Settings");
/// Cửa sổ trình chỉnh sửa ảnh chụp màn hình phủ 1:1.
pub const CAPTURE_CLASS: PCWSTR = w!("NotchNeik.Capture");

pub type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT;

/// Cửa sổ hiển thị không nhận đầu vào và hầu như không cần xử lý gì.
unsafe extern "system" fn visual_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    match msg {
        // WS_EX_TRANSPARENT đã bỏ qua hit test; nếu lọt vào thì chuyển tiếp cho cửa sổ notch (cùng luồng).
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        // Renderer tự đặt vị trí và kích thước cho nó; đổi màn hình không được đổi kích thước.
        WM_DPICHANGED => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn register_classes(island_proc: WndProc, helper_proc: WndProc, settings_proc: WndProc, capture_proc: WndProc) -> Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let icon = LoadIconW(hinst, PCWSTR(1 as _)).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(island_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: ISLAND_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc2 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(helper_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            lpszClassName: HELPER_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc2) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc4 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(settings_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: SETTINGS_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc4) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc3 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(visual_wndproc),
            hInstance: hinst.into(),
            lpszClassName: VISUAL_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc3) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc5 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(capture_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: CAPTURE_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc5) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        Ok(())
    }
}

/// Notch: cửa sổ công cụ không viền, luôn trên cùng, không kích hoạt, phân lớp
/// với kênh alpha từng pixel (không có nút trên thanh tác vụ, không bao giờ
/// cướp tiêu điểm khi nhấp).
pub fn create_island_window() -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            ISLAND_CLASS,
            w!("NotchNeik"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            hinst,
            None,
        )
    }
}

/// Cửa sổ overlay trình chỉnh sửa ảnh chụp màn hình, phủ 1:1 đúng màn hình vừa chụp.
pub fn create_capture_window(x: i32, y: i32, w: i32, h: i32) -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CAPTURE_CLASS,
            w!("NotchNeik Capture"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            hinst,
            None,
        )
    }
}

/// Cửa sổ của GPU renderer, được tạo ở khung hình đầu tiên: hiển thị nội dung
/// DirectComposition vẽ và không bao giờ nhận đầu vào. Khi đó cửa sổ notch
/// chỉ giữ mặt nạ nhấp chuột (một bitmap phân lớp), và chuột, bút hay cảm ứng
/// đi theo độ alpha của nó. Nó thuộc sở hữu của cửa sổ notch nên luôn nằm
/// ngay phía trên mỗi khi được nâng lên.
pub fn create_visual_window(island: HWND) -> Result<HWND> {
    let visual = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            VISUAL_CLASS,
            w!("NotchNeik"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            island,
            None,
            GetModuleHandleW(None)?,
            None,
        )?
    };
    VISUAL.with(|v| v.set(visual.0 as isize));
    // Mang các pixel hiển thị: cũng ẩn khỏi ảnh chụp nếu kính mờ yêu cầu (D113).
    if CAPTURE.with(|c| c.get()) && !unsafe { set_window_affinity(visual, WDA_EXCLUDEFROMCAPTURE) } {
        CAPTURE.with(|c| c.set(false));
    }
    Ok(visual)
}

// Cửa sổ ẩn khỏi ảnh chụp (`exclude_from_capture`, `windows_build`):
// do kính mờ và tùy chọn "Ẩn khi chụp màn hình" yêu cầu (D117).
thread_local! {
    // Trạng thái Windows đang áp dụng hiện tại: notch có đang ẩn khỏi ảnh chụp
    // không. Chỉ dùng trên luồng UI.
    static CAPTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Ai yêu cầu: kính mờ, người dùng và chế độ quay video ẩn Notch. Ẩn nếu một trong ba yêu cầu.
    static GLASS_WANTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static USER_WANTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static RECORD_WANTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Cửa sổ hiển thị, khi GPU renderer đã tạo (trước đó bằng 0).
    static VISUAL: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    // Cờ báo vừa tắt/bật lại WS_EX_LAYERED để đặt DisplayAffinity thành công.
    static LAYERED_RESET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Trả về true nếu Notch hiện đang bị loại khỏi ảnh chụp màn hình.
pub fn is_excluded_from_capture() -> bool {
    CAPTURE.with(|c| c.get())
}

/// Trả về true nếu có yêu cầu đẩy lại toàn bộ bitmap phân lớp ở khung hình tiếp theo.
pub fn layered_reset_pending() -> bool {
    LAYERED_RESET.with(|f| f.get())
}

/// Trả về true một lần nếu vừa tắt/bật lại `WS_EX_LAYERED` để đặt DisplayAffinity,
/// báo cho renderer đẩy lại toàn bộ bitmap phân lớp ở khung hình tiếp theo.
pub fn take_layered_reset() -> bool {
    LAYERED_RESET.with(|f| f.replace(false))
}

unsafe fn set_window_affinity(h: HWND, want: WINDOW_DISPLAY_AFFINITY) -> bool {
    let verify = || {
        let mut got = 0u32;
        GetWindowDisplayAffinity(h, &mut got).is_ok() && got == want.0
    };
    if SetWindowDisplayAffinity(h, want).is_ok() && verify() {
        return true;
    }
    // Windows 11 trả về ERROR_NOT_ENOUGH_MEMORY (8) khi gọi SetWindowDisplayAffinity
    // trên cửa sổ WS_EX_LAYERED dùng UpdateLayeredWindow. Ẩn tạm cửa sổ trước khi
    // tắt WS_EX_LAYERED để DWM không vẽ chớp hình chữ nhật đen đặc trên màn hình.
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
    let layered = WS_EX_LAYERED.0 as isize;
    if ex & layered == 0 {
        return false;
    }
    let was_visible = IsWindowVisible(h).as_bool();
    if was_visible {
        let _ = ShowWindow(h, SW_HIDE);
    }
    SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !layered);
    let ok = SetWindowDisplayAffinity(h, want).is_ok() && verify();
    SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
    if was_visible {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    LAYERED_RESET.with(|f| f.set(true));
    ok && verify()
}

/// Cửa sổ hiển thị, nếu GPU renderer đã tạo một cái.
fn visual() -> Option<HWND> {
    let v = VISUAL.with(|v| v.get());
    (v != 0).then_some(HWND(v as *mut core::ffi::c_void))
}

/// Kính mờ yêu cầu giữ notch khỏi ảnh chụp, quay màn hình và chia sẻ màn hình
/// (`on`), hoặc không yêu cầu nữa (D113). Vẫn ẩn nếu người dùng yêu cầu.
/// Trả về true nếu Windows đang đặt đúng như yêu cầu.
pub fn exclude_from_capture(hwnd: HWND, on: bool) -> bool {
    GLASS_WANTS.with(|g| g.set(on));
    let want = on || USER_WANTS.with(|u| u.get()) || RECORD_WANTS.with(|r| r.get());
    apply_capture(hwnd, want)
}

/// Tùy chọn "Ẩn khi chụp màn hình" (D117): ẩn notch khỏi ảnh chụp với mọi
/// kiểu dáng. Nếu tắt, chỉ ẩn khi kính mờ hoặc quay video yêu cầu.
pub fn hide_in_capture(hwnd: HWND, on: bool) {
    USER_WANTS.with(|u| u.set(on));
    let want = on || GLASS_WANTS.with(|g| g.get()) || RECORD_WANTS.with(|r| r.get());
    apply_capture(hwnd, want);
}

/// Tạm ẩn Notch khỏi video quay màn hình bằng `WDA_EXCLUDEFROMCAPTURE`
/// (Notch vẫn hiển thị và thao tác được trên màn hình).
pub fn hide_in_recording(hwnd: HWND, on: bool) {
    RECORD_WANTS.with(|r| r.set(on));
    let want = on || GLASS_WANTS.with(|g| g.get()) || USER_WANTS.with(|u| u.get());
    apply_capture(hwnd, want);
}

/// Đặt notch ra ngoài ảnh chụp (`on`) hoặc đưa lại vào trong: gồm cửa sổ
/// notch và cửa sổ hiển thị nơi GPU renderer vẽ. Trả về true nếu Windows áp dụng đúng.
fn apply_capture(hwnd: HWND, on: bool) -> bool {
    if CAPTURE.with(|c| c.get()) == on {
        return true;
    }
    let want = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    let set = |h: HWND| unsafe { set_window_affinity(h, want) };
    // Áp dụng cho cả hai, kể cả khi cái đầu tiên từ chối.
    let island = set(hwnd);
    let ok = visual().is_none_or(set) && island;
    if ok {
        CAPTURE.with(|c| c.set(on));
        crate::pinfo!("capture: notch {}", if on { "left out" } else { "back in" });
    } else if on {
        // Áp dụng nửa vời không có tác dụng: đưa cả hai trở lại ảnh chụp.
        unsafe {
            let _ = set_window_affinity(hwnd, WDA_NONE);
            if let Some(v) = visual() {
                let _ = set_window_affinity(v, WDA_NONE);
            }
        }
        crate::pwarn!("capture: Windows refused to leave the notch out");
    } else {
        crate::pwarn!("capture: putting the notch back in failed");
    }
    ok
}

/// Số bản dựng (build) của Windows (19041 = Windows 10 phiên bản 2004, bản
/// đầu tiên hỗ trợ ẩn cửa sổ khỏi ảnh chụp thay vì tô đen nó).
pub fn windows_build() -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if r.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().parse().ok()
}

/// Cửa sổ phụ ẩn: biểu tượng khay hệ thống, đăng ký AppBar (thông báo toàn
/// màn hình) và thông điệp nguồn điện.
pub fn create_helper_window() -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            HELPER_CLASS,
            w!("NotchNeik Helper"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    pub handle: isize,
    /// Hình chữ nhật đầy đủ của màn hình theo pixel vật lý.
    pub rect: RECT,
    /// Vùng làm việc (không tính thanh tác vụ).
    pub work: RECT,
    pub dpi: u32,
}

impl MonitorInfo {
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
    /// Tọa độ Y nơi notch treo xuống: bên dưới thanh tác vụ ở cạnh trên, nếu không thì cạnh trên màn hình.
    pub fn top(&self) -> i32 {
        if self.work.top > self.rect.top && self.work.left <= self.rect.left && self.work.right >= self.rect.right {
            self.work.top
        } else {
            self.rect.top
        }
    }
    pub fn center_x(&self) -> i32 {
        (self.rect.left + self.rect.right) / 2
    }
}

pub fn monitor_info(hmon: HMONITOR) -> Option<MonitorInfo> {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some(MonitorInfo {
            handle: hmon.0 as isize,
            rect: mi.rcMonitor,
            work: mi.rcWork,
            dpi: dx.max(96),
        })
    }
}

/// Một màn hình đang kết nối: handle, mã định danh thiết bị (không đổi khi
/// cắm lại; D103), tên (`\\.\DISPLAY1`), hình chữ nhật theo pixel màn hình
/// và có phải màn hình chính không.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    pub handle: isize,
    pub id: String,
    pub name: String,
    pub rect: RECT,
    pub primary: bool,
}

/// `DeviceID` của màn hình nối với đầu ra `name` (`\\.\DISPLAY1`), hoặc tên
/// nếu Windows không cung cấp.
fn monitor_id(name: &[u16]) -> Option<String> {
    let mut dd = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplayDevicesW(PCWSTR(name.as_ptr()), 0, &mut dd, EDD_GET_DEVICE_INTERFACE_NAME) }.as_bool();
    let len = dd.DeviceID.iter().position(|&c| c == 0).unwrap_or(dd.DeviceID.len());
    (ok && len > 0).then(|| String::from_utf16_lossy(&dd.DeviceID[..len]))
}

/// Các màn hình đang kết nối ngay lúc này.
pub fn displays() -> Vec<Display> {
    unsafe extern "system" fn each(hmon: HMONITOR, _hdc: HDC, _rect: *mut RECT, lp: LPARAM) -> BOOL {
        let out = &mut *(lp.0 as *mut Vec<Display>);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            let len = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            let name = String::from_utf16_lossy(&mi.szDevice[..len]);
            out.push(Display {
                handle: hmon.0 as isize,
                id: monitor_id(&mi.szDevice).unwrap_or_else(|| name.clone()),
                name,
                rect: mi.monitorInfo.rcMonitor,
                primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        BOOL(1)
    }
    let mut out: Vec<Display> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut Vec<Display> as isize));
    }
    out
}

pub fn pick_monitor(choice: &MonitorChoice) -> MonitorInfo {
    let all = displays();
    let keys: Vec<(String, String, bool)> = all.iter().map(|d| (d.id.clone(), d.name.clone(), d.primary)).collect();
    let picked = choose_monitor(choice, &keys).and_then(|(id, _, _)| all.iter().find(|d| &d.id == id));
    // Màn hình đã chọn không còn kết nối: dùng màn hình chính và vẫn giữ lựa
    // chọn cũ (sẽ tự quay lại khi cắm lại; D103).
    let found = picked.is_some_and(|d| match choice {
        MonitorChoice::Primary => true,
        MonitorChoice::Named(n) => &d.name == n,
        MonitorChoice::Device { id, name } => &d.id == id || &d.name == name,
    });
    if !found {
        crate::pinfo!("monitor: the chosen one is not connected; using the primary one");
    }
    let hmon = match picked {
        Some(d) => HMONITOR(d.handle as *mut core::ffi::c_void),
        None => unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) },
    };
    monitor_info(hmon).unwrap_or(MonitorInfo {
        handle: 0,
        rect: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        work: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        },
        dpi: 96,
    })
}

// ---------------------------------------------------------------- đồng hồ khung hình

/// Tần số quét của `hmon` theo Hz dựa trên chế độ hiện tại (0 nếu không rõ).
pub fn refresh_hz(hmon: HMONITOR) -> u32 {
    unsafe {
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            return 0;
        }
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if EnumDisplaySettingsW(PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            dm.dmDisplayFrequency
        } else {
            0
        }
    }
}

/// Đầu ra DXGI (màn hình) hiển thị `hmon`, nếu có adapter điều khiển nó.
fn output_for(hmon: HMONITOR) -> Option<IDXGIOutput> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            let mut j = 0;
            while let Ok(output) = adapter.EnumOutputs(j) {
                if output.GetDesc().is_ok_and(|d| d.Monitor == hmon) {
                    return Some(output);
                }
                j += 1;
            }
            i += 1;
        }
        None
    }
}

/// Nguồn mà đồng hồ chờ ở mỗi lần quét dọc.
enum Vblank {
    /// `WaitForVBlank` trên màn hình của notch: tần số quét thực (60, 144, 240 Hz).
    Output(IDXGIOutput),
    /// Không có đầu ra DXGI (một số phiên điều khiển từ xa): chờ DWM kết xuất.
    Dwm,
    /// Cả hai đều không chặn ổn định: ngủ một chu kỳ (bộ đếm thời gian).
    Timer,
}

impl Vblank {
    fn for_monitor(hmon: HMONITOR) -> Self {
        match output_for(hmon) {
            Some(o) => Vblank::Output(o),
            None => Vblank::Dwm,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Vblank::Output(_) => "display vblank",
            Vblank::Dwm => "DWM flush",
            Vblank::Timer => "timer",
        }
    }

    /// Chặn cho tới vblank tiếp theo. Trả về false nếu nguồn lỗi. Bộ đếm thời
    /// gian tự giữ lịch trong `next_due` (giây đơn điệu).
    fn wait(&self, period: f64, next_due: &mut f64) -> bool {
        match self {
            Vblank::Output(o) => unsafe { o.WaitForVBlank().is_ok() },
            Vblank::Dwm => unsafe { DwmFlush().is_ok() },
            Vblank::Timer => {
                let now = clock::mono();
                if *next_due < now || *next_due > now + 2.0 * period {
                    *next_due = now + period;
                }
                std::thread::sleep(Duration::from_secs_f64(*next_due - now));
                *next_due += period;
                true
            }
        }
    }
}

fn f64_load(a: &AtomicU64) -> f64 {
    f64::from_bits(a.load(Ordering::Acquire))
}

fn f64_store(a: &AtomicU64, v: f64) {
    a.store(v.to_bits(), Ordering::Release);
}

struct ClockShared {
    active: Mutex<bool>,
    cv: Condvar,
    /// Đang có một WM_APP_FRAME trong hàng đợi chưa xử lý.
    pending: AtomicBool,
    stop: AtomicBool,
    /// Gửi một khung hình mỗi n vblank (1 = toàn bộ tần số quét).
    divisor: AtomicU32,
    /// Thời điểm gắn nhịp (giây đơn điệu) của vblank gần nhất.
    latest: AtomicU64,
    /// Ước lượng chu kỳ làm tươi (giây).
    period: AtomicU64,
    /// Màn hình của notch (HMONITOR); đồng hồ bám theo màn hình này.
    monitor: AtomicIsize,
    /// Đồng hồ vừa chạy lại sau khi dừng (UI xóa cờ này).
    resumed: AtomicBool,
    /// Số vblank giữa khung hình đã gửi trước đó và khung hình mới nhất.
    periods: AtomicU32,
    /// Tần số của chế độ màn hình (Hz, 0 = chưa rõ).
    nominal_hz: AtomicU32,
    /// Cấu hình màn hình đã thay đổi: đọc lại tần số và đầu ra.
    display_changed: AtomicBool,
}

impl ClockShared {
    fn new(hz: u32, monitor: isize) -> Self {
        Self {
            active: Mutex::new(false),
            cv: Condvar::new(),
            pending: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            divisor: AtomicU32::new(1),
            latest: AtomicU64::new(clock::mono().to_bits()),
            period: AtomicU64::new(period_for_hz(hz).to_bits()),
            monitor: AtomicIsize::new(monitor),
            resumed: AtomicBool::new(true),
            periods: AtomicU32::new(1),
            nominal_hz: AtomicU32::new(hz),
            display_changed: AtomicBool::new(false),
        }
    }

    /// Đổi bộ chia; nếu giảm xuống, đánh thức giấc ngủ ngắn đang chạy để khung
    /// hình tiếp theo đến ngay ở vblank kế tiếp chứ không đợi hết giấc ngủ.
    fn set_divisor(&self, n: u32) {
        let n = n.max(1);
        let old = self.divisor.swap(n, Ordering::Relaxed);
        if n < old {
            let _active = self.active.lock().unwrap();
            self.cv.notify_all();
        }
    }

    /// Ngủ `dur` giữa các khung hình nền được lấy với bộ chia `div`. Quay lại
    /// sớm hơn nếu bộ chia giảm, đồng hồ dừng hoặc tắt hẳn. Trả về true nếu
    /// giấc ngủ bị cắt ngang.
    fn nap(&self, div: u32, dur: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + dur;
        let mut active = self.active.lock().unwrap();
        loop {
            if self.stop.load(Ordering::Relaxed) || !*active || self.divisor.load(Ordering::Relaxed) < div {
                return true;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            active = self.cv.wait_timeout(active, deadline - now).unwrap().0;
        }
    }
}

/// Một khung hình điều phối bởi vblank, như luồng UI nhìn thấy.
#[derive(Clone, Copy, Debug)]
pub struct FrameTick {
    /// Thời điểm gắn nhịp (giây đơn điệu) của vblank cho khung hình này.
    pub vblank: f64,
    /// Chu kỳ làm tươi (giây).
    pub period: f64,
    /// Khung hình đầu tiên sau khi đồng hồ tạm dừng.
    pub resumed: bool,
    /// Số vblank kể từ khung hình đã gửi trước đó (1 = không bỏ nhịp nào).
    pub periods: u32,
}

/// Gửi `WM_APP_FRAME` ở mỗi lần quét dọc của màn hình notch khi đang chạy,
/// và ngủ (0% CPU) khi dừng. Thời điểm khung hình được gắn vào nhịp màn
/// hình nên mỗi bước hoạt ảnh là bội số chính xác của chu kỳ quét.
pub struct FrameClock {
    shared: Arc<ClockShared>,
}

impl FrameClock {
    pub fn start(hwnd: SendHwnd, monitor: isize) -> Self {
        let hz = refresh_hz(HMONITOR(monitor as *mut core::ffi::c_void));
        let shared = Arc::new(ClockShared::new(hz, monitor));
        let s = shared.clone();
        std::thread::Builder::new()
            .name("notchneik-frame-clock".into())
            .spawn(move || clock_thread(s, hwnd))
            .expect("spawn frame clock");
        Self { shared }
    }

    /// Bắt đầu (true) hoặc dừng (false) đồng hồ.
    pub fn set_active(&self, on: bool) {
        let mut a = self.shared.active.lock().unwrap();
        if *a != on {
            *a = on;
            self.shared.cv.notify_all();
        }
    }

    /// Gửi mỗi `n` vblank (1 = mỗi lần làm tươi).
    pub fn set_divisor(&self, n: u32) {
        self.shared.set_divisor(n);
    }

    /// Bám theo màn hình mà notch đang nằm trên và đọc lại tần số của nó
    /// (có thể đã đổi giữa 60 và 144 Hz trên cùng một màn hình).
    pub fn set_monitor(&self, hmon: isize) {
        self.shared.monitor.store(hmon, Ordering::Relaxed);
        self.shared.display_changed.store(true, Ordering::Release);
    }

    /// Tần số chế độ màn hình theo Hz (ổn định, khác với [`Self::period`]).
    pub fn nominal_hz(&self) -> f64 {
        match self.shared.nominal_hz.load(Ordering::Relaxed) {
            hz if hz >= 20 => hz as f64,
            _ => 1.0 / self.period(),
        }
    }

    /// Chu kỳ làm tươi của màn hình notch (giây).
    pub fn period(&self) -> f64 {
        f64_load(&self.shared.period)
    }

    /// Gọi khi nhận được `WM_APP_FRAME`: thông tin vblank tương ứng.
    pub fn tick(&self) -> FrameTick {
        FrameTick {
            vblank: f64_load(&self.shared.latest),
            period: self.period(),
            resumed: self.shared.resumed.swap(false, Ordering::AcqRel),
            periods: self.shared.periods.load(Ordering::Acquire),
        }
    }

    /// Gọi khi đã xử lý xong một `WM_APP_FRAME`.
    pub fn frame_handled(&self) {
        self.shared.pending.store(false, Ordering::Release);
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.cv.notify_all();
    }
}

fn clock_thread(s: Arc<ClockShared>, hwnd: SendHwnd) {
    let mut monitor = s.monitor.load(Ordering::Relaxed);
    let hmon = |m: isize| HMONITOR(m as *mut core::ffi::c_void);
    let mut src = Vblank::for_monitor(hmon(monitor));
    let mut timeline = VsyncTimeline::new(f64_load(&s.period));
    let mut hz = s.nominal_hz.load(Ordering::Relaxed);
    // Thời điểm đọc chế độ màn hình gần nhất (đọc lại mỗi giây khi đang chạy:
    // chế độ có thể đổi mà không báo trước cho luồng nền).
    let mut checked_at = clock::mono();
    crate::pinfo!("frame clock: {} at {:.1} Hz", src.name(), 1.0 / timeline.period());
    // Số vblank đếm được từ khung hình gửi gần nhất.
    let mut since_post = u32::MAX;
    // Các lần chờ trả về ngay lập tức hoặc lỗi liên tiếp (nguồn không chịu chặn).
    let mut bad = 0u32;
    // Thời điểm đồng hồ chuyển sang bộ đếm thời gian (thử lại màn hình định
    // kỳ), và mốc tiếp theo của bộ đếm thời gian.
    let mut timer_since = 0.0f64;
    let mut next_due = 0.0f64;
    let mut parked = true;
    loop {
        {
            let mut active = s.active.lock().unwrap();
            if !*active {
                parked = true;
            }
            while !*active && !s.stop.load(Ordering::Relaxed) {
                active = s.cv.wait(active).unwrap();
            }
        }
        if s.stop.load(Ordering::Relaxed) {
            break;
        }
        let mut recheck = s.display_changed.swap(false, Ordering::AcqRel)
            || timeline.off_rhythm() >= OFF_RHYTHM_LIMIT
            || clock::mono() - checked_at > 1.0;
        if parked {
            parked = false;
            recheck = true;
            timeline.reset();
            since_post = u32::MAX;
            s.resumed.store(true, Ordering::Release);
        }
        let m = s.monitor.load(Ordering::Relaxed);
        if recheck || m != monitor {
            checked_at = clock::mono();
            let now_hz = refresh_hz(hmon(m));
            if m != monitor || now_hz != hz {
                monitor = m;
                hz = now_hz;
                s.nominal_hz.store(hz, Ordering::Relaxed);
                src = Vblank::for_monitor(hmon(m));
                bad = 0;
                timeline.set_nominal_period(period_for_hz(hz));
                crate::pinfo!("frame clock: {} at {:.1} Hz", src.name(), 1.0 / timeline.period());
            } else if timeline.off_rhythm() >= OFF_RHYTHM_LIMIT {
                timeline.reset();
            }
        } else if matches!(src, Vblank::Timer) && clock::mono() - timer_since > 5.0 {
            // Có thể màn hình đã chặn ổn định trở lại (trước đó tắt hoặc đổi chế độ).
            src = Vblank::for_monitor(hmon(m));
            bad = 0;
        }

        let period = timeline.period();
        // Với bộ chia n (khung hình nền), ngủ n-1 chu kỳ trừ một khoảng dự phòng
        // rồi chỉ chờ đúng vblank cần thiết: thức dậy ở mỗi lần làm tươi để bỏ
        // qua 5 trong 6 lần tốn CPU hơn cả chính việc vẽ khung hình.
        let div = s.divisor.load(Ordering::Relaxed);
        if div > 1 && since_post != u32::MAX && since_post + 1 < div {
            let skip = (div - since_post - 1) as f64;
            let nap = period * skip - 0.5 * period;
            // Có thể ngắt: nếu UI hạ bộ chia (bắt đầu chuyển động), khung hình
            // tiếp theo sẽ tới ngay ở vblank kế tiếp.
            if nap > 0.001 && s.nap(div, std::time::Duration::from_secs_f64(nap)) {
                continue;
            }
        }
        let t0 = clock::mono();
        let ok = src.wait(period, &mut next_due);
        let raw = clock::mono();
        // Lần chờ trả về nhanh hơn nhiều so với một chu kỳ, lặp đi lặp lại,
        // nghĩa là không hề chờ: chuyển sang giữ nhịp bằng bộ đếm thời gian thay vì quay vòng.
        if !ok || raw - t0 < 0.15 * period {
            bad += 1;
            if bad >= 3 && !matches!(src, Vblank::Timer) {
                if timer_since == 0.0 {
                    crate::pwarn!(
                        "frame clock: {} isn't blocking ({}); using the timer",
                        src.name(),
                        if ok { "returns at once" } else { "fails" }
                    );
                }
                src = Vblank::Timer;
                timer_since = raw;
            }
            if !ok || bad >= 3 {
                continue;
            }
        } else {
            bad = 0;
        }

        let (t, n) = timeline.lock(raw);
        if n == 0 {
            continue;
        }
        f64_store(&s.latest, t);
        f64_store(&s.period, timeline.period());
        since_post = since_post.saturating_add(n);
        if since_post < s.divisor.load(Ordering::Relaxed) {
            continue;
        }
        if !s.pending.swap(true, Ordering::AcqRel) {
            s.periods.store(since_post.min(1000), Ordering::Release);
            since_post = 0;
            unsafe {
                let _ = PostMessageW(hwnd.hwnd(), WM_APP_FRAME, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_classes_carry_the_product_name() {
        for class in [ISLAND_CLASS, HELPER_CLASS, VISUAL_CLASS, SETTINGS_CLASS] {
            assert!(unsafe { class.to_string() }.unwrap().starts_with("NotchNeik."));
        }
    }

    #[test]
    fn a_lower_divisor_cuts_the_nap_short() {
        let s = Arc::new(ClockShared::new(60, 0));
        *s.active.lock().unwrap() = true;
        s.set_divisor(6);
        let waker = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            waker.set_divisor(1);
        });
        let t0 = std::time::Instant::now();
        let cut = s.nap(6, std::time::Duration::from_millis(800));
        t.join().unwrap();
        assert!(cut, "giấc ngủ ngắn lẽ ra phải bị cắt ngang");
        assert!(t0.elapsed() < std::time::Duration::from_millis(300), "{:?}", t0.elapsed());
        // Không thay đổi gì thì giấc ngủ kéo dài đúng thời gian yêu cầu.
        let t1 = std::time::Instant::now();
        assert!(!s.nap(1, std::time::Duration::from_millis(40)));
        assert!(t1.elapsed() >= std::time::Duration::from_millis(35));
    }

    #[test]
    fn displays_lists_the_primary_monitor() {
        let d = displays();
        assert!(d.iter().any(|m| m.primary), "{d:?}");
        assert!(d.iter().all(|m| m.name.starts_with(r"\\.\DISPLAY")), "{d:?}");
    }

    #[test]
    fn exclude_from_capture_works_on_layered_window() {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("NotchNeikWdaTest"),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                GetModuleHandleW(None).unwrap(),
                None,
            )
        }
        .unwrap();
        let on = unsafe { set_window_affinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
        let vis_after_on = unsafe { IsWindowVisible(hwnd).as_bool() };
        let off = unsafe { set_window_affinity(hwnd, WDA_NONE) };
        let vis_after_off = unsafe { IsWindowVisible(hwnd).as_bool() };
        let pending = layered_reset_pending();
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        let _ = take_layered_reset();
        assert!(on, "WDA_EXCLUDEFROMCAPTURE must succeed on WS_EX_LAYERED windows");
        assert!(off, "WDA_NONE must restore cleanly");
        assert!(!vis_after_on && !vis_after_off, "hidden window must stay hidden");
        assert!(!pending || !layered_reset_pending());
    }
}
