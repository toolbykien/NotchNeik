//! Dịch vụ quay màn hình / quay vùng chọn thành video **MP4 (H.264 + AAC, 30/60 fps)**
//! bằng Windows Media Foundation (`IMFSinkWriter`) có sẵn trong hệ điều hành,
//! ưu tiên bộ mã hóa phần cứng và tự dự phòng sang phần mềm. Không cần FFmpeg
//! hay crate ngoài. Hỗ trợ quay con trỏ chuột, ghi âm thanh hệ thống (WASAPI
//! Loopback), ghi âm Micro mặc định, chọn thư mục lưu và khung viền đỏ báo vùng
//! đang quay (`WDA_EXCLUDEFROMCAPTURE` nên không xuất hiện trong video).

use crate::events::{AppEvent, EventSink};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{w, Result, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, FillRect, GdiFlush,
    GetDC, ReleaseDC, SelectObject, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    PAINTSTRUCT, RGBQUAD, SRCCOPY,
};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSinkWriter, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateAttributes,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video, MFShutdown,
    MFStartup, MFVideoFormat_H264, MFVideoFormat_RGB32, MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET,
    MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_DISABLE_THROTTLING, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DrawIconEx, GetCursorInfo, GetIconInfo, GetSystemMetrics, GetWindowDisplayAffinity,
    GetWindowLongPtrW, RegisterClassExW, SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, CURSORINFO,
    CURSOR_SHOWING, DI_NORMAL, GWL_EXSTYLE, HICON, HTTRANSPARENT, HWND_TOPMOST, ICONINFO, LWA_ALPHA, MA_NOACTIVATE, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, WDA_EXCLUDEFROMCAPTURE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const H264_PROFILE_MAIN: u32 = 77;
const AUDIO_SAMPLE_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u32 = 2;
const AUDIO_BITS: u32 = 16;
const AUDIO_BLOCK_ALIGN: u32 = AUDIO_CHANNELS * (AUDIO_BITS / 8); // 4 bytes
const AUDIO_PCM_BYTES_PER_SEC: u32 = AUDIO_SAMPLE_RATE * AUDIO_BLOCK_ALIGN; // 192_000
const AUDIO_AAC_BYTES_PER_SEC: u32 = 24_000; // 192 kbps
const AUDIO_MIN_CHUNK: usize = 480; // 10 ms @ 48 kHz
const AUDIO_MAX_QUEUE: usize = 12_000; // 250 ms @ 48 kHz
const AUDIO_SILENCE_SLACK: u64 = 960; // 20 ms
const AUDIO_SILENCE_TRIGGER: u64 = 2_880; // 60 ms
const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const REC_BORDER_CLASS: PCWSTR = w!("NotchNeik.RecBorder");
const REC_BORDER_THICKNESS: i32 = 3;
/// Màu đỏ `#EF4444` theo thứ tự byte `0x00BBGGRR` của Win32 `COLORREF`.
const REC_BORDER_COLOR: COLORREF = COLORREF(0x0044_44EF);
const REC_BORDER_ALPHA_ACTIVE: u8 = 235;
const REC_BORDER_ALPHA_PAUSED: u8 = 110;

static PICKING_FOLDER: AtomicBool = AtomicBool::new(false);
static REC_BORDER_REG: Once = Once::new();

#[derive(Clone, Copy, Debug)]
pub struct RecordRegion {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct RecordOptions {
    pub fps: u32,
    pub capture_cursor: bool,
    pub record_system_audio: bool,
    pub record_mic_audio: bool,
}

impl Default for RecordOptions {
    fn default() -> Self {
        Self {
            fps: 30,
            capture_cursor: true,
            record_system_audio: true,
            record_mic_audio: false,
        }
    }
}

/// Khung ảnh BGRA premultiplied của Notch để ghép vào video khi bật "Hiện Notch khi quay video".
#[derive(Clone)]
pub struct NotchOverlayFrame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

/// Ghép alpha premultiplied BGRA của `ov` lên vùng đệm BGRX top-down `(dst_w × dst_h)`.
pub fn composite_premul_bgra_into_bgrx(dst: &mut [u8], dst_w: u32, dst_h: u32, region_x: i32, region_y: i32, ov: &NotchOverlayFrame) {
    let dw = dst_w as i32;
    let dh = dst_h as i32;
    let sw = ov.w as i32;
    let sh = ov.h as i32;
    if dw <= 0 || dh <= 0 || sw <= 0 || sh <= 0 {
        return;
    }
    if ov.bgra.len() < (ov.w as usize) * (ov.h as usize) * 4 || dst.len() < (dst_w as usize) * (dst_h as usize) * 4 {
        return;
    }
    let ox = ov.x - region_x;
    let oy = ov.y - region_y;
    let x0 = ox.max(0);
    let y0 = oy.max(0);
    let x1 = (ox + sw).min(dw);
    let y1 = (oy + sh).min(dh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let d_stride = dst_w as usize * 4;
    let s_stride = ov.w as usize * 4;
    for dy in y0..y1 {
        let sy = dy - oy;
        let d_row = dy as usize * d_stride;
        let s_row = sy as usize * s_stride;
        for dx in x0..x1 {
            let sx = dx - ox;
            let si = s_row + sx as usize * 4;
            let a = ov.bgra[si + 3] as u32;
            if a == 0 {
                continue;
            }
            let di = d_row + dx as usize * 4;
            if a == 255 {
                dst[di] = ov.bgra[si];
                dst[di + 1] = ov.bgra[si + 1];
                dst[di + 2] = ov.bgra[si + 2];
                dst[di + 3] = 255;
            } else {
                let inv = 255 - a;
                dst[di] = (ov.bgra[si] as u32 + (dst[di] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 1] = (ov.bgra[si + 1] as u32 + (dst[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 2] = (ov.bgra[si + 2] as u32 + (dst[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                dst[di + 3] = 255;
            }
        }
    }
}

pub struct RecorderHandle {
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    discard: Arc<AtomicBool>,
    notch_overlay: Arc<Mutex<Option<NotchOverlayFrame>>>,
    thread: Option<JoinHandle<()>>,
}

impl RecorderHandle {
    pub fn start(region: RecordRegion, out_path: PathBuf, opts: RecordOptions, sink: EventSink) -> std::io::Result<Self> {
        let w = region.w & !1;
        let h = region.h & !1;
        if w < 16 || h < 16 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "region too small"));
        }
        let region = RecordRegion { w, h, ..region };
        let opts = RecordOptions {
            fps: if opts.fps >= 60 { 60 } else { 30 },
            capture_cursor: opts.capture_cursor,
            record_system_audio: opts.record_system_audio,
            record_mic_audio: opts.record_mic_audio,
        };
        let paused = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let discard = Arc::new(AtomicBool::new(false));
        let notch_overlay = Arc::new(Mutex::new(None));
        let p_flag = Arc::clone(&paused);
        let s_flag = Arc::clone(&stop);
        let d_flag = Arc::clone(&discard);
        let ov_ref = Arc::clone(&notch_overlay);
        let thread = std::thread::Builder::new()
            .name("notchneik-recorder".into())
            .spawn(move || record_main(region, out_path, opts, sink, p_flag, s_flag, d_flag, ov_ref))?;
        Ok(Self {
            paused,
            stop,
            discard,
            notch_overlay,
            thread: Some(thread),
        })
    }

    pub fn set_notch_overlay(&self, frame: Option<NotchOverlayFrame>) {
        if let Ok(mut g) = self.notch_overlay.lock() {
            *g = frame;
        }
    }

    pub fn toggle_pause(&self) -> bool {
        let prev = self.paused.load(Ordering::Relaxed);
        let next = !prev;
        self.paused.store(next, Ordering::Relaxed);
        next
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.discard.store(true, Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Thư mục lưu video MP4 mặc định (`Videos`, dự phòng `Pictures` hoặc `cache/recordings`).
pub fn default_record_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|p| {
            let home = PathBuf::from(p);
            let videos = home.join("Videos");
            if videos.is_dir() {
                videos
            } else {
                home.join("Pictures")
            }
        })
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| crate::paths::cache_dir().join("recordings"))
}

/// Trả về thư mục lưu thực tế: ưu tiên `custom_dir` nếu hợp lệ, ngược lại về mặc định.
pub fn resolved_record_dir(custom_dir: &str) -> PathBuf {
    let trimmed = custom_dir.trim();
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        if fs::create_dir_all(&p).is_ok() && p.is_dir() {
            return p;
        }
    }
    let base = default_record_dir();
    let _ = fs::create_dir_all(&base);
    base
}

/// Đường dẫn tệp MP4 mới trong thư mục người dùng chọn (hoặc mặc định).
pub fn record_path_for(custom_dir: &str) -> PathBuf {
    let base = resolved_record_dir(custom_dir);
    let t = crate::clock::local_now();
    base.join(format!(
        "NotchNeik-rec-{:04}{:02}{:02}-{:02}{:02}{:02}.mp4",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    ))
}

/// Đường dẫn lưu tệp MP4 mặc định.
#[allow(dead_code)]
pub fn default_record_path() -> PathBuf {
    record_path_for("")
}

/// Mở hộp thoại chọn thư mục lưu video trên luồng nền (không khóa luồng UI).
pub fn pick_record_folder_async(initial_dir: PathBuf, sink: EventSink) {
    if PICKING_FOLDER
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new().name("notchneik-rec-folder".into()).spawn(move || {
        struct Guard(bool);
        impl Drop for Guard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
                PICKING_FOLDER.store(false, Ordering::Release);
            }
        }
        let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let _guard = Guard(com_ok);
        if let Some(path) = show_folder_dialog(&initial_dir) {
            sink.send(AppEvent::RecordFolderPicked(path));
        }
    });
    if spawned.is_err() {
        PICKING_FOLDER.store(false, Ordering::Release);
    }
}

fn show_folder_dialog(initial_dir: &Path) -> Option<String> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        let _ = dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST);
        let title = notchneik_core::t!("Choose video save folder", "Chọn thư mục lưu video");
        let _ = dialog.SetTitle(&HSTRING::from(title));
        if initial_dir.is_dir() {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(initial_dir.as_os_str()), None) {
                let _ = dialog.SetFolder(&item);
            }
        }
        if dialog.Show(HWND::default()).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0.cast()));
        out
    }
}

// ---------------------------------------------------------------- Red border overlay

/// Tính 4 dải chữ nhật không chồng lấn (trên, dưới, trái, phải) bao quanh `region`.
/// Ưu tiên đặt **bên ngoài** vùng quay để không che nội dung; khi sát mép màn hình
/// (ví dụ quay toàn màn hình) sẽ tự kẹp vào trong biên màn hình ảo.
pub fn border_strip_rects(region: RecordRegion, vx: i32, vy: i32, vw: i32, vh: i32, t: i32) -> [(i32, i32, i32, i32); 4] {
    let t = t.max(1);
    let vr = vx + vw.max(t);
    let vb = vy + vh.max(t);
    let rx = region.x;
    let ry = region.y;
    let rr = rx + region.w as i32;
    let rb = ry + region.h as i32;

    let top_y = (ry - t).max(vy);
    let bot_y = rb.min(vb - t);
    let left_x = (rx - t).max(vx);
    let right_x = rr.min(vr - t);

    let full_x = left_x;
    let full_w = ((right_x + t) - left_x).max(0);
    let mid_y = top_y + t;
    let mid_h = (bot_y - mid_y).max(0);

    [
        (full_x, top_y, full_w, t),
        (full_x, bot_y, full_w, t),
        (left_x, mid_y, t, mid_h),
        (right_x, mid_y, t, mid_h),
    ]
}

unsafe extern "system" fn rec_border_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DPICHANGED => LRESULT(0),
        WM_ERASEBKGND => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let mut rc = windows::Win32::Foundation::RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
            let brush = CreateSolidBrush(REC_BORDER_COLOR);
            let _ = FillRect(hdc, &rc, brush);
            let _ = DeleteObject(HGDIOBJ(brush.0));
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let brush = CreateSolidBrush(REC_BORDER_COLOR);
            let _ = FillRect(hdc, &ps.rcPaint, brush);
            let _ = DeleteObject(HGDIOBJ(brush.0));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn ensure_rec_border_class() {
    REC_BORDER_REG.call_once(|| unsafe {
        if let Ok(hinst) = GetModuleHandleW(None) {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(rec_border_wndproc),
                hInstance: hinst.into(),
                lpszClassName: REC_BORDER_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
        }
    });
}

/// Khung viền đỏ gồm 4 cửa sổ mảnh click-through bao quanh vùng đang quay.
/// Cả 4 cửa sổ đều đặt `WDA_EXCLUDEFROMCAPTURE` và xác minh lại trước khi hiện
/// để đảm bảo **không bao giờ** lọt vào video MP4 xuất ra.
pub struct RecordBorderOverlay {
    hwnds: Vec<HWND>,
}

impl RecordBorderOverlay {
    pub fn open(region: RecordRegion) -> Option<Self> {
        ensure_rec_border_class();
        let hinst = unsafe { GetModuleHandleW(None).ok()? };
        let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        let strips = border_strip_rects(region, vx, vy, vw, vh, REC_BORDER_THICKNESS);
        let mut hwnds = Vec::with_capacity(4);
        let base_ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;

        for (x, y, w, h) in strips {
            if w <= 0 || h <= 0 {
                continue;
            }
            let hwnd = unsafe { CreateWindowExW(base_ex, REC_BORDER_CLASS, w!(""), WS_POPUP, x, y, w, h, None, None, hinst, None) };
            let Ok(hwnd) = hwnd else {
                Self::destroy_all(&mut hwnds);
                return None;
            };
            hwnds.push(hwnd);
            // Đặt WDA_EXCLUDEFROMCAPTURE trước khi bật WS_EX_LAYERED và xác minh lại sau đó.
            let affinity_ok = unsafe {
                let mut got = 0u32;
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok()
                    && GetWindowDisplayAffinity(hwnd, &mut got).is_ok()
                    && got == WDA_EXCLUDEFROMCAPTURE.0
            };
            if !affinity_ok {
                crate::pwarn!("recorder: WDA_EXCLUDEFROMCAPTURE failed for red border; hiding border");
                Self::destroy_all(&mut hwnds);
                return None;
            }
            let layered_ok = unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
                SetLayeredWindowAttributes(hwnd, COLORREF(0), REC_BORDER_ALPHA_ACTIVE, LWA_ALPHA).is_ok()
            };
            let still_excluded = unsafe {
                let mut got = 0u32;
                GetWindowDisplayAffinity(hwnd, &mut got).is_ok() && got == WDA_EXCLUDEFROMCAPTURE.0
            };
            if !layered_ok || !still_excluded {
                crate::pwarn!("recorder: red border lost capture exclusion after layering; hiding border");
                Self::destroy_all(&mut hwnds);
                return None;
            }
            unsafe {
                let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                let _ = UpdateWindow(hwnd);
            }
        }
        (!hwnds.is_empty()).then_some(Self { hwnds })
    }

    pub fn set_paused(&self, paused: bool) {
        let alpha = if paused { REC_BORDER_ALPHA_PAUSED } else { REC_BORDER_ALPHA_ACTIVE };
        for &hwnd in &self.hwnds {
            unsafe {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            }
        }
    }

    fn destroy_all(hwnds: &mut Vec<HWND>) {
        for hwnd in hwnds.drain(..) {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

impl Drop for RecordBorderOverlay {
    fn drop(&mut self) {
        Self::destroy_all(&mut self.hwnds);
    }
}

// ---------------------------------------------------------------- COM / MF guards

struct ComGuard(bool);
impl ComGuard {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct MfGuard;
impl MfGuard {
    fn start() -> Result<Self> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)? };
        Ok(Self)
    }
}
impl Drop for MfGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

#[inline]
fn pack_u32_pair(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

// ---------------------------------------------------------------- Mp4Writer

struct Mp4Writer {
    writer: IMFSinkWriter,
    video_stream_idx: u32,
    audio_stream_idx: Option<u32>,
    expected_len: usize,
    _mf: MfGuard,
}

impl Mp4Writer {
    fn new(out_path: &Path, width: u32, height: u32, fps: u32, with_audio: bool) -> Result<Self> {
        let mf = MfGuard::start()?;
        let url = HSTRING::from(out_path.as_os_str());
        let expected_len = (width as usize) * (height as usize) * 4;

        // Thử ưu tiên mã hóa phần cứng trước; nếu lỗi thì rơi về phần mềm.
        let (writer, video_stream_idx, audio_stream_idx) = Self::try_init(&url, width, height, fps, true, with_audio).or_else(|e| {
            crate::pwarn!("recorder: HW encoder init failed ({e}); retrying software");
            Self::try_init(&url, width, height, fps, false, with_audio)
        })?;

        unsafe { writer.BeginWriting()? };
        Ok(Self {
            writer,
            video_stream_idx,
            audio_stream_idx,
            expected_len,
            _mf: mf,
        })
    }

    fn has_audio(&self) -> bool {
        self.audio_stream_idx.is_some()
    }

    fn try_add_audio_stream(writer: &IMFSinkWriter) -> Result<u32> {
        unsafe {
            let audio_out: IMFMediaType = MFCreateMediaType()?;
            audio_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            audio_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            audio_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, AUDIO_BITS)?;
            audio_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)?;
            audio_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)?;
            audio_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AUDIO_AAC_BYTES_PER_SEC)?;
            audio_out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            audio_out.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
            let audio_idx = writer.AddStream(&audio_out)?;

            let audio_in: IMFMediaType = MFCreateMediaType()?;
            audio_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            audio_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            audio_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, AUDIO_BITS)?;
            audio_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)?;
            audio_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)?;
            audio_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, AUDIO_BLOCK_ALIGN)?;
            audio_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AUDIO_PCM_BYTES_PER_SEC)?;
            writer.SetInputMediaType(audio_idx, &audio_in, None)?;
            Ok(audio_idx)
        }
    }

    fn try_init(url: &HSTRING, width: u32, height: u32, fps: u32, hw: bool, with_audio: bool) -> Result<(IMFSinkWriter, u32, Option<u32>)> {
        unsafe {
            let attrs: Option<IMFAttributes> = if hw {
                let mut a: Option<IMFAttributes> = None;
                MFCreateAttributes(&mut a, 2)?;
                if let Some(ref at) = a {
                    at.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                    at.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
                }
                a
            } else {
                None
            };

            let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(url, None, attrs.as_ref())?;

            let out_type: IMFMediaType = MFCreateMediaType()?;
            let base = (width as u64) * (height as u64) * if fps >= 60 { 6 } else { 4 };
            let max_br = if fps >= 60 { 16_000_000 } else { 10_000_000 };
            let bitrate = base.clamp(1_500_000, max_br) as u32;
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(width, height))?;
            out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))?;
            out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))?;
            out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, H264_PROFILE_MAIN)?;
            let video_stream_idx = writer.AddStream(&out_type)?;

            let in_type: IMFMediaType = MFCreateMediaType()?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(width, height))?;
            in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))?;
            in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))?;
            // Dương = top-down (khớp biHeight = -h của GDI).
            in_type.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            writer.SetInputMediaType(video_stream_idx, &in_type, None)?;

            let audio_stream_idx = if with_audio {
                match Self::try_add_audio_stream(&writer) {
                    Ok(idx) => Some(idx),
                    Err(e) => {
                        crate::pwarn!("recorder: AAC audio stream init failed ({e}); recording video-only");
                        None
                    }
                }
            } else {
                None
            };

            Ok((writer, video_stream_idx, audio_stream_idx))
        }
    }

    fn write_frame(&self, bgra: &[u8], sample_time_100ns: i64, sample_dur_100ns: i64) -> Result<()> {
        debug_assert_eq!(bgra.len(), self.expected_len);
        let len = bgra.len() as u32;
        unsafe {
            let buf: IMFMediaBuffer = MFCreateMemoryBuffer(len)?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), ptr, bgra.len());
            buf.Unlock()?;
            buf.SetCurrentLength(len)?;

            let sample: IMFSample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(sample_time_100ns)?;
            sample.SetSampleDuration(sample_dur_100ns)?;
            self.writer.WriteSample(self.video_stream_idx, &sample)?;
        }
        Ok(())
    }

    fn write_audio(&self, pcm_bytes: &[u8], sample_time_100ns: i64, sample_dur_100ns: i64) -> Result<()> {
        let Some(audio_idx) = self.audio_stream_idx else {
            return Ok(());
        };
        if pcm_bytes.is_empty() {
            return Ok(());
        }
        let len = pcm_bytes.len() as u32;
        unsafe {
            let buf: IMFMediaBuffer = MFCreateMemoryBuffer(len)?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(pcm_bytes.as_ptr(), ptr, pcm_bytes.len());
            buf.Unlock()?;
            buf.SetCurrentLength(len)?;

            let sample: IMFSample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(sample_time_100ns)?;
            sample.SetSampleDuration(sample_dur_100ns)?;
            self.writer.WriteSample(audio_idx, &sample)?;
        }
        Ok(())
    }

    fn finalize(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}

// ---------------------------------------------------------------- WASAPI Audio

#[repr(C)]
struct WaveFormatExtensible {
    format: WAVEFORMATEX,
    valid_bits_per_sample: u16,
    channel_mask: u32,
    sub_format: GUID,
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.85 {
        x
    } else {
        x.signum() * (0.85 + 0.15 * ((a - 0.85) / 0.15).tanh())
    }
}

fn decode_to_stereo_f32(raw: &[u8], frames: usize, channels: usize, bits: u16, is_float: bool, silent: bool, out: &mut Vec<(f32, f32)>) {
    out.clear();
    out.reserve(frames);
    if silent || frames == 0 || channels == 0 {
        out.resize(frames, (0.0, 0.0));
        return;
    }
    let bytes_per_sample = (bits / 8) as usize;
    let frame_stride = channels * bytes_per_sample;
    if frame_stride == 0 || raw.len() < frames * frame_stride {
        out.resize(frames, (0.0, 0.0));
        return;
    }
    let read_ch = |base: usize, ch: usize| -> f32 {
        let off = base + ch * bytes_per_sample;
        if is_float && bits == 32 {
            f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
        } else if !is_float && bits == 16 {
            i16::from_le_bytes([raw[off], raw[off + 1]]) as f32 / 32768.0
        } else {
            0.0
        }
    };
    for i in 0..frames {
        let base = i * frame_stride;
        let (l, r) = if channels == 1 {
            let s = read_ch(base, 0);
            (s, s)
        } else if channels == 2 {
            (read_ch(base, 0), read_ch(base, 1))
        } else {
            let mut l = read_ch(base, 0);
            let mut r = read_ch(base, 1);
            if channels > 2 {
                let fc = 0.707 * read_ch(base, 2);
                l += fc;
                r += fc;
            }
            if channels > 5 {
                l += 0.5 * read_ch(base, 4);
                r += 0.5 * read_ch(base, 5);
            }
            if channels > 7 {
                l += 0.5 * read_ch(base, 6);
                r += 0.5 * read_ch(base, 7);
            }
            (l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0))
        };
        out.push((l, r));
    }
}

struct StereoResampler {
    in_rate: u32,
    out_rate: u32,
    pos: f64,
    prev: (f32, f32),
    has_prev: bool,
}

impl StereoResampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            in_rate,
            out_rate,
            pos: 0.0,
            prev: (0.0, 0.0),
            has_prev: false,
        }
    }

    fn reset(&mut self) {
        self.pos = 0.0;
        self.prev = (0.0, 0.0);
        self.has_prev = false;
    }

    fn push(&mut self, input: &[(f32, f32)], out: &mut VecDeque<(f32, f32)>) {
        if input.is_empty() {
            return;
        }
        if self.in_rate == self.out_rate {
            out.extend(input.iter().copied());
            self.prev = input[input.len() - 1];
            self.has_prev = true;
            return;
        }
        let step = self.in_rate as f64 / self.out_rate as f64;
        let len = input.len();
        let len_f = len as f64;
        if !self.has_prev {
            self.prev = input[0];
            self.has_prev = true;
        }
        while self.pos < len_f {
            let idx = self.pos.floor() as isize;
            let frac = (self.pos - idx as f64) as f32;
            let a = if idx <= 0 { self.prev } else { input[(idx - 1) as usize] };
            let b = input[idx.clamp(0, len as isize - 1) as usize];
            out.push_back((a.0 + (b.0 - a.0) * frac, a.1 + (b.1 - a.1) * frac));
            self.pos += step;
        }
        self.pos -= len_f;
        self.prev = input[len - 1];
    }
}

fn mix_to_pcm16(
    sys: &mut VecDeque<(f32, f32)>,
    mic: &mut VecDeque<(f32, f32)>,
    take_sys: usize,
    take_mic: usize,
    n: usize,
    out_bytes: &mut Vec<u8>,
) {
    out_bytes.clear();
    out_bytes.reserve(n * 4);
    for i in 0..n {
        let (sl, sr) = if i < take_sys {
            sys.pop_front().unwrap_or((0.0, 0.0))
        } else {
            (0.0, 0.0)
        };
        let (ml, mr) = if i < take_mic {
            mic.pop_front().unwrap_or((0.0, 0.0))
        } else {
            (0.0, 0.0)
        };
        let l = (soft_clip(sl + ml) * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        let r = (soft_clip(sr + mr) * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        out_bytes.extend_from_slice(&l.to_le_bytes());
        out_bytes.extend_from_slice(&r.to_le_bytes());
    }
}

struct WasapiStream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    bits: u16,
    is_float: bool,
    resampler: StereoResampler,
    tmp: Vec<(f32, f32)>,
}

impl WasapiStream {
    fn open(loopback: bool) -> std::result::Result<Self, String> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|e| format!("Audio enumerator: {e}"))?;
        let flow = if loopback { eRender } else { eCapture };
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.map_err(|e| format!("No default audio device: {e}"))?;
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(|e| format!("IAudioClient: {e}"))?;
        let pwfx = unsafe { client.GetMixFormat() }.map_err(|e| format!("GetMixFormat: {e}"))?;
        if pwfx.is_null() {
            return Err("Null mix format".into());
        }
        let (channels, sample_rate, bits, is_float, supported_tag) = unsafe {
            let wf = &*pwfx;
            let (is_float, ok) = match wf.wFormatTag {
                WAVE_FORMAT_IEEE_FLOAT => (true, true),
                WAVE_FORMAT_PCM => (false, true),
                WAVE_FORMAT_EXTENSIBLE if wf.cbSize >= 22 => {
                    let ext = &*(pwfx as *const WaveFormatExtensible);
                    if ext.sub_format == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                        (true, true)
                    } else if ext.sub_format == KSDATAFORMAT_SUBTYPE_PCM {
                        (false, true)
                    } else {
                        (false, false)
                    }
                }
                _ => (false, false),
            };
            (wf.nChannels as usize, wf.nSamplesPerSec, wf.wBitsPerSample, is_float, ok)
        };
        let valid = supported_tag && channels > 0 && sample_rate > 0 && ((is_float && bits == 32) || (!is_float && bits == 16));
        if !valid {
            unsafe { CoTaskMemFree(Some(pwfx as *const _)) };
            return Err(format!("Unsupported audio format ({bits}-bit, {sample_rate} Hz, {channels} ch)"));
        }
        let flags = if loopback { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
        let init_res = unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 10_000_000, 0, pwfx, None) };
        unsafe { CoTaskMemFree(Some(pwfx as *const _)) };
        init_res.map_err(|e| format!("Audio Initialize: {e}"))?;
        let capture: IAudioCaptureClient = unsafe { client.GetService() }.map_err(|e| format!("GetService: {e}"))?;
        unsafe { client.Start() }.map_err(|e| format!("Audio Start: {e}"))?;
        Ok(Self {
            client,
            capture,
            channels,
            bits,
            is_float,
            resampler: StereoResampler::new(sample_rate, AUDIO_SAMPLE_RATE),
            tmp: Vec::new(),
        })
    }

    fn reset_resampler(&mut self) {
        self.resampler.reset();
    }

    fn drain_into(&mut self, queue: &mut VecDeque<(f32, f32)>, discard: bool) -> std::result::Result<usize, ()> {
        let mut total_frames = 0usize;
        let frame_bytes = self.channels * (self.bits / 8) as usize;
        loop {
            let pkt = unsafe { self.capture.GetNextPacketSize() }.map_err(|_| ())?;
            if pkt == 0 {
                break;
            }
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames = 0u32;
            let mut flags = 0u32;
            unsafe { self.capture.GetBuffer(&mut ptr, &mut num_frames, &mut flags, None, None) }.map_err(|_| ())?;
            let n = num_frames as usize;
            if !discard && n > 0 {
                let silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || ptr.is_null();
                if silent {
                    decode_to_stereo_f32(&[], n, self.channels, self.bits, self.is_float, true, &mut self.tmp);
                } else {
                    let byte_len = n * frame_bytes;
                    let raw = unsafe { std::slice::from_raw_parts(ptr, byte_len) };
                    decode_to_stereo_f32(raw, n, self.channels, self.bits, self.is_float, false, &mut self.tmp);
                }
                self.resampler.push(&self.tmp, queue);
            }
            let _ = unsafe { self.capture.ReleaseBuffer(num_frames) };
            total_frames += n;
        }
        Ok(total_frames)
    }
}

impl Drop for WasapiStream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

// ---------------------------------------------------------------- GdiCapture

fn draw_cursor_onto(mem_dc: HDC, region_x: i32, region_y: i32, region_w: i32, region_h: i32) {
    unsafe {
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut ci).is_err() || (ci.flags.0 & CURSOR_SHOWING.0) == 0 || ci.hCursor.is_invalid() {
            return;
        }
        let hicon = HICON(ci.hCursor.0);
        let mut ii = ICONINFO::default();
        let (hx, hy) = if GetIconInfo(hicon, &mut ii).is_ok() {
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
            }
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
            }
            (ii.xHotspot as i32, ii.yHotspot as i32)
        } else {
            (0, 0)
        };
        let cx = ci.ptScreenPos.x - region_x - hx;
        let cy = ci.ptScreenPos.y - region_y - hy;
        if cx > -128 && cx < region_w + 128 && cy > -128 && cy < region_h + 128 {
            let _ = DrawIconEx(mem_dc, cx, cy, hicon, 0, 0, 0, None, DI_NORMAL);
        }
    }
}

struct GdiCapture {
    screen_dc: HDC,
    mem_dc: HDC,
    bmp: HBITMAP,
    old_obj: HGDIOBJ,
    w: i32,
    h: i32,
    bits: *mut u8,
    len: usize,
}

impl GdiCapture {
    fn new(w: u32, h: u32) -> Option<Self> {
        let (wi, hi) = (w as i32, h as i32);
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_invalid() {
                ReleaseDC(None, screen_dc);
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: wi,
                    biHeight: -hi,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                bmiColors: [RGBQUAD::default()],
            };
            let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                return None;
            };
            if bmp.is_invalid() || bits_ptr.is_null() {
                if !bmp.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                }
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                return None;
            }
            let old_obj = SelectObject(mem_dc, HGDIOBJ(bmp.0));
            Some(Self {
                screen_dc,
                mem_dc,
                bmp,
                old_obj,
                w: wi,
                h: hi,
                bits: bits_ptr as *mut u8,
                len: (w as usize) * (h as usize) * 4,
            })
        }
    }

    /// Chụp vùng `(x, y, w, h)` dạng top-down 32-bit BGRX (`MFVideoFormat_RGB32`).
    /// Thứ tự lớp luôn là: Màn hình -> Notch (nếu ghép) -> Con trỏ chuột.
    fn grab_bgra(&mut self, x: i32, y: i32, capture_cursor: bool, overlay: &Mutex<Option<NotchOverlayFrame>>) -> Option<&[u8]> {
        unsafe {
            BitBlt(self.mem_dc, 0, 0, self.w, self.h, self.screen_dc, x, y, SRCCOPY | CAPTUREBLT).ok()?;
            let _ = GdiFlush();
        }
        if let Ok(g) = overlay.lock() {
            if let Some(ref ov) = *g {
                let dst = unsafe { std::slice::from_raw_parts_mut(self.bits, self.len) };
                composite_premul_bgra_into_bgrx(dst, self.w as u32, self.h as u32, x, y, ov);
            }
        }
        if capture_cursor {
            draw_cursor_onto(self.mem_dc, x, y, self.w, self.h);
            unsafe {
                let _ = GdiFlush();
            }
        }
        Some(unsafe { std::slice::from_raw_parts(self.bits, self.len) })
    }
}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        unsafe {
            if !self.old_obj.is_invalid() {
                SelectObject(self.mem_dc, self.old_obj);
            }
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem_dc);
            ReleaseDC(None, self.screen_dc);
        }
    }
}

// ---------------------------------------------------------------- worker

#[allow(clippy::too_many_arguments)]
fn record_main(
    region: RecordRegion,
    out_path: PathBuf,
    opts: RecordOptions,
    sink: EventSink,
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    discard: Arc<AtomicBool>,
    notch_overlay: Arc<Mutex<Option<NotchOverlayFrame>>>,
) {
    let _com = ComGuard::enter();
    let Some(mut cap) = GdiCapture::new(region.w, region.h) else {
        sink.send(AppEvent::RecordSaved(Err("Could not initialize screen capture".into())));
        return;
    };
    let fps = if opts.fps >= 60 { 60 } else { 30 };
    let frame_interval = Duration::from_nanos(1_000_000_000 / fps as u64);
    let frame_dur_100ns = 10_000_000 / fps as i64;
    let mut sys_stream = if opts.record_system_audio {
        WasapiStream::open(true)
            .map_err(|e| crate::pwarn!("recorder: system audio unavailable ({e})"))
            .ok()
    } else {
        None
    };
    let mut mic_stream = if opts.record_mic_audio {
        WasapiStream::open(false)
            .map_err(|e| crate::pwarn!("recorder: mic audio unavailable ({e})"))
            .ok()
    } else {
        None
    };
    let want_audio = sys_stream.is_some() || mic_stream.is_some();

    let writer = match Mp4Writer::new(&out_path, region.w, region.h, fps, want_audio) {
        Ok(w) => w,
        Err(e) => {
            let _ = fs::remove_file(&out_path);
            sink.send(AppEvent::RecordSaved(Err(format!("MP4 encoder init failed: {e}"))));
            return;
        }
    };

    let mut elapsed_100ns: i64 = 0;
    let mut frames_written: u64 = 0;
    let mut last_frame_at: Option<Instant> = None;
    let mut last_sent_s: u32 = u32::MAX;
    let mut last_paused = false;

    let mut sys_q: VecDeque<(f32, f32)> = VecDeque::new();
    let mut mic_q: VecDeque<(f32, f32)> = VecDeque::new();
    let mut pcm_buf: Vec<u8> = Vec::new();
    let mut audio_samples_written: u64 = 0;
    let mut sys_last_pkt_at: Option<Instant> = None;

    sink.send(AppEvent::RecordTick {
        elapsed_s: 0,
        paused: false,
    });

    while !stop.load(Ordering::Relaxed) {
        let tick_start = Instant::now();
        let is_paused = paused.load(Ordering::Relaxed);
        if is_paused != last_paused {
            last_paused = is_paused;
            last_frame_at = None;
            if is_paused {
                sys_q.clear();
                mic_q.clear();
                sys_last_pkt_at = None;
                if let Some(s) = sys_stream.as_mut() {
                    s.reset_resampler();
                }
                if let Some(m) = mic_stream.as_mut() {
                    m.reset_resampler();
                }
            }
            sink.send(AppEvent::RecordTick {
                elapsed_s: (elapsed_100ns / 10_000_000) as u32,
                paused: is_paused,
            });
        }
        if is_paused {
            if let Some(s) = sys_stream.as_mut() {
                if s.drain_into(&mut sys_q, true).is_err() {
                    crate::pwarn!("recorder: system audio device disconnected");
                    sys_stream = None;
                }
            }
            if let Some(m) = mic_stream.as_mut() {
                if m.drain_into(&mut mic_q, true).is_err() {
                    crate::pwarn!("recorder: mic audio device disconnected");
                    mic_stream = None;
                }
            }
        } else {
            let now = Instant::now();
            let (sample_t, sample_dur) = match last_frame_at {
                None => {
                    last_frame_at = Some(now);
                    (elapsed_100ns, frame_dur_100ns)
                }
                Some(prev) => {
                    let dt = (now.saturating_duration_since(prev).as_nanos() / 100) as i64;
                    let dur = dt.max(frame_dur_100ns / 2);
                    let t = elapsed_100ns;
                    last_frame_at = Some(now);
                    (t, dur)
                }
            };
            if let Some(bgra) = cap.grab_bgra(region.x, region.y, opts.capture_cursor, &notch_overlay) {
                if let Err(e) = writer.write_frame(bgra, sample_t, sample_dur) {
                    drop(writer);
                    let _ = fs::remove_file(&out_path);
                    sink.send(AppEvent::RecordSaved(Err(format!("MP4 write failed: {e}"))));
                    return;
                }
                frames_written += 1;
                elapsed_100ns = sample_t + sample_dur;
                let s = (elapsed_100ns / 10_000_000) as u32;
                if s != last_sent_s {
                    last_sent_s = s;
                    sink.send(AppEvent::RecordTick {
                        elapsed_s: s,
                        paused: false,
                    });
                }
            }
            if writer.has_audio() {
                if let Some(s) = sys_stream.as_mut() {
                    match s.drain_into(&mut sys_q, false) {
                        Ok(n) if n > 0 => sys_last_pkt_at = Some(now),
                        Ok(_) => {}
                        Err(()) => {
                            crate::pwarn!("recorder: system audio device disconnected");
                            sys_stream = None;
                        }
                    }
                }
                if let Some(m) = mic_stream.as_mut() {
                    if m.drain_into(&mut mic_q, false).is_err() {
                        crate::pwarn!("recorder: mic audio device disconnected");
                        mic_stream = None;
                    }
                }
                if sys_q.len() > AUDIO_MAX_QUEUE {
                    sys_q.drain(..sys_q.len() - AUDIO_MAX_QUEUE);
                }
                if mic_q.len() > AUDIO_MAX_QUEUE {
                    mic_q.drain(..mic_q.len() - AUDIO_MAX_QUEUE);
                }
                let target_samples = ((elapsed_100ns.max(0) as u128 * AUDIO_SAMPLE_RATE as u128) / 10_000_000) as u64;
                let sys_live =
                    sys_stream.is_some() && sys_last_pkt_at.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(60));
                let (n, take_sys, take_mic) = if mic_stream.is_some() && sys_live {
                    let avail = sys_q.len().min(mic_q.len());
                    if avail >= AUDIO_MIN_CHUNK {
                        (avail, avail, avail)
                    } else {
                        (0, 0, 0)
                    }
                } else if mic_stream.is_some() {
                    let avail = mic_q.len();
                    if avail >= AUDIO_MIN_CHUNK {
                        (avail, sys_q.len().min(avail), avail)
                    } else {
                        (0, 0, 0)
                    }
                } else if sys_live {
                    let avail = sys_q.len();
                    if avail >= AUDIO_MIN_CHUNK {
                        (avail, avail, 0)
                    } else {
                        (0, 0, 0)
                    }
                } else if target_samples.saturating_sub(audio_samples_written) > AUDIO_SILENCE_TRIGGER {
                    let pad = (target_samples - audio_samples_written - AUDIO_SILENCE_SLACK) as usize;
                    (pad, sys_q.len().min(pad), mic_q.len().min(pad))
                } else {
                    (0, 0, 0)
                };
                if n > 0 {
                    mix_to_pcm16(&mut sys_q, &mut mic_q, take_sys, take_mic, n, &mut pcm_buf);
                    let t0 = ((audio_samples_written as i128 * 10_000_000) / AUDIO_SAMPLE_RATE as i128) as i64;
                    let t1 = (((audio_samples_written + n as u64) as i128 * 10_000_000) / AUDIO_SAMPLE_RATE as i128) as i64;
                    if let Err(e) = writer.write_audio(&pcm_buf, t0, (t1 - t0).max(1)) {
                        drop(writer);
                        let _ = fs::remove_file(&out_path);
                        sink.send(AppEvent::RecordSaved(Err(format!("MP4 audio write failed: {e}"))));
                        return;
                    }
                    audio_samples_written += n as u64;
                }
            }
        }
        let spent = tick_start.elapsed();
        if spent < frame_interval {
            std::thread::sleep(frame_interval - spent);
        }
    }

    if discard.load(Ordering::Relaxed) || frames_written == 0 {
        drop(writer);
        let _ = fs::remove_file(&out_path);
        sink.send(AppEvent::RecordCancelled);
        return;
    }

    if writer.has_audio() {
        let target_samples = ((elapsed_100ns.max(0) as u128 * AUDIO_SAMPLE_RATE as u128) / 10_000_000) as u64;
        let rem = sys_q
            .len()
            .max(mic_q.len())
            .max(target_samples.saturating_sub(audio_samples_written) as usize);
        if rem > 0 {
            let take_sys = sys_q.len().min(rem);
            let take_mic = mic_q.len().min(rem);
            mix_to_pcm16(&mut sys_q, &mut mic_q, take_sys, take_mic, rem, &mut pcm_buf);
            let t0 = ((audio_samples_written as i128 * 10_000_000) / AUDIO_SAMPLE_RATE as i128) as i64;
            let t1 = (((audio_samples_written + rem as u64) as i128 * 10_000_000) / AUDIO_SAMPLE_RATE as i128) as i64;
            if let Err(e) = writer.write_audio(&pcm_buf, t0, (t1 - t0).max(1)) {
                drop(writer);
                let _ = fs::remove_file(&out_path);
                sink.send(AppEvent::RecordSaved(Err(format!("MP4 audio tail write failed: {e}"))));
                return;
            }
        }
    }

    match writer.finalize() {
        Ok(()) => sink.send(AppEvent::RecordSaved(Ok(out_path.to_string_lossy().into_owned()))),
        Err(e) => {
            let _ = fs::remove_file(&out_path);
            sink.send(AppEvent::RecordSaved(Err(format!("MP4 finalize failed: {e}"))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_mp4_via_media_foundation() {
        let _com = ComGuard::enter();
        for (fps, with_audio) in [(30u32, false), (30u32, true), (60u32, true)] {
            let path = std::env::temp_dir().join(format!(
                "notchneik-mp4-test-{}-{fps}-{}.mp4",
                std::process::id(),
                u8::from(with_audio)
            ));
            let _ = fs::remove_file(&path);
            let dur_100ns = 10_000_000 / fps as i64;
            let writer = Mp4Writer::new(&path, 64, 64, fps, with_audio).expect("Mp4Writer::new");
            if with_audio {
                assert!(writer.has_audio(), "expected AAC audio stream at {fps}fps");
            }
            let frame = vec![0x80u8; 64 * 64 * 4];
            for i in 0..5i64 {
                writer.write_frame(&frame, i * dur_100ns, dur_100ns).expect("write_frame");
            }
            if with_audio {
                let total_samples = (5 * AUDIO_SAMPLE_RATE as usize) / fps as usize;
                let mut pcm = Vec::with_capacity(total_samples * 4);
                for s in 0..total_samples {
                    let v = ((s as f32 * 440.0 * std::f32::consts::TAU / AUDIO_SAMPLE_RATE as f32).sin() * 8000.0) as i16;
                    pcm.extend_from_slice(&v.to_le_bytes());
                    pcm.extend_from_slice(&v.to_le_bytes());
                }
                let audio_dur = ((total_samples as i128 * 10_000_000) / AUDIO_SAMPLE_RATE as i128) as i64;
                writer.write_audio(&pcm, 0, audio_dur).expect("write_audio");
            }
            writer.finalize().expect("finalize");
            let bytes = fs::read(&path).expect("read mp4");
            let _ = fs::remove_file(&path);
            assert!(
                bytes.len() > 256,
                "expected non-trivial mp4 at {fps}fps (audio={with_audio}), got {} bytes",
                bytes.len()
            );
            assert_eq!(&bytes[4..8], b"ftyp", "missing MP4 ftyp header at {fps}fps");
        }
    }

    #[test]
    fn audio_decode_resample_and_mix_work_cleanly() {
        let mut out = Vec::new();
        // Mono float32
        let mono: Vec<u8> = [0.5f32, -0.5f32].iter().flat_map(|v| v.to_le_bytes()).collect();
        decode_to_stereo_f32(&mono, 2, 1, 32, true, false, &mut out);
        assert_eq!(out, vec![(0.5, 0.5), (-0.5, -0.5)]);

        // Stereo PCM16
        let pcm16: Vec<u8> = [16384i16, -16384i16].iter().flat_map(|v| v.to_le_bytes()).collect();
        decode_to_stereo_f32(&pcm16, 1, 2, 16, false, false, &mut out);
        assert!((out[0].0 - 0.5).abs() < 0.001 && (out[0].1 + 0.5).abs() < 0.001);

        // 5.1 float32 downmix clamps cleanly
        let six: Vec<u8> = [0.9f32, 0.9, 0.8, 0.0, 0.4, 0.4].iter().flat_map(|v| v.to_le_bytes()).collect();
        decode_to_stereo_f32(&six, 1, 6, 32, true, false, &mut out);
        assert_eq!(out[0], (1.0, 1.0));

        // Silent buffer flag
        decode_to_stereo_f32(&[], 3, 2, 32, true, true, &mut out);
        assert_eq!(out, vec![(0.0, 0.0); 3]);

        // 44.1 kHz -> 48 kHz resampling across chunks
        let mut rs = StereoResampler::new(44_100, 48_000);
        let mut q = VecDeque::new();
        let in1 = vec![(0.25f32, -0.25f32); 441];
        rs.push(&in1, &mut q);
        rs.push(&in1, &mut q);
        assert!((q.len() as i32 - 960).abs() <= 2, "expected ~960 samples, got {}", q.len());

        // Soft-clipping mix prevents wraparound overflow
        let mut sys = VecDeque::from(vec![(0.95f32, -0.95f32), (0.25, 0.0)]);
        let mut mic = VecDeque::from(vec![(0.95f32, -0.95f32)]);
        let mut bytes = Vec::new();
        mix_to_pcm16(&mut sys, &mut mic, 2, 1, 2, &mut bytes);
        assert_eq!(bytes.len(), 8);
        let l0 = i16::from_le_bytes([bytes[0], bytes[1]]);
        let r0 = i16::from_le_bytes([bytes[2], bytes[3]]);
        assert!(l0 > 28_000 && r0 < -28_000);
        let l1 = i16::from_le_bytes([bytes[4], bytes[5]]);
        assert!(l1 > 7_000 && l1 < 9_000);
    }

    #[test]
    fn border_strip_rects_outside_and_clamped_fullscreen() {
        let mid = RecordRegion {
            x: 200,
            y: 150,
            w: 400,
            h: 300,
        };
        let [top, bot, left, right] = border_strip_rects(mid, 0, 0, 1920, 1080, 3);
        assert_eq!(top, (197, 147, 406, 3));
        assert_eq!(bot, (197, 450, 406, 3));
        assert_eq!(left, (197, 150, 3, 300));
        assert_eq!(right, (600, 150, 3, 300));

        let full = RecordRegion {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        let [top, bot, left, right] = border_strip_rects(full, 0, 0, 1920, 1080, 3);
        assert_eq!(top, (0, 0, 1920, 3));
        assert_eq!(bot, (0, 1077, 1920, 3));
        assert_eq!(left, (0, 3, 3, 1074));
        assert_eq!(right, (1917, 3, 3, 1074));
    }

    #[test]
    fn record_border_overlay_sets_exclude_from_capture() {
        let overlay = RecordBorderOverlay::open(RecordRegion {
            x: 100,
            y: 100,
            w: 120,
            h: 80,
        })
        .expect("RecordBorderOverlay::open");
        assert_eq!(overlay.hwnds.len(), 4);
        for &hwnd in &overlay.hwnds {
            let mut got = 0u32;
            unsafe {
                GetWindowDisplayAffinity(hwnd, &mut got).expect("GetWindowDisplayAffinity");
            }
            assert_eq!(got, WDA_EXCLUDEFROMCAPTURE.0);
        }
        overlay.set_paused(true);
        overlay.set_paused(false);
    }

    #[test]
    fn composite_premul_bgra_into_bgrx_blends_and_clips() {
        let mut dst = vec![100u8; 4 * 4 * 4];
        let ov = NotchOverlayFrame {
            x: -1,
            y: 1,
            w: 2,
            h: 2,
            bgra: vec![
                // (-1,1) clipped, (0,1) opaque red (BGR=0,0,255,A=255)
                0, 255, 0, 255, 0, 0, 255, 255, // (-1,2) clipped, (0,2) 50% premul white (128,128,128,128)
                0, 0, 0, 0, 128, 128, 128, 128,
            ],
        };
        composite_premul_bgra_into_bgrx(&mut dst, 4, 4, 0, 0, &ov);
        // (0,1) -> opaque red
        let p01 = 4 * 4;
        assert_eq!(&dst[p01..p01 + 4], &[0, 0, 255, 255]);
        // (0,2) -> 128 + round(100 * 127 / 255) = 178
        let p02 = 2 * 4 * 4;
        assert_eq!(&dst[p02..p02 + 4], &[178, 178, 178, 255]);
        // (1,1) untouched
        let p11 = 4 * 4 + 4;
        assert_eq!(&dst[p11..p11 + 4], &[100, 100, 100, 100]);
    }
}
