//! Tiến trình phụ nhẹ chạy quyền Admin qua Task Scheduler (`NotchNeikCaptureHelper`)
//! để bắt phím tắt chụp màn hình (đặc biệt là `PrtSc`) ngay cả khi cửa sổ quyền Admin
//! đang có tiêu điểm, trong khi tiến trình NotchNeik chính vẫn chạy ở quyền thường
//! (`asInvoker`) để giữ nguyên kéo-thả OLE.

use crate::events::{AppEvent, EventSink};
use crate::services::hotkey::{self, HotkeyEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_HIDE};

pub const TASK_NAME: &str = "NotchNeikCaptureHelper";
pub const ARG_RUN: &str = "--capture-helper";
pub const ARG_INSTALL: &str = "--install-capture-helper";
pub const ARG_UNINSTALL: &str = "--uninstall-capture-helper";

const HELPER_MUTEX: windows::core::PCWSTR = w!("Local\\NotchNeik.CaptureHelper");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RECONNECT_SLEEP: Duration = Duration::from_millis(1500);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
const AUTH_TIMEOUT: Duration = Duration::from_secs(2);
const SETUP_WAIT_MS: u32 = 30_000;

/// Trạng thái kết nối của tiến trình phụ chụp màn hình quyền Admin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureHelperState {
    #[default]
    Off,
    Busy,
    Waiting,
    Connected,
    NotElevated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct EndpointFile {
    port: u16,
    pid: u32,
    token: String,
    hide_combo: String,
    with_combo: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum MainToHelper {
    Reload { hide_combo: String, with_combo: String },
    Suspend { on: bool },
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
enum HelperToMain {
    Hello { token: String, pid: u32, elevated: bool },
    Status { hide_state: u8, with_state: u8 },
    Trigger { hide_notch: bool },
    Record { combo: String },
}

pub fn is_helper_cli(args: &[String]) -> bool {
    args.iter().any(|a| matches!(a.as_str(), ARG_RUN | ARG_INSTALL | ARG_UNINSTALL))
}

pub fn run_cli(args: &[String]) -> i32 {
    if args.iter().any(|a| a == ARG_INSTALL) {
        return run_install();
    }
    if args.iter().any(|a| a == ARG_UNINSTALL) {
        return run_uninstall();
    }
    if args.iter().any(|a| a == ARG_RUN) {
        return run_helper();
    }
    0
}

fn endpoint_path() -> PathBuf {
    crate::paths::cache_dir().join("capture_helper.json")
}

fn system_schtasks() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(root).join("System32").join("schtasks.exe")
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn encode_utf16le_bom(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + s.len() * 2);
    out.extend_from_slice(&[0xFF, 0xFE]);
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn build_task_xml(exe: &Path) -> String {
    let exe_str = exe.to_string_lossy();
    let dir_str = exe.parent().map(|d| d.to_string_lossy()).unwrap_or_default();
    let work_dir = if dir_str.is_empty() {
        String::new()
    } else {
        format!("\n      <WorkingDirectory>{}</WorkingDirectory>", xml_escape(&dir_str))
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
         <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
           <Triggers>\n\
             <LogonTrigger>\n\
               <Enabled>true</Enabled>\n\
               <Delay>PT30S</Delay>\n\
             </LogonTrigger>\n\
           </Triggers>\n\
           <Principals>\n\
             <Principal id=\"Author\">\n\
               <LogonType>InteractiveToken</LogonType>\n\
               <RunLevel>HighestAvailable</RunLevel>\n\
             </Principal>\n\
           </Principals>\n\
           <Settings>\n\
             <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n\
             <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n\
             <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n\
             <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\n\
             <Enabled>true</Enabled>\n\
           </Settings>\n\
           <Actions Context=\"Author\">\n\
             <Exec>\n\
               <Command>{cmd}</Command>\n\
               <Arguments>{ARG_RUN}</Arguments>{work_dir}\n\
             </Exec>\n\
           </Actions>\n\
         </Task>\n",
        cmd = xml_escape(&exe_str),
        work_dir = work_dir,
    )
}

fn is_process_elevated() -> bool {
    unsafe {
        let mut token = windows::Win32::Foundation::HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

fn task_exists() -> bool {
    Command::new(system_schtasks())
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run_install() -> i32 {
    if !is_process_elevated() {
        crate::perror!("capture_helper: install requires elevation");
        return 1;
    }
    let Ok(exe) = std::env::current_exe() else {
        crate::perror!("capture_helper: current_exe failed");
        return 1;
    };
    let xml = build_task_xml(&exe);
    let xml_path = crate::paths::cache_dir().join("capture_helper_task.xml");
    if let Some(parent) = xml_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = fs::write(&xml_path, encode_utf16le_bom(&xml)) {
        crate::perror!("capture_helper: write xml failed: {e}");
        return 1;
    }
    let schtasks = system_schtasks();
    let create = Command::new(&schtasks)
        .args(["/Create", "/TN", TASK_NAME, "/F", "/XML"])
        .arg(&xml_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&xml_path);
    match create {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            crate::perror!("capture_helper: schtasks /Create failed: {}", err.trim());
            return 1;
        }
        Err(e) => {
            crate::perror!("capture_helper: schtasks /Create spawn failed: {e}");
            return 1;
        }
    }
    let run = Command::new(&schtasks)
        .args(["/Run", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match run {
        Ok(out) if out.status.success() => {
            crate::pinfo!("capture_helper: task installed and started");
            0
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            crate::pwarn!("capture_helper: schtasks /Run failed: {}", err.trim());
            1
        }
        Err(e) => {
            crate::pwarn!("capture_helper: schtasks /Run spawn failed: {e}");
            1
        }
    }
}

fn run_uninstall() -> i32 {
    let schtasks = system_schtasks();
    match Command::new(schtasks)
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(out) if out.status.success() || !task_exists() => {
            crate::pinfo!("capture_helper: task removed");
            0
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            crate::pwarn!("capture_helper: schtasks /Delete failed: {}", err.trim());
            1
        }
        Err(e) => {
            crate::pwarn!("capture_helper: schtasks /Delete spawn failed: {e}");
            1
        }
    }
}

fn generate_token() -> String {
    let mut hasher = Sha256::new();
    for i in 0..4u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(i);
        hasher.update(h.finish().to_le_bytes());
    }
    hasher.update(std::process::id().to_le_bytes());
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    hasher.update(nanos.to_le_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

fn write_json_line<T: Serialize>(stream: &mut TcpStream, msg: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_string(msg).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()
}

fn write_endpoint_atomic(path: &Path, ep: &EndpointFile) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec(ep).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp, data)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(path);
        if let Err(e2) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(e2);
        }
        let _ = e;
    }
    Ok(())
}

fn run_helper() -> i32 {
    let _mutex = unsafe { CreateMutexW(None, true, HELPER_MUTEX) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        crate::pinfo!("capture_helper: already running; exiting");
        return 0;
    }
    let elevated = is_process_elevated();
    crate::pinfo!("capture_helper: started (elevated={elevated})");

    let active_writer: Arc<Mutex<Option<(u32, TcpStream)>>> = Arc::new(Mutex::new(None));
    let writer_cb = active_writer.clone();

    // Ngủ yên cho tới khi kết nối được với tiến trình chính.
    hotkey::set_delegated(true);
    hotkey::install_with_handler(
        move |ev| {
            let (main_pid, mut stream) = {
                let g = writer_cb.lock().unwrap_or_else(|e| e.into_inner());
                let Some((pid, s)) = g.as_ref() else {
                    return;
                };
                let Ok(cloned) = s.try_clone() else {
                    return;
                };
                (*pid, cloned)
            };
            let msg = match ev {
                HotkeyEvent::Trigger { hide_notch } => {
                    unsafe {
                        let _ = AllowSetForegroundWindow(main_pid);
                    }
                    HelperToMain::Trigger { hide_notch }
                }
                HotkeyEvent::Record(combo) => HelperToMain::Record { combo },
                HotkeyEvent::Status { hide_state, with_state } => HelperToMain::Status { hide_state, with_state },
            };
            let _ = write_json_line(&mut stream, &msg);
        },
        String::new(),
        String::new(),
    );

    let ep_path = endpoint_path();
    loop {
        let Some(ep) = fs::read(&ep_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<EndpointFile>(&b).ok())
        else {
            std::thread::sleep(RECONNECT_SLEEP);
            continue;
        };
        let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) else {
            std::thread::sleep(RECONNECT_SLEEP);
            continue;
        };
        let _ = stream.set_nodelay(true);
        let hello = HelperToMain::Hello {
            token: ep.token.clone(),
            pid: std::process::id(),
            elevated,
        };
        if write_json_line(&mut stream, &hello).is_err() {
            std::thread::sleep(RECONNECT_SLEEP);
            continue;
        }
        let Ok(read_stream) = stream.try_clone() else {
            std::thread::sleep(RECONNECT_SLEEP);
            continue;
        };
        {
            let mut g = active_writer.lock().unwrap_or_else(|e| e.into_inner());
            *g = Some((ep.pid, stream));
        }
        crate::pinfo!("capture_helper: connected to main pid={}", ep.pid);
        hotkey::set_suspended(false);

        let mut quit = false;
        let reader = BufReader::new(read_stream);
        for line in reader.lines() {
            let Ok(line) = line else {
                break;
            };
            let Ok(cmd) = serde_json::from_str::<MainToHelper>(&line) else {
                continue;
            };
            match cmd {
                MainToHelper::Reload { hide_combo, with_combo } => {
                    hotkey::set_delegated(false);
                    hotkey::reload(hide_combo, with_combo);
                }
                MainToHelper::Suspend { on } => {
                    hotkey::set_suspended(on);
                }
                MainToHelper::Quit => {
                    crate::pinfo!("capture_helper: quit requested");
                    quit = true;
                    break;
                }
            }
        }

        // Nhả toàn bộ hook & phím tắt ngay khi mất kết nối hoặc nhận lệnh thoát.
        hotkey::set_delegated(true);
        hotkey::set_suspended(false);
        {
            let mut g = active_writer.lock().unwrap_or_else(|e| e.into_inner());
            *g = None;
        }
        if quit {
            return 0;
        }
        crate::pinfo!("capture_helper: disconnected; waiting for main");
        std::thread::sleep(RECONNECT_SLEEP);
    }
}

/// Máy chủ loopback trong tiến trình NotchNeik chính giao tiếp với tiến trình phụ quyền Admin.
pub struct CaptureHelperHost {
    addr: SocketAddr,
    ep_path: PathBuf,
    stop: Arc<AtomicBool>,
    active: Arc<Mutex<Option<TcpStream>>>,
    suspended: Arc<AtomicBool>,
    combos: Arc<Mutex<(String, String)>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl CaptureHelperHost {
    pub fn start(sink: EventSink, hide_combo: String, with_combo: String) -> std::io::Result<Self> {
        Self::start_with(
            endpoint_path(),
            hide_combo,
            with_combo,
            Arc::new(move |ev| sink.send(ev)),
            Arc::new(hotkey::set_delegated),
            Arc::new(hotkey::set_remote_status),
        )
    }

    fn start_with(
        ep_path: PathBuf,
        hide_combo: String,
        with_combo: String,
        emit: Arc<dyn Fn(AppEvent) + Send + Sync>,
        set_delegated: Arc<dyn Fn(bool) + Send + Sync>,
        set_status: Arc<dyn Fn(u8, u8) + Send + Sync>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let token = generate_token();
        let ep = EndpointFile {
            port: addr.port(),
            pid: std::process::id(),
            token: token.clone(),
            hide_combo: hide_combo.clone(),
            with_combo: with_combo.clone(),
        };
        write_endpoint_atomic(&ep_path, &ep)?;

        let stop = Arc::new(AtomicBool::new(false));
        let active: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let suspended = Arc::new(AtomicBool::new(false));
        let combos = Arc::new(Mutex::new((hide_combo, with_combo)));

        let stop_t = stop.clone();
        let active_t = active.clone();
        let suspended_t = suspended.clone();
        let combos_t = combos.clone();
        let thread = std::thread::Builder::new().name("notchneik-capture-host".into()).spawn(move || {
            crate::services::background_thread();
            while !stop_t.load(Ordering::Relaxed) {
                let Ok((stream, _)) = listener.accept() else {
                    break;
                };
                if stop_t.load(Ordering::Relaxed) {
                    let _ = stream.shutdown(Shutdown::Both);
                    break;
                }
                let _ = stream.set_nodelay(true);
                let _ = stream.set_read_timeout(Some(AUTH_TIMEOUT));
                let Ok(reader_stream) = stream.try_clone() else {
                    continue;
                };
                let mut reader = BufReader::new(reader_stream);
                let mut first_line = String::new();
                if reader.read_line(&mut first_line).unwrap_or(0) == 0 {
                    continue;
                }
                let Ok(HelperToMain::Hello {
                    token: got_token,
                    pid: helper_pid,
                    elevated,
                }) = serde_json::from_str::<HelperToMain>(&first_line)
                else {
                    crate::pwarn!("capture_helper: rejected invalid hello");
                    continue;
                };
                if got_token != token {
                    crate::pwarn!("capture_helper: rejected mismatched token");
                    continue;
                }
                let _ = reader.get_ref().set_read_timeout(None);
                let Ok(mut writer) = stream.try_clone() else {
                    continue;
                };
                // Hủy đăng ký phím tắt cục bộ đồng bộ TRƯỚC khi lệnh cho helper đăng ký
                // để tránh xung đột `RegisterHotKey` khiến cả hai bên đều mất phím tắt.
                set_delegated(true);
                let (hc, wc) = combos_t.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let susp = suspended_t.load(Ordering::Relaxed);
                if write_json_line(
                    &mut writer,
                    &MainToHelper::Reload {
                        hide_combo: hc,
                        with_combo: wc,
                    },
                )
                .is_err()
                    || write_json_line(&mut writer, &MainToHelper::Suspend { on: susp }).is_err()
                {
                    set_delegated(false);
                    continue;
                }
                {
                    let mut g = active_t.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(old) = g.take() {
                        let _ = old.shutdown(Shutdown::Both);
                    }
                    *g = Some(writer);
                }
                crate::pinfo!("capture_helper: helper connected (pid={helper_pid}, elevated={elevated})");
                let state = if elevated {
                    CaptureHelperState::Connected
                } else {
                    CaptureHelperState::NotElevated
                };
                emit(AppEvent::CaptureHelperState(state));

                for line in reader.lines() {
                    if stop_t.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(line) = line else {
                        break;
                    };
                    let Ok(msg) = serde_json::from_str::<HelperToMain>(&line) else {
                        continue;
                    };
                    match msg {
                        HelperToMain::Hello { .. } => {}
                        HelperToMain::Status { hide_state, with_state } => {
                            set_status(hide_state, with_state);
                        }
                        HelperToMain::Trigger { hide_notch } => {
                            emit(AppEvent::StartCapture { hide_notch });
                        }
                        HelperToMain::Record { combo } => {
                            emit(AppEvent::RecordHotkey(combo));
                        }
                    }
                }

                {
                    let mut g = active_t.lock().unwrap_or_else(|e| e.into_inner());
                    *g = None;
                }
                set_delegated(false);
                if !stop_t.load(Ordering::Relaxed) {
                    crate::pinfo!("capture_helper: helper disconnected; falling back locally");
                    emit(AppEvent::CaptureHelperState(CaptureHelperState::Waiting));
                }
            }
        })?;

        Ok(Self {
            addr,
            ep_path,
            stop,
            active,
            suspended,
            combos,
            thread: Some(thread),
        })
    }

    pub fn reload(&self, hide_combo: String, with_combo: String) {
        {
            let mut g = self.combos.lock().unwrap_or_else(|e| e.into_inner());
            *g = (hide_combo.clone(), with_combo.clone());
        }
        self.send(&MainToHelper::Reload { hide_combo, with_combo });
    }

    pub fn set_suspended(&self, on: bool) {
        self.suspended.store(on, Ordering::Relaxed);
        self.send(&MainToHelper::Suspend { on });
    }

    pub fn request_helper_quit(&self) {
        self.send(&MainToHelper::Quit);
    }

    fn send(&self, msg: &MainToHelper) {
        let mut g = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = g.as_mut() {
            let _ = write_json_line(s, msg);
        }
    }

    pub fn stop(mut self) {
        self.shutdown_inner();
    }

    fn shutdown_inner(&mut self) {
        if self.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = fs::remove_file(&self.ep_path);
        if let Some(s) = self.active.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(100));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        hotkey::set_delegated(false);
    }
}

impl Drop for CaptureHelperHost {
    fn drop(&mut self) {
        self.shutdown_inner();
    }
}

fn run_elevated_self(arg: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(arg);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut info) }.is_err() {
        crate::pwarn!("capture_helper: elevated launch cancelled or failed ({arg})");
        return false;
    }
    if info.hProcess.is_invalid() {
        return false;
    }
    let waited = unsafe { WaitForSingleObject(info.hProcess, SETUP_WAIT_MS) };
    let mut exit_code = 1u32;
    let ok = waited == WAIT_OBJECT_0 && unsafe { GetExitCodeProcess(info.hProcess, &mut exit_code) }.is_ok() && exit_code == 0;
    unsafe {
        let _ = CloseHandle(info.hProcess);
    }
    ok
}

/// Tự động cài đặt ở lần đầu khởi chạy: đợi khung hình đầu tiên vẽ xong rồi
/// kiểm tra tác vụ; nếu chưa có mới hỏi UAC một lần duy nhất.
pub fn setup_first_run_async(sink: EventSink) {
    let _ = std::thread::Builder::new().name("notchneik-capture-setup".into()).spawn(move || {
        crate::services::background_thread();
        std::thread::sleep(Duration::from_millis(600));
        let ok = if task_exists() { true } else { run_elevated_self(ARG_INSTALL) };
        sink.send(AppEvent::CaptureHelperSetupDone { enabled: true, ok });
    });
}

/// Cài đặt hoặc gỡ bỏ tác vụ Task Scheduler quyền cao trên luồng nền (chỉ hỏi UAC 1 lần).
pub fn setup_async(enable: bool, sink: EventSink) {
    let _ = std::thread::Builder::new().name("notchneik-capture-setup".into()).spawn(move || {
        crate::services::background_thread();
        let ok = if enable {
            run_elevated_self(ARG_INSTALL)
        } else if task_exists() {
            run_elevated_self(ARG_UNINSTALL)
        } else {
            true
        };
        sink.send(AppEvent::CaptureHelperSetupDone { enabled: enable, ok });
    });
}

/// Gỡ bỏ best-effort khi chạy `--uninstall`.
pub fn cleanup_on_uninstall() {
    let _ = fs::remove_file(endpoint_path());
    let _ = Command::new(system_schtasks())
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn task_xml_uses_highest_available_and_capture_helper_arg() {
        let xml = build_task_xml(Path::new(r"C:\Apps\A & B\NotchNeik.exe"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<Delay>PT30S</Delay>"));
        assert!(xml.contains("<Command>C:\\Apps\\A &amp; B\\NotchNeik.exe</Command>"));
        assert!(xml.contains(&format!("<Arguments>{ARG_RUN}</Arguments>")));
        assert!(xml.contains("<WorkingDirectory>C:\\Apps\\A &amp; B</WorkingDirectory>"));
    }

    #[test]
    fn endpoint_and_ipc_messages_round_trip() {
        let ep = EndpointFile {
            port: 12345,
            pid: 99,
            token: "abc".into(),
            hide_combo: "prtsc".into(),
            with_combo: "ctrl+shift+s".into(),
        };
        let ep_back: EndpointFile = serde_json::from_str(&serde_json::to_string(&ep).unwrap()).unwrap();
        assert_eq!(ep_back, ep);

        let cmd = MainToHelper::Reload {
            hide_combo: "prtsc".into(),
            with_combo: String::new(),
        };
        assert_eq!(
            serde_json::from_str::<MainToHelper>(&serde_json::to_string(&cmd).unwrap()).unwrap(),
            cmd
        );

        let ev = HelperToMain::Trigger { hide_notch: true };
        assert_eq!(
            serde_json::from_str::<HelperToMain>(&serde_json::to_string(&ev).unwrap()).unwrap(),
            ev
        );
    }

    #[test]
    fn host_rejects_wrong_token_and_forwards_valid_trigger() {
        let tmp = std::env::temp_dir().join(format!("notchneik-cap-host-{}.json", std::process::id()));
        let _ = fs::remove_file(&tmp);

        let (tx, rx) = mpsc::channel();
        let delegated = Arc::new(AtomicBool::new(false));
        let delegated_cb = delegated.clone();
        let status = Arc::new(Mutex::new((0u8, 0u8)));
        let status_cb = status.clone();

        let host = CaptureHelperHost::start_with(
            tmp.clone(),
            "prtsc".into(),
            "ctrl+shift+s".into(),
            Arc::new(move |ev| {
                let _ = tx.send(ev);
            }),
            Arc::new(move |d| delegated_cb.store(d, Ordering::SeqCst)),
            Arc::new(move |h, w| *status_cb.lock().unwrap() = (h, w)),
        )
        .unwrap();

        let ep: EndpointFile = serde_json::from_slice(&fs::read(&tmp).unwrap()).unwrap();
        let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));

        // 1. Sai token -> bị từ chối, không ủy quyền.
        let mut bad = TcpStream::connect(addr).unwrap();
        write_json_line(
            &mut bad,
            &HelperToMain::Hello {
                token: "wrong".into(),
                pid: 1,
                elevated: true,
            },
        )
        .unwrap();
        let mut buf = String::new();
        let _ = BufReader::new(bad).read_line(&mut buf);
        assert!(buf.is_empty());
        assert!(!delegated.load(Ordering::SeqCst));

        // 2. Đúng token -> nhận Reload + Suspend và chuyển tiếp Trigger/Status.
        let mut good = TcpStream::connect(addr).unwrap();
        write_json_line(
            &mut good,
            &HelperToMain::Hello {
                token: ep.token,
                pid: 42,
                elevated: true,
            },
        )
        .unwrap();
        let mut reader = BufReader::new(good.try_clone().unwrap());
        let mut line1 = String::new();
        let mut line2 = String::new();
        reader.read_line(&mut line1).unwrap();
        reader.read_line(&mut line2).unwrap();
        assert!(line1.contains("reload") && line2.contains("suspend"));

        let ev1 = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(ev1, AppEvent::CaptureHelperState(CaptureHelperState::Connected)));
        assert!(delegated.load(Ordering::SeqCst));

        write_json_line(
            &mut good,
            &HelperToMain::Status {
                hide_state: 1,
                with_state: 2,
            },
        )
        .unwrap();
        write_json_line(&mut good, &HelperToMain::Trigger { hide_notch: true }).unwrap();
        let ev2 = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(ev2, AppEvent::StartCapture { hide_notch: true }));
        assert_eq!(*status.lock().unwrap(), (1, 2));

        drop(good);
        drop(reader);
        let ev3 = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(ev3, AppEvent::CaptureHelperState(CaptureHelperState::Waiting)));
        assert!(!delegated.load(Ordering::SeqCst));

        host.stop();
        assert!(!tmp.exists());
    }
}
