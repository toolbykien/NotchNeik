//! Dịch vụ quay màn hình / quay vùng chọn thành ảnh động GIF89a (10 fps),
//! sử dụng bộ mã hóa LZW thuần Rust `notchneik_core::capture::gif`.

use crate::events::{AppEvent, EventSink};
use notchneik_core::capture::gif::{downscale_rgba, GifEncoder};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, RGBQUAD, SRCCOPY,
};

const MAX_RECORD_S: u32 = 180;
const FRAME_INTERVAL: Duration = Duration::from_millis(100); // 10 fps
const FRAME_DELAY_CS: u16 = 10;
const MAX_GIF_WIDTH: u32 = 960;

#[derive(Clone, Copy, Debug)]
pub struct RecordRegion {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub struct RecorderHandle {
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RecorderHandle {
    pub fn start(region: RecordRegion, out_path: PathBuf, sink: EventSink) -> std::io::Result<Self> {
        if region.w < 4 || region.h < 4 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "region too small"));
        }
        let paused = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let p_flag = Arc::clone(&paused);
        let s_flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("notchneik-recorder".into())
            .spawn(move || record_main(region, out_path, sink, p_flag, s_flag))?;
        Ok(Self {
            paused,
            stop,
            thread: Some(thread),
        })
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
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Đường dẫn lưu tệp GIF mặc định (thư mục Pictures hoặc cache/recordings).
pub fn default_record_path() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Pictures"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| crate::paths::cache_dir().join("recordings"));
    let _ = fs::create_dir_all(&base);
    let t = crate::clock::local_now();
    base.join(format!(
        "NotchNeik-rec-{:04}{:02}{:02}-{:02}{:02}{:02}.gif",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    ))
}

struct GdiCapture {
    screen_dc: HDC,
    mem_dc: HDC,
    bmp: HBITMAP,
    old_obj: HGDIOBJ,
    w: i32,
    h: i32,
    buf: Vec<u8>,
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
            let bmp = CreateCompatibleBitmap(screen_dc, wi, hi);
            if bmp.is_invalid() {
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
                buf: vec![0u8; (w * h * 4) as usize],
            })
        }
    }

    fn grab_rgba(&mut self, x: i32, y: i32) -> Option<&[u8]> {
        unsafe {
            BitBlt(self.mem_dc, 0, 0, self.w, self.h, self.screen_dc, x, y, SRCCOPY | CAPTUREBLT).ok()?;
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.w,
                    biHeight: -self.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                bmiColors: [RGBQUAD::default()],
            };
            let lines = GetDIBits(
                self.mem_dc,
                self.bmp,
                0,
                self.h as u32,
                Some(self.buf.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if lines == 0 {
                return None;
            }
        }
        // BGRA -> RGBA.
        for px in self.buf.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        Some(&self.buf)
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

fn record_main(region: RecordRegion, out_path: PathBuf, sink: EventSink, paused: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    let Some(mut cap) = GdiCapture::new(region.w, region.h) else {
        sink.send(AppEvent::RecordSaved(Err("Could not initialize screen capture".into())));
        return;
    };
    let file = match File::create(&out_path) {
        Ok(f) => f,
        Err(e) => {
            sink.send(AppEvent::RecordSaved(Err(format!("Create file failed: {e}"))));
            return;
        }
    };
    let out_w = region.w.min(MAX_GIF_WIDTH);
    let out_h = if region.w > MAX_GIF_WIDTH {
        ((region.h as u64 * out_w as u64) / region.w as u64).max(1) as u32
    } else {
        region.h
    };
    let mut enc = match GifEncoder::new(BufWriter::new(file), out_w as u16, out_h as u16) {
        Ok(e) => e,
        Err(e) => {
            sink.send(AppEvent::RecordSaved(Err(format!("GIF header failed: {e}"))));
            return;
        }
    };

    let mut elapsed_frames: u32 = 0;
    let mut last_sent_s: u32 = u32::MAX;
    let mut last_paused = false;
    sink.send(AppEvent::RecordTick {
        elapsed_s: 0,
        paused: false,
    });

    while !stop.load(Ordering::Relaxed) {
        let tick_start = Instant::now();
        let is_paused = paused.load(Ordering::Relaxed);
        if is_paused != last_paused {
            last_paused = is_paused;
            sink.send(AppEvent::RecordTick {
                elapsed_s: elapsed_frames / 10,
                paused: is_paused,
            });
        }
        if !is_paused {
            if let Some(rgba) = cap.grab_rgba(region.x, region.y) {
                let write_res = if region.w > MAX_GIF_WIDTH {
                    let (scaled, _, _) = downscale_rgba(rgba, region.w, region.h, MAX_GIF_WIDTH);
                    enc.add_frame(&scaled, FRAME_DELAY_CS)
                } else {
                    enc.add_frame(rgba, FRAME_DELAY_CS)
                };
                if let Err(e) = write_res {
                    sink.send(AppEvent::RecordSaved(Err(format!("GIF encode failed: {e}"))));
                    return;
                }
                elapsed_frames += 1;
                let s = elapsed_frames / 10;
                if s != last_sent_s {
                    last_sent_s = s;
                    sink.send(AppEvent::RecordTick {
                        elapsed_s: s,
                        paused: false,
                    });
                }
                if s >= MAX_RECORD_S {
                    break;
                }
            }
        }
        let spent = tick_start.elapsed();
        if spent < FRAME_INTERVAL {
            std::thread::sleep(FRAME_INTERVAL - spent);
        }
    }

    match enc.finish() {
        Ok(_) => sink.send(AppEvent::RecordSaved(Ok(out_path.to_string_lossy().into_owned()))),
        Err(e) => sink.send(AppEvent::RecordSaved(Err(format!("GIF finish failed: {e}")))),
    }
}
