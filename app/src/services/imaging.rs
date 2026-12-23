//! Giải mã ảnh bằng WIC (ảnh bìa). [`decode_art`] chạy trên luồng đang gọi:
//! nó vào multithreaded apartment nếu luồng chưa thuộc apartment nào và cũng
//! hoạt động được bên trong một STA sẵn có.
//!
//! Worker xử lý ảnh thu nhỏ của Shelf nằm ở `shelf_worker`, dùng các hàm
//! hỗ trợ WIC tại đây.

use crate::gfx::{Image, ImageData};
use windows::core::{Interface, Result as WinResult};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT, COINIT_MULTITHREADED};

/// Kích thước giải mã lớn nhất cho phép (chống các giá trị `max_px` vô lý).
const MAX_DECODE_PX: u32 = 4096;

/// `CoInitializeEx` cân bằng cho luồng hiện tại. Luồng vốn đã ở loại
/// apartment khác (`RPC_E_CHANGED_MODE`) vẫn dùng COM được bình thường, nên
/// không phải lỗi; chỉ cần không hủy khởi tạo nó.
pub(crate) struct ComInit(bool);

impl ComInit {
    pub(crate) fn new(flags: COINIT) -> Self {
        let hr = unsafe { CoInitializeEx(None, flags) };
        ComInit(hr.is_ok())
    }
}

impl Drop for ComInit {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn wic_factory() -> WinResult<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Giải mã ảnh bìa hoặc ảnh thu nhỏ của nội dung đang phát (PNG/JPEG/BMP/…)
/// sang BGRA nhân trước (premultiplied), đúng kích thước vẽ (O31): cạnh dài
/// tối đa `side_px`, hoặc rộng hơn nếu là ảnh của video.
pub fn decode_art(bytes: &[u8], side_px: u32) -> Result<Image, String> {
    if bytes.is_empty() {
        return Err("no image data".into());
    }
    if u32::try_from(bytes.len()).is_err() {
        return Err("image data too large".into());
    }
    let _com = ComInit::new(COINIT_MULTITHREADED);
    let factory = wic_factory().map_err(|e| format!("WIC unavailable: {e}"))?;
    unsafe { decode_with(&factory, bytes, side_px) }.map_err(|e| format!("image decode failed: {e}"))
}

unsafe fn decode_with(factory: &IWICImagingFactory, bytes: &[u8], side_px: u32) -> WinResult<Image> {
    // Stream đọc trực tiếp từ `bytes`; mọi đối tượng WIC tạo ở đây đều được
    // giải phóng trước khi trả về, nên tham chiếu mượn sống lâu hơn chúng.
    let stream = factory.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
    let frame = decoder.GetFrame(0)?;
    let source: IWICBitmapSource = frame.cast()?;
    let (w, h) = source_size(&source)?;
    let max_px = notchneik_core::music_layout::art_limit(w, h, side_px);
    let limit = if max_px == 0 { MAX_DECODE_PX } else { max_px.min(MAX_DECODE_PX) };
    let (tw, th) = fit_within(w, h, limit);
    let pixels = to_pbgra(factory, &source, (w, h), (tw, th))?;
    Ok(ImageData::new(tw, th, pixels))
}

pub(crate) unsafe fn source_size(src: &IWICBitmapSource) -> WinResult<(u32, u32)> {
    let (mut w, mut h) = (0u32, 0u32);
    src.GetSize(&mut w, &mut h)?;
    if w == 0 || h == 0 {
        return Err(E_FAIL.into());
    }
    Ok((w, h))
}

/// Thu tỷ lệ để cạnh dài nhất tối đa bằng `max` (không bao giờ phóng to).
pub(crate) fn fit_within(w: u32, h: u32, max: u32) -> (u32, u32) {
    let max = max.max(1);
    if w <= max && h <= max {
        return (w, h);
    }
    let s = max as f64 / w.max(h) as f64;
    (
        ((w as f64 * s).round() as u32).clamp(1, max),
        ((h as f64 * s).round() as u32).clamp(1, max),
    )
}

/// Các định dạng mà bộ thu tỷ lệ có thể nhận trực tiếp từ bộ giải mã
/// (không trong suốt hoặc đã nhân trước alpha). Thu tỷ lệ trước giúp JPEG dùng
/// được bước giải mã thu gọn nhanh; phần còn lại (alpha thẳng, bảng màu, CMYK,
/// độ sâu màu cao) được chuyển sang BGRA nhân trước trước đó, để viền trong suốt
/// không bị dính dải tối.
fn scale_first(fmt: &windows::core::GUID) -> bool {
    [
        GUID_WICPixelFormat24bppBGR,
        GUID_WICPixelFormat24bppRGB,
        GUID_WICPixelFormat32bppBGR,
        GUID_WICPixelFormat8bppGray,
        GUID_WICPixelFormat32bppPBGRA,
        GUID_WICPixelFormat32bppPRGBA,
    ]
    .contains(fmt)
}

unsafe fn convert_pbgra(factory: &IWICImagingFactory, src: &IWICBitmapSource) -> WinResult<IWICBitmapSource> {
    let conv = factory.CreateFormatConverter()?;
    conv.Initialize(
        src,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapDitherTypeNone,
        None::<&IWICPalette>,
        0.0,
        WICBitmapPaletteTypeMedianCut,
    )?;
    conv.cast()
}

/// Thu tỷ lệ `src` (`size`) về `target` bằng Fant và trả về các hàng BGRA
/// nhân trước được đóng gói khít.
pub(crate) unsafe fn to_pbgra(
    factory: &IWICImagingFactory,
    src: &IWICBitmapSource,
    size: (u32, u32),
    target: (u32, u32),
) -> WinResult<Vec<u8>> {
    let (tw, th) = target;
    let stride = tw.checked_mul(4).ok_or(windows::core::Error::from(E_INVALIDARG))?;
    let len = stride.checked_mul(th).ok_or(windows::core::Error::from(E_INVALIDARG))?;
    let mut cur = src.clone();
    if !scale_first(&cur.GetPixelFormat()?) {
        cur = convert_pbgra(factory, &cur)?;
    }
    if target != size {
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&cur, tw, th, WICBitmapInterpolationModeFant)?;
        cur = scaler.cast()?;
    }
    if cur.GetPixelFormat()? != GUID_WICPixelFormat32bppPBGRA {
        cur = convert_pbgra(factory, &cur)?;
    }
    let mut pixels = vec![0u8; len as usize];
    cur.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting() {
        assert_eq!(fit_within(400, 200, 100), (100, 50));
        assert_eq!(fit_within(50, 20, 100), (50, 20));
        assert_eq!(fit_within(10, 10, 0), (1, 1));
    }

    /// Một ảnh BMP 2×2 24-bit viết tay: header tệp (14 byte),
    /// header DIB (40) và hai hàng 6 byte được đệm thành 8.
    fn tiny_bmp() -> Vec<u8> {
        let mut b = Vec::new();
        let u32le = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        let u16le = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
        b.extend_from_slice(b"BM");
        u32le(&mut b, 70);
        u32le(&mut b, 0);
        u32le(&mut b, 54);
        u32le(&mut b, 40);
        u32le(&mut b, 2);
        u32le(&mut b, 2);
        u16le(&mut b, 1);
        u16le(&mut b, 24);
        u32le(&mut b, 0);
        u32le(&mut b, 16);
        u32le(&mut b, 2835);
        u32le(&mut b, 2835);
        u32le(&mut b, 0);
        u32le(&mut b, 0);
        // Hàng dưới: đỏ, xanh lá; hàng trên: xanh dương, trắng (BGR).
        b.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        b.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]);
        assert_eq!(b.len(), 70);
        b
    }

    #[test]
    fn decodes_a_tiny_bmp() {
        let img = decode_art(&tiny_bmp(), 160).expect("a decoded image");
        assert_eq!((img.width, img.height, img.pixels.len()), (2, 2, 16));
        // Hàng đầu (trên cùng): xanh dương đục ở dạng BGRA nhân trước.
        assert_eq!(&img.pixels[0..4], &[255, 0, 0, 255]);
        assert_eq!(&img.pixels[4..8], &[255, 255, 255, 255]);
        // Thu nhỏ xuống cạnh dài nhất 1 px.
        let small = decode_art(&tiny_bmp(), 1).expect("a scaled image");
        assert_eq!((small.width, small.height), (1, 1));
    }

    /// Một ảnh BMP xám kích thước `w`×`h` 24-bit.
    fn gray_bmp(w: u32, h: u32) -> Vec<u8> {
        let row = (w * 3).div_ceil(4) * 4;
        let mut b = b"BM".to_vec();
        for v in [54 + row * h, 0, 54, 40, w, h] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[1, 0, 24, 0]);
        for v in [0, row * h, 2835, 2835, 0, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.resize((54 + row * h) as usize, 128);
        b
    }

    #[test]
    fn a_video_thumbnail_keeps_its_height() {
        // Ảnh bài hát giữ như trước; ảnh video thì rộng hơn.
        let size = |bmp: Vec<u8>| decode_art(&bmp, 62).map(|i| (i.width, i.height)).expect("a decoded image");
        assert_eq!(size(gray_bmp(300, 300)), (62, 62));
        assert_eq!(size(gray_bmp(480, 270)), (110, 62));
        assert_eq!(size(gray_bmp(30, 20)), (30, 20), "không bao giờ phóng to");
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(decode_art(b"no es una imagen", 160).is_err());
        assert!(decode_art(b"", 160).is_err());
    }
}
