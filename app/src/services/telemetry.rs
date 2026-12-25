//! Dịch vụ giám sát hệ thống nền (CPU, RAM, GPU VRAM, tốc độ mạng).
//! Chỉ chạy khi bật cả công tắc Telemetry và trang Dashboard.

use crate::events::{AppEvent, EventSink};
use notchneik_core::telemetry::{cpu_percent, TelemetrySnapshot};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};
use windows::Win32::NetworkManagement::IpHelper::{GetIfTable, MIB_IFTABLE};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

const MIB_IF_TYPE_LOOPBACK: u32 = 24;

pub struct TelemetryService {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TelemetryService {
    pub fn start(sink: EventSink) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("notchneik-telemetry".into())
            .spawn(move || worker_main(sink, flag))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for TelemetryService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn filetime_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn sample_cpu() -> Option<(u64, u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    Some((filetime_u64(idle), filetime_u64(kernel), filetime_u64(user)))
}

fn sample_ram() -> (f32, f32, f32) {
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_err() {
        return (0.0, 0.0, 0.0);
    }
    let total = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
    let avail = ms.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
    let used = (total - avail).max(0.0);
    (ms.dwMemoryLoad as f32, used as f32, total as f32)
}

fn sample_net_bytes() -> Option<(u64, u64)> {
    let mut size = 0u32;
    let _ = unsafe { GetIfTable(None, &mut size, false) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let rc = unsafe { GetIfTable(Some(buf.as_mut_ptr() as *mut MIB_IFTABLE), &mut size, false) };
    if rc != 0 {
        return None;
    }
    let table = unsafe { &*(buf.as_ptr() as *const MIB_IFTABLE) };
    let count = table.dwNumEntries as usize;
    let row_size = std::mem::size_of_val(&table.table[0]);
    let base = table.table.as_ptr();
    let max_rows = (buf.len().saturating_sub(std::mem::size_of::<u32>())) / row_size.max(1);
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    for i in 0..count.min(max_rows) {
        let row = unsafe { &*base.add(i) };
        if row.dwType == MIB_IF_TYPE_LOOPBACK {
            continue;
        }
        rx_total = rx_total.saturating_add(row.dwInOctets as u64);
        tx_total = tx_total.saturating_add(row.dwOutOctets as u64);
    }
    Some((rx_total, tx_total))
}

fn sample_gpu_vram_pct() -> Option<f32> {
    use windows::core::Interface;
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };
    let adapter = unsafe { factory.EnumAdapters1(0).ok()? };
    let adapter3: IDXGIAdapter3 = adapter.cast().ok()?;
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    unsafe {
        adapter3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()?;
    }
    if info.Budget == 0 {
        return None;
    }
    Some(((info.CurrentUsage as f64 / info.Budget as f64) * 100.0).clamp(0.0, 100.0) as f32)
}

fn worker_main(sink: EventSink, stop: Arc<AtomicBool>) {
    crate::services::background_thread();
    let mut prev_cpu = sample_cpu();
    let mut prev_net = sample_net_bytes();
    let mut prev_t = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        for _ in 0..20 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let now = Instant::now();
        let dt = now.duration_since(prev_t).as_secs_f32().max(0.1);
        prev_t = now;

        let cur_cpu = sample_cpu();
        let cpu_pct = match (prev_cpu, cur_cpu) {
            (Some((pi, pk, pu)), Some((i, k, u))) => cpu_percent(pi, pk, pu, i, k, u),
            _ => 0.0,
        };
        prev_cpu = cur_cpu;

        let (ram_pct, ram_used_gb, ram_total_gb) = sample_ram();

        let cur_net = sample_net_bytes();
        let (net_down_kbps, net_up_kbps) = match (prev_net, cur_net) {
            (Some((pr, pt)), Some((r, t))) => {
                let dr = r.saturating_sub(pr) as f32 / 1024.0 / dt;
                let dt_b = t.saturating_sub(pt) as f32 / 1024.0 / dt;
                (dr, dt_b)
            }
            _ => (0.0, 0.0),
        };
        prev_net = cur_net;

        let gpu_vram_pct = sample_gpu_vram_pct();
        sink.send(AppEvent::Telemetry(TelemetrySnapshot {
            cpu_pct,
            ram_pct,
            ram_used_gb,
            ram_total_gb,
            gpu_vram_pct,
            net_down_kbps,
            net_up_kbps,
        }));
    }
}
