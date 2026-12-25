//! Chụp màn hình đang hoạt động bằng Win32 GDI, mã hóa PNG và hộp thoại lưu tệp.

use crate::gfx::{Image, ImageData};
use std::io::Cursor;
use std::path::PathBuf;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, MonitorFromPoint,
    MonitorFromWindow, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, RGBQUAD, SRCCOPY,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SYSTEM_METRICS_INDEX,
};

/// Ảnh chụp một màn hình: giữ cả RGBA cho rasterizer/OCR/PNG lẫn BGRA sẵn sàng vẽ Direct2D.
#[derive(Clone, Debug)]
pub struct CapturedScreen {
    pub rgba: image::RgbaImage,
    pub bgra_image: Image,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub origin_x: i32,
    pub origin_y: i32,
}

/// Chụp toàn bộ màn hình đang chứa con trỏ chuột (fallback cửa sổ foreground rồi màn hình chính).
pub fn capture_active_monitor() -> Result<CapturedScreen, String> {
    struct ScreenDc(HDC);
    impl Drop for ScreenDc {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    ReleaseDC(None, self.0);
                }
            }
        }
    }
    struct MemDc(HDC);
    impl Drop for MemDc {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
    }
    struct Bitmap(HBITMAP);
    impl Drop for Bitmap {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(self.0 .0));
                }
            }
        }
    }
    struct SelectedObj {
        dc: HDC,
        old: HGDIOBJ,
    }
    impl Drop for SelectedObj {
        fn drop(&mut self) {
            if !self.dc.is_invalid() && !self.old.is_invalid() {
                unsafe {
                    SelectObject(self.dc, self.old);
                }
            }
        }
    }

    unsafe {
        let mut pt = POINT::default();
        let hmon = if GetCursorPos(&mut pt).is_ok() {
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        } else {
            let fg = GetForegroundWindow();
            if !fg.0.is_null() {
                MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
            }
        };

        let mut x = 0i32;
        let mut y = 0i32;
        let mut w = 0i32;
        let mut h = 0i32;
        let mut scale_factor = 1.0f32;
        if !hmon.is_invalid() {
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                x = mi.rcMonitor.left;
                y = mi.rcMonitor.top;
                w = mi.rcMonitor.right - mi.rcMonitor.left;
                h = mi.rcMonitor.bottom - mi.rcMonitor.top;
            }
            let (mut dx, mut dy) = (96u32, 96u32);
            if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
                scale_factor = (dx as f32 / 96.0).clamp(0.75, 4.0);
            }
        }
        if w <= 0 || h <= 0 {
            x = 0;
            y = 0;
            w = GetSystemMetrics(SM_CXSCREEN);
            h = GetSystemMetrics(SM_CYSCREEN);
        }
        if w <= 0 || h <= 0 {
            x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            h = GetSystemMetrics(SYSTEM_METRICS_INDEX(79)); // SM_CYVIRTUALSCREEN
        }
        if w <= 0 || h <= 0 {
            return Err("Could not determine screen dimensions".to_string());
        }

        let screen_dc = ScreenDc(GetDC(None));
        if screen_dc.0.is_invalid() {
            return Err("GetDC failed".to_string());
        }
        let mem_dc = MemDc(CreateCompatibleDC(screen_dc.0));
        if mem_dc.0.is_invalid() {
            return Err("CreateCompatibleDC failed".to_string());
        }
        let bitmap = Bitmap(CreateCompatibleBitmap(screen_dc.0, w, h));
        if bitmap.0.is_invalid() {
            return Err("CreateCompatibleBitmap failed".to_string());
        }
        let old_obj = SelectObject(mem_dc.0, HGDIOBJ(bitmap.0 .0));
        if old_obj.is_invalid() {
            return Err("SelectObject failed".to_string());
        }
        let selected = SelectedObj {
            dc: mem_dc.0,
            old: old_obj,
        };
        BitBlt(mem_dc.0, 0, 0, w, h, screen_dc.0, x, y, SRCCOPY | CAPTUREBLT).map_err(|e| format!("BitBlt failed: {e}"))?;
        drop(selected);

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            bmiColors: [RGBQUAD::default()],
        };
        let byte_len = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "Screen buffer overflow".to_string())?;
        let mut bgra = vec![0u8; byte_len];
        let lines = GetDIBits(
            mem_dc.0,
            bitmap.0,
            0,
            h as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if lines == 0 {
            return Err("GetDIBits returned 0 scan lines".to_string());
        }

        let mut rgba_buf = Vec::with_capacity(byte_len);
        for px in bgra.as_chunks_mut::<4>().0.iter_mut() {
            px[3] = 255;
            rgba_buf.push(px[2]);
            rgba_buf.push(px[1]);
            rgba_buf.push(px[0]);
            rgba_buf.push(255);
        }
        let rgba = image::RgbaImage::from_raw(w as u32, h as u32, rgba_buf).ok_or_else(|| "Invalid RGBA buffer size".to_string())?;
        let bgra_image = ImageData::new(w as u32, h as u32, bgra);

        Ok(CapturedScreen {
            rgba,
            bgra_image,
            width: w as u32,
            height: h as u32,
            scale_factor,
            origin_x: x,
            origin_y: y,
        })
    }
}

/// Ghép bitmap Notch (BGRA premultiplied) lên ảnh chụp màn hình tại tọa độ
/// màn hình `(dst_x_screen, dst_y_screen)` bằng phép trộn alpha Porter-Duff `src-over`.
pub fn composite_premul_bgra(screen: &mut CapturedScreen, src_bgra: &[u8], src_w: u32, src_h: u32, dst_x_screen: i32, dst_y_screen: i32) {
    let needed = (src_w as usize).saturating_mul(src_h as usize).saturating_mul(4);
    if src_w == 0 || src_h == 0 || src_bgra.len() < needed {
        return;
    }
    let dx0 = dst_x_screen - screen.origin_x;
    let dy0 = dst_y_screen - screen.origin_y;
    let sw = screen.width as i32;
    let sh = screen.height as i32;

    let clip_left = dx0.max(0);
    let clip_top = dy0.max(0);
    let clip_right = (dx0 + src_w as i32).min(sw);
    let clip_bottom = (dy0 + src_h as i32).min(sh);
    if clip_left >= clip_right || clip_top >= clip_bottom {
        return;
    }

    let rgba_raw = screen.rgba.as_mut();
    let row_bytes = (sw as usize) * 4;
    let mut modified = false;
    for sy in clip_top..clip_bottom {
        let src_y = (sy - dy0) as usize;
        let dst_row = (sy as usize) * row_bytes;
        for sx in clip_left..clip_right {
            let src_x = (sx - dx0) as usize;
            let si = (src_y * src_w as usize + src_x) * 4;
            let a = src_bgra[si + 3] as u32;
            if a == 0 {
                continue;
            }
            let sb = src_bgra[si] as u32;
            let sg = src_bgra[si + 1] as u32;
            let sr = src_bgra[si + 2] as u32;
            let di = dst_row + (sx as usize) * 4;
            let inv_a = 255 - a;
            rgba_raw[di] = (sr + (rgba_raw[di] as u32 * inv_a + 127) / 255).min(255) as u8;
            rgba_raw[di + 1] = (sg + (rgba_raw[di + 1] as u32 * inv_a + 127) / 255).min(255) as u8;
            rgba_raw[di + 2] = (sb + (rgba_raw[di + 2] as u32 * inv_a + 127) / 255).min(255) as u8;
            rgba_raw[di + 3] = 255;
            modified = true;
        }
    }

    if modified {
        let mut bgra = Vec::with_capacity(rgba_raw.len());
        for &[r, g, b, _] in rgba_raw.as_chunks::<4>().0 {
            bgra.extend_from_slice(&[b, g, r, 255]);
        }
        screen.bgra_image = ImageData::new(screen.width, screen.height, bgra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_blends_premul_alpha_and_clips_bounds() {
        let rgba = image::RgbaImage::from_pixel(4, 4, image::Rgba([100, 100, 100, 255]));
        let bgra_image = ImageData::new(4, 4, vec![100, 100, 100, 255].repeat(16));
        let mut screen = CapturedScreen {
            rgba,
            bgra_image,
            width: 4,
            height: 4,
            scale_factor: 1.0,
            origin_x: 10,
            origin_y: 20,
        };
        // 2x1: left transparent, right 50% red premul (r=128,g=0,b=0,a=128) in BGRA
        let src = [0, 0, 0, 0, 0, 0, 128, 128];
        composite_premul_bgra(&mut screen, &src, 2, 1, 10, 20);
        // Transparent pixel unchanged
        assert_eq!(*screen.rgba.get_pixel(0, 0), image::Rgba([100, 100, 100, 255]));
        // Half-alpha red over (100, 100, 100)
        let p = *screen.rgba.get_pixel(1, 0);
        assert!((p[0] as i32 - 178).abs() <= 1);
        assert!((p[1] as i32 - 50).abs() <= 1);
        assert!((p[2] as i32 - 50).abs() <= 1);
        assert_eq!(p[3], 255);
        // Outside screen clipped harmlessly
        composite_premul_bgra(&mut screen, &src, 2, 1, 999, 999);
    }
}

/// Mã hóa ảnh RGBA thành bytes PNG.
pub fn encode_png(rgba: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    rgba.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(out)
}

/// Tên tệp PNG mặc định theo thời gian hiện tại.
pub fn default_filename() -> String {
    let t = crate::clock::local_now();
    format!(
        "NotchNeik_{:04}{:02}{:02}_{:02}{:02}{:02}.png",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// Mở hộp thoại lưu tệp PNG của Windows (`IFileSaveDialog`).
pub fn save_png_dialog(owner: HWND, default_name: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC {
            pszName: w!("PNG Image (*.png)"),
            pszSpec: w!("*.png"),
        }];
        let _ = dialog.SetFileTypes(&filter);
        let _ = dialog.SetDefaultExtension(w!("png"));
        let _ = dialog.SetFileName(&HSTRING::from(default_name));
        if let Ok(opts) = dialog.GetOptions() {
            let _ = dialog.SetOptions(opts | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM);
        }
        if dialog.Show(owner).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr.to_string().ok().map(PathBuf::from);
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0.cast()));
        path
    }
}
