//! Dịch vụ theo dõi toast thông báo ứng dụng Windows 10/11.
//!
//! Ưu tiên đọc trực tiếp `wpndatabase.db` (chế độ chỉ đọc qua `winsqlite3.dll`
//! có sẵn trong Windows, theo dõi bằng `FindFirstChangeNotificationW`) để bắt
//! trọn vẹn mọi thông báo toast kể cả trên Windows 11 hoặc khi Focus Assist ẩn
//! banner, không cần package identity hay crate ngoài. Chỉ dự phòng sang
//! `CUIAutomation` nếu không mở được `winsqlite3.dll` hoặc `wpndatabase.db`.

use crate::events::{AppEvent, EventSink};
use notchneik_core::app_notify::{decode_payload_bytes, friendly_app_name_from_aumid, normalize_notice, parse_toast_xml, NoticeDeduper};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::SystemTime;
use windows::core::{s, w, Result, HSTRING, PCWSTR, PWSTR, VARIANT};
use windows::Win32::Foundation::{
    CloseHandle, FreeLibrary, BOOL, E_FAIL, HANDLE, HMODULE, HWND, INVALID_HANDLE_VALUE, LPARAM, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_TextControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible};

const UIA_POLL_INTERVAL_MS: u32 = 500;
const WPN_WAIT_MS: u32 = 1500;
const WPN_FALLBACK_WAIT_MS: u32 = 1000;
const WPN_SETTLE_MS: u32 = 40;
const DEDUPE_WINDOW_S: f64 = 12.0;

const SQLITE_OPEN_READONLY: c_int = 1;
const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_BUSY_MS: c_int = 150;

pub struct NotificationService {
    stop: Arc<AtomicBool>,
    stop_event: isize,
    thread: Option<JoinHandle<()>>,
}

impl NotificationService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let ev = unsafe { CreateEventW(None, true, false, None) }?;
        let stop_event = ev.0 as isize;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("notchneik-notify".into())
            .spawn(move || worker(sink, stop_bg, stop_event));
        match thread {
            Ok(thread) => Ok(Self {
                stop,
                stop_event,
                thread: Some(thread),
            }),
            Err(e) => {
                unsafe {
                    let _ = CloseHandle(HANDLE(stop_event as *mut c_void));
                }
                Err(windows::core::Error::new(E_FAIL, format!("notify thread: {e}")))
            }
        }
    }
}

impl Drop for NotificationService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        unsafe {
            let _ = SetEvent(HANDLE(self.stop_event as *mut c_void));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        unsafe {
            let _ = CloseHandle(HANDLE(self.stop_event as *mut c_void));
        }
    }
}

struct ComMta(bool);
impl ComMta {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}
impl Drop for ComMta {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

// ---------------------------------------------------------------- winsqlite3

type SqliteOpenV2 = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type SqliteClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type SqliteBusyTimeout = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type SqlitePrepareV2 = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type SqliteBindInt64 = unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int;
type SqliteStep = unsafe extern "C" fn(*mut c_void) -> c_int;
type SqliteFinalize = unsafe extern "C" fn(*mut c_void) -> c_int;
type SqliteColumnInt64 = unsafe extern "C" fn(*mut c_void, c_int) -> i64;
type SqliteColumnBlob = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_void;
type SqliteColumnText = unsafe extern "C" fn(*mut c_void, c_int) -> *const u8;
type SqliteColumnBytes = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

struct RawToast {
    id: i64,
    primary_id: String,
    asset_name: String,
    payload: Vec<u8>,
}

struct WinSqlite {
    module: HMODULE,
    open_v2: SqliteOpenV2,
    close: SqliteClose,
    busy_timeout: Option<SqliteBusyTimeout>,
    prepare_v2: SqlitePrepareV2,
    bind_int64: SqliteBindInt64,
    step: SqliteStep,
    finalize: SqliteFinalize,
    column_int64: SqliteColumnInt64,
    column_blob: SqliteColumnBlob,
    column_text: SqliteColumnText,
    column_bytes: SqliteColumnBytes,
}

impl Drop for WinSqlite {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.module);
        }
    }
}

unsafe fn proc_fn<T: Copy>(module: HMODULE, name: windows::core::PCSTR) -> Option<T> {
    let addr = GetProcAddress(module, name)?;
    Some(std::mem::transmute_copy(&addr))
}

impl WinSqlite {
    fn load() -> Option<Self> {
        unsafe {
            let module = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let loaded = (|| -> Option<Self> {
                let open_v2 = proc_fn(module, s!("sqlite3_open_v2"))?;
                let close = proc_fn(module, s!("sqlite3_close_v2")).or_else(|| proc_fn(module, s!("sqlite3_close")))?;
                let busy_timeout = proc_fn(module, s!("sqlite3_busy_timeout"));
                let prepare_v2 = proc_fn(module, s!("sqlite3_prepare_v2"))?;
                let bind_int64 = proc_fn(module, s!("sqlite3_bind_int64"))?;
                let step = proc_fn(module, s!("sqlite3_step"))?;
                let finalize = proc_fn(module, s!("sqlite3_finalize"))?;
                let column_int64 = proc_fn(module, s!("sqlite3_column_int64"))?;
                let column_blob = proc_fn(module, s!("sqlite3_column_blob"))?;
                let column_text = proc_fn(module, s!("sqlite3_column_text"))?;
                let column_bytes = proc_fn(module, s!("sqlite3_column_bytes"))?;
                Some(Self {
                    module,
                    open_v2,
                    close,
                    busy_timeout,
                    prepare_v2,
                    bind_int64,
                    step,
                    finalize,
                    column_int64,
                    column_blob,
                    column_text,
                    column_bytes,
                })
            })();
            if loaded.is_none() {
                let _ = FreeLibrary(module);
            }
            loaded
        }
    }

    fn with_db<R>(&self, db_path: &Path, f: impl FnOnce(*mut c_void) -> Option<R>) -> Option<R> {
        let c_path = CString::new(db_path.to_str()?).ok()?;
        let mut db: *mut c_void = std::ptr::null_mut();
        let rc = unsafe { (self.open_v2)(c_path.as_ptr(), &mut db, SQLITE_OPEN_READONLY, std::ptr::null()) };
        if rc != SQLITE_OK || db.is_null() {
            if !db.is_null() {
                unsafe { (self.close)(db) };
            }
            return None;
        }
        if let Some(bt) = self.busy_timeout {
            unsafe { bt(db, SQLITE_BUSY_MS) };
        }
        let out = f(db);
        unsafe { (self.close)(db) };
        out
    }

    fn col_text(&self, stmt: *mut c_void, col: c_int) -> String {
        let ptr = unsafe { (self.column_text)(stmt, col) };
        let len = unsafe { (self.column_bytes)(stmt, col) };
        if ptr.is_null() || len <= 0 {
            return String::new();
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        String::from_utf8_lossy(slice).into_owned()
    }

    fn col_blob(&self, stmt: *mut c_void, col: c_int) -> Vec<u8> {
        let ptr = unsafe { (self.column_blob)(stmt, col) } as *const u8;
        let len = unsafe { (self.column_bytes)(stmt, col) };
        if ptr.is_null() || len <= 0 {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(ptr, len as usize) }.to_vec()
    }

    fn max_toast_id(&self, db_path: &Path) -> Option<i64> {
        const SQL: &[u8] = b"SELECT COALESCE(MAX(Id), 0) FROM Notification WHERE Type = 'toast'\0";
        self.with_db(db_path, |db| unsafe {
            let mut stmt: *mut c_void = std::ptr::null_mut();
            let rc = (self.prepare_v2)(db, SQL.as_ptr() as *const c_char, -1, &mut stmt, std::ptr::null_mut());
            if rc != SQLITE_OK || stmt.is_null() {
                return None;
            }
            let out = if (self.step)(stmt) == SQLITE_ROW {
                Some((self.column_int64)(stmt, 0))
            } else {
                None
            };
            (self.finalize)(stmt);
            out
        })
    }

    fn fetch_toasts_after(&self, db_path: &Path, after_id: i64) -> Option<Vec<RawToast>> {
        const SQL: &[u8] = b"SELECT n.Id, COALESCE(h.PrimaryId, ''), \
            COALESCE((SELECT a.AssetValue FROM HandlerAssets a WHERE a.HandlerId = n.HandlerId AND a.AssetKey = 'DisplayName' LIMIT 1), ''), \
            n.Payload \
            FROM Notification n \
            LEFT JOIN NotificationHandler h ON n.HandlerId = h.RecordId \
            WHERE n.Type = 'toast' AND n.Id > ?1 \
            ORDER BY n.Id ASC \
            LIMIT 16\0";
        self.with_db(db_path, |db| unsafe {
            let mut stmt: *mut c_void = std::ptr::null_mut();
            let rc = (self.prepare_v2)(db, SQL.as_ptr() as *const c_char, -1, &mut stmt, std::ptr::null_mut());
            if rc != SQLITE_OK || stmt.is_null() {
                return None;
            }
            (self.bind_int64)(stmt, 1, after_id);
            let mut rows = Vec::new();
            while (self.step)(stmt) == SQLITE_ROW {
                rows.push(RawToast {
                    id: (self.column_int64)(stmt, 0),
                    primary_id: self.col_text(stmt, 1),
                    asset_name: self.col_text(stmt, 2),
                    payload: self.col_blob(stmt, 3),
                });
            }
            (self.finalize)(stmt);
            Some(rows)
        })
    }
}

// ---------------------------------------------------------------- worker

fn wpn_dir_and_db() -> Option<(PathBuf, PathBuf)> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let dir = PathBuf::from(local).join("Microsoft").join("Windows").join("Notifications");
    let db = dir.join("wpndatabase.db");
    db.is_file().then_some((dir, db))
}

type FileStamp = (Option<SystemTime>, u64);

fn file_stamp(path: &Path) -> FileStamp {
    match fs::metadata(path) {
        Ok(m) => (m.modified().ok(), m.len()),
        Err(_) => (None, 0),
    }
}

fn db_stamp(db_path: &Path) -> (FileStamp, FileStamp) {
    let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
    (file_stamp(db_path), file_stamp(&wal_path))
}

fn worker(sink: EventSink, stop: Arc<AtomicBool>, stop_event: isize) {
    super::background_thread();
    let _com = ComMta::enter();
    if let (Some(sqlite), Some((dir, db_path))) = (WinSqlite::load(), wpn_dir_and_db()) {
        run_wpn_watcher(sink, stop, HANDLE(stop_event as *mut c_void), &sqlite, &dir, &db_path);
        return;
    }
    crate::pwarn!("notify: wpndatabase unavailable, falling back to UIAutomation");
    run_uia_fallback(sink, stop, HANDLE(stop_event as *mut c_void));
}

fn run_wpn_watcher(sink: EventSink, stop: Arc<AtomicBool>, stop_ev: HANDLE, sqlite: &WinSqlite, dir: &Path, db_path: &Path) {
    let mut last_id = sqlite.max_toast_id(db_path).unwrap_or(0);
    let mut last_stamp = db_stamp(db_path);
    let mut deduper = NoticeDeduper::new(DEDUPE_WINDOW_S);
    let mut name_cache: HashMap<String, String> = HashMap::new();
    crate::pinfo!("notify: watching wpndatabase.db (last_id={last_id})");

    let dir_w = HSTRING::from(dir.as_os_str());
    let change_handle = unsafe {
        FindFirstChangeNotificationW(
            PCWSTR(dir_w.as_ptr()),
            false,
            FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME,
        )
        .ok()
        .filter(|h| !h.is_invalid() && *h != INVALID_HANDLE_VALUE)
    };

    while !stop.load(Ordering::Relaxed) {
        let should_check = if let Some(ch) = change_handle {
            let handles = [stop_ev, ch];
            let wait = unsafe { WaitForMultipleObjects(&handles, false, WPN_WAIT_MS) };
            if wait == WAIT_OBJECT_0 {
                break;
            }
            if wait.0 == WAIT_OBJECT_0.0 + 1 {
                let _ = unsafe { FindNextChangeNotification(ch) };
                if unsafe { WaitForSingleObject(stop_ev, WPN_SETTLE_MS) } == WAIT_OBJECT_0 {
                    break;
                }
                true
            } else {
                let cur = db_stamp(db_path);
                if cur != last_stamp {
                    last_stamp = cur;
                    true
                } else {
                    false
                }
            }
        } else {
            if unsafe { WaitForSingleObject(stop_ev, WPN_FALLBACK_WAIT_MS) } == WAIT_OBJECT_0 {
                break;
            }
            let cur = db_stamp(db_path);
            if cur != last_stamp {
                last_stamp = cur;
                true
            } else {
                false
            }
        };

        if !should_check || stop.load(Ordering::Relaxed) {
            continue;
        }
        last_stamp = db_stamp(db_path);
        let Some(max_id) = sqlite.max_toast_id(db_path) else {
            continue;
        };
        if max_id < last_id {
            last_id = max_id;
            continue;
        }
        if max_id == last_id {
            continue;
        }
        let Some(toasts) = sqlite.fetch_toasts_after(db_path, last_id) else {
            continue;
        };
        let now = crate::clock::mono();
        for toast in toasts {
            if toast.id > last_id {
                last_id = toast.id;
            }
            if toast.primary_id.to_ascii_lowercase().contains("notchneik") {
                continue;
            }
            let xml = decode_payload_bytes(&toast.payload);
            let Some((title, body, attribution)) = parse_toast_xml(&xml) else {
                continue;
            };
            let app = resolve_app_name(&toast.primary_id, &toast.asset_name, attribution.as_deref(), &mut name_cache);
            if let Some(notice) = normalize_notice(&app, &title, &body) {
                if deduper.accept(&notice, now) {
                    crate::pinfo!("notify: toast from {}", notice.app);
                    sink.send(AppEvent::AppNotice(notice));
                }
            }
        }
    }

    if let Some(ch) = change_handle {
        unsafe {
            let _ = FindCloseChangeNotification(ch);
        }
    }
}

fn resolve_app_name(primary_id: &str, asset_name: &str, attribution: Option<&str>, cache: &mut HashMap<String, String>) -> String {
    let asset = asset_name.trim();
    if !asset.is_empty() && !asset.starts_with("ms-resource:") && !asset.starts_with("@{") {
        return asset.to_string();
    }
    if let Some(cached) = cache.get(primary_id) {
        return cached.clone();
    }
    let resolved = if let Some(shell_name) = crate::services::media::shell_display_name(primary_id) {
        shell_name
    } else if primary_id.to_ascii_lowercase().starts_with("notifyicongeneratedaumid_") {
        if let Some(attr) = attribution.map(str::trim).filter(|s| !s.is_empty()) {
            attr.to_string()
        } else {
            friendly_app_name_from_aumid(primary_id, None)
        }
    } else {
        friendly_app_name_from_aumid(primary_id, None)
    };
    if !primary_id.is_empty() {
        cache.insert(primary_id.to_string(), resolved.clone());
    }
    resolved
}

// ---------------------------------------------------------------- UIA fallback

fn run_uia_fallback(sink: EventSink, stop: Arc<AtomicBool>, stop_ev: HANDLE) {
    let Ok(uia) = (unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }) else {
        crate::pwarn!("notify: UIAutomation unavailable");
        return;
    };
    let Ok(cond) = (unsafe { uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TextControlTypeId.0)) }) else {
        return;
    };
    let mut deduper = NoticeDeduper::new(DEDUPE_WINDOW_S);

    while !stop.load(Ordering::Relaxed) {
        let hwnds = find_toast_windows();
        let now = crate::clock::mono();
        for hwnd in hwnds {
            if let Some((app, title, body)) = read_toast_texts(&uia, &cond, hwnd) {
                if let Some(notice) = normalize_notice(&app, &title, &body) {
                    if deduper.accept(&notice, now) {
                        crate::pinfo!("notify: toast from {}", notice.app);
                        sink.send(AppEvent::AppNotice(notice));
                    }
                }
            }
        }
        if unsafe { WaitForSingleObject(stop_ev, UIA_POLL_INTERVAL_MS) } == WAIT_OBJECT_0 {
            break;
        }
    }
}

fn find_toast_windows() -> Vec<HWND> {
    let mut out: Vec<HWND> = Vec::new();
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        if !unsafe { IsWindowVisible(hwnd).as_bool() } {
            return BOOL(1);
        }
        let mut cls = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut cls) };
        if len <= 0 {
            return BOOL(1);
        }
        let class_name = String::from_utf16_lossy(&cls[..len as usize]);
        if class_name != "Windows.UI.Core.CoreWindow" {
            return BOOL(1);
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if is_shell_experience_host(pid) {
            let list = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
            list.push(hwnd);
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut Vec<HWND> as isize));
    }
    out
}

fn is_shell_experience_host(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Ok(proc_h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) };
    unsafe {
        let _ = CloseHandle(proc_h);
    }
    if ok.is_err() || len == 0 {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
    path.ends_with("\\shellexperiencehost.exe")
}

fn read_toast_texts(
    uia: &IUIAutomation,
    cond: &windows::Win32::UI::Accessibility::IUIAutomationCondition,
    hwnd: HWND,
) -> Option<(String, String, String)> {
    let elem = unsafe { uia.ElementFromHandle(hwnd) }.ok()?;
    let found = unsafe { elem.FindAll(TreeScope_Descendants, cond) }.ok()?;
    let count = unsafe { found.Length() }.ok()?;
    let mut app = String::new();
    let mut title = String::new();
    let mut body = String::new();
    let mut fallback: Vec<String> = Vec::new();
    for i in 0..count.min(24) {
        let Ok(el) = (unsafe { found.GetElement(i) }) else {
            continue;
        };
        let aid = unsafe { el.CurrentAutomationId() }.map(|b| b.to_string()).unwrap_or_default();
        let name = unsafe { el.CurrentName() }.map(|b| b.to_string()).unwrap_or_default();
        let text = name.trim();
        if text.is_empty() {
            continue;
        }
        match aid.as_str() {
            "AppNameText" => {
                if app.is_empty() {
                    app = text.to_string();
                }
            }
            "TitleText" => {
                if title.is_empty() {
                    title = text.to_string();
                }
            }
            "MessageText" => {
                if body.is_empty() {
                    body = text.to_string();
                }
            }
            _ => fallback.push(text.to_string()),
        }
    }
    if title.is_empty() && body.is_empty() {
        if let Some(t) = fallback.first() {
            title = t.clone();
        }
        if let Some(b) = fallback.get(1) {
            body = b.clone();
        }
    }
    if title.is_empty() && body.is_empty() {
        return None;
    }
    if app.is_empty() {
        app = "Windows".to_string();
    }
    Some((app, title, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winsqlite3_loads_on_windows() {
        assert!(WinSqlite::load().is_some(), "expected System32\\winsqlite3.dll to load");
    }
}
