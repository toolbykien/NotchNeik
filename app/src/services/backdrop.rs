//! Phần nền phía sau kính màn hình (D113): bản sao vùng bên dưới
//! cửa sổ notch, để lớp kính bẻ cong, làm mờ và nhuộm màu.
//!
//! Chỉ chạy khi chọn Kính mờ (Frosted) hoặc Kính lỏng (Liquid) và notch đang hiện.
//! Một thread riêng giữ thiết bị Direct3D trên adapter của màn hình
//! chứa notch và nhân bản đầu ra đó (DXGI Desktop Duplication). Cửa sổ
//! notch được loại khỏi vùng chụp (`window::exclude_from_capture`), nên
//! bản sao chỉ thấy nội dung bên dưới, không bao giờ thấy notch. Windows chỉ
//! giao khung hình khi desktop thay đổi; thread sao chép vùng hình chữ nhật
//! của cửa sổ và, nếu các pixel thực sự khác bản sao gần nhất, thì lưu lại
//! và đánh thức UI thread.
//!
//! Bản sao chỉ nằm trong bộ nhớ và bị ghi đè mỗi lần: không bao giờ lưu ra đĩa,
//! ghi vào log hay gửi đi đâu. Các gián đoạn (màn hình bảo mật của
//! thông báo UAC, đổi chế độ hoặc cắm lại màn hình, reset GPU) đều được
//! chờ phục hồi. Chỉ những lỗi không thể tự hết mới khiến bỏ cuộc hẳn
//! và notch chuyển sang kính khói (Smoke): màn hình bị xoay, hoặc màn hình
//! mà máy này không cho phép sao chép (Remote Desktop, hoặc không adapter nào
//! hiển thị nó có thể sao chép được). Màn hình HDR được sao chép ở dạng half-float
//! và chuyển tại đây sang sRGB 8-bit (`notchneik_core::hdr`); mọi màn hình khác
//! đều yêu cầu 8-bit, Windows tự chuyển đổi dù trình quản lý màu ghép
//! desktop ở 16-bit. Log sẽ ghi rõ lý do.

use crate::events::{AppEvent, EventSink};
use notchneik_core::hdr::{white_from_level, HalfToSrgb, DEFAULT_WHITE};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{Interface, Result};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;

/// Bản sao vùng hình chữ nhật của cửa sổ: BGRA, từ trên xuống dưới, `w * 4`
/// byte mỗi hàng, chụp khi góc cửa sổ ở tọa độ (`left`, `top`) pixel màn hình.
pub struct Frame {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u8>,
    pub left: i32,
    pub top: i32,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Starting,
    Running,
    /// Đã bỏ cuộc hẳn (notch chuyển sang vẽ kính khói); lý do để ghi log.
    Failed(String),
}

struct Shared {
    /// Hình chữ nhật của cửa sổ notch theo tọa độ pixel màn hình.
    rect: Mutex<RECT>,
    /// Tăng khi hình chữ nhật di chuyển: thread bắt đầu một phiên duplication mới,
    /// phiên mới sẽ giao toàn bộ màn hình một lần.
    rect_gen: AtomicU64,
    latest: Mutex<Option<Arc<Frame>>>,
    generation: AtomicU64,
    status: Mutex<Status>,
    stop: AtomicBool,
    /// Khoảng nghỉ tối thiểu giữa hai lần chờ khung hình, tính bằng ms (O2): notch
    /// khi đóng không cần hơn 20 bản sao mỗi giây của phần nền phía sau, nhờ đó
    /// con trỏ chuột và thay đổi ở phần còn lại của màn hình không đánh thức
    /// thread hàng trăm lần mỗi giây.
    pace_ms: AtomicU32,
    /// Tần số quét của màn hình đang sao chép (Hz; 0 khi chưa biết), dùng cho
    /// độ mượt Tối đa (D134).
    refresh_hz: AtomicU32,
}

pub struct Backdrop {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    taken: u64,
}

impl Backdrop {
    /// Bắt đầu sao chép `rect` (pixel màn hình) trên `monitor`.
    pub fn start(sink: EventSink, monitor: isize, rect: RECT) -> Self {
        let shared = Arc::new(Shared {
            rect: Mutex::new(rect),
            rect_gen: AtomicU64::new(0),
            latest: Mutex::new(None),
            generation: AtomicU64::new(0),
            status: Mutex::new(Status::Starting),
            stop: AtomicBool::new(false),
            pace_ms: AtomicU32::new(notchneik_core::glass_prefs::pace_ms(
                notchneik_core::glass_prefs::Fluency::Normal,
                false,
                0,
            )),
            refresh_hz: AtomicU32::new(0),
        });
        let s = shared.clone();
        let tell = sink.clone();
        let thread = std::thread::Builder::new()
            .name("notchneik-backdrop".into())
            .spawn(move || {
                let status = match run(&s, &sink, monitor) {
                    Ok(()) => return,
                    Err(why) => why,
                };
                crate::pinfo!("glass: screen copy stopped ({status}); smoke style instead");
                *s.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Failed(status);
                sink.send(AppEvent::Backdrop);
            })
            .ok();
        if thread.is_none() {
            *shared.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Failed("couldn't start the copy thread".into());
            tell.send(AppEvent::Backdrop);
        }
        Self { shared, thread, taken: 0 }
    }

    /// Nhịp tối đa của việc sao chép, tính bằng ms giữa hai lần chờ (O2, D134;
    /// `notchneik_core::glass_prefs::pace_ms`).
    pub fn set_pace(&self, ms: u32) {
        self.shared.pace_ms.store(ms, Ordering::Relaxed);
    }

    /// Tần số quét của màn hình đang sao chép (0 khi chưa biết).
    pub fn refresh_hz(&self) -> u32 {
        self.shared.refresh_hz.load(Ordering::Relaxed)
    }

    /// Cửa sổ notch đã di chuyển hoặc đổi kích thước.
    pub fn set_rect(&self, rect: RECT) {
        let mut r = self.shared.rect.lock().unwrap_or_else(|p| p.into_inner());
        if *r != rect {
            *r = rect;
            self.shared.rect_gen.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Bản sao mới nhất, mỗi bản chỉ lấy một lần.
    pub fn take_new(&mut self) -> Option<Arc<Frame>> {
        if self.shared.generation.load(Ordering::Acquire) == self.taken {
            return None;
        }
        let f = self.shared.latest.lock().unwrap_or_else(|p| p.into_inner()).clone()?;
        self.taken = f.generation;
        Some(f)
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // O27: không chờ thread trên UI thread (tối đa 250 ms khi đổi
        // kiểu kính, A19). Thread thức dậy ít nhất mỗi 250 ms, thấy `stop` và tự
        // kết thúc; dữ liệu dùng chung nằm trong `Arc`.
        drop(self.thread.take());
    }
}

/// Mỗi đầu ra hiển thị `monitor`, kèm adapter của nó. Laptop có hai
/// GPU có thể liệt kê màn hình trên cả hai; chỉ GPU điều khiển màn hình mới sao chép được.
unsafe fn find_outputs(monitor: isize) -> std::result::Result<Vec<(IDXGIAdapter1, IDXGIOutput, DXGI_OUTPUT_DESC)>, String> {
    let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| format!("no DXGI factory: {e}"))?;
    let mut found = Vec::new();
    let mut a = 0;
    while let Ok(adapter) = factory.EnumAdapters1(a) {
        let mut o = 0;
        while let Ok(output) = adapter.EnumOutputs(o) {
            if let Ok(desc) = output.GetDesc() {
                if desc.Monitor == HMONITOR(monitor as *mut core::ffi::c_void) {
                    found.push((adapter.clone(), output, desc));
                }
            }
            o += 1;
        }
        a += 1;
    }
    if found.is_empty() {
        return Err("the notch's monitor isn't on any adapter's outputs".into());
    }
    Ok(found)
}

fn luid(adapter: &IDXGIAdapter1) -> Option<(u32, i32)> {
    unsafe { adapter.GetDesc1().ok().map(|d| (d.AdapterLuid.LowPart, d.AdapterLuid.HighPart)) }
}

unsafe fn device_on(adapter: &IDXGIAdapter1) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
        D3D_FEATURE_LEVEL_9_3,
    ];
    let (mut dev, mut ctx) = (None, None);
    D3D11CreateDevice(
        adapter,
        D3D_DRIVER_TYPE_UNKNOWN,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        Some(&levels),
        D3D11_SDK_VERSION,
        Some(&mut dev),
        None,
        Some(&mut ctx),
    )?;
    match (dev, ctx) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(windows::Win32::Foundation::E_FAIL.into()),
    }
}

/// Màn hình đang ở chế độ HDR (Windows gửi tín hiệu HDR10).
unsafe fn is_hdr(output: &IDXGIOutput) -> bool {
    output
        .cast::<IDXGIOutput6>()
        .ok()
        .and_then(|o| o.GetDesc1().ok())
        .is_some_and(|d| d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020)
}

/// Độ sáng nội dung SDR của Windows trên màn hình `gdi`
/// ("\\.\DISPLAY1"), theo đơn vị scRGB (1.0 = 80 nits): mức đặt màu trắng
/// của các cửa sổ trên desktop HDR.
unsafe fn sdr_white(gdi: &str) -> Option<f32> {
    let (mut np, mut nm) = (0u32, 0u32);
    if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).0 != 0 {
        return None;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
    if QueryDisplayConfig(
        QDC_ONLY_ACTIVE_PATHS,
        &mut np,
        paths.as_mut_ptr(),
        &mut nm,
        modes.as_mut_ptr(),
        None,
    )
    .0 != 0
    {
        return None;
    }
    for p in paths.iter().take(np as usize) {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
            continue;
        }
        if !String::from_utf16_lossy(&source.viewGdiDeviceName)
            .trim_end_matches('\0')
            .eq_ignore_ascii_case(gdi)
        {
            continue;
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size: std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                adapterId: p.targetInfo.adapterId,
                id: p.targetInfo.id,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut white.header) != 0 {
            return None;
        }
        return Some(white_from_level(white.SDRWhiteLevel));
    }
    None
}

/// Nhân bản `output`: màn hình HDR dùng half-float (bản 8-bit
/// của Windows bị nhợt nhạt), các màn hình khác dùng BGRA 8-bit mà
/// kính lấy mẫu. Trình quản lý màu của Windows cũng có thể
/// ghép desktop SDR ở 16-bit; yêu cầu 8-bit sẽ buộc Windows tự chuyển đổi.
unsafe fn duplicate(output: &IDXGIOutput, dev: &ID3D11Device, hdr: bool) -> std::result::Result<IDXGIOutputDuplication, String> {
    let formats: &[DXGI_FORMAT] = if hdr {
        &[DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM]
    } else {
        &[DXGI_FORMAT_B8G8R8A8_UNORM]
    };
    let dup = match output.cast::<IDXGIOutput5>() {
        Ok(o5) => o5.DuplicateOutput1(dev, 0, formats),
        Err(_) => output
            .cast::<IDXGIOutput1>()
            .map_err(|e| format!("no IDXGIOutput1: {e}"))?
            .DuplicateOutput(dev),
    };
    dup.map_err(|e| {
        if e.code() == DXGI_ERROR_UNSUPPORTED {
            format!("Windows can't copy this display from the adapter that drives it ({e})")
        } else if e.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE {
            format!("too many screen copies running ({e})")
        } else {
            format!("screen copy refused ({e})")
        }
    })
}

/// `r` trừ `origin`, cắt gọn trong `w`×`h`.
fn local(r: RECT, origin: (i32, i32), w: i32, h: i32) -> RECT {
    RECT {
        left: (r.left - origin.0).clamp(0, w),
        top: (r.top - origin.1).clamp(0, h),
        right: (r.right - origin.0).clamp(0, w),
        bottom: (r.bottom - origin.1).clamp(0, h),
    }
}

fn overlaps(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Kiểm tra xem có dirty rect hay move rect nào của khung hình chạm vào `area` không. `meta` là
/// kích thước theo byte của metadata khung hình, giới hạn hai danh sách đó.
unsafe fn frame_touches(
    dup: &IDXGIOutputDuplication,
    meta: u32,
    area: &RECT,
    moves: &mut Vec<DXGI_OUTDUPL_MOVE_RECT>,
    dirty: &mut Vec<RECT>,
) -> bool {
    if meta == 0 {
        return true;
    }
    let move_size = std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>();
    moves.resize(meta as usize / move_size + 1, DXGI_OUTDUPL_MOVE_RECT::default());
    let mut used = 0u32;
    if dup
        .GetFrameMoveRects((moves.len() * move_size) as u32, moves.as_mut_ptr(), &mut used)
        .is_err()
    {
        return true;
    }
    if moves[..(used as usize / move_size).min(moves.len())]
        .iter()
        .any(|m| overlaps(&m.DestinationRect, area))
    {
        return true;
    }
    let rect_size = std::mem::size_of::<RECT>();
    dirty.resize(meta as usize / rect_size + 1, RECT::default());
    let mut used = 0u32;
    if dup
        .GetFrameDirtyRects((dirty.len() * rect_size) as u32, dirty.as_mut_ptr(), &mut used)
        .is_err()
    {
        return true;
    }
    dirty[..(used as usize / rect_size).min(dirty.len())]
        .iter()
        .any(|d| overlaps(d, area))
}

/// Các gián đoạn được chờ với khoảng nghỉ tăng dần; màn hình nào
/// chưa từng sao chép được lần nào sẽ bị bỏ cuộc sau khoảng thời gian này.
const NEVER_WORKED: Duration = Duration::from_secs(10);

/// Khoảng nghỉ trước khi thử lại sau một gián đoạn (`tries` lần cho đến hiện tại).
fn backoff(s: &Shared, tries: u32) -> bool {
    let wait = Duration::from_millis((100u64 << tries.min(4)).min(1000));
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if s.stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Vòng lặp sao chép. Trả về Ok(()) khi được yêu cầu dừng; Err(lý do) nếu không thể tiếp tục.
fn run(s: &Shared, sink: &EventSink, monitor: isize) -> std::result::Result<(), String> {
    unsafe {
        let started = Instant::now();
        let mut device: Option<(ID3D11Device, ID3D11DeviceContext)> = None;
        // Adapter nơi `device` đang chạy.
        let mut device_on_luid = None;
        let mut staging: Option<(ID3D11Texture2D, i32, i32, DXGI_FORMAT)> = None;
        // Nơi chứa bản sao tạm; chỉ chuyển sang `Frame` nếu có thay đổi.
        let mut spare: Vec<u8> = Vec::new();
        // Chuyển từ half-float sang sRGB 8-bit, theo mức trắng SDR mục tiêu
        // (chỉ dùng với màn hình HDR).
        let mut to_srgb: Option<HalfToSrgb> = None;
        let (mut moves, mut dirty) = (Vec::new(), Vec::new());
        let mut last: Option<Arc<Frame>> = None;
        let mut announced = false;
        let mut tries = 0u32;
        // Thử lại sau gián đoạn, trừ khi dừng hoặc màn hình này
        // chưa từng hoạt động (khi đó `why` là lý do bỏ cuộc).
        let retry = |tries: &mut u32, announced: bool, why: String| -> std::result::Result<bool, String> {
            if !announced && started.elapsed() > NEVER_WORKED {
                return Err(why);
            }
            *tries += 1;
            Ok(backoff(s, *tries))
        };
        'dup: loop {
            if s.stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            // Màn hình có thể di chuyển, xoay và kết nối lại: tìm lại mỗi lần.
            let found = match find_outputs(monitor) {
                Ok(v) => v,
                Err(why) => {
                    if !retry(&mut tries, announced, why)? {
                        return Ok(());
                    }
                    continue;
                }
            };
            let rect_gen = s.rect_gen.load(Ordering::Relaxed);
            // Ưu tiên adapter đã hoạt động lần trước, rồi đến các adapter khác.
            let mut order: Vec<usize> = (0..found.len()).collect();
            order.sort_by_key(|&i| luid(&found[i].0) != device_on_luid);
            let mut why = String::new();
            let mut got = None;
            for i in order {
                let (adapter, output, odesc) = &found[i];
                if !matches!(odesc.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED) {
                    return Err("the display is rotated".into());
                }
                if device.is_none() || luid(adapter) != device_on_luid {
                    match device_on(adapter) {
                        Ok(d) => {
                            device = Some(d);
                            device_on_luid = luid(adapter);
                            staging = None;
                        }
                        Err(e) => {
                            why = format!("no Direct3D device on the display's adapter: {e}");
                            device = None;
                            continue;
                        }
                    }
                }
                let Some((dev, _)) = device.as_ref() else { continue };
                let hdr = is_hdr(output);
                match duplicate(output, dev, hdr) {
                    Ok(d) => {
                        got = Some((d, *odesc, hdr));
                        break;
                    }
                    Err(e) => {
                        // Bị từ chối khi đang có thông báo UAC hoặc màn hình khóa,
                        // hoặc trong lúc đổi chế độ; thiết bị có thể từ trước khi
                        // reset; hoặc adapter này chỉ liệt kê màn hình do GPU khác điều khiển.
                        why = e;
                        device = None;
                    }
                }
            }
            let Some((dup, odesc, hdr)) = got else {
                if !retry(&mut tries, announced, why)? {
                    return Ok(());
                }
                continue;
            };
            let Some((dev, ctx)) = device.clone() else { continue };
            let origin = (odesc.DesktopCoordinates.left, odesc.DesktopCoordinates.top);
            let name = String::from_utf16_lossy(&odesc.DeviceName).trim_end_matches('\0').to_string();
            // Các cửa sổ SDR giữ mức sáng SDR của Windows trên desktop
            // HDR; mọi nội dung half-float khác có mức trắng tại 1.0.
            let white = if hdr { sdr_white(&name).unwrap_or(DEFAULT_WHITE) } else { 1.0 };
            // Bảng tra (64 KB) chỉ cần khi bật HDR.
            if !hdr {
                to_srgb = None;
            } else if to_srgb.as_ref().map(|t| t.white()) != Some(white) {
                to_srgb = Some(HalfToSrgb::new(white));
            }
            let ddesc = dup.GetDesc();
            let (ow, oh) = (ddesc.ModeDesc.Width as i32, ddesc.ModeDesc.Height as i32);
            let rate = ddesc.ModeDesc.RefreshRate;
            s.refresh_hz.store(rate.Numerator / rate.Denominator.max(1), Ordering::Relaxed);
            let mut fresh = true; // phiên duplication mới bắt đầu với toàn màn hình
            let mut last_wait: Option<Instant> = None;
            loop {
                if s.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                // O2: tối đa một vòng lặp mỗi `pace_ms`. Desktop Duplication
                // tích lũy các thay đổi ở giữa (bao gồm cả dirty rect),
                // nên không mất gì: chỉ gom lại.
                if let Some(t) = last_wait {
                    let pace = Duration::from_millis(s.pace_ms.load(Ordering::Relaxed) as u64);
                    let left = pace.saturating_sub(t.elapsed());
                    if !left.is_zero() {
                        std::thread::sleep(left);
                        continue;
                    }
                }
                last_wait = Some(Instant::now());
                if s.rect_gen.load(Ordering::Relaxed) != rect_gen {
                    continue 'dup;
                }
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res: Option<IDXGIResource> = None;
                match dup.AcquireNextFrame(250, &mut info, &mut res) {
                    Ok(()) => {}
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                    Err(e) => {
                        // Mất phiên (đổi desktop hoặc đổi chế độ) hoặc GPU bị
                        // reset: khởi tạo lại từ màn hình, sau một khoảng nghỉ.
                        if e.code() == DXGI_ERROR_DEVICE_REMOVED || e.code() == DXGI_ERROR_DEVICE_RESET {
                            device = None;
                        }
                        if !retry(&mut tries, announced, format!("frame wait failed: {e}"))? {
                            return Ok(());
                        }
                        continue 'dup;
                    }
                }
                let rect = *s.rect.lock().unwrap_or_else(|p| p.into_inner());
                let area = local(rect, origin, ow, oh);
                let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
                let wanted = w > 0
                    && h > 0
                    && area.right > area.left
                    && area.bottom > area.top
                    && info.LastPresentTime != 0
                    && (fresh || frame_touches(&dup, info.TotalMetadataBufferSize, &area, &mut moves, &mut dirty));
                let mut copied = None;
                if wanted {
                    if let Some(tex) = res.as_ref().and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                        let mut tdesc = D3D11_TEXTURE2D_DESC::default();
                        tex.GetDesc(&mut tdesc);
                        let half = tdesc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT;
                        if tdesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM && !half {
                            let _ = dup.ReleaseFrame();
                            return Err(format!("the display sends {:?} pixels", tdesc.Format));
                        }
                        let convert = if half { to_srgb.as_ref() } else { None };
                        match copy_area(
                            &dev,
                            &ctx,
                            &tex,
                            tdesc.Format,
                            convert,
                            &mut staging,
                            area,
                            rect,
                            origin,
                            w,
                            h,
                            &mut spare,
                        ) {
                            Ok(()) => copied = Some(()),
                            Err(e) => crate::pwarn!("glass: copying the screen failed ({e})"),
                        }
                    }
                }
                let _ = dup.ReleaseFrame();
                tries = 0;
                if copied.is_some() {
                    fresh = false;
                    // Dirty rect cũng bao gồm các lần vẽ lại nhưng không
                    // đổi gì: khi đó giữ lại bộ đệm cho lần sau.
                    let same = last
                        .as_ref()
                        .is_some_and(|l| l.w == w && l.h == h && l.left == rect.left && l.top == rect.top && l.px == spare);
                    if !same {
                        let px = std::mem::take(&mut spare);
                        let generation = s.generation.load(Ordering::Relaxed) + 1;
                        let f = Arc::new(Frame {
                            w,
                            h,
                            px,
                            left: rect.left,
                            top: rect.top,
                            generation,
                        });
                        *s.latest.lock().unwrap_or_else(|p| p.into_inner()) = Some(f.clone());
                        s.generation.store(generation, Ordering::Release);
                        last = Some(f);
                        if !announced {
                            announced = true;
                            *s.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Running;
                            let mode = if hdr {
                                format!(", HDR, SDR white {:.0} nits", white * 80.0)
                            } else {
                                String::new()
                            };
                            crate::pinfo!("glass: screen copy on ({name}, {ow}x{oh}{mode}, window {w}x{h} px)");
                        }
                        sink.send(AppEvent::Backdrop);
                    }
                }
            }
        }
    }
}

/// Sao chép vùng hình chữ nhật của cửa sổ từ ảnh desktop (BGRA 8-bit,
/// hoặc half-float qua `to_srgb`) vào bộ nhớ dưới dạng BGRA 8-bit.
/// (Cửa sổ nằm trên màn hình này; phần nằm ngoài vẫn giữ bản sao trước đó.)
#[allow(clippy::too_many_arguments)]
unsafe fn copy_area(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    desktop: &ID3D11Texture2D,
    format: DXGI_FORMAT,
    to_srgb: Option<&HalfToSrgb>,
    staging: &mut Option<(ID3D11Texture2D, i32, i32, DXGI_FORMAT)>,
    area: RECT,
    rect: RECT,
    origin: (i32, i32),
    w: i32,
    h: i32,
    out: &mut Vec<u8>,
) -> Result<()> {
    if !staging.as_ref().is_some_and(|s| s.1 == w && s.2 == h && s.3 == format) {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut tex = None;
        dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
        *staging = tex.map(|t| (t, w, h, format));
    }
    let Some((st, ..)) = staging.as_ref() else {
        return Err(windows::Win32::Foundation::E_FAIL.into());
    };
    // Vị trí phần hiển thị của cửa sổ rơi vào bên trong cửa sổ.
    let (dx, dy) = ((area.left + origin.0 - rect.left) as u32, (area.top + origin.1 - rect.top) as u32);
    let src = D3D11_BOX {
        left: area.left as u32,
        top: area.top as u32,
        front: 0,
        right: area.right as u32,
        bottom: area.bottom as u32,
        back: 1,
    };
    ctx.CopySubresourceRegion(st, 0, dx, dy, 0, desktop, 0, Some(&src));
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    ctx.Map(st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
    let row = w as usize * 4;
    // Bộ đệm của bản sao trước nếu chưa được công bố (do giống hệt): không
    // cần cấp phát lại bộ nhớ ở mỗi vòng (O2).
    out.resize(row * h as usize, 0);
    let half = format == DXGI_FORMAT_R16G16B16A16_FLOAT;
    let built;
    let to_srgb = match (half, to_srgb) {
        (true, None) => {
            built = HalfToSrgb::new(1.0);
            Some(&built)
        }
        (_, t) => t,
    };
    for y in 0..h as usize {
        let line = (m.pData as *const u8).add(y * m.RowPitch as usize);
        let dst = &mut out[y * row..(y + 1) * row];
        if let (true, Some(t)) = (half, to_srgb) {
            t.convert_row(std::slice::from_raw_parts(line, row * 2), dst);
        } else {
            dst.copy_from_slice(std::slice::from_raw_parts(line, row));
        }
    }
    // Kênh alpha của desktop không có ý nghĩa; kính mờ coi bản sao
    // là hoàn toàn đục.
    for a in out.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    ctx.Unmap(st, 0);
    Ok(())
}
