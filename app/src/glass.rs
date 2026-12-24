//! Trình kết xuất kính (chỉ GPU): các kiểu Kính mờ và Kính lỏng cho
//! phần thân của notch (D113).
//!
//! Bản sao màn hình (`services::backdrop`) được tải lên một texture và làm mờ
//! hai lần bằng bộ làm mờ Gaussian của Direct2D (một lớp nhẹ và một lớp mạnh,
//! trộn với nhau theo độ dày của kính; kiểu Kính mờ dùng cả hai ở mức mạnh hơn).
//! Trước mỗi khung hình, shader tại `res/glass.hlsl` vẽ phần kính, ánh sáng viền
//! và bóng đổ vào một texture có kích thước bằng cửa sổ; khung hình vẽ texture
//! đó tại vị trí thân đen cổ điển, còn các trang vẽ đè lên như bình thường.
//!
//! Shader được biên dịch lần đầu bằng `d3dcompiler_47.dll` từ System32
//! (giống cách `gfx.rs` nạp `dcomp.dll`). Mọi lỗi ở đây sẽ đưa notch về kiểu
//! Kính khói, không bao giờ để trống.
//!
//! Ngoài phạm vi file này: kính sáng và việc chuyển đổi giữa sáng và tối theo
//! nền phía sau (NotchNeik luôn dùng kính tối với chữ trắng).

use notchneik_core::geom::{Color, Rect};
use notchneik_core::glass_prefs::BlurQuality;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::core::{s, w, Interface, Result, HRESULT, PCSTR};
use windows::Win32::Foundation::{FreeLibrary, E_FAIL, E_NOTIMPL, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

const SHADER: &str = include_str!("../res/glass.hlsl");

/// Mọi thứ lớp kính cần cho một khung hình. Độ dài tính theo DIP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassParams {
    /// Phần thân notch và đường viền của nó (như `gfx::notch_segments`).
    pub body: Rect,
    pub radius: f32,
    pub shoulder: f32,
    /// Độ rộng dải viền và mức độ hướng vào trong của cạnh sắc
    /// (`notchneik_core::glass`).
    pub bevel: f32,
    pub mag: f32,
    /// 0 = mờ nhẹ (kính mỏng) .. 1 = mờ mạnh (kính dày).
    pub frost_mix: f32,
    /// Hai độ mờ (DIP độ lệch chuẩn).
    pub frost: (f32, f32),
    /// Độ nhuộm về phía màu đen.
    pub tint: f32,
    /// Khi chưa có bản sao màn hình: nền khói và độ mờ đục của nó.
    pub ground: Color,
    /// Độ sáng cạnh viền, ánh sáng hắt bên trong và hướng nguồn sáng.
    pub rim: f32,
    pub glow: f32,
    pub light_dir: (f32, f32),
    pub shadow_alpha: f32,
    pub shadow_reach: f32,
    pub shadow_drop: f32,
    pub saturation: f32,
    pub dispersion: f32,
    /// Cường độ thấu kính (0 ở kiểu kính mờ) và độ sắc nét sát viền.
    pub lens: f32,
    pub rim_sharp: f32,
    /// Lấy mẫu bản sao màn hình (false = dùng nền khói dù có bản sao).
    pub use_copy: bool,
    /// Vẽ các pixel dò tìm được kiểm tra trong bản sao.
    pub probe: bool,
    /// Vị trí góc của bản sao, tính theo pixel của cửa sổ này (được chụp
    /// trước lần di chuyển hoặc đổi kích thước gần nhất của cửa sổ).
    pub copy_origin: (f32, f32),
    /// Pixel đầu tiên của đầu dò ở hàng `probe_y` của cửa sổ (bản sao
    /// được kiểm tra tại cùng vị trí).
    pub probe_x: i32,
    pub probe_y: i32,
    /// 0 = kính tối .. 1 = kính sáng (D133), và độ nhuộm về phía trắng của kính sáng.
    pub light_mix: f32,
    pub tint_light: f32,
    /// Chất lượng làm mờ áp dụng cho bản sao.
    pub blur_quality: BlurQuality,
}

/// Đầu dò: bốn pixel ở hàng trên cùng có màu của pixel đầu tiên,
/// dịch chuyển theo các bước này (r, g, b, đơn vị 8-bit). Vô hình, và
/// quá chính xác để có thể trùng ngẫu nhiên với nội dung bên dưới notch.
pub const PROBE_STEPS: [[i16; 3]; 4] = [[0, 0, 0], [2, -1, 1], [-1, 2, -1], [1, 1, -2]];

/// Vị trí bắt đầu của đầu dò trên hàng trên cùng của cửa sổ (pixel).
pub fn probe_x(body: Rect, scale: f32) -> i32 {
    ((body.x + body.w / 2.0) * scale).floor() as i32 - 2
}

/// Hàng pixel của đầu dò: hàng 0 khi dính cạnh trên, hoặc giữa thân viên thuốc nổi.
pub fn probe_y(body: Rect, scale: f32) -> i32 {
    if body.y <= 0.0 {
        0
    } else {
        ((body.y + body.h * 0.5) * scale).floor() as i32
    }
}

/// Kiểm tra xem bản sao màn hình (BGRA, rộng `w`) có lộ đầu dò tại `x` không:
/// tức là Windows đã đưa cả notch vào bản sao của chính nó.
pub fn probe_in(px: &[u8], w: i32, x: i32) -> bool {
    if x < 0 || x + 4 > w {
        return false;
    }
    let rgb = |i: usize| {
        px.get((x as usize + i) * 4..(x as usize + i) * 4 + 3)
            .map(|p| [p[2] as i16, p[1] as i16, p[0] as i16])
    };
    let Some(base) = rgb(0) else { return false };
    // Gần màu đen hoặc màu trắng thì mức dịch chuyển bị cắt: không đọc ở đó.
    if base.iter().any(|&v| !(3..=252).contains(&v)) {
        return false;
    }
    (1..4).all(|i| rgb(i).is_some_and(|c| (0..3).all(|k| c[k] - base[k] == PROBE_STEPS[i][k])))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Consts {
    body: [f32; 4],
    shape: [f32; 4],
    lens: [f32; 4],
    tint: [f32; 4],
    light: [f32; 4],
    shadow: [f32; 4],
    copy: [f32; 4],
    probe: [f32; 4],
    origin: [f32; 4],
    lite: [f32; 4],
}

type D3DCompileFn = unsafe extern "system" fn(
    *const c_void,
    usize,
    PCSTR,
    *const c_void,
    *const c_void,
    PCSTR,
    PCSTR,
    u32,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HRESULT;

/// Hai shader (đỉnh và pixel) đã biên dịch (O6, D121): một lần mỗi tiến trình
/// và lưu giữa các lần chạy tại `<cache>\glass-<hash>.cso`; nhờ vậy
/// `d3dcompiler_47.dll` chỉ được nạp lần đầu và khi `glass.hlsl` thay đổi,
/// rồi giải phóng ngay sau đó. Trước đây nó được biên dịch trên luồng UI mỗi
/// lần tạo thiết bị và DLL (4,5 MB) bị giữ lại trong bộ nhớ.
fn shader_code() -> Result<(Vec<u8>, Vec<u8>)> {
    static CODE: std::sync::Mutex<Option<(Vec<u8>, Vec<u8>)>> = std::sync::Mutex::new(None);
    let mut kept = CODE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(c) = kept.as_ref() {
        return Ok(c.clone());
    }
    let dir = crate::paths::cache_dir();
    let name = format!("glass-{:016x}.cso", shader_key(SHADER));
    let path = dir.join(&name);
    let code = match std::fs::read(&path).ok().and_then(|b| unpack_code(&b)) {
        Some(c) => c,
        None => {
            let c = unsafe { compile_both()? };
            // Các tệp cache của phiên bản shader khác thì xóa bớt.
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for e in entries.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.starts_with("glass-") && n.ends_with(".cso") && n != name {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = std::fs::write(&path, pack_code(&c.0, &c.1)) {
                crate::pwarn!("glass: compiled shader not cached ({e})");
            }
            c
        }
    };
    *kept = Some(code.clone());
    Ok(code)
}

/// Dấu vân tay của mã nguồn shader (FNV-1a 64-bit) dùng làm tên tệp cache:
/// HLSL khác sẽ tạo tệp khác.
fn shader_key(src: &str) -> u64 {
    src.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// `[độ dài shader đỉnh: u32 LE][đỉnh][pixel]`.
fn pack_code(vs: &[u8], ps: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + vs.len() + ps.len());
    out.extend_from_slice(&(vs.len() as u32).to_le_bytes());
    out.extend_from_slice(vs);
    out.extend_from_slice(ps);
    out
}

fn unpack_code(b: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let vs = b.get(4..4 + n)?;
    let ps = b.get(4 + n..)?;
    (!vs.is_empty() && !ps.is_empty() && is_dxbc(vs) && is_dxbc(ps)).then(|| (vs.to_vec(), ps.to_vec()))
}

/// Bytecode D3D luôn bắt đầu bằng "DXBC"; tệp thử nghiệm hoặc bị hỏng thì không.
fn is_dxbc(code: &[u8]) -> bool {
    code.starts_with(b"DXBC")
}

/// Biên dịch cả hai shader bằng trình biên dịch của System32 rồi giải phóng nó.
unsafe fn compile_both() -> Result<(Vec<u8>, Vec<u8>)> {
    let lib = LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let out = match GetProcAddress(lib, s!("D3DCompile")) {
        Some(f) => {
            let f: D3DCompileFn = std::mem::transmute(f);
            compile(f, s!("vs_main"), s!("vs_4_0")).and_then(|vs| Ok((vs, compile(f, s!("ps_main"), s!("ps_4_0"))?)))
        }
        None => Err(E_NOTIMPL.into()),
    };
    let _ = FreeLibrary(lib);
    out
}

/// Biên dịch `entry` của shader cho `target` bằng `D3DCompile`.
unsafe fn compile(f: D3DCompileFn, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    // D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3
    let flags = (1 << 11) | (1 << 15);
    let (mut code, mut errors) = (std::ptr::null_mut(), std::ptr::null_mut());
    let hr = f(
        SHADER.as_ptr() as *const c_void,
        SHADER.len(),
        s!("glass.hlsl"),
        std::ptr::null(),
        std::ptr::null(),
        entry,
        target,
        flags,
        0,
        &mut code,
        &mut errors,
    );
    if !errors.is_null() {
        let e = ID3DBlob::from_raw(errors);
        let msg = std::slice::from_raw_parts(e.GetBufferPointer() as *const u8, e.GetBufferSize());
        let msg = String::from_utf8_lossy(msg);
        if hr.is_err() {
            crate::pwarn!("glass: shader didn't compile: {}", msg.trim());
        }
    }
    hr.ok()?;
    if code.is_null() {
        return Err(E_FAIL.into());
    }
    let blob = ID3DBlob::from_raw(code);
    Ok(std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec())
}

/// Một texture mà shader đọc, và phần tương ứng mà Direct2D nhìn thấy từ nó.
struct Tex {
    tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    bmp: ID2D1Bitmap1,
}

unsafe fn texture(d3d: &ID3D11Device, dc: &ID2D1DeviceContext, w: i32, h: i32, target: bool, dpi: f32) -> Result<Tex> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w as u32,
        Height: h as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | if target { D3D11_BIND_RENDER_TARGET.0 } else { 0 }) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    d3d.CreateTexture2D(&desc, None, Some(&mut tex))?;
    let tex = tex.ok_or(windows::core::Error::from(E_FAIL))?;
    let mut srv = None;
    d3d.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
    let srv = srv.ok_or(windows::core::Error::from(E_FAIL))?;
    let surface: IDXGISurface = tex.cast()?;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: if target {
            D2D1_BITMAP_OPTIONS_TARGET
        } else {
            D2D1_BITMAP_OPTIONS_NONE
        },
        colorContext: ManuallyDrop::new(None),
    };
    let bmp = dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
    Ok(Tex { tex, srv, bmp })
}

/// Bản sao màn hình và hai lớp làm mờ của nó.
struct Copy {
    sharp: Tex,
    lo: Tex,
    hi: Tex,
    w: i32,
    h: i32,
    /// Tỷ lệ (px mỗi DIP), các độ mờ và chất lượng đã dùng để làm mờ.
    frosted: Option<Frosted>,
}

type Frosted = (f32, (f32, f32), BlurQuality);

/// Làm mờ bản sao của `c` vào hai lớp mờ nhẹ và mờ mạnh của nó.
unsafe fn blur_into(
    blur: &ID2D1Effect,
    dc: &ID2D1DeviceContext,
    c: &Copy,
    scale: f32,
    sigmas: (f32, f32),
    quality: BlurQuality,
) -> Result<()> {
    let opt = match quality {
        BlurQuality::Fast => D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED,
        BlurQuality::Balanced => D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
        BlurQuality::Best => D2D1_GAUSSIANBLUR_OPTIMIZATION_QUALITY,
    };
    blur.SetValue(
        D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32,
        D2D1_PROPERTY_TYPE_ENUM,
        &(opt.0 as u32).to_le_bytes(),
    )?;
    blur.SetInput(0, &c.sharp.bmp, true);
    let output = blur.GetOutput()?;
    let mut r = Ok(());
    for (target, sigma) in [(&c.lo.bmp, sigmas.0), (&c.hi.bmp, sigmas.1)] {
        r = blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &(sigma * scale).to_le_bytes(),
        );
        if r.is_err() {
            break;
        }
        dc.SetTarget(target);
        dc.SetDpi(96.0, 96.0);
        dc.BeginDraw();
        dc.DrawImage(&output, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_COPY);
        r = dc.EndDraw(None, None);
        dc.SetTarget(None::<&ID2D1Image>);
        if r.is_err() {
            break;
        }
    }
    blur.SetInput(0, None::<&ID2D1Image>, true);
    r
}

/// Texture đích nơi vẽ lớp kính lên.
struct Out {
    rtv: ID3D11RenderTargetView,
    tex: Tex,
    w: i32,
    h: i32,
    dpi: f32,
}

pub struct GlassPass {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blur: ID2D1Effect,
    copy: Option<Copy>,
    out: Option<Out>,
    /// Tăng mỗi khi bản sao hoặc lớp làm mờ của nó thay đổi.
    rev: u64,
    /// Đầu vào đã dùng để vẽ đầu ra lần gần nhất: nếu giống hệt, texture
    /// đã có sẵn lớp kính đó và lượt vẽ này được bỏ qua (O14).
    drawn: Option<Drawn>,
}

/// Dữ liệu đã dùng để vẽ đầu ra: tham số, vùng (px) và phiên bản bản sao.
type Drawn = (GlassParams, (i32, i32, i32, i32), u64);

/// Quyết định các pixel của đầu ra kính có giữ nguyên không (O14).
fn same_glass(last: Option<&Drawn>, p: &GlassParams, area: (i32, i32, i32, i32), rev: u64) -> bool {
    last.is_some_and(|(lp, la, lr)| lp == p && *la == area && *lr == rev)
}

impl GlassPass {
    pub unsafe fn new(d3d: &ID3D11Device, dc: &ID2D1DeviceContext) -> Result<Self> {
        if d3d.GetFeatureLevel().0 < D3D_FEATURE_LEVEL_10_0.0 {
            return Err(E_NOTIMPL.into());
        }
        let (vs_code, ps_code) = shader_code()?;
        let mut vs = None;
        d3d.CreateVertexShader(&vs_code, None, Some(&mut vs))?;
        let mut ps = None;
        d3d.CreatePixelShader(&ps_code, None, Some(&mut ps))?;
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<Consts>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut cb = None;
        d3d.CreateBuffer(&desc, None, Some(&mut cb))?;
        let sdesc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
        };
        let mut sampler = None;
        d3d.CreateSamplerState(&sdesc, Some(&mut sampler))?;
        let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes(),
        )?;
        let none = || windows::core::Error::from(E_FAIL);
        Ok(Self {
            vs: vs.ok_or_else(none)?,
            ps: ps.ok_or_else(none)?,
            cb: cb.ok_or_else(none)?,
            sampler: sampler.ok_or_else(none)?,
            blur,
            copy: None,
            out: None,
            rev: 0,
            drawn: None,
        })
    }

    pub fn has_copy(&self) -> bool {
        self.copy.is_some()
    }

    pub fn clear_copy(&mut self) {
        self.copy = None;
        self.rev += 1;
    }

    /// Tải lên một bản sao màn hình (BGRA, `w`×`h`, hình chữ nhật của cửa sổ)
    /// và làm mờ theo tỷ lệ `scale` pixel mỗi DIP với `sigmas`.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn set_copy(
        &mut self,
        d3d: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        dc: &ID2D1DeviceContext,
        px: &[u8],
        w: i32,
        h: i32,
        scale: f32,
        sigmas: (f32, f32),
        quality: BlurQuality,
    ) -> Result<()> {
        if w <= 0 || h <= 0 || px.len() < (w * h * 4) as usize {
            return Err(E_FAIL.into());
        }
        if !self.copy.as_ref().is_some_and(|c| c.w == w && c.h == h) {
            self.copy = None;
            let sharp = texture(d3d, dc, w, h, false, 96.0)?;
            let lo = texture(d3d, dc, w, h, true, 96.0)?;
            let hi = texture(d3d, dc, w, h, true, 96.0)?;
            self.copy = Some(Copy {
                sharp,
                lo,
                hi,
                w,
                h,
                frosted: None,
            });
        }
        let Some(c) = self.copy.as_mut() else { return Err(E_FAIL.into()) };
        ctx.UpdateSubresource(&c.sharp.tex, 0, None, px.as_ptr() as *const c_void, (w * 4) as u32, 0);
        c.frosted = None;
        self.rev += 1;
        self.frost(dc, scale, sigmas, quality)
    }

    /// Làm mờ bản sao thành hai lớp mờ (chạy lại nếu tỷ lệ, độ mờ hoặc
    /// chất lượng thay đổi so với lần trước).
    unsafe fn frost(&mut self, dc: &ID2D1DeviceContext, scale: f32, sigmas: (f32, f32), quality: BlurQuality) -> Result<()> {
        let key = Some((scale, sigmas, quality));
        let r = match self.copy.as_ref() {
            Some(c) if c.frosted != key => blur_into(&self.blur, dc, c, scale, sigmas, quality),
            _ => return Ok(()),
        };
        self.rev += 1;
        match r {
            Ok(()) => {
                if let Some(c) = self.copy.as_mut() {
                    c.frosted = key;
                }
                Ok(())
            }
            Err(e) => {
                self.copy = None;
                Err(e)
            }
        }
    }

    /// Vẽ lớp kính của `p` vào texture đầu ra, trong vùng `area`
    /// (pixel của cửa sổ). Sau đó khung hình vẽ [`GlassPass::output`]
    /// đè lên cùng vùng đó.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn render(
        &mut self,
        d3d: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        dc: &ID2D1DeviceContext,
        surf_w: i32,
        surf_h: i32,
        dpi: f32,
        p: &GlassParams,
        area: RECT,
    ) -> Result<()> {
        let scale = dpi / 96.0;
        if self.copy.is_some() {
            self.frost(dc, scale, p.frost, p.blur_quality)?;
        }
        if !self.out.as_ref().is_some_and(|o| o.w == surf_w && o.h == surf_h && o.dpi == dpi) {
            self.out = None;
            self.drawn = None;
            let tex = texture(d3d, dc, surf_w, surf_h, true, dpi)?;
            let mut rtv = None;
            d3d.CreateRenderTargetView(&tex.tex, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or(windows::core::Error::from(E_FAIL))?;
            self.out = Some(Out {
                rtv,
                tex,
                w: surf_w,
                h: surf_h,
                dpi,
            });
        }
        let Some(out) = self.out.as_ref() else { return Err(E_FAIL.into()) };
        let key = (area.left, area.top, area.right, area.bottom);
        if same_glass(self.drawn.as_ref(), p, key, self.rev) {
            return Ok(());
        }
        self.drawn = None;
        let use_copy = p.use_copy && self.copy.is_some();
        let (cw, ch) = self.copy.as_ref().map_or((1, 1), |c| (c.w, c.h));
        let b = p.body;
        let max_h = if p.shoulder <= 0.0 { b.h / 2.0 } else { b.h };
        let r = p.radius.min(max_h).min(b.w / 2.0).max(0.0);
        let k = Consts {
            body: [b.x * scale, b.y * scale, (b.x + b.w) * scale, (b.y + b.h) * scale],
            shape: [r * scale, p.shoulder.max(0.0) * scale, scale, if use_copy { 1.0 } else { 0.0 }],
            lens: [
                (p.bevel * scale).max(1.0),
                p.mag * scale,
                notchneik_core::glass::RIM_POWER,
                p.frost_mix.clamp(0.0, 1.0),
            ],
            tint: [p.ground.r, p.ground.g, p.ground.b, p.tint],
            light: [p.light_dir.0, p.light_dir.1, p.rim, p.glow],
            shadow: [
                p.shadow_alpha,
                (p.shadow_reach * scale).max(1.0),
                p.shadow_drop * scale,
                if use_copy { 1.0 } else { p.ground.a },
            ],
            copy: [cw as f32, ch as f32, p.saturation, p.dispersion],
            probe: [p.probe_x as f32, if p.probe { 1.0 } else { 0.0 }, p.lens, p.rim_sharp],
            origin: [p.copy_origin.0, p.copy_origin.1, p.probe_y as f32, 0.0],
            lite: [p.light_mix.clamp(0.0, 1.0), p.tint_light, 0.0, 0.0],
        };
        ctx.UpdateSubresource(&self.cb, 0, None, &k as *const Consts as *const c_void, 0, 0);
        let (x0, y0) = (area.left.clamp(0, surf_w), area.top.clamp(0, surf_h));
        let (x1, y1) = (area.right.clamp(x0, surf_w), area.bottom.clamp(y0, surf_h));
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        let vp = D3D11_VIEWPORT {
            TopLeftX: x0 as f32,
            TopLeftY: y0 as f32,
            Width: (x1 - x0) as f32,
            Height: (y1 - y0) as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        ctx.OMSetRenderTargets(Some(&[Some(out.rtv.clone())]), None::<&ID3D11DepthStencilView>);
        ctx.RSSetViewports(Some(&[vp]));
        ctx.RSSetState(None::<&ID3D11RasterizerState>);
        ctx.OMSetBlendState(None::<&ID3D11BlendState>, None, 0xffff_ffff);
        ctx.IASetInputLayout(None::<&ID3D11InputLayout>);
        ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx.VSSetShader(&self.vs, None);
        ctx.PSSetShader(&self.ps, None);
        let views = match self.copy.as_ref() {
            Some(c) if use_copy => [Some(c.sharp.srv.clone()), Some(c.lo.srv.clone()), Some(c.hi.srv.clone())],
            _ => [None, None, None],
        };
        ctx.PSSetShaderResources(0, Some(&views));
        ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
        ctx.Draw(3, 0);
        ctx.PSSetShaderResources(0, Some(&[None, None, None]));
        ctx.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        self.drawn = Some((*p, key, self.rev));
        Ok(())
    }

    /// Đọc từ GPU những gì [`GlassPass::render`] đã vẽ trong `area`
    /// (pixel của cửa sổ): định dạng BGRA premultiplied, để tiếp tục hiển thị
    /// lớp kính bằng phần mềm khi nghỉ dài (O23).
    pub unsafe fn read_output(&self, d3d: &ID3D11Device, ctx: &ID3D11DeviceContext, area: RECT) -> Result<(u32, u32, Vec<u8>)> {
        let Some(out) = self.out.as_ref().filter(|_| self.drawn.is_some()) else {
            return Err(E_FAIL.into());
        };
        let (x0, y0) = (area.left.clamp(0, out.w), area.top.clamp(0, out.h));
        let (x1, y1) = (area.right.clamp(x0, out.w), area.bottom.clamp(y0, out.h));
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        if w == 0 || h == 0 {
            return Err(E_FAIL.into());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut st = None;
        d3d.CreateTexture2D(&desc, None, Some(&mut st))?;
        let st = st.ok_or(windows::core::Error::from(E_FAIL))?;
        let src = D3D11_BOX {
            left: x0 as u32,
            top: y0 as u32,
            front: 0,
            right: x1 as u32,
            bottom: y1 as u32,
            back: 1,
        };
        ctx.CopySubresourceRegion(&st, 0, 0, 0, 0, &out.tex.tex, 0, Some(&src));
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let row = w as usize * 4;
        let mut px = vec![0u8; row * h as usize];
        for y in 0..h as usize {
            let line = (m.pData as *const u8).add(y * m.RowPitch as usize);
            px[y * row..(y + 1) * row].copy_from_slice(std::slice::from_raw_parts(line, row));
        }
        ctx.Unmap(&st, 0);
        Ok((w, h, px))
    }

    /// Kết quả do [`GlassPass::render`] vẽ ra, dùng cho Direct2D (ở DPI của khung hình).
    pub fn output(&self) -> Option<&ID2D1Bitmap1> {
        self.out.as_ref().map(|o| &o.tex.bmp)
    }
}

// ---------------------------------------------------------------- lớp kính đang hoạt động

use crate::events::EventSink;
use crate::gfx::Gfx;
use crate::services::backdrop::{Backdrop, Frame, Status};
use crate::window;
use notchneik_core::glass::{shadow_alpha, thickness, tint_for_contrast, Flip, Tuning, LIGHT_DIR, LIGHT_TINT, LIGHT_WHITE};
use notchneik_core::glass_prefs::{pace_ms, shadow_scaled, GlassMode, GlassPrefs};
use std::sync::Arc;
use windows::Win32::Foundation::HWND;

/// Thời lượng chuyển mờ giữa kính tối và kính sáng (giây).
const FLIP_TIME: f32 = 0.2;

/// Lớp kính của một khung hình và những gì ứng dụng cần làm với nó.
pub struct GlassFrame {
    pub params: GlassParams,
    /// Chữ tối (`light_mix` >= 0.5): khung hình dùng `look::GLASS_LIGHT`.
    /// Đổi ở giữa quá trình chuyển mờ, không đi qua màu xám khó đọc.
    pub dark_ink: bool,
    /// Quá trình chuyển mờ đang diễn ra: cần thêm khung hình khác.
    pub fading: bool,
    /// Thời điểm hết hạn chờ đổi bên, nếu có: cần một khung hình vào lúc đó
    /// (không cần vẽ thêm gì ở giữa).
    pub flip_due: Option<f64>,
}

/// Xác định xem kính có ở phía sáng trong khung hình này không. Ở chế độ Tự động,
/// nó theo nền phía sau khi notch đóng; khi mở thì giữ nguyên phía đang có
/// (đặc tả 5.1). Tối và Sáng không xét gì cả và đặt lại `seeded` về false để
/// chế độ Tự động lấy lại phía ngay lập tức khi quay về.
pub(crate) fn light_side(mode: GlassMode, flip: &mut Flip, seeded: &mut bool, lum: Option<f32>, open: bool, now: f64) -> bool {
    match mode {
        GlassMode::Dark | GlassMode::Light => {
            *seeded = false;
            flip.light = mode == GlassMode::Light;
            flip.light
        }
        GlassMode::Auto => {
            if let (Some(l), false) = (lum, open) {
                if *seeded {
                    flip.update(l, now);
                } else {
                    flip.settle(l);
                    *seeded = true;
                }
            }
            flip.light
        }
    }
}

/// Mức độ pha về phía sáng sau `dt` giây: `FLIP_TIME` từ đầu đến cuối,
/// hoặc nhảy thẳng khi `snap` là true.
pub(crate) fn step_mix(mix: f32, light: bool, dt: f32, snap: bool) -> f32 {
    let target = if light { 1.0 } else { 0.0 };
    if snap {
        return target;
    }
    let step = dt / FLIP_TIME;
    if mix < target {
        (mix + step).min(target)
    } else {
        (mix - step).max(target)
    }
}

/// Windows 10 phiên bản 2004: bản đầu tiên hỗ trợ loại cửa sổ khỏi ảnh chụp
/// màn hình (các bản cũ hơn vẽ cửa sổ thành màu đen, khiến bản sao bị lỗ đen).
pub(crate) const EXCLUDE_FROM_CAPTURE_BUILD: u32 = 19041;

/// Lớp kính khi được chọn: bản sao màn hình, nội dung dưới notch và dữ liệu
/// kính của mỗi khung hình.
pub struct Glass {
    copy: Option<Backdrop>,
    /// Màn hình mà bản sao thuộc về.
    monitor: isize,
    rect: RECT,
    /// Notch đang được loại khỏi ảnh chụp màn hình.
    excluded: bool,
    /// Bản sao mới nhất, dùng để đọc nền dưới notch và tải lại sau khi mất GPU.
    frame: Option<Arc<Frame>>,
    under: Option<notchneik_core::glass::Backdrop>,
    under_px: RECT,
    /// Lý do ngừng sao chép vĩnh viễn (từ lúc đó chuyển sang kính khói, cho tới
    /// khi tắt kính rồi bật lại).
    stopped: Option<String>,
    probe_hits: u32,
    /// Vị trí cửa sổ này vẽ đầu dò (được cập nhật ở mỗi khung hình).
    probe_px: i32,
    probe_py: i32,
    /// Chỉ dùng trong kiểm thử (`NOTCHNEIK_SIMULATE=1` với `NOTCHNEIK_GLASS_CAPTURE=1`):
    /// sau bản sao đầu tiên sẽ dừng luồng, đóng băng bản sao đó và bỏ loại trừ
    /// chụp màn hình để ảnh chụp kiểm thử thấy được notch.
    capture_test: bool,
    frozen: bool,
    /// Thế hệ của bản sao đang nằm trên GPU: mỗi bản sao mới đều được tải lên (D116).
    uploaded: Option<u64>,
    /// Chuyển đổi giữa sáng và tối (D133): phía hiện tại, đã lấy mẫu ban đầu chưa,
    /// tỷ lệ pha chuyển mờ và có bỏ qua chuyển mờ ở khung hình tiếp theo không.
    flip: Flip,
    flip_seeded: bool,
    light_mix: f32,
    snap: bool,
    /// Chế độ và cấu hình kính (`Tuning` gốc) của khung hình trước: nếu thay đổi,
    /// nhảy thẳng không chuyển mờ.
    last_key: Option<(GlassMode, usize)>,
}

impl Glass {
    pub fn new(capture_test: bool) -> Self {
        Self {
            copy: None,
            monitor: 0,
            rect: RECT::default(),
            excluded: false,
            frame: None,
            under: None,
            under_px: RECT::default(),
            stopped: None,
            probe_hits: 0,
            probe_px: 0,
            probe_py: 0,
            capture_test,
            frozen: false,
            uploaded: None,
            flip: Flip::new(false),
            flip_seeded: false,
            light_mix: 0.0,
            snap: true,
            last_key: None,
        }
    }

    /// Nhịp độ chụp bản sao màn hình (O2, D134): tùy độ mượt đã chọn, nhanh hơn
    /// khi mở hoặc đang di chuyển.
    pub fn set_pace(&self, prefs: &GlassPrefs, open: bool, moving: bool) {
        if let Some(c) = &self.copy {
            c.set_pace(pace_ms(prefs.fluency, open || moving, c.refresh_hz()));
        }
    }

    /// Bắt đầu hoặc dừng chụp bản sao màn hình: `on` khi dùng kiểu kính,
    /// notch đang hiển thị và trình kết xuất GPU đang vẽ (kính khói không cần
    /// bản sao). `rect` là tọa độ cửa sổ theo pixel màn hình.
    pub fn sync(&mut self, on: bool, hwnd: HWND, sink: &EventSink, monitor: isize, rect: RECT, gfx: &mut Gfx) {
        if !on {
            self.stop(hwnd, gfx);
            return;
        }
        if self.frozen {
            if monitor == self.monitor && rect == self.rect {
                return;
            }
            // Bản sao đóng băng không còn khớp vị trí này nữa: lấy bản mới.
            self.frozen = false;
            self.drop_frame(gfx);
        }
        if self.copy.is_some() && (monitor != self.monitor || rect != self.rect) {
            if monitor != self.monitor {
                // Màn hình khác: tạo bộ chụp cho màn hình đó.
                self.copy = None;
                self.drop_frame(gfx);
            } else if let Some(c) = &self.copy {
                // Cửa sổ vừa di chuyển hoặc đổi cỡ: tiếp tục hiển thị bản sao cuối
                // tại nơi đã chụp cho tới khi bản mới về.
                c.set_rect(rect);
                self.under = None;
            }
            self.rect = rect;
        }
        if self.copy.is_some() || self.stopped.is_some() {
            return;
        }
        match window::windows_build() {
            Some(b) if b >= EXCLUDE_FROM_CAPTURE_BUILD => {}
            b => {
                let b = b.map_or("unknown".into(), |b| b.to_string());
                self.stop_for(hwnd, gfx, format!("Windows build {b} can't leave a window out of capture"));
                return;
            }
        }
        if !self.excluded {
            if !window::exclude_from_capture(hwnd, true) {
                self.stop_for(hwnd, gfx, "Windows didn't leave the notch out of capture".into());
                return;
            }
            self.excluded = true;
        }
        self.monitor = monitor;
        self.rect = rect;
        pinfo!("glass: screen copy starting");
        self.copy = Some(Backdrop::start(sink.clone(), monitor, rect));
    }

    fn drop_frame(&mut self, gfx: &mut Gfx) {
        self.frame = None;
        self.under = None;
        self.uploaded = None;
        gfx.glass_clear_copy();
    }

    /// Kính vẫn có thể chạy: chưa bị bỏ cuộc (không chụp được, màn hình xoay,
    /// Windows không cho loại notch khỏi ảnh chụp...).
    pub fn can_run(&self) -> bool {
        self.stopped.is_none()
    }

    fn include_in_capture(&mut self, hwnd: HWND) {
        if self.excluded {
            window::exclude_from_capture(hwnd, false);
            self.excluded = false;
        }
    }

    fn stop_for(&mut self, hwnd: HWND, gfx: &mut Gfx, why: String) {
        pinfo!("glass: smoke instead ({why})");
        self.stopped = Some(why);
        self.copy = None;
        self.include_in_capture(hwnd);
        self.drop_frame(gfx);
    }

    /// Thông báo từ luồng sao chép: lấy bản sao mới nhất. Trả về true nếu
    /// notch cần vẽ lại.
    pub fn on_backdrop(&mut self, hwnd: HWND, gfx: &mut Gfx) -> bool {
        let probe_x = self.probe_px;
        let Some(c) = self.copy.as_mut() else { return false };
        if let Status::Failed(why) = c.status() {
            self.stop_for(hwnd, gfx, why);
            return true;
        }
        let Some(f) = c.take_new() else { return false };
        let probe_hit = if self.probe_py >= 0 && self.probe_py < f.h {
            let row = (self.probe_py as usize) * (f.w as usize) * 4;
            f.px.get(row..).is_some_and(|slice| probe_in(slice, f.w, probe_x))
        } else {
            false
        };
        if probe_hit {
            // Bị thấy hai lần liên tiếp: Windows đã đưa notch vào bản sao.
            self.probe_hits += 1;
            if self.probe_hits >= 2 {
                self.stop_for(hwnd, gfx, "Windows put the notch into its own screen copy".into());
                return true;
            }
            return false;
        }
        self.probe_hits = 0;
        self.frame = Some(f);
        self.under = None;
        if self.capture_test {
            // Kiểm thử chụp màn hình: đóng băng bản sao và đưa notch trở lại
            // ảnh chụp (bản sao đã chụp sẽ không còn thấy nó).
            self.copy = None;
            self.frozen = true;
            self.include_in_capture(hwnd);
            pinfo!("glass: screen copy frozen for capture tests");
        }
        true
    }

    /// Dữ liệu kính của khung hình này cho notch `body` (DIP) với bán kính
    /// `radius`, được vẽ theo cài đặt `prefs` trên cấu hình kính gốc `base`.
    /// `open`: notch đang mở (không đổi phía sáng/tối). Trả về None nếu không
    /// có bản sao trên GPU (ứng dụng sẽ vẽ nền khói).
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        body: Rect,
        radius: f32,
        shoulder: f32,
        scale: f32,
        prefs: &GlassPrefs,
        base: &'static Tuning,
        open: bool,
        now: f64,
        dt: f32,
        gfx: &mut Gfx,
    ) -> Option<GlassFrame> {
        let tuning = &prefs.tuning(base);
        // Mỗi bản sao mới được tải lên (và làm mờ) một lần; bản sao cuối cũng
        // được tải lại nếu thiết bị GPU bị mất (D116).
        if let Some(f) = self.frame.as_ref() {
            if notchneik_core::glass::needs_upload(f.generation, self.uploaded, gfx.glass_has_copy()) {
                if gfx.glass_copy(&f.px, f.w, f.h, tuning.frost, prefs.blur_quality) {
                    self.uploaded = Some(f.generation);
                } else {
                    self.uploaded = None;
                }
            }
        }
        if !gfx.glass_has_copy() {
            return None;
        }
        // Bản sao có thể được chụp trước lần di chuyển cửa sổ gần nhất:
        // tính vị trí hiện tại của nó.
        let origin = match self.frame.as_ref() {
            Some(f) => (f.left - self.rect.left, f.top - self.rect.top),
            None => (0, 0),
        };
        let px = RECT {
            left: (body.x * scale).floor() as i32 - origin.0,
            top: (body.y * scale).floor() as i32 - origin.1,
            right: ((body.x + body.w) * scale).ceil() as i32 - origin.0,
            bottom: ((body.y + body.h) * scale).ceil() as i32 - origin.1,
        };
        if self.under.is_none() || px != self.under_px {
            let step = (2.0 * scale).max(2.0) as usize;
            self.under = self.frame.as_ref().and_then(|f| {
                notchneik_core::glass::sample_backdrop(&f.px, f.w as usize * 4, (px.left, px.top, px.right, px.bottom), step)
            });
            self.under_px = px;
        }
        let th = thickness(body.h);
        self.probe_px = probe_x(body, scale);
        self.probe_py = probe_y(body, scale);
        // Sáng hay tối (D133): khi đổi chế độ hoặc kiểu kính thì nhảy thẳng
        // không chuyển mờ, giống khung hình đầu tiên.
        let key = (prefs.mode, base as *const Tuning as usize);
        if self.last_key != Some(key) {
            self.last_key = Some(key);
            self.snap = true;
            self.flip_seeded = false;
        }
        let light = light_side(
            prefs.mode,
            &mut self.flip,
            &mut self.flip_seeded,
            self.under.map(|u| u.lum),
            open,
            now,
        );
        self.light_mix = step_mix(self.light_mix, light, dt, std::mem::take(&mut self.snap));
        // Vật liệu giống như shader xử lý: đã làm mờ và tăng độ bão hòa.
        let saturated = |c: [f32; 3]| {
            let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            c.map(|v| (l + (v - l) * tuning.saturation).clamp(0.0, 1.0))
        };
        let ink_dark = notchneik_core::look::LIGHT.ink;
        let ink_dark = [ink_dark.r, ink_dark.g, ink_dark.b];
        let (tint, tint_light, busy) = match self.under {
            // Kính tối tính từ phần sáng của nền phía sau (phân vị 85):
            // với nền nửa sáng nửa tối, chữ trắng vẫn đọc được trên phần sáng
            // (D116). Kính sáng thì ngược lại, tính từ phần tối (phân vị 15)
            // cho chữ tối màu.
            Some(u) => (
                tint_for_contrast(
                    saturated(u.bright),
                    [1.0; 3],
                    [0.0; 3],
                    tuning.tint.0,
                    tuning.tint.1,
                    tuning.contrast,
                ),
                tint_for_contrast(
                    saturated(u.dark),
                    ink_dark,
                    [LIGHT_WHITE; 3],
                    prefs.light_tint_min(),
                    LIGHT_TINT.1,
                    tuning.contrast,
                ),
                u.busy,
            ),
            None => (tuning.tint.0, prefs.light_tint_min(), 0.0),
        };
        let smoke = &notchneik_core::look::SMOKE;
        let fading = self.light_mix != if light { 1.0 } else { 0.0 };
        let flip_due = if prefs.mode == GlassMode::Auto && !open {
            self.flip.pending_until()
        } else {
            None
        };
        let params = GlassParams {
            body,
            radius,
            shoulder,
            bevel: th.bevel,
            mag: th.mag * tuning.lens,
            frost_mix: th.t,
            frost: tuning.frost,
            tint,
            ground: smoke.ground,
            rim: tuning.rim,
            glow: tuning.glow,
            light_dir: LIGHT_DIR,
            shadow_alpha: shadow_scaled(shadow_alpha(busy, th.t), prefs.shadow),
            shadow_reach: th.shadow_reach,
            shadow_drop: th.shadow_drop,
            saturation: tuning.saturation,
            dispersion: tuning.dispersion,
            lens: tuning.lens,
            rim_sharp: tuning.rim_sharp,
            use_copy: true,
            probe: self.copy.is_some(),
            copy_origin: (origin.0 as f32, origin.1 as f32),
            probe_x: self.probe_px,
            probe_y: self.probe_py,
            light_mix: self.light_mix,
            tint_light,
            blur_quality: prefs.blur_quality,
        };
        Some(GlassFrame {
            params,
            dark_ink: self.light_mix >= 0.5,
            fading,
            flip_due,
        })
    }

    /// Dừng mọi thứ: đổi kiểu khác, ẩn notch hoặc đóng ứng dụng.
    /// Luồng sao chép dừng lại, bộ nhớ bản sao được giải phóng và notch quay lại
    /// trong ảnh chụp màn hình. Nếu không có gì đang chạy thì không làm gì.
    pub fn stop(&mut self, hwnd: HWND, gfx: &mut Gfx) {
        if self.copy.take().is_some() {
            pinfo!("glass: screen copy off");
        }
        // Lần sau bắt đầu lại từ đầu, ngay cả khi trước đó đã bỏ cuộc; và lấy
        // phía sáng/tối từ nền phía sau ngay lập tức (kể cả khi thoát trạng thái nghỉ).
        self.stopped = None;
        self.probe_hits = 0;
        self.frozen = false;
        self.flip_seeded = false;
        self.snap = true;
        self.include_in_capture(hwnd);
        if self.frame.is_some() {
            self.drop_frame(gfx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> GlassParams {
        GlassParams {
            body: Rect::new(10.0, 0.0, 200.0, 36.0),
            radius: 12.0,
            shoulder: 6.0,
            bevel: 3.0,
            mag: 1.0,
            frost_mix: 0.5,
            frost: (4.0, 12.0),
            tint: 0.3,
            ground: notchneik_core::look::SMOKE.ground,
            rim: 0.5,
            glow: 0.2,
            light_dir: (0.0, -1.0),
            shadow_alpha: 0.3,
            shadow_reach: 8.0,
            shadow_drop: 2.0,
            saturation: 1.2,
            dispersion: 0.1,
            lens: 1.0,
            rim_sharp: 0.5,
            use_copy: true,
            probe: false,
            copy_origin: (0.0, 0.0),
            probe_x: 0,
            probe_y: 0,
            light_mix: 0.0,
            tint_light: 0.42,
            blur_quality: BlurQuality::Balanced,
        }
    }

    #[test]
    fn a_mode_change_snaps() {
        let (mut f, mut seeded) = (Flip::new(false), false);
        assert!(!light_side(GlassMode::Dark, &mut f, &mut seeded, Some(0.9), false, 0.0));
        assert!(light_side(GlassMode::Light, &mut f, &mut seeded, Some(0.1), false, 0.1));
        // Quay về Tự động: lấy ngay phía của nền phía sau không cần chờ.
        assert!(!light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), false, 0.2));
        assert!(!light_side(GlassMode::Dark, &mut f, &mut seeded, Some(0.9), false, 0.3));
        assert!(light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.9), false, 0.4));
    }

    #[test]
    fn the_open_notch_keeps_its_side() {
        let (mut f, mut seeded) = (Flip::new(false), false);
        assert!(light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.9), false, 0.0));
        for t in [0.1, 0.5, 1.0] {
            assert!(
                light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), true, t),
                "khi đang mở, tại {t}"
            );
        }
        // Khi đóng: bắt đầu chờ và đổi sau khi hết thời gian chờ.
        assert!(light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), false, 1.1));
        assert_eq!(f.pending_until(), Some(1.1 + notchneik_core::glass::FLIP_HOLD));
        assert!(!light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), false, 1.4));
    }

    #[test]
    fn light_mix_fades_in_flip_time() {
        assert!((step_mix(0.0, true, 0.1, false) - 0.5).abs() < 1e-6);
        assert_eq!(step_mix(0.0, true, 0.1, true), 1.0);
        assert_eq!(step_mix(0.9, true, 0.5, false), 1.0);
        assert_eq!(step_mix(0.1, false, 0.5, false), 0.0);
        assert_eq!(step_mix(1.0, false, 0.0, true), 0.0);
    }

    #[test]
    fn the_glass_pass_is_skipped_only_with_the_same_inputs() {
        let p = params();
        let area = (0, 0, 220, 40);
        let last = Some((p, area, 7));
        assert!(same_glass(last.as_ref(), &p, area, 7));
        assert!(!same_glass(None, &p, area, 7), "lần đầu tiên sẽ vẽ");
        assert!(!same_glass(last.as_ref(), &p, area, 8), "bản sao màn hình khác");
        assert!(!same_glass(last.as_ref(), &p, (0, 0, 230, 40), 7), "vùng khác");
        let moved = GlassParams {
            body: Rect::new(11.0, 0.0, 200.0, 36.0),
            ..p
        };
        assert!(!same_glass(last.as_ref(), &moved, area, 7), "đường viền đã di chuyển");
        let fading = GlassParams { light_mix: 0.5, ..p };
        assert!(!same_glass(last.as_ref(), &fading, area, 7), "đang ở giữa quá trình chuyển mờ");
        let best = GlassParams {
            blur_quality: BlurQuality::Best,
            ..p
        };
        assert!(!same_glass(last.as_ref(), &best, area, 7), "chất lượng làm mờ khác");
    }

    /// Một hàng BGRA gồm 12 pixel màu `rgb`, với đầu dò bắt đầu từ `at`.
    fn row_with_probe(rgb: [u8; 3], at: usize) -> Vec<u8> {
        let mut px = Vec::new();
        for _ in 0..12 {
            px.extend_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
        }
        for (i, step) in PROBE_STEPS.iter().enumerate() {
            let o = (at + i) * 4;
            px[o] = (rgb[2] as i16 + step[2]) as u8;
            px[o + 1] = (rgb[1] as i16 + step[1]) as u8;
            px[o + 2] = (rgb[0] as i16 + step[0]) as u8;
        }
        px
    }

    #[test]
    fn the_probe_is_found_only_where_it_was_drawn() {
        let px = row_with_probe([140, 120, 100], 5);
        assert!(probe_in(&px, 12, 5));
        assert!(!probe_in(&px, 12, 4));
        assert!(!probe_in(&px, 12, 6));
        assert!(!probe_in(&px, 12, 10), "vượt ra ngoài hàng");
        assert!(!probe_in(&px, 12, -1));
        // Gần màu đen thì mức dịch chuyển bị cắt: không tính là đã thấy.
        assert!(!probe_in(&row_with_probe([2, 120, 100], 5), 12, 5));
    }

    #[test]
    fn the_probe_sits_on_the_middle_of_the_body() {
        let body = Rect::new(100.0, 0.0, 150.0, 30.0);
        assert_eq!(probe_x(body, 1.0), 173);
        assert_eq!(probe_x(body, 2.0), 348);
        assert_eq!(probe_y(body, 1.0), 0);
        assert_eq!(probe_y(Rect::new(100.0, 8.0, 150.0, 30.0), 1.0), 23);
        assert_eq!(probe_y(Rect::new(100.0, 8.0, 150.0, 30.0), 1.5), 34);
    }

    #[test]
    fn the_shader_compiles_with_the_system_compiler() {
        // Shader được biên dịch lần đầu khi lớp kính khởi chạy: nếu không
        // biên dịch được, kính sẽ luôn kẹt ở chế độ khói mà không ai nhận ra.
        let (vs, ps) = unsafe { compile_both() }.expect("glass.hlsl phải biên dịch được");
        assert!(!vs.is_empty() && !ps.is_empty());
    }

    #[test]
    fn compiled_shaders_round_trip_through_the_cache_file() {
        let (vs, ps) = (b"DXBCvert".to_vec(), b"DXBCpix".to_vec());
        let packed = pack_code(&vs, &ps);
        assert_eq!(unpack_code(&packed), Some((vs.clone(), ps.clone())));
        // Tệp bị cắt cụt, trống hoặc không phải bytecode đều không hợp lệ:
        // sẽ biên dịch lại.
        assert_eq!(unpack_code(&packed[..packed.len() - 4]), None);
        assert_eq!(unpack_code(&[]), None);
        assert_eq!(unpack_code(&pack_code(&[], &ps)), None);
        assert_eq!(unpack_code(&pack_code(b"hola", &ps)), None);
    }

    #[test]
    fn the_cache_key_follows_the_shader_text() {
        assert_eq!(shader_key("a"), shader_key("a"));
        assert_ne!(shader_key("a"), shader_key("b"));
    }
}
