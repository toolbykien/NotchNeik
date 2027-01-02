//! Quản lý vòng đời tiến trình con `--sing-worker`:
//! - Mặc định ưu tiên chạy trên **GPU qua DirectML** (tương thích mọi GPU DX12: NVIDIA, AMD, Intel).
//! - Nếu GPU không khởi tạo được, treo quá hạn hoặc reset driver giữa bài hát, tự động chuyển mềm
//!   sang **ONNX Runtime CPU** (lưu dấu `cpu-fallback`) và tách lại đúng đoạn đó mà không rớt mẫu.
//! - Gắn tiến trình con vào **Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`)** để tiến trình
//!   con luôn kết thúc ngay khi ứng dụng thoát, kể cả khi bị đóng cưỡng bức.

use super::{proto, SingModel};
use std::io::{BufReader, BufWriter};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionBackend {
    Cpu = 0,
    DirectMl = 1,
}

impl ExecutionBackend {
    pub fn preferred() -> Self {
        if cfg!(windows) {
            Self::DirectMl
        } else {
            Self::Cpu
        }
    }

    pub fn cli_name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::DirectMl => "dml",
        }
    }

    pub fn ui_label(self) -> &'static str {
        match self {
            Self::Cpu => "ONNX CPU",
            Self::DirectMl => "DirectML GPU",
        }
    }

    pub fn from_cli(s: &str) -> Option<Self> {
        match s {
            "cpu" => Some(Self::Cpu),
            "dml" => Some(Self::DirectMl),
            _ => None,
        }
    }

    pub fn code(self) -> u32 {
        self as u32
    }
}

pub trait WorkerConnection: Send {
    fn separate_segment(&mut self, sample_rate: u32, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String>;
}

pub type WorkerSpawner = Box<dyn FnMut(ExecutionBackend) -> Result<Box<dyn WorkerConnection>, String> + Send>;

pub struct WorkerClient {
    spawner: WorkerSpawner,
    active: Option<Box<dyn WorkerConnection>>,
    preferred: ExecutionBackend,
    force_cpu: bool,
    on_cpu_fallback: Box<dyn FnMut() + Send>,
}

impl WorkerClient {
    pub fn new(spawner: WorkerSpawner, preferred: ExecutionBackend, force_cpu: bool, on_cpu_fallback: Box<dyn FnMut() + Send>) -> Self {
        Self {
            spawner,
            active: None,
            preferred,
            force_cpu: force_cpu || preferred == ExecutionBackend::Cpu,
            on_cpu_fallback,
        }
    }

    pub fn active_backend(&self) -> ExecutionBackend {
        if self.force_cpu {
            ExecutionBackend::Cpu
        } else {
            self.preferred
        }
    }

    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    pub fn stop(&mut self) {
        self.active = None;
    }

    fn switch_to_cpu(&mut self, reason: &str) {
        crate::pwarn!(
            "sing: {} worker failed ({reason}), falling back to ONNX CPU",
            self.active_backend().cli_name()
        );
        self.force_cpu = true;
        (self.on_cpu_fallback)();
    }

    pub fn ensure_started(&mut self, still_wanted: &dyn Fn() -> bool) -> Result<(), String> {
        let mut last_err = None;
        for _ in 0..2 {
            if !still_wanted() {
                return Err(last_err.unwrap_or_else(|| "sing: cancelled".to_string()));
            }
            if self.active.is_some() {
                return Ok(());
            }
            let backend = self.active_backend();
            match (self.spawner)(backend) {
                Ok(conn) => {
                    self.active = Some(conn);
                    return Ok(());
                }
                Err(e) if backend != ExecutionBackend::Cpu && still_wanted() => {
                    self.switch_to_cpu(&e);
                    last_err = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last_err.unwrap_or_else(|| "sing: worker unavailable".to_string()))
    }

    pub fn separate(
        &mut self,
        sample_rate: u32,
        left: &[f32],
        right: &[f32],
        still_wanted: &dyn Fn() -> bool,
    ) -> Result<(Vec<f32>, Vec<f32>), String> {
        let mut last_err = None;
        for _ in 0..3 {
            if !still_wanted() {
                return Err(last_err.unwrap_or_else(|| "sing: cancelled".to_string()));
            }
            let backend = self.active_backend();
            if self.active.is_none() {
                match (self.spawner)(backend) {
                    Ok(conn) => self.active = Some(conn),
                    Err(e) if backend != ExecutionBackend::Cpu && still_wanted() => {
                        self.switch_to_cpu(&e);
                        last_err = Some(e);
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            let Some(conn) = self.active.as_mut() else {
                continue;
            };
            match conn.separate_segment(sample_rate, left, right) {
                Ok(vocals) => return Ok(vocals),
                Err(e) => {
                    self.active = None;
                    if !still_wanted() {
                        return Err(e);
                    }
                    if backend != ExecutionBackend::Cpu {
                        self.switch_to_cpu(&e);
                    } else {
                        crate::pwarn!("sing: CPU worker error: {e}");
                    }
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| "sing: worker unavailable".to_string()))
    }
}

pub struct ChildWorkerConn {
    child: Arc<Mutex<Child>>,
    stdin: BufWriter<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl Drop for ChildWorkerConn {
    fn drop(&mut self) {
        let mut guard = self.child.lock().unwrap_or_else(|p| p.into_inner());
        let _ = guard.kill();
        let _ = guard.wait();
    }
}

impl ChildWorkerConn {
    fn format_exit_status(&self) -> String {
        for _ in 0..10 {
            if let Ok(Some(status)) = self.child.lock().unwrap_or_else(|p| p.into_inner()).try_wait() {
                return format!(" ({status})");
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        String::new()
    }
}

impl WorkerConnection for ChildWorkerConn {
    fn separate_segment(&mut self, sample_rate: u32, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
        let io_res = proto::write_segment_request(&mut self.stdin, sample_rate, left, right)
            .and_then(|()| proto::read_vocal_response(&mut self.stdout, left.len()));
        io_res.map_err(|e| {
            let status = self.format_exit_status();
            format!("sing: worker process terminated{status}: {e}")
        })
    }
}

#[cfg(windows)]
fn attach_to_kill_on_close_job(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    static JOB_HANDLE: OnceLock<usize> = OnceLock::new();
    let job_raw = *JOB_HANDLE.get_or_init(|| {
        let created = unsafe {
            CreateJobObjectW(None, PCWSTR::null()).and_then(|h| {
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                match SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    std::ptr::addr_of!(info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) {
                    Ok(()) => Ok(h),
                    Err(err) => {
                        let _ = CloseHandle(h);
                        Err(err)
                    }
                }
            })
        };
        match created {
            Ok(h) => h.0 as usize,
            Err(e) => {
                crate::pwarn!("sing: CreateJobObjectW failed: {e}");
                0
            }
        }
    });

    if job_raw != 0 {
        let job_h = HANDLE(job_raw as *mut core::ffi::c_void);
        let proc_h = HANDLE(child.as_raw_handle());
        if let Err(e) = unsafe { AssignProcessToJobObject(job_h, proc_h) } {
            crate::pwarn!("sing: AssignProcessToJobObject failed: {e}");
        }
    }
}

pub fn cpu_worker_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| (n.get() * 3) / 4).clamp(4, 8)
}

pub fn spawn_worker_process(
    backend: ExecutionBackend,
    model: &SingModel,
    watchdog_slot: &Mutex<Option<Arc<Mutex<Child>>>>,
) -> Result<Box<dyn WorkerConnection>, String> {
    let base_dir = super::sing_dir();
    let _ = std::fs::create_dir_all(&base_dir);
    let rt_dir = super::install::runtime_dir(&base_dir);
    let m_path = super::install::model_file_path(&base_dir, model);
    let exe = std::env::current_exe().map_err(|e| format!("sing: current_exe: {e}"))?;

    let _ = std::fs::rename(base_dir.join("worker.log"), base_dir.join("worker.old.log"));
    let stderr_log = std::fs::File::create(base_dir.join("worker.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());

    let mut cmd = Command::new(exe);
    cmd.arg(super::worker::WORKER_CLI_FLAG)
        .arg(&rt_dir)
        .arg(&m_path)
        .arg(model.id)
        .arg(backend.cli_name())
        .arg(cpu_worker_threads().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr_log);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| format!("sing: spawn worker: {e}"))?;
    #[cfg(windows)]
    attach_to_kill_on_close_job(&child);

    let stdin = BufWriter::with_capacity(1 << 20, child.stdin.take().ok_or_else(|| "sing: missing worker stdin".to_string())?);
    let stdout = BufReader::with_capacity(
        1 << 20,
        child.stdout.take().ok_or_else(|| "sing: missing worker stdout".to_string())?,
    );
    let shared_child = Arc::new(Mutex::new(child));
    if let Ok(mut slot) = watchdog_slot.lock() {
        *slot = Some(Arc::clone(&shared_child));
    }

    let mut conn = ChildWorkerConn {
        child: shared_child,
        stdin,
        stdout,
    };
    let ready_code = proto::read_worker_ready(&mut conn.stdout).map_err(|e| {
        let exit = conn.format_exit_status();
        format!("sing: {} worker failed startup{exit}: {e}", backend.cli_name())
    })?;
    if ready_code != backend.code() {
        return Err(format!("sing: worker reported backend {ready_code}, expected {}", backend.code()));
    }
    crate::pinfo!("sing: worker ready on {} ({})", backend.ui_label(), model.id);
    Ok(Box::new(conn))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockWorker {
        remaining_ok: Option<usize>,
    }

    impl WorkerConnection for MockWorker {
        fn separate_segment(&mut self, _sr: u32, l: &[f32], r: &[f32]) -> Result<(Vec<f32>, Vec<f32>), String> {
            if let Some(rem) = &mut self.remaining_ok {
                if *rem == 0 {
                    return Err("simulated GPU reset".into());
                }
                *rem -= 1;
            }
            Ok((l.iter().map(|v| v * 0.5).collect(), r.iter().map(|v| v * 0.5).collect()))
        }
    }

    #[test]
    fn gpu_failure_automatically_falls_back_to_cpu_without_dropping_segment() {
        let history = Arc::new(Mutex::new(Vec::new()));
        let fb_count = Arc::new(AtomicUsize::new(0));
        let h_clone = Arc::clone(&history);
        let spawner: WorkerSpawner = Box::new(move |ep| {
            h_clone.lock().unwrap().push(ep);
            match ep {
                ExecutionBackend::DirectMl => Ok(Box::new(MockWorker { remaining_ok: Some(1) })),
                ExecutionBackend::Cpu => Ok(Box::new(MockWorker { remaining_ok: None })),
            }
        });
        let fb_clone = Arc::clone(&fb_count);
        let mut client = WorkerClient::new(
            spawner,
            ExecutionBackend::DirectMl,
            false,
            Box::new(move || {
                fb_clone.fetch_add(1, Ordering::Relaxed);
            }),
        );

        // Segment 1 succeeds on DirectML; Segment 2 crashes DirectML and retries seamlessly on CPU.
        for _ in 0..3 {
            let out = client.separate(44_100, &[1.0, 0.5], &[0.4, 0.2], &|| true).unwrap();
            assert_eq!(out, (vec![0.5, 0.25], vec![0.2, 0.1]));
        }
        assert_eq!(client.active_backend(), ExecutionBackend::Cpu);
        assert_eq!(fb_count.load(Ordering::Relaxed), 1);
        assert_eq!(*history.lock().unwrap(), vec![ExecutionBackend::DirectMl, ExecutionBackend::Cpu]);
    }

    #[test]
    fn cancelled_job_does_not_trigger_permanent_cpu_fallback() {
        let fb_count = Arc::new(AtomicUsize::new(0));
        let spawner: WorkerSpawner = Box::new(|_ep| Ok(Box::new(MockWorker { remaining_ok: Some(0) })));
        let fb_clone = Arc::clone(&fb_count);
        let mut client = WorkerClient::new(
            spawner,
            ExecutionBackend::DirectMl,
            false,
            Box::new(move || {
                fb_clone.fetch_add(1, Ordering::Relaxed);
            }),
        );
        let flag = std::sync::atomic::AtomicBool::new(true);
        let res = client.separate(44_100, &[1.0], &[1.0], &|| flag.swap(false, Ordering::Relaxed));
        assert!(res.is_err());
        assert_eq!(client.active_backend(), ExecutionBackend::DirectMl);
        assert_eq!(fb_count.load(Ordering::Relaxed), 0);
    }
}
