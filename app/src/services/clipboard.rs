//! Văn bản thuần trong clipboard cho các ô nhập liệu của notch (Ctrl+V,
//! Ctrl+C, Ctrl+X). Được đọc và ghi trên UI thread, chỉ khi người dùng
//! yêu cầu (D55). Khi trang Clipboard bật, cửa sổ phụ còn lắng nghe
//! `WM_CLIPBOARDUPDATE` (`listen`) và lịch sử đọc dữ liệu sao chép qua
//! `read_for_history`, tôn trọng cờ riêng tư do trình quản lý mật khẩu
//! đánh dấu (D142).
//!
//! Clipboard là khóa toàn cục dùng chung: tiến trình khác (trình quản lý
//! clipboard, lịch sử clipboard Windows, RDP) có thể giữ nó trong vài
//! mili-giây ngay sau khi sao chép, nên việc mở clipboard được thử lại
//! ngắn thay vì thất bại ngay lần đầu. Mỗi lần mở đều được đóng qua
//! [`OpenGuard`].

use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Các hằng định dạng clipboard `CF_DIB` (8) và `CF_DIBV5` (17).
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;
/// Giới hạn tối đa khi đọc ảnh DIB từ clipboard.
const MAX_DIB_BYTES: usize = 64 * 1024 * 1024;
const MAX_IMAGE_DIM: u32 = 8192;
/// Kích thước thumbnail cho mỗi hàng ảnh trong trang Bộ nhớ tạm.
const CLIP_THUMB_MAX_W: u32 = 56;
const CLIP_THUMB_MAX_H: u32 = 36;

/// Mã hóa ảnh `RgbaImage` thành byte `CF_DIB` 32-bit bottom-up BGRA (40 byte header + pixel).
pub(crate) fn encode_dib_bytes(rgba: &image::RgbaImage) -> Option<Vec<u8>> {
    let (w, h) = (rgba.width(), rgba.height());
    if w == 0 || h == 0 {
        return None;
    }
    let header_size = 40usize;
    let pixel_bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let total_bytes = header_size.checked_add(pixel_bytes)?;
    let mut out = vec![0u8; total_bytes];
    // BITMAPINFOHEADER (BGRA 32-bit từ dưới lên).
    out[0..4].copy_from_slice(&(40u32).to_le_bytes());
    out[4..8].copy_from_slice(&(w as i32).to_le_bytes());
    out[8..12].copy_from_slice(&(h as i32).to_le_bytes());
    out[12..14].copy_from_slice(&(1u16).to_le_bytes());
    out[14..16].copy_from_slice(&(32u16).to_le_bytes());
    // BI_RGB = 0 (đã được khởi tạo bằng 0).
    out[20..24].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());

    let src = rgba.as_raw();
    let row_bytes = w as usize * 4;
    let out_pixels = &mut out[header_size..];
    for y in 0..h as usize {
        let src_y = h as usize - 1 - y;
        let s_row = &src[src_y * row_bytes..(src_y + 1) * row_bytes];
        let d_row = &mut out_pixels[y * row_bytes..(y + 1) * row_bytes];
        for (sp, dp) in s_row.as_chunks::<4>().0.iter().zip(d_row.as_chunks_mut::<4>().0.iter_mut()) {
            dp[0] = sp[2]; // B
            dp[1] = sp[1]; // G
            dp[2] = sp[0]; // R
            dp[3] = 255; // A
        }
    }
    Some(out)
}

/// Đặt ảnh RGBA vào clipboard dưới dạng `CF_DIB` 32-bit (`hwnd` trở thành chủ sở hữu).
pub fn set_image(hwnd: HWND, rgba: &image::RgbaImage) -> bool {
    let Some(dib) = encode_dib_bytes(rgba) else {
        return false;
    };
    let Some(_open) = OpenGuard::open(hwnd) else {
        return false;
    };
    unsafe {
        if let Err(e) = EmptyClipboard() {
            crate::pwarn!("clipboard: EmptyClipboard failed ({e})");
            return false;
        }
        let mem = match GlobalAlloc(GMEM_MOVEABLE, dib.len()) {
            Ok(m) => m,
            Err(e) => {
                crate::pwarn!("clipboard: GlobalAlloc({}) failed ({e})", dib.len());
                return false;
            }
        };
        let dst = GlobalLock(mem) as *mut u8;
        if dst.is_null() {
            crate::pwarn!("clipboard: GlobalLock failed ({})", windows::core::Error::from_win32());
            let _ = GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(dib.as_ptr(), dst, dib.len());
        let _ = GlobalUnlock(mem);
        if let Err(e) = SetClipboardData(CF_DIB, HANDLE(mem.0)) {
            crate::pwarn!("clipboard: SetClipboardData(CF_DIB) failed ({e})");
            let _ = GlobalFree(mem);
            return false;
        }
        true
    }
}

/// Văn bản clipboard lớn nhất đọc hoặc ghi: 1 MiB UTF-16 (512 Ki đơn vị).
const MAX_TEXT_UNITS: usize = 1024 * 1024 / 2;

/// Thời gian nghỉ giữa các lần thử `OpenClipboard` (tối đa khoảng ~50 ms tổng cộng).
const OPEN_RETRY_MS: [u64; 4] = [4, 8, 16, 24];

/// Văn bản hiện tại trong clipboard (để dán vào các ô nhập liệu).
pub fn read_text(hwnd: HWND) -> Option<String> {
    let _open = OpenGuard::open(hwnd)?;
    unsafe { read_unicode_text() }
}

/// Kết quả mà lịch sử tìm thấy trong clipboard (D142).
#[derive(Debug, PartialEq, Eq)]
pub enum HistoryRead {
    Text(String),
    Image(image::RgbaImage),
    /// Trình quản lý mật khẩu (hoặc app khác) yêu cầu loại trừ.
    Private,
    /// Không có văn bản hay ảnh đọc được, hoặc không mở được clipboard.
    Nothing,
}

/// Bắt đầu (hoặc ngừng) lắng nghe `WM_CLIPBOARDUPDATE` trên `hwnd`: Windows chỉ
/// báo khi có ai đó sao chép; không cần thread hay polling (D142). Trả về `true`
/// nếu đặt đúng như yêu cầu.
pub fn listen(hwnd: HWND, on: bool) -> bool {
    let r = unsafe {
        if on {
            AddClipboardFormatListener(hwnd)
        } else {
            RemoveClipboardFormatListener(hwnd)
        }
    };
    if let Err(e) = &r {
        crate::pwarn!("clipboard: {} the listener failed ({e})", if on { "adding" } else { "removing" });
    }
    r.is_ok()
}

/// Văn bản vừa sao chép cho lịch sử, trừ khi được đánh dấu là riêng tư:
/// `ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer Ignore`
/// hoặc `CanIncludeInClipboardHistory` = 0 (định dạng mà lịch sử Windows
/// Win+V tuân thủ). Dữ liệu riêng tư sẽ không được đọc.
pub fn read_for_history(hwnd: HWND) -> HistoryRead {
    let Some(_open) = OpenGuard::open(hwnd) else {
        return HistoryRead::Nothing;
    };
    unsafe {
        if is_private() {
            return HistoryRead::Private;
        }
        if let Some(t) = read_unicode_text() {
            if !t.trim().is_empty() {
                return HistoryRead::Text(t);
            }
        }
        if let Some(img) = read_dib_image() {
            return HistoryRead::Image(img);
        }
        HistoryRead::Nothing
    }
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    bytes
        .get(off..off + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map(u32::from_le_bytes)
}

fn read_i32_le(bytes: &[u8], off: usize) -> Option<i32> {
    bytes
        .get(off..off + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map(i32::from_le_bytes)
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    bytes
        .get(off..off + 2)
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map(u16::from_le_bytes)
}

fn extract_channel(px: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    if max == 0 {
        return 0;
    }
    (((px & mask) >> shift) as u64 * 255 / max as u64).min(255) as u8
}

/// Giải mã `CF_DIB` / `CF_DIBV5` (24-bit `BI_RGB`, 32-bit `BI_RGB` và 32-bit
/// `BI_BITFIELDS`, bottom-up hoặc top-down) thành ảnh `RgbaImage`.
pub(crate) fn decode_dib(bytes: &[u8]) -> Option<image::RgbaImage> {
    if bytes.len() < 40 {
        return None;
    }
    let hdr_size = read_u32_le(bytes, 0)? as usize;
    if hdr_size < 40 || hdr_size > bytes.len() {
        return None;
    }
    let width_i = read_i32_le(bytes, 4)?;
    let height_i = read_i32_le(bytes, 8)?;
    let planes = read_u16_le(bytes, 12)?;
    let bpp = read_u16_le(bytes, 14)?;
    let compression = read_u32_le(bytes, 16)?;
    let clr_used = read_u32_le(bytes, 32)? as usize;
    if width_i <= 0 || height_i == 0 || planes != 1 || !matches!(bpp, 24 | 32) {
        return None;
    }
    let w = width_i as u32;
    let h = height_i.unsigned_abs();
    let top_down = height_i < 0;
    if w == 0 || h == 0 || w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return None;
    }
    let palette_bytes = clr_used.checked_mul(4)?;
    let (offset, masks) = match (compression, bpp) {
        (0, _) => (hdr_size.checked_add(palette_bytes)?, None),
        (3, 32) => {
            if hdr_size >= 52 {
                let r = read_u32_le(bytes, 40)?;
                let g = read_u32_le(bytes, 44)?;
                let b = read_u32_le(bytes, 48)?;
                let a = if hdr_size >= 56 { read_u32_le(bytes, 52)? } else { 0 };
                (hdr_size.checked_add(palette_bytes)?, Some((r, g, b, a)))
            } else if bytes.len() >= 52 {
                let r = read_u32_le(bytes, 40)?;
                let g = read_u32_le(bytes, 44)?;
                let b = read_u32_le(bytes, 48)?;
                (52usize.checked_add(palette_bytes)?, Some((r, g, b, 0)))
            } else {
                return None;
            }
        }
        _ => return None,
    };
    let row_bits = (w as usize).checked_mul(bpp as usize)?;
    let stride = row_bits.checked_add(31)?.checked_div(32)?.checked_mul(4)?;
    let total_src = stride.checked_mul(h as usize)?;
    let end = offset.checked_add(total_src)?;
    if end > bytes.len() {
        return None;
    }
    let pixel_count = (w as usize).checked_mul(h as usize)?;
    let mut rgba = vec![0u8; pixel_count.checked_mul(4)?];
    let dst_row_bytes = w as usize * 4;
    let src = &bytes[offset..end];
    let mut any_alpha = false;
    let force_opaque = bpp == 24 || masks.is_some_and(|(_, _, _, a)| a == 0);

    for y in 0..h as usize {
        let src_y = if top_down { y } else { h as usize - 1 - y };
        let s_row = &src[src_y * stride..src_y * stride + stride];
        let d_row = &mut rgba[y * dst_row_bytes..(y + 1) * dst_row_bytes];
        match (bpp, masks) {
            (24, _) => {
                for x in 0..w as usize {
                    let s = x * 3;
                    let d = x * 4;
                    d_row[d] = s_row[s + 2];
                    d_row[d + 1] = s_row[s + 1];
                    d_row[d + 2] = s_row[s];
                    d_row[d + 3] = 255;
                }
            }
            (32, None) => {
                for x in 0..w as usize {
                    let d = x * 4;
                    let a = s_row[d + 3];
                    any_alpha |= a != 0;
                    d_row[d] = s_row[d + 2];
                    d_row[d + 1] = s_row[d + 1];
                    d_row[d + 2] = s_row[d];
                    d_row[d + 3] = a;
                }
            }
            (32, Some((rm, gm, bm, am))) => {
                for x in 0..w as usize {
                    let d = x * 4;
                    let px = u32::from_le_bytes([s_row[d], s_row[d + 1], s_row[d + 2], s_row[d + 3]]);
                    let a = if am == 0 { 255 } else { extract_channel(px, am) };
                    any_alpha |= a != 0;
                    d_row[d] = extract_channel(px, rm);
                    d_row[d + 1] = extract_channel(px, gm);
                    d_row[d + 2] = extract_channel(px, bm);
                    d_row[d + 3] = a;
                }
            }
            _ => return None,
        }
    }

    if !force_opaque && !any_alpha {
        for px in rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }

    image::RgbaImage::from_raw(w, h, rgba)
}

unsafe fn read_dib_image() -> Option<image::RgbaImage> {
    for fmt in [CF_DIBV5, CF_DIB] {
        if IsClipboardFormatAvailable(fmt).is_err() {
            continue;
        }
        let Ok(handle) = GetClipboardData(fmt) else {
            continue;
        };
        let mem = HGLOBAL(handle.0);
        let size = GlobalSize(mem);
        if !(40..=MAX_DIB_BYTES).contains(&size) {
            continue;
        }
        let ptr = GlobalLock(mem) as *const u8;
        if ptr.is_null() {
            continue;
        }
        let decoded = decode_dib(std::slice::from_raw_parts(ptr, size));
        let _ = GlobalUnlock(mem);
        if decoded.is_some() {
            return decoded;
        }
    }
    None
}

/// Tạo thumbnail BGRA premultiplied nhỏ gọn (tối đa 56×36 px) giữ đúng tỷ lệ khung hình.
pub fn make_clip_thumbnail(rgba: &image::RgbaImage) -> crate::gfx::Image {
    let (w, h) = (rgba.width().max(1), rgba.height().max(1));
    let scale = (CLIP_THUMB_MAX_W as f32 / w as f32)
        .min(CLIP_THUMB_MAX_H as f32 / h as f32)
        .min(1.0);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    let resized = if tw == w && th == h {
        std::borrow::Cow::Borrowed(rgba)
    } else {
        std::borrow::Cow::Owned(image::imageops::resize(rgba, tw, th, image::imageops::FilterType::Triangle))
    };
    let mut bgra = Vec::with_capacity((tw * th * 4) as usize);
    for px in resized.as_raw().as_chunks::<4>().0 {
        let a = px[3] as u16;
        bgra.push(((px[2] as u16 * a + 127) / 255) as u8);
        bgra.push(((px[1] as u16 * a + 127) / 255) as u8);
        bgra.push(((px[0] as u16 * a + 127) / 255) as u8);
        bgra.push(px[3]);
    }
    crate::gfx::ImageData::new(tw, th, bgra)
}

pub fn encode_clip_png(rgba: &image::RgbaImage) -> Option<Vec<u8>> {
    crate::services::screenshot::encode_png(rgba).ok()
}

pub fn decode_clip_png(png: &[u8]) -> Option<image::RgbaImage> {
    image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()
        .map(|i| i.to_rgba8())
}

/// Mã băm FNV-1a 64-bit theo kích thước và pixel RGBA để khử ảnh trùng.
pub fn hash_rgba(rgba: &image::RgbaImage) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in rgba.width().to_le_bytes().into_iter().chain(rgba.height().to_le_bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    for &b in rgba.as_raw() {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Một định dạng đã đăng ký với tên đó, nếu đang có trong clipboard.
unsafe fn has_format(name: PCWSTR) -> Option<u32> {
    let f = RegisterClipboardFormatW(name);
    (f != 0 && IsClipboardFormatAvailable(f).is_ok()).then_some(f)
}

/// Kiểm tra nội dung vừa sao chép có yêu cầu loại khỏi lịch sử không. Gọi khi đang mở clipboard.
unsafe fn is_private() -> bool {
    if has_format(w!("ExcludeClipboardContentFromMonitorProcessing")).is_some() || has_format(w!("Clipboard Viewer Ignore")).is_some() {
        return true;
    }
    let Some(f) = has_format(w!("CanIncludeInClipboardHistory")) else {
        return false;
    };
    // Định dạng tồn tại: coi là riêng tư trừ khi đọc được một DWORD khác 0 (nếu
    // không đọc được, thà bỏ qua một bản sao còn hơn lưu nhầm mật khẩu).
    let Ok(h) = GetClipboardData(f) else { return true };
    with_locked(h, stays_out).unwrap_or(true)
}

/// Kiểm tra giá trị `CanIncludeInClipboardHistory` có yêu cầu loại trừ không: DWORD
/// bằng 0, hoặc dữ liệu không hiểu được (fail-closed).
fn stays_out(bytes: &[u8]) -> bool {
    !bytes
        .get(..4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .is_some_and(|b| u32::from_le_bytes(b) != 0)
}

/// Đặt `text` vào clipboard dưới dạng `CF_UNICODETEXT` (`hwnd` trở thành chủ sở hữu).
pub fn set_text(hwnd: HWND, text: &str) {
    let mut units: Vec<u16> = text.encode_utf16().take(MAX_TEXT_UNITS).collect();
    trim_split_surrogate(&mut units);
    units.push(0);

    // Lỗi khi mở clipboard đã được guard ghi log.
    let Some(_open) = OpenGuard::open(hwnd) else { return };
    unsafe {
        if let Err(e) = EmptyClipboard() {
            crate::pwarn!("clipboard: EmptyClipboard failed ({e})");
            return;
        }
        let bytes = units.len() * std::mem::size_of::<u16>();
        let mem = match GlobalAlloc(GMEM_MOVEABLE, bytes) {
            Ok(m) => m,
            Err(e) => {
                crate::pwarn!("clipboard: GlobalAlloc({bytes}) failed ({e})");
                return;
            }
        };
        let dst = GlobalLock(mem) as *mut u16;
        if dst.is_null() {
            crate::pwarn!("clipboard: GlobalLock failed ({})", windows::core::Error::from_win32());
            let _ = GlobalFree(mem);
            return;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
        // Trả về FALSE khi bộ đếm khóa về 0; đó là thành công.
        let _ = GlobalUnlock(mem);
        if let Err(e) = SetClipboardData(u32::from(CF_UNICODETEXT.0), HANDLE(mem.0)) {
            // Quyền sở hữu chỉ chuyển cho hệ thống khi thành công.
            crate::pwarn!("clipboard: SetClipboardData failed ({e})");
            // Wrapper của GlobalFree báo thành công là lỗi (trả về NULL); bỏ qua.
            let _ = GlobalFree(mem);
        }
    }
}

/// Clipboard đang mở; tự đóng khi drop.
struct OpenGuard;

impl OpenGuard {
    fn open(hwnd: HWND) -> Option<Self> {
        let mut last = None;
        for (i, pause) in std::iter::once(0).chain(OPEN_RETRY_MS).enumerate() {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(pause));
            }
            match unsafe { OpenClipboard(hwnd) } {
                Ok(()) => return Some(Self),
                Err(e) => last = Some(e),
            }
        }
        if let Some(e) = last {
            crate::pwarn!("clipboard: OpenClipboard failed after {} attempts ({e})", OPEN_RETRY_MS.len() + 1);
        }
        None
    }
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        unsafe {
            if let Err(e) = CloseClipboard() {
                crate::pwarn!("clipboard: CloseClipboard failed ({e})");
            }
        }
    }
}

/// Đọc `CF_UNICODETEXT` (hệ thống tự chuyển từ `CF_TEXT`/`CF_OEMTEXT`).
/// Phải gọi khi clipboard đang mở.
unsafe fn read_unicode_text() -> Option<String> {
    if IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT.0)).is_err() {
        return None;
    }
    let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
    with_locked(handle, |bytes| {
        if bytes.as_ptr().align_offset(std::mem::align_of::<u16>()) == 0 {
            // Bộ nhớ toàn cục căn lề 8 byte: đọc UTF-16 trực tiếp tại chỗ.
            decode_clipboard_text(std::slice::from_raw_parts(bytes.as_ptr().cast::<u16>(), bytes.len() / 2))
        } else {
            let units: Vec<u16> = (0..bytes.len() / 2)
                .map(|i| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]))
                .collect();
            decode_clipboard_text(&units)
        }
    })
    .flatten()
}

/// Khóa một `HGLOBAL` của clipboard và cho `f` mượn byte của nó (tối đa 1 MiB).
/// Clipboard vẫn giữ quyền sở hữu; ta chỉ khóa và mở khóa.
unsafe fn with_locked<R>(handle: HANDLE, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    let mem = HGLOBAL(handle.0);
    let size = GlobalSize(mem).min(MAX_TEXT_UNITS * 2);
    let ptr = GlobalLock(mem) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let r = f(std::slice::from_raw_parts(ptr, size));
    let _ = GlobalUnlock(mem);
    Some(r)
}

/// Văn bản clipboard UTF-16 cho tới ký tự NUL đầu tiên (hoặc hết bộ đệm).
/// Một cặp surrogate bị cắt do giới hạn kích thước sẽ bị bỏ thay vì thành U+FFFD.
fn decode_clipboard_text(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    let mut text = units[..end].to_vec();
    trim_split_surrogate(&mut text);
    if text.is_empty() {
        return None;
    }
    Some(String::from_utf16_lossy(&text))
}

/// Bỏ high surrogate lẻ ở cuối (do bị cắt cụt).
fn trim_split_surrogate(units: &mut Vec<u16>) {
    if units.last().is_some_and(|u| (0xD800..=0xDBFF).contains(u)) {
        units.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn only_a_nonzero_dword_lets_a_copy_in() {
        assert!(stays_out(&[0, 0, 0, 0]));
        assert!(!stays_out(&[1, 0, 0, 0]));
        assert!(stays_out(&[1, 0]), "ngắn: không hiểu được, mặc định từ chối");
        assert!(stays_out(&[]));
    }

    #[test]
    fn reads_up_to_the_nul() {
        let mut u = utf16("hello");
        u.push(0);
        u.extend(utf16("garbage after nul"));
        assert_eq!(decode_clipboard_text(&u).as_deref(), Some("hello"));
    }

    #[test]
    fn missing_nul_reads_the_whole_buffer() {
        assert_eq!(decode_clipboard_text(&utf16("no terminator")).as_deref(), Some("no terminator"));
    }

    #[test]
    fn empty_text_is_none() {
        assert_eq!(decode_clipboard_text(&[0, 65, 66]), None);
        assert_eq!(decode_clipboard_text(&[]), None);
    }

    #[test]
    fn split_surrogate_pair_is_dropped() {
        let mut u = utf16("ok \u{1F600}");
        u.pop(); // cắt mất low surrogate, giống như khi bị giới hạn kích thước
        assert_eq!(decode_clipboard_text(&u).as_deref(), Some("ok "));
    }

    fn dib_header(w: i32, h: i32, bpp: u16, compression: u32, extra: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; 40 + extra.len()];
        let hdr_size = if compression == 3 && extra.len() >= 16 { 56u32 } else { 40u32 };
        buf[0..4].copy_from_slice(&hdr_size.to_le_bytes());
        buf[4..8].copy_from_slice(&w.to_le_bytes());
        buf[8..12].copy_from_slice(&h.to_le_bytes());
        buf[12..14].copy_from_slice(&1u16.to_le_bytes());
        buf[14..16].copy_from_slice(&bpp.to_le_bytes());
        buf[16..20].copy_from_slice(&compression.to_le_bytes());
        buf[40..].copy_from_slice(extra);
        buf
    }

    #[test]
    fn decode_dib_32bit_bottom_up_zero_alpha_becomes_opaque() {
        let mut dib = dib_header(2, 2, 32, 0, &[]);
        // Hàng dưới: đỏ, xanh lá; hàng trên: xanh dương, trắng (mọi alpha = 0).
        dib.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0]);
        dib.extend_from_slice(&[255, 0, 0, 0, 255, 255, 255, 0]);
        let img = decode_dib(&dib).unwrap();
        assert_eq!(img.dimensions(), (2, 2));
        assert_eq!(img.get_pixel(0, 0).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [255, 255, 255, 255]);
        assert_eq!(img.get_pixel(0, 1).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 1).0, [0, 255, 0, 255]);
    }

    #[test]
    fn decode_dib_32bit_top_down_preserves_real_alpha() {
        let mut dib = dib_header(1, -2, 32, 0, &[]);
        dib.extend_from_slice(&[10, 20, 30, 128]);
        dib.extend_from_slice(&[40, 50, 60, 0]);
        let img = decode_dib(&dib).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [30, 20, 10, 128]);
        assert_eq!(img.get_pixel(0, 1).0, [60, 50, 40, 0]);
    }

    #[test]
    fn decode_dib_24bit_handles_padded_stride() {
        let mut dib = dib_header(1, 2, 24, 0, &[]);
        // Stride cho 1px * 24bpp = 4 byte (3 BGR + 1 pad).
        dib.extend_from_slice(&[1, 2, 3, 0xAA]); // hàng dưới (y=1)
        dib.extend_from_slice(&[4, 5, 6, 0xBB]); // hàng trên (y=0)
        let img = decode_dib(&dib).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [6, 5, 4, 255]);
        assert_eq!(img.get_pixel(0, 1).0, [3, 2, 1, 255]);
    }

    #[test]
    fn decode_dib_bitfields_and_invalid() {
        let mut extra = Vec::new();
        extra.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // R
        extra.extend_from_slice(&0x0000_FF00u32.to_le_bytes()); // G
        extra.extend_from_slice(&0x0000_00FFu32.to_le_bytes()); // B
        extra.extend_from_slice(&0xFF00_0000u32.to_le_bytes()); // A
        let mut dib = dib_header(1, -1, 32, 3, &extra);
        dib.extend_from_slice(&0x80_11_22_33u32.to_le_bytes());
        let img = decode_dib(&dib).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [0x11, 0x22, 0x33, 0x80]);

        assert!(decode_dib(&[0u8; 10]).is_none());
        assert!(decode_dib(&dib_header(0, 1, 32, 0, &[])).is_none());
        assert!(decode_dib(&dib_header(2, 2, 16, 0, &[])).is_none());
    }

    #[test]
    fn make_clip_thumbnail_scales_and_premultiplies() {
        let mut rgba = image::RgbaImage::new(200, 100);
        for px in rgba.pixels_mut() {
            *px = image::Rgba([200, 100, 50, 128]);
        }
        let thumb = make_clip_thumbnail(&rgba);
        assert!(thumb.width <= CLIP_THUMB_MAX_W && thumb.height <= CLIP_THUMB_MAX_H);
        assert_eq!(thumb.width, 56);
        assert_eq!(thumb.height, 28);
        assert_eq!(thumb.pixels.len(), (thumb.width * thumb.height * 4) as usize);
        // Kiểm tra BGRA premultiplied.
        assert_eq!(thumb.pixels[3], 128);
        assert!(thumb.pixels[2] < 200);
    }
}
