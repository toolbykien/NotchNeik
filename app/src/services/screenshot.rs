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
