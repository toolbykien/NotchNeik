//! Software DIB and GPU DirectComposition render targets.

use super::*;

// ---------------------------------------------------------------- targets

/// Direct2D (software) into a top-down 32-bit premultiplied DIB that is
/// pushed to the layered window with `UpdateLayeredWindowIndirect`.
pub(super) struct SoftTarget {
    pub(super) rt: ID2D1DCRenderTarget,
    pub(super) mem_dc: HDC,
    pub(super) dib: HBITMAP,
    pub(super) old_bmp: HGDIOBJ,
    pub(super) bits: *mut u8,
    pub(super) cap_w: i32,
    pub(super) cap_h: i32,
    /// Position and size last given to the window: (x, y, w, h).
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

    /// Make sure the DIB can hold a `w`×`h` pixel frame.
    pub(super) fn ensure_capacity(&mut self, w: i32, h: i32) -> Result<()> {
        if w <= self.cap_w && h <= self.cap_h && !self.bits.is_null() {
            return Ok(());
        }
        let (nw, nh) = dib_capacity(w.max(self.cap_w), h.max(self.cap_h));
        self.alloc(nw, nh)
    }

    /// El DIB justo para un frame de `w`×`h` (redondeado a 64): crece y
    /// también encoge, para que la ventana del planificador no deje memoria
    /// atrás al cerrarse (D62).
    pub(super) fn fit_capacity(&mut self, w: i32, h: i32) -> Result<()> {
        let (nw, nh) = dib_capacity(w, h);
        if (nw, nh) == (self.cap_w, self.cap_h) && !self.bits.is_null() {
            return Ok(());
        }
        self.alloc(nw, nh)
    }

    /// Un DIB nuevo de `nw`×`nh` en lugar del de ahora.
    pub(super) fn alloc(&mut self, nw: i32, nh: i32) -> Result<()> {
        unsafe {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: nw,
                    biHeight: -nh, // top-down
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
            // A fresh DIB is zeroed (transparent); the window must get all of it.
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

    /// Push the DIB to the window at (`x`, `y`), size `w`×`h`. With `dirty`,
    /// only that rectangle is copied (unless the window moved or resized).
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

    /// Give `hwnd`, another layered window, a fully transparent `w`×`h`
    /// bitmap at (`x`, `y`): it places and sizes that window and shows
    /// nothing of its own. Clears the DIB on the way; what the island's
    /// window shows stays, and its next push redraws what it copies.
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

/// Direct2D on a Direct3D 11 device, drawing into a flip-model swap chain
/// that DirectComposition shows on the island window.
pub(super) struct GpuTarget {
    // Declaration order is drop order: the composition target goes first, so
    // the window falls back to its own bitmap before the device goes away.
    pub(super) _target: IDCompositionTarget,
    pub(super) _visual: IDCompositionVisual,
    pub(super) _dcomp: IDCompositionDevice,
    /// The bitmap over the back buffer and its DPI (O14).
    pub(super) target_bmp: Option<(ID2D1Bitmap1, f32)>,
    pub(super) dc: ID2D1DeviceContext,
    pub(super) swap: IDXGISwapChain1,
    pub(super) ctx: ID3D11DeviceContext,
    pub(super) d3d: ID3D11Device,
    pub(super) w: i32,
    pub(super) h: i32,
    pub(super) warp: bool,
    /// The adapter is Microsoft's software rasterizer (WARP, or the Basic
    /// Render Driver a machine without a GPU driver offers as "hardware").
    pub(super) soft_adapter: bool,
    /// The adapter's name, for the log.
    pub(super) adapter: String,
}

/// Microsoft's PCI vendor id and the Basic Render Driver's device id: a
/// "hardware" adapter that is really WARP (VMs and CI runners without a GPU).
const MICROSOFT_VENDOR: u32 = 0x1414;
const BASIC_RENDER_DEVICE: u32 = 0x8C;

/// A Direct3D 11 device that Direct2D can draw with: the GPU, else WARP.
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
        // Runtimes that don't know 11.1 reject the whole list: retry without it.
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

/// `DCompositionCreateDevice`, looked up at run time from System32 (it is
/// missing or a stub on some systems, and must never load from the app folder).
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

/// A D3D11 device made on another thread (O30). The device is free-threaded;
/// the immediate context is only handed over, never shared.
pub(super) struct MadeDevice(pub(super) ID3D11Device, pub(super) ID3D11DeviceContext, pub(super) bool);
unsafe impl Send for MadeDevice {}

impl GpuTarget {
    /// The rest of the GPU renderer over a device from [`create_d3d_device`]:
    /// what belongs to this thread (Direct2D, the swap chain, DirectComposition).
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
            // Three: drawing the next frame never waits for DWM to let go of one.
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

    /// Point the device context at the swap chain's back buffer. The bitmap
    /// over buffer 0 is made once per size and DPI (O14): with the flip
    /// model, D3D11 renames buffer 0 to the next back buffer on each present.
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

    /// The target is unset between frames (the glass pass points the same
    /// context at its own bitmaps); the bitmap stays for the next frame.
    pub(super) unsafe fn end(&mut self) {
        self.dc.SetTarget(None::<&ID2D1Image>);
    }
}
