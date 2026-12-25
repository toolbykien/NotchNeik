//! Đích vẽ (render target) phần mềm DIB và GPU DirectComposition.

use super::*;

// ---------------------------------------------------------------- targets

/// Direct2D (phần mềm) vẽ vào DIB 32-bit premultiplied từ trên xuống, được
/// đẩy lên cửa sổ layered bằng `UpdateLayeredWindowIndirect`.
pub(super) struct SoftTarget {
    pub(super) rt: ID2D1DCRenderTarget,
    pub(super) mem_dc: HDC,
    pub(super) dib: HBITMAP,
    pub(super) old_bmp: HGDIOBJ,
    pub(super) bits: *mut u8,
    pub(super) cap_w: i32,
    pub(super) cap_h: i32,
    /// Vị trí và kích thước lần cuối gán cho cửa sổ: (x, y, w, h).
    pub(super) shown: Option<(i32, i32, i32, i32)>,
}

impl Drop for SoftTarget {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_bmp);
            let _ = DeleteObject(self.dib);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

impl SoftTarget {
    pub(super) fn new(d2d: &ID2D1Factory) -> Result<Self> {
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: PREMUL_BGRA,
                dpiX: 0.0,
                dpiY: 0.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let mem_dc = CreateCompatibleDC(None);
            let mut t = SoftTarget {
                rt,
                mem_dc,
                dib: HBITMAP::default(),
                old_bmp: HGDIOBJ::default(),
                bits: std::ptr::null_mut(),
                cap_w: 0,
                cap_h: 0,
                shown: None,
            };
            t.ensure_capacity(512, 128)?;
            Ok(t)
        }
    }

    /// Đảm bảo DIB đủ chỗ chứa khung hình `w`×`h` pixel.
    pub(super) fn ensure_capacity(&mut self, w: i32, h: i32) -> Result<()> {
        if w <= self.cap_w && h <= self.cap_h && !self.bits.is_null() {
            return Ok(());
        }
        let (nw, nh) = dib_capacity(w.max(self.cap_w), h.max(self.cap_h));
        self.alloc(nw, nh)
    }

    /// DIB vừa khít cho khung hình `w`×`h` (làm tròn lên bội 64): vừa tăng
    /// vừa thu nhỏ lại, để cửa sổ lập lịch không giữ lại bộ nhớ khi đóng (D62).
    pub(super) fn fit_capacity(&mut self, w: i32, h: i32) -> Result<()> {
        let (nw, nh) = dib_capacity(w, h);
        if (nw, nh) == (self.cap_w, self.cap_h) && !self.bits.is_null() {
            return Ok(());
        }
        self.alloc(nw, nh)
    }

    /// Một DIB mới kích thước `nw`×`nh` thay cho cái hiện tại.
    pub(super) fn alloc(&mut self, nw: i32, nh: i32) -> Result<()> {
        unsafe {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: nw,
                    biHeight: -nh, // từ trên xuống
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(self.mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let prev = SelectObject(self.mem_dc, dib);
            if self.dib.is_invalid() {
                self.old_bmp = prev;
            } else {
                let _ = DeleteObject(self.dib);
            }
            self.dib = dib;
            self.bits = bits as *mut u8;
            self.cap_w = nw;
            self.cap_h = nh;
            // DIB mới được điền 0 (trong suốt); cửa sổ phải nhận toàn bộ nội dung.
            self.shown = None;
        }
        Ok(())
    }

    pub(super) unsafe fn begin(&mut self, w: i32, h: i32, dpi: f32) -> Result<()> {
        let rc = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        self.rt.BindDC(self.mem_dc, &rc)?;
        self.rt.SetDpi(dpi, dpi);
        self.rt.BeginDraw();
        Ok(())
    }

    /// Đẩy DIB lên cửa sổ tại (`x`, `y`), kích thước `w`×`h`. Với `dirty`,
    /// chỉ vùng chữ nhật đó được sao chép (trừ khi cửa sổ đã di chuyển hoặc đổi cỡ).
    pub(super) unsafe fn push(&mut self, hwnd: HWND, x: i32, y: i32, w: i32, h: i32, dirty: Option<RECT>) -> Result<()> {
        let same = self.shown == Some((x, y, w, h));
        let dirty = dirty.filter(|_| same).map(|d| RECT {
            left: d.left.clamp(0, w),
            top: d.top.clamp(0, h),
            right: d.right.clamp(0, w),
            bottom: d.bottom.clamp(0, h),
        });
        if dirty.is_some_and(|d| d.right <= d.left || d.bottom <= d.top) {
            return Ok(());
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (dst, size, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: &dst,
            psize: &size,
            hdcSrc: self.mem_dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: dirty.as_ref().map_or(std::ptr::null(), |d| d as *const RECT),
        };
        if UpdateLayeredWindowIndirect(hwnd, &info).as_bool() {
            self.shown = Some((x, y, w, h));
            Ok(())
        } else {
            self.shown = None;
            Err(windows::core::Error::from_win32())
        }
    }

    /// Cấp cho `hwnd` (một cửa sổ layered khác) bitmap `w`×`h` trong suốt hoàn toàn
    /// tại (`x`, `y`): dùng để đặt vị trí và kích thước mà không tự hiển thị gì.
    /// Xóa DIB trong quá trình này; nội dung cửa sổ island giữ nguyên và lần đẩy
    /// kế tiếp sẽ vẽ lại phần nó sao chép.
    pub(super) unsafe fn push_clear(&mut self, hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> Result<()> {
        self.ensure_capacity(w, h)?;
        for row in 0..h {
            std::ptr::write_bytes(self.bits.add((row * self.cap_w * 4) as usize), 0, (w * 4) as usize);
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (dst, size, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: &dst,
            psize: &size,
            hdcSrc: self.mem_dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: std::ptr::null(),
        };
        if UpdateLayeredWindowIndirect(hwnd, &info).as_bool() {
            Ok(())
        } else {
            Err(windows::core::Error::from_win32())
        }
    }
}

/// Direct2D trên thiết bị Direct3D 11, vẽ vào swap chain mô hình flip
/// mà DirectComposition hiển thị trên cửa sổ island.
pub(super) struct GpuTarget {
    // Thứ tự khai báo cũng là thứ tự giải phóng: đích composition hủy trước,
    // để cửa sổ quay về bitmap riêng trước khi thiết bị bị giải phóng.
    pub(super) _target: IDCompositionTarget,
    pub(super) _visual: IDCompositionVisual,
    pub(super) _dcomp: IDCompositionDevice,
    /// Bitmap gắn với back buffer và DPI của nó (O14).
    pub(super) target_bmp: Option<(ID2D1Bitmap1, f32)>,
    pub(super) dc: ID2D1DeviceContext,
    pub(super) swap: IDXGISwapChain1,
    pub(super) ctx: ID3D11DeviceContext,
    pub(super) d3d: ID3D11Device,
    pub(super) w: i32,
    pub(super) h: i32,
    pub(super) warp: bool,
    /// Adapter là trình rasterizer phần mềm của Microsoft (WARP, hoặc Basic
    /// Render Driver mà máy không có driver GPU báo là "phần cứng").
    pub(super) soft_adapter: bool,
    /// Tên adapter, dùng để ghi log.
    pub(super) adapter: String,
}

/// Mã vendor PCI của Microsoft và mã thiết bị Basic Render Driver: một adapter
/// "phần cứng" thực chất là WARP (máy ảo và CI runner không có GPU).
const MICROSOFT_VENDOR: u32 = 0x1414;
const BASIC_RENDER_DEVICE: u32 = 0x8C;

/// Thiết bị Direct3D 11 mà Direct2D vẽ được: ưu tiên GPU, nếu không thì dùng WARP.
pub(super) unsafe fn create_d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext, bool)> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
        D3D_FEATURE_LEVEL_9_3,
        D3D_FEATURE_LEVEL_9_2,
        D3D_FEATURE_LEVEL_9_1,
    ];
    let mut last = None;
    for (driver, warp) in [(D3D_DRIVER_TYPE_HARDWARE, false), (D3D_DRIVER_TYPE_WARP, true)] {
        // Runtime không hỗ trợ 11.1 sẽ từ chối cả danh sách: thử lại không có 11.1.
        for lv in [&levels[..], &levels[1..]] {
            let (mut dev, mut ctx) = (None, None);
            match D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(lv),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            ) {
                Ok(()) => {
                    if let (Some(d), Some(c)) = (dev, ctx) {
                        return Ok((d, c, warp));
                    }
                }
                Err(e) => last = Some(e),
            }
        }
    }
    Err(last.unwrap_or_else(|| E_NOTIMPL.into()))
}

/// `DCompositionCreateDevice`, tra cứu lúc chạy từ System32 (có thể thiếu
/// hoặc chỉ là stub trên một số hệ thống, và tuyệt đối không nạp từ thư mục app).
pub(super) unsafe fn dcomp_create_device(dxgi: &IDXGIDevice) -> Result<IDCompositionDevice> {
    type Create = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    let lib = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let Some(f) = GetProcAddress(lib, windows::core::s!("DCompositionCreateDevice")) else {
        return Err(E_NOTIMPL.into());
    };
    let create: Create = std::mem::transmute(f);
    let mut out = std::ptr::null_mut();
    create(dxgi.as_raw(), &IDCompositionDevice::IID, &mut out).ok()?;
    if out.is_null() {
        return Err(E_NOTIMPL.into());
    }
    Ok(IDCompositionDevice::from_raw(out))
}

/// Thiết bị D3D11 được tạo trên luồng khác (O30). Thiết bị là free-threaded;
/// immediate context chỉ được bàn giao, không bao giờ dùng chung.
pub(super) struct MadeDevice(pub(super) ID3D11Device, pub(super) ID3D11DeviceContext, pub(super) bool);
unsafe impl Send for MadeDevice {}

impl GpuTarget {
    /// Phần còn lại của trình kết xuất GPU trên thiết bị từ [`create_d3d_device`]:
    /// các tài nguyên thuộc về luồng này (Direct2D, swap chain, DirectComposition).
    pub(super) unsafe fn new(d2d: &ID2D1Factory1, hwnd: HWND, w: i32, h: i32, dev: MadeDevice) -> Result<Self> {
        let MadeDevice(d3d, ctx, warp) = dev;
        let dxgi: IDXGIDevice = d3d.cast()?;
        let dc = d2d.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let dxgi_adapter = dxgi.GetAdapter()?;
        let (soft_adapter, adapter) = match dxgi_adapter.GetDesc() {
            Ok(d) => {
                let name = String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string();
                (warp || (d.VendorId == MICROSOFT_VENDOR && d.DeviceId == BASIC_RENDER_DEVICE), name)
            }
            Err(_) => (warp, String::new()),
        };
        let factory: IDXGIFactory2 = dxgi_adapter.GetParent()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w as u32,
            Height: h as u32,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            // Ba buffer: vẽ khung hình tiếp theo không phải chờ DWM nhả buffer cũ.
            BufferCount: 3,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap = factory.CreateSwapChainForComposition(&d3d, &desc, None)?;
        let dcomp = dcomp_create_device(&dxgi)?;
        let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
        let visual = dcomp.CreateVisual()?;
        visual.SetContent(&swap)?;
        target.SetRoot(&visual)?;
        dcomp.Commit()?;
        Ok(Self {
            _target: target,
            _visual: visual,
            _dcomp: dcomp,
            target_bmp: None,
            dc,
            swap,
            ctx,
            d3d,
            w,
            h,
            warp,
            soft_adapter,
            adapter,
        })
    }

    pub(super) unsafe fn resize(&mut self, w: i32, h: i32) -> Result<()> {
        self.dc.SetTarget(None::<&ID2D1Image>);
        self.target_bmp = None;
        self.swap
            .ResizeBuffers(3, w as u32, h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
        self.w = w;
        self.h = h;
        Ok(())
    }

    /// Trỏ device context vào back buffer của swap chain. Bitmap của buffer 0
    /// chỉ tạo một lần cho mỗi kích thước và DPI (O14): với mô hình flip,
    /// D3D11 tự đổi tên buffer 0 sang back buffer kế tiếp sau mỗi lần present.
    pub(super) unsafe fn begin(&mut self, dpi: f32) -> Result<()> {
        let bmp = match &self.target_bmp {
            Some((bmp, d)) if *d == dpi => bmp.clone(),
            _ => {
                self.target_bmp = None;
                let surface: IDXGISurface = self.swap.GetBuffer(0)?;
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: PREMUL_BGRA,
                    dpiX: dpi,
                    dpiY: dpi,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: ManuallyDrop::new(None),
                };
                let bmp = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
                self.target_bmp = Some((bmp.clone(), dpi));
                bmp
            }
        };
        self.dc.SetTarget(&bmp);
        self.dc.SetDpi(dpi, dpi);
        self.dc.BeginDraw();
        Ok(())
    }

    /// Gỡ đích vẽ giữa các khung hình (bước kính cũng trỏ cùng context vào
    /// bitmap riêng của nó); bitmap được giữ lại cho khung hình sau.
    pub(super) unsafe fn end(&mut self) {
        self.dc.SetTarget(None::<&ID2D1Image>);
    }
}
