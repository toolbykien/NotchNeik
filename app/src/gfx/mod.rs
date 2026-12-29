//! Kết xuất đồ họa: Direct2D trên GPU, hiển thị qua DirectComposition, kèm
//! chế độ dự phòng bằng phần mềm đẩy DIB qua `UpdateLayeredWindowIndirect`.
//!
//! Cửa sổ island là một cửa sổ layered kích thước cố định có alpha từng pixel,
//! đủ lớn cho island ở kích thước cực đại (trang mở rộng rộng nhất, cao nhất
//! cộng thêm độ vọt lò xo). Island được vẽ căn giữa bên trong nên không có gì
//! di chuyển hay đổi kích thước khi biến hình: tâm nằm cố định trên một pixel
//! còn các cạnh trượt mượt ở độ chính xác sub-pixel.
//!
//! Trình kết xuất GPU (mọi thiết bị Direct3D 11, kể cả WARP): các khung hình
//! được đưa vào swap chain mô hình flip có premultiplied alpha mà DWM ghép
//! theo nhịp vblank, không sao chép qua CPU. DWM hiển thị chúng trong một cửa
//! sổ riêng không nhận đầu vào (`window::create_visual_window`); bitmap riêng
//! của cửa sổ layered island khi đó chỉ chứa mặt nạ hit-test vô hình (alpha
//! 1/255 ở nơi island nhận chuột, bút và cảm ứng, 0 ở nơi khác), để các pixel
//! trong suốt vẫn xuyên chuột và xuyên chạm như trước.
//!
//! Trình kết xuất phần mềm (không có Direct3D hoặc DirectComposition, ví dụ
//! chạy dưới Wine, hoặc sau nhiều lần mất thiết bị): bản thân khung hình là
//! bitmap của cửa sổ, và mỗi khung hình chỉ sao chép hình chữ nhật island chiếm.
//!
//! Mọi tọa độ vẽ đều tính bằng DIP; DPI của render target được đặt theo DPI
//! màn hình để Direct2D tự co giãn. Khung hình chỉ được tạo khi có chuyển động,
//! nên mức dùng CPU khi nghỉ luôn bằng không.
// Những phần chưa dùng sẽ được dùng ở các kế hoạch tiếp theo (Nhạc, Kệ tệp, cài đặt).
#![allow(dead_code)]

use crate::glass::{GlassParams, GlassPass};
use crate::icons::{self, Icon};
use notchneik_core::geom::{Color, Point, Rect};
use notchneik_core::look::{self, Look};
use notchneik_core::svgpath::Seg;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use windows::core::{w, Interface, Result, GUID, HRESULT, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, COLORREF, E_NOTIMPL, HMODULE, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::WindowsAndMessaging::{
    ShowWindow, UpdateLayeredWindowIndirect, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, UPDATELAYEREDWINDOWINFO,
};

mod canvas;
mod targets;
#[cfg(test)]
mod tests;
mod types;

pub use canvas::{notch_segments, Canvas, RichSpan};
use targets::{create_d3d_device, GpuTarget, MadeDevice, SoftTarget};
use types::{d2d_color, pt, rectf, wide};
pub use types::{ts, Align, Image, ImageData, TextStyle, Weight};

// ---------------------------------------------------------------- Gfx

/// Trình kết xuất nào đang vẽ các khung hình.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// Direct2D trên thiết bị Direct3D 11 (`warp` = trình rasterizer phần mềm
    /// của Microsoft), hiển thị qua DirectComposition.
    Gpu { warp: bool },
    /// Direct2D bằng phần mềm, đẩy lên bằng `UpdateLayeredWindowIndirect`.
    Software,
}

/// Vùng island nhận chuột khi trình kết xuất GPU vẽ (bitmap riêng của cửa sổ
/// layered: alpha 1/255 bên trong, 0 ở bên ngoài). Đơn vị DIP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitMask {
    /// Hình chữ nhật đơn thuần (island khi mở rộng và lề dễ bấm của nó).
    pub rect: Option<Rect>,
    /// Đường dáng island: thân, bán kính góc dưới, độ rộng vai.
    pub notch: Option<(Rect, f32, f32)>,
}

impl HitMask {
    pub(super) fn bounds(&self) -> Option<Rect> {
        let a = self.rect;
        let b = self
            .notch
            .map(|(body, _, s)| Rect::new(body.x - s, body.y, body.w + 2.0 * s, body.h));
        [a, b].into_iter().flatten().reduce(union_rect)
    }

    /// Kiểm tra `p` (DIP) có nằm trong mặt nạ không: dùng cùng hình khối với
    /// khi tô mặt nạ để bài test của ứng dụng khớp với vùng nhận chuột của cửa sổ.
    pub fn contains(&self, p: Point) -> bool {
        self.rect.is_some_and(|r| r.contains(p))
            || self
                .notch
                .is_some_and(|(body, radius, shoulder)| in_notch(body, radius, shoulder, p))
    }
}

/// `p` có nằm trong đường bao [`notch_segments`] không: từ mép trên đi xuống,
/// phần thân với góc dưới bo tròn và hai vai lõm xòe ra mép trên hai bên.
pub(super) fn in_notch(body: Rect, radius: f32, shoulder: f32, p: Point) -> bool {
    if shoulder <= 0.0 {
        if p.x < body.x || p.x >= body.right() || p.y < body.y || p.y >= body.bottom() {
            return false;
        }
        let r = radius.min(body.h / 2.0).min(body.w / 2.0).max(0.0);
        let cx = p.x.max(body.x + r).min(body.right() - r);
        let cy = p.y.max(body.y + r).min(body.bottom() - r);
        return (p.x - cx).hypot(p.y - cy) <= r;
    }
    if p.y < 0.0 || p.y >= body.bottom() {
        return false;
    }
    if p.x >= body.x && p.x < body.right() {
        let r = radius.min(body.h).min(body.w / 2.0).max(0.0);
        // Dùng max/min thay vì clamp (xem in_rounded_rect).
        let cx = p.x.max(body.x + r).min(body.right() - r);
        let cy = p.y.min(body.bottom() - r);
        return (p.x - cx).hypot(p.y - cy) <= r;
    }
    // Một bên vai: phần góc giữa mép trên và cạnh bên của thân, nằm ngoài cung
    // tròn nối từ vị trí cách `shoulder` dọc mép trên tới cách `shoulder` dọc
    // cạnh bên (thành hình elip nếu thân thấp hơn mức đó).
    let (sw, sh) = (shoulder.max(0.0), shoulder.max(0.0).min(body.h));
    let out = if p.x < body.x { body.x - p.x } else { p.x - body.right() };
    if sw <= 0.0 || sh <= 0.0 || out > sw || p.y >= sh {
        return false;
    }
    let (u, v) = ((sw - out) / sw, (sh - p.y) / sh);
    u * u + v * v >= 1.0
}

/// Dung lượng của DIB cho một khung hình `w`×`h` pixel: làm tròn lên
/// bội số của 64 cho mỗi cạnh.
pub(super) fn dib_capacity(w: i32, h: i32) -> (i32, i32) {
    (((w.max(1) + 63) / 64) * 64, ((h.max(1) + 63) / 64) * 64)
}

/// Hình chữ nhật nhỏ nhất chứa cả hai hình.
pub fn union_rect(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x0, y0, a.right().max(b.right()) - x0, a.bottom().max(b.bottom()) - y0)
}

/// Quy đổi `r` (DIP) ra pixel nguyên, nới ra ngoài `pad` px và giới hạn trong `w`×`h`.
pub fn px_rect(r: Rect, scale: f32, pad: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: (((r.x * scale).floor() as i32) - pad).clamp(0, w),
        top: (((r.y * scale).floor() as i32) - pad).clamp(0, h),
        right: (((r.right() * scale).ceil() as i32) + pad).clamp(0, w),
        bottom: (((r.bottom() * scale).ceil() as i32) + pad).clamp(0, h),
    }
}

/// Hình chữ nhật pixel nhỏ nhất chứa cả hai.
pub fn px_union(a: RECT, b: RECT) -> RECT {
    if a.right <= a.left || a.bottom <= a.top {
        return b;
    }
    if b.right <= b.left || b.bottom <= b.top {
        return a;
    }
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// Phóng to/thu nhỏ theo tỉ lệ `s` quanh điểm `p`.
pub fn scale_about(p: Point, s: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: s,
        M12: 0.0,
        M21: 0.0,
        M22: s,
        M31: p.x * (1.0 - s),
        M32: p.y * (1.0 - s),
    }
}

/// Layout văn bản được lưu cache theo mọi yếu tố định hình nó (trừ màu):
/// các thuộc tính này và chuỗi văn bản. Chuỗi là khóa bên trong, tra cứu bằng
/// `&str` nên khi hit cache không cần cấp phát bộ nhớ (O43).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct LayoutKey {
    size: u32,
    weight: Weight,
    wrap: bool,
    align: Align,
    vcenter: bool,
    tabular: bool,
    line: u32,
    w: u32,
    h: u32,
}

pub(super) const PREMUL_BGRA: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};
pub(super) const CLEAR: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

pub struct Gfx {
    pub d2d: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    /// Đích vẽ hiện tại: khung hình chính hoặc một lớp offscreen.
    pub(super) rt: ID2D1RenderTarget,
    /// Render target của khung hình chính; brush và bitmap được tạo trên nó.
    pub(super) main: ID2D1RenderTarget,
    gpu: Option<GpuTarget>,
    /// Thiết bị GPU đang chờ khung hình phần mềm vẽ xong rồi mới ẩn visual & giải phóng (tránh chớp nháy).
    retiring_gpu: Option<GpuTarget>,
    soft: SoftTarget,
    /// Brush dành cho mặt nạ hit-test, tạo trên đích vẽ phần mềm.
    pub(super) mask_brush: ID2D1SolidColorBrush,
    pub(super) hwnd: HWND,
    /// Cửa sổ hiển thị khung hình của trình kết xuất GPU (tạo cùng GPU target
    /// đầu tiên) và vị trí đặt gần nhất: (x, y, w, h) theo pixel màn hình.
    pub(super) visual: Option<HWND>,
    pub(super) visual_at: Option<(i32, i32, i32, i32)>,
    /// Ứng dụng đang hiện island; cửa sổ visual đi kèm theo trạng thái này.
    pub(super) shown: bool,
    /// Kích thước bề mặt (= cửa sổ) tính bằng pixel.
    pub(super) surf_w: i32,
    pub(super) surf_h: i32,
    pub dpi: f32,
    pub(super) brush: ID2D1SolidColorBrush,
    pub(super) round_stroke: ID2D1StrokeStyle,
    /// Họ font UI của hệ thống (Segoe UI Variable / Segoe UI).
    pub(super) system_family: Vec<u16>,
    /// Họ font đang dùng để vẽ chữ: font của look, nếu không có thì font hệ thống.
    pub(super) family: Vec<u16>,
    /// Cách nội dung được tô màu (theme).
    pub(super) look: &'static Look,
    pub(super) accent: Option<Color>,
    /// Theo kích thước, độ đậm, xuống dòng và ngôn ngữ (locale của DirectWrite, D147).
    pub(super) formats: HashMap<(u32, Weight, bool, notchneik_core::i18n::Lang), IDWriteTextFormat>,
    /// Các layout văn bản kèm số thứ tự khung hình dùng gần nhất.
    pub(super) layouts: HashMap<LayoutKey, HashMap<String, (IDWriteTextLayout, u64)>>,
    /// Số lượng layout đang lưu trong `layouts`.
    pub(super) layout_count: usize,
    pub(super) bitmaps: HashMap<u64, ID2D1Bitmap>,
    pub(super) icon_geoms: HashMap<Icon, Vec<(ID2D1PathGeometry, bool)>>,
    /// Vài hình khối gần nhất đã vẽ (O37).
    pub(super) shapes: ShapeCache<ID2D1PathGeometry>,
    /// Khung hình gần nhất mà mỗi bitmap trong cache được vẽ (O22: chúng hết hạn
    /// như layout văn bản; khi dùng kính GPU không bao giờ được giải phóng, nên
    /// phát nhạc cả ngày trước đây giữ tới 48 ảnh bìa cũ).
    pub(super) used_bitmaps: HashMap<u64, u64>,
    /// Ghi nhận mỗi mặt nạ hình khối có thực sự đẩy một layer không (để pop cân đối).
    pub(super) mask_stack: Vec<bool>,
    /// Các lớp offscreen cho [`Canvas::layered`], tái sử dụng giữa các khung hình.
    pub(super) layers: Vec<ID2D1BitmapRenderTarget>,
    pub(super) layers_used: usize,
    pub(super) frame_no: u64,
    /// Vùng pixel mà lần present phần mềm của khung hình này sao chép.
    pub(super) dirty: RECT,
    /// Lần present phần mềm tiếp theo phải sao chép toàn bộ bề mặt.
    pub(super) soft_full: bool,
    /// Cho phép dùng trình kết xuất GPU (chưa bị tắt ép, chưa bỏ cuộc do lỗi).
    pub(super) gpu_allowed: bool,
    /// Trình kết xuất GPU đã được giải phóng khi nghỉ (hoặc chưa tạo: ứng dụng
    /// khởi động ở trạng thái đỗ, O5); nó bật lại khi gọi `wake`.
    pub(super) gpu_parked: bool,
    /// Số lần lỗi GPU liên tiếp (chạy ổn định đủ lâu sẽ xóa bỏ các lỗi cũ).
    pub(super) gpu_failures: u32,
    /// Thiết bị đang được tạo trên luồng `notchneik-gpu` và thời điểm bắt đầu (O30).
    gpu_pending: Option<(std::sync::mpsc::Receiver<Result<MadeDevice>>, std::time::Instant)>,
    pub(super) gpu_frames: u32,
    /// Trình kết xuất vừa đổi (mất GPU hoặc vừa khởi động) từ lần hỏi trước.
    pub(super) renderer_changed: bool,
    /// Shader và các texture của kính (chỉ GPU, tạo khi dùng lần đầu; D113).
    pub(super) glass: Option<GlassPass>,
    /// Lớp kính đóng băng khi nghỉ dài và vị trí đặt (pixel của bề mặt):
    /// vẽ được cả bằng phần mềm, không cần GPU (O23).
    pub(super) frozen_glass: Option<(Image, RECT)>,
    /// Shader không thể chạy ở đây (biên dịch lỗi, GPU cũ): dùng kiểu khói mờ.
    pub(super) glass_broken: bool,
    pub(super) glass_failures: u32,
    pub(super) glass_ok: u32,
    /// `prepare_glass` đã vẽ lớp kính cho khung hình này.
    pub(super) glass_drawn: bool,
    /// Chụp lại bitmap BGRA premultiplied của khung hình tiếp theo (phục vụ chụp màn hình kèm Notch).
    pub(super) capture_snapshot: bool,
    pub(super) snapshot: Option<(u32, u32, Vec<u8>)>,
}

pub(super) fn pick_font_family(dwrite: &IDWriteFactory) -> Vec<u16> {
    // Windows 11 có sẵn "Segoe UI Variable"; Windows 10 dùng "Segoe UI".
    unsafe {
        let mut coll: Option<IDWriteFontCollection> = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_ok() {
            if let Some(coll) = coll {
                for name in ["Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"] {
                    let w: Vec<u16> = wide(name).into_iter().chain(Some(0)).collect();
                    let mut index = 0u32;
                    let mut exists = BOOL(0);
                    if coll.FindFamilyName(PCWSTR(w.as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool() {
                        return w;
                    }
                }
            }
        }
    }
    wide("Segoe UI").into_iter().chain(Some(0)).collect()
}

/// `NOTCHNEIK_RENDERER=software` ép dùng trình kết xuất phần mềm (gỡ lỗi).
pub(super) fn gpu_wanted() -> bool {
    !std::env::var("NOTCHNEIK_RENDERER").is_ok_and(|v| v.trim().eq_ignore_ascii_case("software"))
}

pub(super) fn setup_target(rt: &ID2D1RenderTarget) {
    unsafe {
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
}

impl Gfx {
    /// `Gfx` cho một cửa sổ thông thường (cửa sổ cài đặt, D106): luôn dùng
    /// phần mềm, vẽ vào DIB để `blit_to` sao chép lên cửa sổ khi `WM_PAINT`.
    pub fn software(dpi: f32, hwnd: HWND) -> Result<Self> {
        let mut g = Self::new(dpi, hwnd)?;
        g.gpu_allowed = false;
        Ok(g)
    }

    /// Sao chép vào `hdc` phần `r` (pixel) của khung hình phần mềm cuối cùng:
    /// chỉ phần mà Windows yêu cầu vẽ lại (O40).
    pub fn blit_to(&self, hdc: HDC, r: RECT) {
        let (x0, y0) = (r.left.clamp(0, self.surf_w), r.top.clamp(0, self.surf_h));
        let (x1, y1) = (r.right.clamp(x0, self.surf_w), r.bottom.clamp(y0, self.surf_h));
        if x1 > x0 && y1 > y0 {
            unsafe {
                let _ = BitBlt(hdc, x0, y0, x1 - x0, y1 - y0, self.soft.mem_dc, x0, y0, SRCCOPY);
            }
        }
    }

    pub fn new(dpi: f32, hwnd: HWND) -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let soft = SoftTarget::new(&d2d)?;
            let mask_brush = soft.rt.CreateSolidColorBrush(&d2d_color(Color::black(1.0 / 255.0)), None)?;
            let main: ID2D1RenderTarget = soft.rt.cast()?;
            setup_target(&main);
            let brush = main.CreateSolidColorBrush(&d2d_color(Color::white(1.0)), None)?;
            let round_stroke = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            let family = pick_font_family(&dwrite);
            let gpu_allowed = gpu_wanted();
            if !gpu_allowed {
                crate::pinfo!("renderer: software (NOTCHNEIK_RENDERER=software)");
            }
            Ok(Gfx {
                d2d,
                dwrite,
                rt: main.clone(),
                main,
                gpu: None,
                retiring_gpu: None,
                soft,
                mask_brush,
                hwnd,
                visual: None,
                visual_at: None,
                shown: false,
                surf_w: 0,
                surf_h: 0,
                dpi,
                brush,
                round_stroke,
                system_family: family.clone(),
                family,
                look: &look::CLASSIC,
                accent: None,
                formats: HashMap::new(),
                layouts: HashMap::new(),
                layout_count: 0,
                bitmaps: HashMap::new(),
                icon_geoms: HashMap::new(),
                shapes: ShapeCache::default(),
                used_bitmaps: HashMap::new(),
                mask_stack: Vec::new(),
                layers: Vec::new(),
                layers_used: 0,
                frame_no: 0,
                dirty: RECT::default(),
                soft_full: true,
                gpu_allowed,
                // O5: khởi tạo ở trạng thái đỗ, giống sau khi nghỉ của D25. Notch
                // đóng và đứng yên được vẽ bằng phần mềm; GPU chỉ bật lên khi có
                // chuyển động thực sự đầu tiên, khi mở ra hoặc khi dùng kính (`wake`).
                gpu_parked: true,
                gpu_failures: 0,
                gpu_pending: None,
                gpu_frames: 0,
                renderer_changed: false,
                glass: None,
                glass_broken: false,
                glass_failures: 0,
                glass_ok: 0,
                glass_drawn: false,
                frozen_glass: None,
                capture_snapshot: false,
                snapshot: None,
            })
        }
    }

    pub fn scale(&self) -> f32 {
        self.dpi / 96.0
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        if dpi != self.dpi {
            self.dpi = dpi;
            self.layers.clear();
        }
    }

    /// Đọc ngược back buffer của swap chain GPU thành mảng byte BGRA premultiplied.
    unsafe fn readback_gpu_bgra(g: &GpuTarget) -> Option<(u32, u32, Vec<u8>)> {
        let back: ID3D11Texture2D = g.swap.GetBuffer(0).ok()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        back.GetDesc(&mut desc);
        if desc.Width == 0 || desc.Height == 0 {
            return None;
        }
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        g.d3d.CreateTexture2D(&staging_desc, None, Some(&mut staging)).ok()?;
        let staging = staging?;
        g.ctx.CopyResource(&staging, &back);

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        g.ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
        let (w, h) = (desc.Width as usize, desc.Height as usize);
        let pitch = mapped.RowPitch as usize;
        let base = mapped.pData as *const u8;
        let mut out = Vec::with_capacity(w * h * 4);
        for row in 0..h {
            let src = std::slice::from_raw_parts(base.add(row * pitch), w * 4);
            out.extend_from_slice(src);
        }
        g.ctx.Unmap(&staging, 0);
        Some((desc.Width, desc.Height, out))
    }

    /// Tô màu xanh của NotchNeik bằng `accent` (D157), hoặc giữ nguyên khi `None`.
    pub fn set_accent(&mut self, accent: Option<Color>) {
        self.accent = accent;
    }

    /// Màu thực tế để tô cho `c`: màu của look, thay màu xanh bằng màu nhấn.
    pub(super) fn paint(&self, c: Color) -> Color {
        accented(self.look.paint(c), self.accent)
    }

    pub(super) fn paint_text(&self, c: Color) -> Color {
        accented(self.look.paint_text(c), self.accent)
    }

    /// Tô màu theo `look` từ khung hình tiếp theo.
    pub fn set_look(&mut self, look: &'static Look) {
        if std::ptr::eq(self.look, look) {
            return;
        }
        self.look = look;
    }

    pub fn renderer(&self) -> Renderer {
        match &self.gpu {
            Some(g) => Renderer::Gpu { warp: g.warp },
            None => Renderer::Software,
        }
    }

    /// Đang vẽ theo đường dẫn GPU nhưng bằng trình rasterizer phần mềm của
    /// Microsoft (WARP hoặc Basic Render Driver): đúng về hiển thị nhưng không
    /// dùng để đo hiệu năng GPU.
    pub fn software_gpu(&self) -> bool {
        self.gpu.as_ref().is_some_and(|g| g.soft_adapter)
    }

    /// Trình kết xuất GPU đang vẽ: bitmap của cửa sổ phải mang mặt nạ hit-test.
    pub fn needs_hit_mask(&self) -> bool {
        self.gpu.is_some()
    }

    /// Trình kết xuất có thay đổi từ lần gọi trước không. Khi đó bitmap riêng
    /// của cửa sổ đang giữ nội dung của trình kia (mặt nạ hit-test hoặc khung
    /// phần mềm): ứng dụng phải vẽ lại và đẩy lại toàn bộ.
    pub fn take_renderer_changed(&mut self) -> bool {
        std::mem::take(&mut self.renderer_changed)
    }

    /// Đặt kích thước bề mặt (và cửa sổ) thành `w`×`h` pixel.
    pub fn set_surface(&mut self, w: i32, h: i32) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.surf_w, self.surf_h) {
            return Ok(());
        }
        self.surf_w = w;
        self.surf_h = h;
        self.layers.clear();
        self.soft_full = true;
        self.soft.fit_capacity(w, h)?;
        if let Some(g) = self.gpu.as_mut() {
            if let Err(e) = unsafe { g.resize(w, h) } {
                self.gpu_lost("resize", e);
            }
        }
        Ok(())
    }

    /// Chuyển việc vẽ sang `main` (trình kết xuất mới): khởi tạo lại tài nguyên thiết bị.
    pub(super) fn use_main(&mut self, main: ID2D1RenderTarget) -> Result<()> {
        setup_target(&main);
        self.brush = unsafe { main.CreateSolidColorBrush(&d2d_color(Color::white(1.0)), None)? };
        self.rt = main.clone();
        self.main = main;
        self.bitmaps.clear();
        self.layers.clear();
        Ok(())
    }

    /// Khởi động (hoặc khởi động lại) trình kết xuất GPU khi được phép và chưa có.
    pub(super) fn ensure_gpu(&mut self) {
        if self.gpu.is_some() || !self.gpu_allowed || self.gpu_parked || self.surf_w <= 0 {
            return;
        }
        if self.retiring_gpu.is_some() {
            self.finish_idle_gpu_release();
        }
        // Phần tốn kém (nạp driver, 50-100 ms) chạy trên một luồng ngắn; trong
        // lúc đó, các khung hình vẫn tiếp tục vẽ bằng phần mềm (O30).
        let dev = match self.gpu_pending.as_ref().map(|(rx, _)| rx.try_recv()) {
            None => return self.start_device(),
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
            Some(Ok(r)) => r,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => Err(windows::Win32::Foundation::E_FAIL.into()),
        };
        let device_ms = self.gpu_pending.take().map_or(0, |(_, t)| t.elapsed().as_millis());
        let dev = match dev {
            Ok(d) => d,
            Err(e) => return self.gpu_failed(e),
        };
        let started = std::time::Instant::now();
        let visual = match self.visual {
            Some(v) => v,
            None => match crate::window::create_visual_window(self.hwnd) {
                Ok(v) => *self.visual.insert(v),
                Err(e) => return self.gpu_failed(e),
            },
        };
        let made = self
            .d2d
            .cast::<ID2D1Factory1>()
            .and_then(|f| unsafe { GpuTarget::new(&f, visual, self.surf_w, self.surf_h, dev) });
        match made {
            Ok(g) => {
                let main = g.dc.cast::<ID2D1RenderTarget>();
                match main.and_then(|m| self.use_main(m)) {
                    Ok(()) => {
                        crate::pinfo!(
                            "renderer: GPU ({}), DirectComposition, {}x{} px, device in {} ms on its own thread, up in {} ms",
                            if g.warp { "WARP" } else { "hardware" },
                            self.surf_w,
                            self.surf_h,
                            device_ms,
                            started.elapsed().as_millis()
                        );
                        crate::pinfo!(
                            "renderer: adapter {}{}",
                            g.adapter,
                            if g.soft_adapter { " (software rasterizer)" } else { "" }
                        );
                        self.gpu = Some(g);
                        self.visual_at = None;
                        self.renderer_changed = true;
                    }
                    Err(e) => self.gpu_failed(e),
                }
            }
            Err(e) => self.gpu_failed(e),
        }
    }

    /// Tạo thiết bị D3D11 trên luồng `notchneik-gpu`; luồng này báo cho cửa sổ
    /// khi xong để khung hình tiếp theo nhận lấy (O30).
    pub(super) fn start_device(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        let hwnd = crate::events::SendHwnd::new(self.hwnd);
        let spawned = std::thread::Builder::new().name("notchneik-gpu".into()).spawn(move || {
            let made = unsafe { create_d3d_device() }.map(|(d, c, w)| MadeDevice(d, c, w));
            if tx.send(made).is_ok() {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        hwnd.hwnd(),
                        crate::events::WM_APP_GPU_READY,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            }
        });
        match spawned {
            Ok(_) => self.gpu_pending = Some((rx, std::time::Instant::now())),
            Err(e) => {
                crate::pwarn!("renderer: no thread for the GPU device ({e}); making it here");
                let made = unsafe { create_d3d_device() }.map(|(d, c, w)| MadeDevice(d, c, w));
                let (tx, rx) = std::sync::mpsc::channel();
                let _ = tx.send(made);
                self.gpu_pending = Some((rx, std::time::Instant::now()));
                self.ensure_gpu();
            }
        }
    }

    pub(super) fn gpu_failed(&mut self, e: windows::core::Error) {
        self.gpu_failures += 1;
        // Thiếu DirectComposition (Wine, hệ thống quá cũ) sẽ không tự có lại.
        if e.code() == E_NOTIMPL || self.gpu_failures >= 3 {
            self.gpu_allowed = false;
            crate::pinfo!("renderer: software (GPU unavailable: {e})");
        } else {
            crate::pwarn!("GPU renderer failed to start ({e}); retrying");
        }
    }

    /// Mất thiết bị (cập nhật driver, reset GPU) hoặc một lệnh gọi thất bại:
    /// vẽ bằng phần mềm cho tới khi dựng lại được trình kết xuất GPU.
    pub(super) fn gpu_lost(&mut self, what: &str, e: windows::core::Error) {
        crate::pwarn!("GPU renderer lost at {what} ({e})");
        self.drop_gpu();
        self.gpu_failures += 1;
        if self.gpu_failures >= 3 {
            self.gpu_allowed = false;
            crate::pwarn!("renderer: staying on software after {} GPU failures", self.gpu_failures);
        }
    }

    /// Giải phóng thiết bị GPU và vẽ bằng phần mềm từ khung hình tiếp theo.
    pub(super) fn drop_gpu(&mut self) {
        // Lớp kính nằm trên thiết bị: đi cùng với nó.
        self.glass = None;
        self.gpu = None;
        self.retiring_gpu = None;
        // Trình kết xuất phần mềm vẽ trực tiếp trên cửa sổ riêng của island.
        if let Some(v) = self.visual {
            unsafe {
                let _ = ShowWindow(v, SW_HIDE);
            }
        }
        self.visual_at = None;
        self.gpu_frames = 0;
        self.renderer_changed = true;
        self.soft_full = true;
        if let Ok(m) = self.soft.rt.cast::<ID2D1RenderTarget>() {
            let _ = self.use_main(m);
        }
    }

    /// Pha 1 giải phóng GPU khi nghỉ: chuyển `main` về phần mềm nhưng vẫn giữ
    /// `visual` và `retiring_gpu` hiển thị cho tới khi khung hình phần mềm đã
    /// được đẩy lên `hwnd`, tránh chớp nháy 1–2 khung trống.
    pub fn begin_idle_gpu_release(&mut self) -> bool {
        // Thiết bị đang tạo dở sẽ tự được giải phóng trên luồng của nó khi không thể bàn giao.
        self.gpu_pending = None;
        self.gpu_parked = true;
        let Some(g) = self.gpu.take() else {
            return false;
        };
        self.glass = None;
        self.retiring_gpu = Some(g);
        self.gpu_frames = 0;
        self.renderer_changed = true;
        self.soft_full = true;
        if let Ok(m) = self.soft.rt.cast::<ID2D1RenderTarget>() {
            let _ = self.use_main(m);
        }
        true
    }

    /// Pha 2 giải phóng GPU khi nghỉ: ẩn `visual`, hủy `retiring_gpu` và dọn cache.
    pub fn finish_idle_gpu_release(&mut self) {
        if self.retiring_gpu.take().is_none() {
            return;
        }
        if let Some(v) = self.visual {
            unsafe {
                let _ = ShowWindow(v, SW_HIDE);
            }
        }
        self.visual_at = None;
        self.layouts.clear();
        self.layout_count = 0;
        self.formats.clear();
        // Biểu tượng và hình khối thuộc về factory: giữ lại chúng (O37).
        crate::pinfo!("renderer: GPU released while idle");
    }

    /// Nghỉ một lúc: giải phóng thiết bị GPU và các cache khung hình để bộ nhớ
    /// tiến trình gần với trình kết xuất phần mềm. `wake` sẽ bật lại.
    pub fn release_gpu_for_idle(&mut self) {
        if self.begin_idle_gpu_release() {
            self.finish_idle_gpu_release();
        }
    }

    /// Sắp có chuyển động: cho phép khởi động lại trình kết xuất GPU ở khung tiếp theo.
    pub fn wake(&mut self) {
        self.gpu_parked = false;
    }

    pub fn gpu_active(&self) -> bool {
        self.gpu.is_some()
    }

    /// Shader của kính, được tạo khi dùng lần đầu. Trả về false với trình kết
    /// xuất phần mềm, với WARP hoặc nơi không chạy được (khi đó notch vẽ
    /// kiểu khói mờ).
    pub(super) fn ensure_glass(&mut self) -> bool {
        if self.glass.is_some() {
            return true;
        }
        if self.glass_broken {
            return false;
        }
        let Some(g) = self.gpu.as_ref().filter(|g| !g.soft_adapter) else {
            return false;
        };
        match unsafe { GlassPass::new(&g.d3d, &g.dc) } {
            Ok(p) => {
                crate::pinfo!("glass: shader ready");
                self.glass = Some(p);
                true
            }
            Err(e) => {
                crate::pwarn!("glass: no glass shader here ({e}); smoke style");
                self.glass_broken = true;
                false
            }
        }
    }

    /// Kính: truyền bản sao màn hình (BGRA, hình chữ nhật của cửa sổ) và làm
    /// mờ bằng `sigmas`. Trả về false nếu không dùng được ở đây (phần mềm,
    /// không có shader).
    pub fn glass_copy(&mut self, px: &[u8], w: i32, h: i32, sigmas: (f32, f32), quality: notchneik_core::glass_prefs::BlurQuality) -> bool {
        if !self.ensure_glass() {
            return false;
        }
        let scale = self.scale();
        let (Some(g), Some(p)) = (self.gpu.as_ref(), self.glass.as_mut()) else {
            return false;
        };
        match unsafe { p.set_copy(&g.d3d, &g.ctx, &g.dc, px, w, h, scale, sigmas, quality) } {
            Ok(()) => true,
            Err(e) => {
                crate::pwarn!("glass: uploading the screen copy failed ({e})");
                false
            }
        }
    }

    /// Giải phóng bản sao màn hình khỏi GPU.
    pub fn glass_clear_copy(&mut self) {
        if let Some(p) = self.glass.as_mut() {
            p.clear_copy();
        }
    }

    /// Có một bản sao màn hình trên GPU (bị mất cùng thiết bị; ứng dụng tải
    /// lại bản gần nhất khi hàm này trả về false).
    /// Shader kính có thể chạy ở đây (không lỗi khi biên dịch hay vẽ): nếu
    /// không thì không giữ bản sao màn hình cũng như không bật GPU vì nó.
    pub fn glass_available(&self) -> bool {
        !self.glass_broken
    }

    /// Lưu vào bộ nhớ lớp kính đã vẽ trong `area` (pixel của bề mặt) cho
    /// trạng thái nghỉ dài (O23). Trả về true nếu đã có sẵn.
    pub fn freeze_glass(&mut self, area: RECT) -> bool {
        if self.frozen_glass.as_ref().is_some_and(|(_, a)| *a == area) {
            return true;
        }
        let (Some(g), Some(p)) = (self.gpu.as_ref(), self.glass.as_ref()) else {
            return false;
        };
        match unsafe { p.read_output(&g.d3d, &g.ctx, area) } {
            Ok((w, h, px)) => {
                self.frozen_glass = Some((ImageData::new(w, h, px), area));
                crate::pinfo!("glass: frozen for the long rest");
                true
            }
            Err(e) => {
                crate::pwarn!("glass: could not freeze it ({e})");
                false
            }
        }
    }

    /// Có lớp kính đóng băng cho `area` (lớp mà `Canvas::frozen_glass` vẽ
    /// thay cho kính động).
    pub fn has_frozen_glass(&self, area: RECT) -> bool {
        self.frozen_glass.as_ref().is_some_and(|(_, a)| *a == area)
    }

    pub fn glass_has_copy(&self) -> bool {
        self.glass.as_ref().is_some_and(|p| p.has_copy())
    }

    /// Vẽ lớp kính của khung hình này (trước [`Gfx::begin`]) trong `area`
    /// (pixel của bề mặt). Trả về false: khung hình vẽ kiểu khói mờ.
    pub fn prepare_glass(&mut self, params: &GlassParams, area: RECT) -> bool {
        self.glass_drawn = false;
        // (Không khởi động GPU từ đây: việc đó do `begin` làm, mỗi khung hình một lần.)
        if !self.ensure_glass() {
            return false;
        }
        let (w, h, dpi) = (self.surf_w, self.surf_h, self.dpi);
        let (Some(g), Some(p)) = (self.gpu.as_ref(), self.glass.as_mut()) else {
            return false;
        };
        match unsafe { p.render(&g.d3d, &g.ctx, &g.dc, w, h, dpi, params, area) } {
            Ok(()) => {
                self.glass_drawn = true;
                // Kính động hoạt động lại: bỏ lớp đóng băng (O23).
                self.frozen_glass = None;
                // Hoạt động ổn định đủ lâu sẽ xóa bỏ các lỗi trước đó (khởi động lại driver).
                self.glass_ok = self.glass_ok.saturating_add(1);
                if self.glass_ok > 600 {
                    self.glass_failures = 0;
                }
                true
            }
            Err(e) => {
                self.glass_ok = 0;
                self.glass_failures += 1;
                crate::pwarn!("glass: drawing failed ({e})");
                self.glass = None;
                if self.glass_failures >= 3 {
                    self.glass_broken = true;
                    crate::pwarn!("glass: smoke style from now on");
                }
                false
            }
        }
    }

    /// Look hiện tại mà nội dung đang được tô màu theo.
    pub fn look(&self) -> &'static Look {
        self.look
    }

    /// Bắt đầu một khung hình; `dirty` là phần bề mặt (pixel) thay đổi.
    /// Trả về canvas theo đơn vị DIP.
    pub fn begin(&mut self, dirty: RECT) -> Result<Canvas<'_>> {
        self.ensure_gpu();
        self.layers_used = 0;
        self.frame_no += 1;
        let full = RECT {
            left: 0,
            top: 0,
            right: self.surf_w,
            bottom: self.surf_h,
        };
        self.dirty = if self.soft_full { full } else { px_union(RECT::default(), dirty) };
        if let Some(g) = self.gpu.as_mut() {
            if let Err(e) = unsafe { g.begin(self.dpi) } {
                self.gpu_lost("begin", e);
                self.dirty = full;
            }
        }
        unsafe {
            if self.gpu.is_none() {
                self.soft.begin(self.surf_w, self.surf_h, self.dpi)?;
            }
            self.main.SetTransform(&Matrix3x2::identity());
            if self.gpu.is_some() {
                self.main.Clear(Some(&CLEAR));
            } else {
                // Chỉ xóa vùng bẩn: phần còn lại của DIB đã trong suốt sẵn.
                let s = self.scale();
                let d = self.dirty;
                let r = D2D_RECT_F {
                    left: d.left as f32 / s,
                    top: d.top as f32 / s,
                    right: d.right as f32 / s,
                    bottom: d.bottom as f32 / s,
                };
                self.main.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
                self.main.Clear(Some(&CLEAR));
                self.main.PopAxisAlignedClip();
            }
        }
        self.rt = self.main.clone();
        Ok(Canvas {
            g: self,
            alpha: 1.0,
            snap_text: true,
        })
    }

    /// Kết thúc khung hình. Dọn các bitmap và layout văn bản lâu không dùng
    /// khi cache phình lớn.
    pub fn end(&mut self) -> Result<()> {
        self.glass_drawn = false;
        // Cân bằng mọi mặt nạ hình khối mà nơi gọi quên pop.
        while let Some(pushed) = self.mask_stack.pop() {
            if pushed {
                unsafe { self.main.PopLayer() };
            }
        }
        self.rt = self.main.clone();
        let r = unsafe { self.main.EndDraw(None, None) };
        if let Some(g) = self.gpu.as_mut() {
            unsafe { g.end() };
            if let Err(e) = &r {
                self.gpu_lost("draw", e.clone());
            }
        }
        if self.frame_no.is_multiple_of(120) || self.bitmaps.len() > 48 {
            let keep_after = self.frame_no.saturating_sub(if self.bitmaps.len() > 48 { 0 } else { 240 });
            let used = &mut self.used_bitmaps;
            used.retain(|_, f| *f >= keep_after);
            self.bitmaps.retain(|k, _| used.contains_key(k));
        }
        if self.frame_no.is_multiple_of(120) || self.layout_count > 1500 {
            let keep_after = self.frame_no.saturating_sub(if self.layout_count > 1500 { 2 } else { 240 });
            let mut count = 0;
            self.layouts.retain(|_, texts| {
                texts.retain(|_, (_, used)| *used >= keep_after);
                count += texts.len();
                !texts.is_empty()
            });
            self.layout_count = count;
        }
        r
    }

    fn sync_layered_reset(&mut self) {
        if crate::window::take_layered_reset() {
            self.soft_full = true;
            self.soft.shown = None;
            self.visual_at = None;
        }
    }

    /// Yêu cầu lưu lại bitmap BGRA premultiplied ở lần `present()` tiếp theo.
    pub fn request_snapshot(&mut self) {
        self.capture_snapshot = true;
        self.snapshot = None;
    }

    pub fn has_pending_snapshot(&self) -> bool {
        self.capture_snapshot
    }

    /// Lấy bitmap BGRA premultiplied vừa chụp được (nếu có).
    pub fn take_snapshot(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        self.snapshot.take()
    }

    /// Hiển thị khung hình. Cửa sổ đặt tại (`x`, `y`) theo pixel màn hình.
    pub fn present(&mut self, x: i32, y: i32) -> Result<()> {
        self.sync_layered_reset();
        let want_snap = std::mem::take(&mut self.capture_snapshot);
        let show_visual = if self.gpu.is_some() { self.place_visual(x, y) } else { false };
        if let Some(g) = self.gpu.as_ref() {
            if want_snap {
                self.snapshot = unsafe { Self::readback_gpu_bgra(g) };
            }
            if let Err(e) = unsafe { g.swap.Present(1, DXGI_PRESENT(0)) }.ok() {
                self.gpu_lost("present", e.clone());
                return Err(e);
            }
            if show_visual && self.shown {
                if let Some(v) = self.visual {
                    unsafe {
                        let _ = ShowWindow(v, SW_SHOWNOACTIVATE);
                    }
                }
            }
            self.gpu_frames = self.gpu_frames.saturating_add(1);
            if self.gpu_frames > 600 {
                self.gpu_failures = 0;
            }
            return Ok(());
        }
        if want_snap && !self.soft.bits.is_null() && self.surf_w > 0 && self.surf_h > 0 {
            let (w, h) = (self.surf_w as usize, self.surf_h as usize);
            let stride = self.soft.cap_w as usize * 4;
            let mut buf = Vec::with_capacity(w * h * 4);
            unsafe {
                for row in 0..h {
                    let src = std::slice::from_raw_parts(self.soft.bits.add(row * stride), w * 4);
                    buf.extend_from_slice(src);
                }
            }
            self.snapshot = Some((self.surf_w as u32, self.surf_h as u32, buf));
        }
        let dirty = std::mem::take(&mut self.dirty);
        let r = unsafe {
            self.soft
                .push(self.hwnd, x, y, self.surf_w, self.surf_h, (!self.soft_full).then_some(dirty))
        };
        if r.is_ok() {
            self.soft_full = false;
            self.finish_idle_gpu_release();
        }
        r
    }

    /// Trình kết xuất GPU: đặt cửa sổ visual đúng vị trí cửa sổ island (`x`, `y`)
    /// với kích thước bề mặt trước khi hiển thị khung hình trong đó. Trả về `true`
    /// nếu cần hiện cửa sổ visual sau khi `Present` hoàn tất.
    pub(super) fn place_visual(&mut self, x: i32, y: i32) -> bool {
        let Some(v) = self.visual else { return false };
        let at = (x, y, self.surf_w, self.surf_h);
        if self.visual_at == Some(at) {
            return false;
        }
        match unsafe { self.soft.push_clear(v, x, y, self.surf_w, self.surf_h) } {
            Ok(()) => {
                self.visual_at = Some(at);
                true
            }
            Err(e) => {
                crate::pwarn!("visual window: placing it failed ({e})");
                false
            }
        }
    }

    /// Ứng dụng hiện hoặc ẩn island: cửa sổ visual đi kèm khi trình kết xuất
    /// GPU đang vẽ trong nó.
    /// Cửa sổ hiển thị của DirectComposition, nếu trình kết xuất GPU đang dùng nó.
    pub fn visual_hwnd(&self) -> Option<HWND> {
        self.visual.filter(|_| self.gpu.is_some() && self.visual_at.is_some())
    }

    pub fn set_shown(&mut self, on: bool) {
        self.shown = on;
        if !on && self.retiring_gpu.is_some() {
            self.finish_idle_gpu_release();
        }
        if let Some(v) = self.visual.filter(|_| self.gpu.is_some() && self.visual_at.is_some()) {
            unsafe {
                let _ = ShowWindow(v, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }

    /// Trình kết xuất GPU: cập nhật bitmap riêng của cửa sổ — mặt nạ vô hình
    /// quyết định vùng nào island nhận chuột. `prev` là mặt nạ đã đẩy lần trước
    /// (chỉ vẽ lại hợp của hai vùng).
    pub fn push_hit_mask(&mut self, x: i32, y: i32, mask: &HitMask, prev: Option<&HitMask>) -> Result<()> {
        self.sync_layered_reset();
        let s = self.scale();
        let (w, h) = (self.surf_w, self.surf_h);
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let area = |m: &HitMask| m.bounds().map(|b| px_rect(b, s, 2, w, h)).unwrap_or_default();
        let dirty = match prev {
            Some(p) if !self.soft_full => px_union(area(p), area(mask)),
            _ => full,
        };
        let notch = mask
            .notch
            .and_then(|(body, radius, shoulder)| self.shape(&notch_segments(body, radius, shoulder), true).ok());
        unsafe {
            self.soft.begin(w, h, self.dpi)?;
            let rt = &self.soft.rt;
            rt.SetTransform(&Matrix3x2::identity());
            let r = D2D_RECT_F {
                left: dirty.left as f32 / s,
                top: dirty.top as f32 / s,
                right: dirty.right as f32 / s,
                bottom: dirty.bottom as f32 / s,
            };
            rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.Clear(Some(&CLEAR));
            if let Some(r) = mask.rect {
                rt.FillRectangle(&rectf(r), &self.mask_brush);
            }
            if let Some(geo) = &notch {
                rt.FillGeometry(geo, &self.mask_brush, None);
            }
            rt.PopAxisAlignedClip();
            rt.EndDraw(None, None)?;
            let full_push = self.soft_full || prev.is_none();
            self.soft.push(self.hwnd, x, y, w, h, (!full_push).then_some(dirty))?;
        }
        self.soft_full = false;
        Ok(())
    }

    /// Một lớp offscreen kích thước bằng bề mặt (xem [`Canvas::layered`]).
    pub(super) fn layer(&mut self) -> Result<ID2D1BitmapRenderTarget> {
        let i = self.layers_used;
        self.layers_used += 1;
        if let Some(l) = self.layers.get(i) {
            return Ok(l.clone());
        }
        let s = self.scale();
        let px = D2D_SIZE_U {
            width: self.surf_w.max(1) as u32,
            height: self.surf_h.max(1) as u32,
        };
        let dip = D2D_SIZE_F {
            width: px.width as f32 / s,
            height: px.height as f32 / s,
        };
        let l = unsafe {
            self.main.CreateCompatibleRenderTarget(
                Some(&dip),
                Some(&px),
                Some(&PREMUL_BGRA),
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?
        };
        setup_target(&l.cast()?);
        self.layers.push(l.clone());
        Ok(l)
    }

    pub(super) fn format(&mut self, size: f32, weight: Weight, wrap: bool) -> Result<IDWriteTextFormat> {
        let lang = notchneik_core::i18n::lang();
        let key = ((size * 100.0) as u32, weight, wrap, lang);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let f = unsafe {
            let f = self.dwrite.CreateTextFormat(
                PCWSTR(self.family.as_ptr()),
                None,
                weight.dwrite(),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                &windows::core::HSTRING::from(lang.locale()),
            )?;
            f.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            if !wrap {
                let sign = self.dwrite.CreateEllipsisTrimmingSign(&f)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                f.SetTrimming(&trimming, &sign)?;
            }
            f
        };
        self.formats.insert(key, f.clone());
        Ok(f)
    }

    /// Layout văn bản, tái sử dụng giữa các khung hình: ở 144 fps, định hình lại
    /// mọi chuỗi mỗi khung hình sẽ chiếm phần lớn thời gian CPU.
    pub(super) fn layout(&mut self, s: &str, st: &TextStyle, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        let (w, h) = (w.max(1.0), h.max(1.0));
        let key = LayoutKey {
            size: st.size.to_bits(),
            weight: st.weight,
            wrap: st.wrap,
            align: st.align,
            vcenter: st.vcenter,
            tabular: st.tabular,
            line: st.line.to_bits(),
            w: w.to_bits(),
            h: h.to_bits(),
        };
        let frame = self.frame_no;
        if let Some((l, used)) = self.layouts.get_mut(&key).and_then(|t| t.get_mut(s)) {
            *used = frame;
            return Ok(l.clone());
        }
        let fmt = self.format(st.size, st.weight, st.wrap)?;
        let text = wide(s);
        let layout = unsafe {
            let layout = self.dwrite.CreateTextLayout(&text, &fmt, w, h)?;
            layout.SetTextAlignment(match st.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            layout.SetParagraphAlignment(if st.vcenter {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            })?;
            if st.line > 0.0 {
                layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, st.line * st.size, 0.8 * st.line * st.size)?;
            }
            if st.tabular && !text.is_empty() {
                let typo = self.dwrite.CreateTypography()?;
                typo.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })?;
                layout.SetTypography(
                    &typo,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: text.len() as u32,
                    },
                )?;
            }
            layout
        };
        self.layouts.entry(key).or_default().insert(s.to_string(), (layout.clone(), frame));
        self.layout_count += 1;
        Ok(layout)
    }

    /// Tạo `IDWriteTextLayout` mới (không dùng cache) để áp dụng định dạng rich text theo từng dải.
    pub(super) fn fresh_layout(&mut self, s: &str, st: &TextStyle, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        let (w, h) = (w.max(1.0), h.max(1.0));
        let fmt = self.format(st.size, st.weight, st.wrap)?;
        let text = wide(s);
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&text, &fmt, w, h)?;
            layout.SetTextAlignment(match st.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            layout.SetParagraphAlignment(if st.vcenter {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            })?;
            if st.line > 0.0 {
                layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, st.line * st.size, 0.8 * st.line * st.size)?;
            }
            Ok(layout)
        }
    }

    /// Hit-test chuỗi nhiều dòng có xuống hàng tại `(px, py)` tương đối so với
    /// góc trên-trái của layout, trả về chỉ số ký tự Unicode scalar (`char`)
    /// trong khoảng `0..=s.chars().count()`.
    pub fn hit_test_text(&mut self, s: &str, st: &TextStyle, max_w: f32, px: f32, py: f32) -> usize {
        if s.is_empty() {
            return 0;
        }
        let mut st = *st;
        st.align = Align::Left;
        let Ok(layout) = self.layout(s, &st, max_w.max(1.0), 10_000.0) else {
            return s.chars().count();
        };
        let (mut trailing, mut inside) = (BOOL::from(false), BOOL::from(false));
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        if unsafe { layout.HitTestPoint(px, py, &mut trailing, &mut inside, &mut m) }.is_err() {
            return s.chars().count();
        }
        let u16_idx = m.textPosition + if trailing.as_bool() { m.length } else { 0 };
        let bounds = notchneik_core::textedit::utf16_boundaries(s);
        bounds.iter().position(|&b| b >= u16_idx).unwrap_or(bounds.len().saturating_sub(1))
    }

    pub(super) fn bitmap_for(&mut self, img: &Image) -> Result<ID2D1Bitmap> {
        self.used_bitmaps.insert(img.id, self.frame_no);
        if let Some(b) = self.bitmaps.get(&img.id) {
            return Ok(b.clone());
        }
        let bmp = unsafe {
            self.main.CreateBitmap(
                D2D_SIZE_U {
                    width: img.width,
                    height: img.height,
                },
                Some(img.pixels.as_ptr() as *const c_void),
                img.width * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )?
        };
        self.bitmaps.insert(img.id, bmp.clone());
        Ok(bmp)
    }

    /// Tạo geometry Direct2D từ các đoạn đường dẫn SVG đã phân tích.
    pub fn path_geometry(&self, segs: &[Seg], close_fill: bool) -> Result<ID2D1PathGeometry> {
        make_path(&self.d2d, segs, close_fill)
    }

    /// Giống [`Gfx::path_geometry`], nhưng giữ lại vài hình khối gần nhất (O37):
    /// dáng island, mặt nạ hit-test và cung tròn đứng yên lặp lại qua từng khung hình.
    /// Path geometry thuộc về factory, không phải device: chúng sống lâu hơn GPU.
    pub fn shape(&mut self, segs: &[Seg], close_fill: bool) -> Result<ID2D1PathGeometry> {
        let d2d = &self.d2d;
        self.shapes.get_or(segs, close_fill, || make_path(d2d, segs, close_fill))
    }

    pub(super) fn icon_geometry(&mut self, icon: Icon) -> &[(ID2D1PathGeometry, bool)] {
        if !self.icon_geoms.contains_key(&icon) {
            let mut out = Vec::new();
            for part in icons::parts(icon) {
                match notchneik_core::svgpath::parse(part.d) {
                    Ok(segs) => match self.path_geometry(&segs, part.fill) {
                        Ok(geo) => out.push((geo, part.fill)),
                        Err(e) => crate::pwarn!("icon {icon:?} geometry failed: {e}"),
                    },
                    Err(e) => crate::pwarn!("icon {icon:?} path parse failed: {}", e.0),
                }
            }
            self.icon_geoms.insert(icon, out);
        }
        self.icon_geoms.get(&icon).map_or(&[], Vec::as_slice)
    }
}

/// Đường dẫn Direct2D tạo từ `segs` (tô nền và khép kín khi `close_fill`).
pub(super) fn make_path(d2d: &ID2D1Factory, segs: &[Seg], close_fill: bool) -> Result<ID2D1PathGeometry> {
    unsafe {
        let geo = d2d.CreatePathGeometry()?;
        let sink = geo.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        let mut open = false;
        let mut cur = (0.0f32, 0.0f32);
        let begin = if close_fill {
            D2D1_FIGURE_BEGIN_FILLED
        } else {
            D2D1_FIGURE_BEGIN_HOLLOW
        };
        for s in segs {
            match *s {
                Seg::MoveTo(x, y) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(pt(x, y), begin);
                    open = true;
                    cur = (x, y);
                }
                Seg::LineTo(x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    sink.AddLine(pt(x, y));
                    cur = (x, y);
                }
                Seg::CubicTo(x1, y1, x2, y2, x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(x1, y1),
                        point2: pt(x2, y2),
                        point3: pt(x, y),
                    });
                    cur = (x, y);
                }
                Seg::QuadTo(x1, y1, x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: pt(x1, y1),
                        point2: pt(x, y),
                    });
                    cur = (x, y);
                }
                Seg::ArcTo(rx, ry, rot, large, sweep, x, y) => {
                    if !open {
                        sink.BeginFigure(pt(cur.0, cur.1), begin);
                        open = true;
                    }
                    // Tự làm phẳng thành đường Bézier: hỗ trợ arc gốc khác nhau giữa
                    // các bản triển khai Direct2D (Wine vẽ thành dây cung thẳng).
                    for c in notchneik_core::svgpath::arc_to_cubics(cur.0, cur.1, rx, ry, rot, large, sweep, x, y) {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: pt(c[0], c[1]),
                            point2: pt(c[2], c[3]),
                            point3: pt(c[4], c[5]),
                        });
                    }
                    cur = (x, y);
                }
                Seg::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(geo)
    }
}

/// Bộ nhớ đệm hình khối, phần tử dùng gần nhất nằm cuối (O37).
pub(super) struct ShapeCache<G> {
    items: Vec<(Vec<Seg>, bool, G)>,
}

impl<G> Default for ShapeCache<G> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<G: Clone> ShapeCache<G> {
    const MAX: usize = 12;

    pub(super) fn get_or(&mut self, segs: &[Seg], fill: bool, make: impl FnOnce() -> Result<G>) -> Result<G> {
        if let Some(i) = self.items.iter().position(|(s, f, _)| *f == fill && s == segs) {
            let item = self.items.remove(i);
            let g = item.2.clone();
            self.items.push(item);
            return Ok(g);
        }
        let g = make()?;
        if self.items.len() >= Self::MAX {
            self.items.remove(0);
        }
        self.items.push((segs.to_vec(), fill, g.clone()));
        Ok(g)
    }
}

/// `c` với màu nhấn thay cho màu xanh của NotchNeik, nếu có (D157).
pub(super) fn accented(c: Color, accent: Option<Color>) -> Color {
    match accent {
        Some(a) => notchneik_core::rusty_skin::with_accent(c, a),
        None => c,
    }
}
