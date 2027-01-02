//! Đồng bộ lịch iCalendar (`.ics`) từ Google Calendar, Outlook, iCloud…:
//! tải định kỳ mỗi 30 phút (thử lại sau 5 phút nếu lỗi mạng) và lưu bản sao gần
//! nhất đã mã hóa bằng Windows DPAPI trong `%APPDATA%\NotchNeik\calendars\`.
//!
//! Bảo mật:
//! - Địa chỉ URL iCal chứa token bí mật của người dùng nên luôn được mã hóa DPAPI
//!   trên đĩa (`list.bin` + `<id>.bin`), xóa khỏi bộ nhớ sau khi nhập, không bao giờ
//!   lưu trong `settings.json`, không ghi ra log và không hiển thị lại trên màn hình
//!   (chỉ hiển thị `X-WR-CALNAME` hoặc tên máy chủ).
//! - Các sự kiện đã phân tích được giữ sẵn trong bộ nhớ (`Arc<Vec<Event>>` kèm số
//!   phiên bản `rev`) để trang Lịch biểu và Tổng quan đọc ở 60 FPS không tốn I/O đĩa.
//! - Luồng nền tự kết thúc hoàn toàn khi người dùng chưa đăng ký lịch nào (0 luồng rảnh).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use notchneik_core::appointments::{accept_address, host, id_of, may_follow, next_dashboard_event, MAX_CALENDARS};
use notchneik_core::datetime::Date;
use notchneik_core::ical::{calendar_name, is_calendar, occurrences, parse, Event, Occurrence};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

use super::http::{self, Client, FetchError, Page};
use super::seal::{seal, unseal};
use crate::events::{AppEvent, EventSink};

/// Giới hạn kích thước tối đa của một tệp lịch `.ics` (32 MB).
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;
const USER_AGENT: &str = concat!("NotchNeik/", env!("CARGO_PKG_VERSION"));
const EVERY: Duration = Duration::from_secs(30 * 60);
const AGAIN: Duration = Duration::from_secs(5 * 60);
const TRIES: u32 = 3;
const SETTLE: Duration = Duration::from_secs(8);
const RECENT: Duration = Duration::from_secs(2 * 60);
const TIMEOUT: Duration = Duration::from_secs(45);
const HOPS: usize = 5;

/// Trạng thái đồng bộ của một nguồn lịch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Fine,
    Failed { copy: bool },
}

/// Dòng thông tin hiển thị trong cửa sổ Cài đặt (không chứa URL bí mật).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarRow {
    pub id: u64,
    pub name: String,
    pub state: State,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    address: String,
    #[serde(default)]
    name: String,
}

impl Entry {
    fn id(&self) -> u64 {
        id_of(&self.address)
    }

    fn shown(&self) -> String {
        if self.name.is_empty() {
            host(&self.address).to_string()
        } else {
            self.name.clone()
        }
    }
}

#[derive(Clone, Copy)]
enum Order {
    Changed,
    Nudge,
    RefreshNow,
}

static SINK: OnceLock<EventSink> = OnceLock::new();
static SIMULATED: AtomicBool = AtomicBool::new(false);
static ROWS: Mutex<Vec<CalendarRow>> = Mutex::new(Vec::new());
static CACHE: Mutex<(u64, Option<Arc<Vec<Event>>>)> = Mutex::new((0, None));
static DOOR: Mutex<Option<Sender<Order>>> = Mutex::new(None);
static FILES: Mutex<()> = Mutex::new(());

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Khởi động dịch vụ lịch khi mở ứng dụng. Nếu chưa có lịch nào, luồng nền kiểm tra xong sẽ thoát ngay.
pub fn init(sink: EventSink, simulated: bool) {
    SIMULATED.store(simulated, Ordering::Relaxed);
    let _ = SINK.set(sink);
    ask(Order::Changed);
}

/// Danh sách các lịch đã đăng ký để hiển thị trong Cài đặt.
pub fn rows() -> Vec<CalendarRow> {
    locked(&ROWS).clone()
}

/// Bản chụp bộ nhớ `(revision, events)` hiện tại của toàn bộ lịch đã đồng bộ (0 I/O đĩa).
pub fn snapshot() -> (u64, Arc<Vec<Event>>) {
    let mut g = locked(&CACHE);
    let arc = g.1.get_or_insert_with(|| Arc::new(Vec::new())).clone();
    (g.0, arc)
}

/// Chuyển đổi ngày & phút UTC sang giờ địa phương của Windows (tính đúng DST của ngày đó).
pub fn utc_to_local(day: Date, minute: u16) -> (Date, u16) {
    let utc = SYSTEMTIME {
        wYear: day.year.clamp(1601, 30_000) as u16,
        wMonth: day.month as u16,
        wDay: day.day as u16,
        wHour: minute / 60,
        wMinute: minute % 60,
        ..Default::default()
    };
    let mut here = SYSTEMTIME::default();
    if unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut here) }.is_err() {
        return (day, minute);
    }
    (
        Date {
            year: here.wYear as i32,
            month: here.wMonth as u8,
            day: here.wDay as u8,
        },
        here.wHour * 60 + here.wMinute,
    )
}

/// Trải các sự kiện iCal trong khoảng `from..=to` theo múi giờ máy tính.
pub fn occurrences_between(events: &[Event], from: Date, to: Date) -> Vec<Occurrence> {
    if events.is_empty() {
        return Vec::new();
    }
    occurrences(events, from, to, &utc_to_local)
}

/// Chọn sự kiện iCal gần nhất cho thẻ Lịch trên trang Tổng quan (Dashboard).
pub fn upcoming_for_dashboard(events: &[Event], today: Date, now_min: u16) -> Option<Occurrence> {
    if events.is_empty() {
        return None;
    }
    next_dashboard_event(events, today, now_min, &utc_to_local)
}

/// Đăng ký thêm một địa chỉ lịch iCal đã qua kiểm tra `accept_address`.
pub fn add(address: String) {
    let entry = Entry {
        address,
        name: String::new(),
    };
    {
        let mut rows = locked(&ROWS);
        if rows.len() >= MAX_CALENDARS || rows.iter().any(|r| r.id == entry.id()) {
            return;
        }
        rows.push(CalendarRow {
            id: entry.id(),
            name: entry.shown(),
            state: State::Waiting,
        });
    }
    change(move |list| {
        if list.len() < MAX_CALENDARS && list.iter().all(|e| e.id() != entry.id()) {
            list.push(entry);
        }
    });
}

/// Gỡ một lịch đã đăng ký và xóa sạch cả URL lẫn bản sao `.bin` trên đĩa.
pub fn remove(id: u64) {
    locked(&ROWS).retain(|r| r.id != id);
    change(move |list| list.retain(|e| e.id() != id));
}

/// Yêu cầu đồng bộ lại toàn bộ lịch ngay lập tức (nút "Làm mới" trong Cài đặt).
pub fn refresh_now() {
    if !locked(&ROWS).is_empty() {
        ask(Order::RefreshNow);
    }
}

/// Đánh thức nhẹ khi máy tính vừa thức dậy từ chế độ ngủ hoặc mạng kết nối lại.
pub fn nudge() {
    if !locked(&ROWS).is_empty() {
        ask(Order::Nudge);
    }
}

// ---------------------------------------------------------------- lưu trữ mã hóa

fn folder() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("notchneik-calendars-{}", std::process::id()));
    }
    crate::platform::paths::calendars_dir()
}

fn list_path() -> PathBuf {
    folder().join("list.bin")
}

fn copy_path(id: u64) -> PathBuf {
    folder().join(format!("{id:016x}.bin"))
}

fn read_sealed(path: &Path) -> Option<Vec<u8>> {
    unseal(&std::fs::read(path).ok()?)
}

fn write_sealed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let shut = seal(bytes).ok_or("DPAPI seal failed")?;
    let part = path.with_extension("part");
    std::fs::create_dir_all(folder())
        .and_then(|()| std::fs::write(&part, shut))
        .and_then(|()| std::fs::rename(&part, path))
        .map_err(|e| e.kind().to_string())
}

fn read_list() -> Option<Vec<Entry>> {
    let shut = match std::fs::read(list_path()) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(e) => {
            crate::pwarn!("calendars: list unreadable ({})", e.kind());
            return None;
        }
    };
    let list = unseal(&shut).and_then(|b| serde_json::from_slice::<Vec<Entry>>(&b).ok());
    if list.is_none() {
        crate::pwarn!("calendars: list belongs to another Windows account or is damaged");
    }
    let mut list = list.unwrap_or_default();
    list.retain(|e| may_follow(&e.address));
    list.truncate(MAX_CALENDARS);
    Some(list)
}

fn load_events_from_disk(list: &[Entry]) -> Vec<Event> {
    list.iter()
        .filter_map(|e| read_sealed(&copy_path(e.id())))
        .flat_map(|bytes| parse(&String::from_utf8_lossy(&bytes)))
        .collect()
}

fn refresh_memory_cache(list: &[Entry]) {
    let parsed = Arc::new(load_events_from_disk(list));
    {
        let mut g = locked(&CACHE);
        g.0 = g.0.wrapping_add(1);
        g.1 = Some(parsed);
    }
    if let Some(sink) = SINK.get() {
        sink.send(AppEvent::CalendarsUpdated);
    }
}

fn change(f: impl FnOnce(&mut Vec<Entry>) + Send + 'static) {
    let work = move || {
        super::background_thread();
        {
            let _one = locked(&FILES);
            let Some(mut list) = read_list() else {
                return ask(Order::Changed);
            };
            f(&mut list);
            if let Err(e) = save_list(&list) {
                crate::pwarn!("calendars: list not saved ({e})");
            }
            sweep(&list);
            refresh_memory_cache(&list);
            crate::pinfo!("calendars: {} subscription(s)", list.len());
        }
        ask(Order::Changed);
    };
    if let Err(e) = std::thread::Builder::new().name("notchneik-callist".into()).spawn(work) {
        crate::pwarn!("calendars: failed to spawn list worker ({e})");
    }
}

fn sweep(list: &[Entry]) {
    let ours: Vec<PathBuf> = list.iter().map(|e| copy_path(e.id())).chain([list_path()]).collect();
    let Ok(all) = std::fs::read_dir(folder()) else { return };
    for f in all.flatten().map(|f| f.path()).filter(|p| !ours.contains(p)) {
        let _ = std::fs::remove_file(f);
    }
    if list.is_empty() {
        let _ = std::fs::remove_dir(folder());
    }
}

fn save_list(list: &[Entry]) -> Result<(), String> {
    if list.is_empty() {
        return match std::fs::remove_file(list_path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.kind().to_string()),
            _ => Ok(()),
        };
    }
    write_sealed(&list_path(), &serde_json::to_vec(list).map_err(|_| "serialize error")?)
}

// ------------------------------------------------------------------ luồng nền

fn ask(order: Order) {
    let mut door = locked(&DOOR);
    let order = match door.as_ref().map(|d| d.send(order)) {
        Some(Ok(())) => return,
        Some(Err(back)) => back.0,
        None => order,
    };
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(order);
    match std::thread::Builder::new().name("notchneik-cal".into()).spawn(move || run(&rx)) {
        Ok(_) => *door = Some(tx),
        Err(e) => crate::pwarn!("calendars: failed to spawn sync thread ({e})"),
    }
}

fn next_or_leave(rx: &Receiver<Order>) -> Option<Order> {
    let mut door = locked(&DOOR);
    let order = rx.try_recv().ok();
    if order.is_none() {
        *door = None;
    }
    order
}

struct Turn {
    next: Instant,
    asked: Option<Instant>,
    fails: u32,
    state: State,
}

#[derive(Default)]
struct Worker {
    list: Vec<Entry>,
    turns: HashMap<u64, Turn>,
    cache_initialized: bool,
}

fn run(rx: &Receiver<Order>) {
    super::background_thread();
    let _com = http::MtaGuard::new();
    let mut w = Worker::default();
    w.reload();
    loop {
        while let Ok(o) = rx.try_recv() {
            w.take(o);
        }
        w.publish();
        if let Some(e) = w.overdue() {
            w.renew(&e);
            continue;
        }
        let order = match w.wait() {
            Some(t) => match rx.recv_timeout(t) {
                Ok(o) => Some(o),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match next_or_leave(rx) {
                Some(o) => Some(o),
                None => return,
            },
        };
        if let Some(o) = order {
            w.take(o);
        }
    }
}

impl Worker {
    fn take(&mut self, order: Order) {
        match order {
            Order::Changed => self.reload(),
            Order::RefreshNow => {
                self.reload();
                let now = Instant::now();
                for t in self.turns.values_mut() {
                    t.next = now;
                    t.state = State::Waiting;
                }
            }
            Order::Nudge => {
                let now = Instant::now();
                for t in self.turns.values_mut() {
                    let recent = t.asked.is_some_and(|a| now.duration_since(a) < RECENT);
                    if !recent || matches!(t.state, State::Failed { .. }) {
                        t.next = t.next.min(now + SETTLE);
                    }
                }
            }
        }
    }

    fn reload(&mut self) {
        let _one = locked(&FILES);
        if let Some(list) = read_list() {
            self.list = list;
        }
        if !self.cache_initialized {
            self.cache_initialized = true;
            if !self.list.is_empty() {
                refresh_memory_cache(&self.list);
            }
        }
        let ids: Vec<u64> = self.list.iter().map(Entry::id).collect();
        self.turns.retain(|id, _| ids.contains(id));
        for id in ids {
            self.turns.entry(id).or_insert_with(|| Turn {
                next: Instant::now(),
                asked: None,
                fails: 0,
                state: if copy_path(id).is_file() { State::Fine } else { State::Waiting },
            });
        }
    }

    fn overdue(&self) -> Option<Entry> {
        let now = Instant::now();
        self.list
            .iter()
            .find(|e| self.turns.get(&e.id()).is_some_and(|t| t.next <= now))
            .cloned()
    }

    fn wait(&self) -> Option<Duration> {
        let now = Instant::now();
        self.turns.values().map(|t| t.next.saturating_duration_since(now)).min()
    }

    fn renew(&mut self, e: &Entry) {
        let id = e.id();
        let got = fetch(&e.address).and_then(|text| keep(id, &text).map(|changed| (text, changed)));
        let Some(t) = self.turns.get_mut(&id) else { return };
        let now = Instant::now();
        t.asked = Some(now);
        match got {
            Ok((text, body_changed)) => {
                if t.state != State::Fine {
                    crate::pinfo!("calendars: synced feed");
                }
                (t.fails, t.state, t.next) = (0, State::Fine, now + EVERY);
                self.rename(id, calendar_name(&text).unwrap_or_default());
                if body_changed {
                    let _one = locked(&FILES);
                    refresh_memory_cache(&self.list);
                }
            }
            Err(why) => {
                t.fails = t.fails.saturating_add(1);
                t.next = now + if t.fails <= TRIES { AGAIN } else { EVERY };
                if !matches!(t.state, State::Failed { .. }) {
                    crate::pwarn!("calendars: sync failed ({why:?})");
                }
                t.state = State::Failed {
                    copy: copy_path(id).is_file(),
                };
            }
        }
    }

    fn rename(&mut self, id: u64, name: String) {
        let _one = locked(&FILES);
        let Some(mut list) = read_list() else { return };
        let Some(e) = list.iter_mut().find(|e| e.id() == id && e.name != name) else {
            return;
        };
        e.name = name;
        if let Err(e) = save_list(&list) {
            crate::pwarn!("calendars: name not saved ({e})");
        }
        self.list = list;
    }

    fn publish(&self) {
        let now: Vec<CalendarRow> = self
            .list
            .iter()
            .map(|e| CalendarRow {
                id: e.id(),
                name: e.shown(),
                state: self.turns.get(&e.id()).map_or(State::Waiting, |t| t.state),
            })
            .collect();
        let changed = {
            let mut rows = locked(&ROWS);
            let changed = *rows != now;
            *rows = now;
            changed
        };
        if let Some(sink) = SINK.get().filter(|_| changed) {
            sink.send(AppEvent::CalendarsUpdated);
        }
    }
}

/// Lưu bản sao `.ics` đã mã hóa DPAPI; trả về `Ok(true)` nếu nội dung sự kiện thay đổi.
fn keep(id: u64, text: &str) -> Result<bool, Why> {
    let _one = locked(&FILES);
    if !read_list().is_some_and(|l| l.iter().any(|e| e.id() == id)) {
        return Err(Why::Removed);
    }
    if read_sealed(&copy_path(id)).is_some_and(|old| old == text.as_bytes()) {
        return Ok(false);
    }
    write_sealed(&copy_path(id), text.as_bytes()).map_err(|_| Why::NotSaved)?;
    Ok(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Timeout,
    Network,
    Status(u16),
    TooBig,
    NotSafe,
    NotACalendar,
    NotSaved,
    Removed,
    Other,
}

impl From<FetchError> for Why {
    fn from(e: FetchError) -> Why {
        match e {
            FetchError::Timeout => Why::Timeout,
            FetchError::Network(_) => Why::Network,
            FetchError::Other(_) => Why::Other,
        }
    }
}

fn fetch(address: &str) -> Result<String, Why> {
    let bytes = if SIMULATED.load(Ordering::Relaxed) {
        pretend().ok_or(Why::Network)?
    } else {
        download(address)?
    };
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let text = String::from_utf8_lossy(bytes).into_owned();
    if is_calendar(&text) {
        Ok(text)
    } else {
        Err(Why::NotACalendar)
    }
}

fn pretend() -> Option<Vec<u8>> {
    let path = PathBuf::from(std::env::var_os("NOTCHNEIK_ICS")?);
    path.metadata().ok().filter(|m| m.len() <= MAX_BYTES)?;
    std::fs::read(path).ok()
}

fn download(address: &str) -> Result<Vec<u8>, Why> {
    let mut at = accept_address(address).map_err(|_| Why::NotSafe)?;
    let client = Client::for_secrets(USER_AGENT)?;
    let end = Instant::now() + TIMEOUT;
    for _ in 0..=HOPS {
        let left = end.saturating_duration_since(Instant::now());
        match client.get_page(&at, left, MAX_BYTES)? {
            Page::Body(b) => return Ok(b),
            Page::TooBig => return Err(Why::TooBig),
            Page::Status(s) => return Err(Why::Status(s)),
            Page::Moved(to) if may_follow(&to) => at = to,
            Page::Moved(_) => return Err(Why::NotSafe),
        }
    }
    Err(Why::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_never_exposes_secret_url() {
        let e = Entry {
            address: "https://calendar.google.com/calendar/ical/secret-token/basic.ics".into(),
            name: String::new(),
        };
        assert_eq!(e.shown(), "calendar.google.com");
        let named = Entry {
            name: "Công việc".into(),
            ..e
        };
        assert_eq!(named.shown(), "Công việc");
    }

    #[test]
    fn error_reason_never_logs_url() {
        let why: Why = FetchError::Other("invalid URL: https://example.com/secret".into()).into();
        assert_eq!(format!("{why:?}"), "Other");
        assert_eq!(download("http://example.com/x.ics"), Err(Why::NotSafe));
    }

    fn soon(what: impl Fn() -> bool) -> bool {
        (0..500).any(|_| {
            what() || {
                std::thread::sleep(Duration::from_millis(10));
                false
            }
        })
    }

    #[test]
    fn lifecycle_encrypts_caches_and_cleans_up() {
        let _ = std::fs::remove_dir_all(folder());
        let feed = std::env::temp_dir().join(format!("notchneik-feed-{}.ics", std::process::id()));
        let text = "BEGIN:VCALENDAR\nX-WR-CALNAME:Team\nBEGIN:VEVENT\nSUMMARY:Sync\nDTSTART:20270102T140000\nEND:VEVENT\nEND:VCALENDAR";
        std::fs::write(&feed, text).unwrap();
        std::env::set_var("NOTCHNEIK_ICS", &feed);
        SIMULATED.store(true, Ordering::Relaxed);

        let address = "https://calendar.example.com/secret-token/basic.ics";
        add(address.into());
        add(address.into());
        assert_eq!(rows().len(), 1);
        assert!(soon(|| rows().first().is_some_and(|r| r.name == "Team" && r.state == State::Fine)));
        assert_eq!(snapshot().1.len(), 1);

        for f in std::fs::read_dir(folder()).unwrap().flatten() {
            let bytes = std::fs::read(f.path()).unwrap();
            let shows = |w: &[u8]| bytes.windows(w.len()).any(|x| x == w);
            assert!(!shows(b"example.com") && !shows(b"Sync") && !shows(b"Team"));
        }

        remove(id_of(address));
        assert!(rows().is_empty());
        assert!(soon(|| snapshot().1.is_empty()));
        assert!(soon(|| locked(&DOOR).is_none()));
        let _ = std::fs::remove_dir_all(folder());
        let _ = std::fs::remove_file(feed);
    }
}
