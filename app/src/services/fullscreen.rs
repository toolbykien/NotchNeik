//! Toàn màn hình: notch ẩn đi khi một game, video hoặc bài thuyết trình
//! che phủ màn hình của nó (D93), và nổi lên trên trở lại khi
//! cửa sổ khác lên tiền cảnh (D94).
//!
//! Mọi thứ đều dựa trên sự kiện (không có polling):
//! * thông báo `ABN_FULLSCREENAPP` của shell, gửi tới cửa sổ phụ được đăng ký
//!   như một AppBar. Cửa sổ này không bao giờ gọi `ABM_SETPOS` nên không chiếm
//!   chỗ trên màn hình;
//! * một WinEvent hook `EVENT_SYSTEM_FOREGROUND` toàn cục out-of-context;
//! * NotchNeik (O1): chỉ khi không đăng ký được AppBar thì mới gắn các hook
//!   `EVENT_OBJECT_LOCATIONCHANGE` giới hạn theo thread của cửa sổ tiền cảnh
//!   (và của cửa sổ toàn màn hình được giữ lại khi tiêu điểm ở màn hình khác),
//!   để nhận biết phím F11 trên trình duyệt. Khi có AppBar thì không gắn:
//!   nếu chạy out-of-context, mọi di chuyển chuột hoặc con trỏ văn bản của app tiền cảnh
//!   đều đánh thức UI thread (đo được 200-334 lần/giây) trong khi
//!   `ABN_FULLSCREENAPP` đã báo sẵn khi nhấn F11. Callback bỏ qua mọi thứ trừ
//!   `OBJID_WINDOW` của các cửa sổ đang theo dõi, và việc di chuyển chỉ kích hoạt
//!   đánh giá lại toàn bộ khi nó làm thay đổi quan hệ giữa cửa sổ với màn hình
//!   của island (bao phủ, che kín, nằm trên đó).
//!
//! Mọi tín hiệu đều chạy cùng một quy tắc ([`evaluate`]) và chỉ các thay đổi
//! mới được báo. Các callback WinEvent là hàm tự do chạy trên thread đã gắn
//! chúng (UI thread), nên trạng thái dùng chung nằm trong một thread-local.
//!
use crate::events::{AppEvent, EventSink, WM_APP_APPBAR};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{E_UNEXPECTED, HMODULE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, SHQueryUserNotificationState, ABM_NEW, ABM_REMOVE, ABN_FULLSCREENAPP, APPBARDATA, QUERY_USER_NOTIFICATION_STATE,
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, CHILDID_SELF, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GWL_STYLE, GW_HWNDPREV, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WS_CAPTION,
    WS_THICKFRAME,
};

/// Các bề mặt desktop và shell phủ cả màn hình mà không phải ứng dụng toàn
/// màn hình: desktop, taskbar, và các host của Alt+Tab / Task View.
const SHELL_CLASSES: [&str; 8] = [
    // Chính cửa sổ desktop (GetDesktopWindow); có thể là "tiền cảnh" khi không
    // có cửa sổ nào khác, ví dụ ngay sau khi đóng cửa sổ cuối cùng.
    "#32769",
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "XamlExplorerHostIslandWindow",
];

/// Các pop-up có thể nằm trên island: menu, tooltip và các flyout của shell
/// (Start và Search, khay hệ thống tràn, thumbnail trên taskbar).
const POPUP_CLASSES: [&str; 7] = [
    "#32768",
    "tooltips_class32",
    "Xaml_WindowedPopupClass",
    "Windows.UI.Core.CoreWindow",
    "TaskListThumbnailWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

/// Số lần chạy lại [`evaluate`] khi có tín hiệu đến trong lúc đang chạy.
const MAX_PASSES: usize = 3;

thread_local! {
    static WATCH: RefCell<Option<Rc<Watch>>> = const { RefCell::new(None) };
}

static WARNED_THREAD_HOOK: AtomicBool = AtomicBool::new(false);

/// Dùng chung cho nhánh AppBar và các callback WinEvent (chỉ trên UI thread).
struct Watch {
    sink: EventSink,
    pid: u32,
    /// Trạng thái báo lần cuối lên app.
    fullscreen: Cell<bool>,
    /// Cửa sổ island đã cache (tìm theo class, chỉ trong tiến trình này).
    island: Cell<HWND>,
    /// Cửa sổ tiền cảnh ở lần đánh giá cuối.
    fg: Cell<Tracked>,
    /// Cửa sổ đã làm màn hình của island thành toàn màn hình. Giữ lại khi tiêu
    /// điểm chuyển sang màn hình khác (xem video một màn hình trong khi làm việc
    /// trên màn hình kia); ngược lại là null.
    culprit: Cell<Tracked>,
    thread_hooks: RefCell<Vec<ThreadHooks>>,
    /// Theo dõi di chuyển của cửa sổ tiền cảnh: chỉ bật khi không có
    /// thông báo từ shell (không có AppBar), O1.
    moves: Cell<bool>,
    busy: Cell<bool>,
    dirty: Cell<bool>,
}

/// Một cửa sổ và hình học của nó ở lần đánh giá cuối, giúp các sự kiện
/// vị trí theo từng bước di chuyển nhanh chóng biết có gì quan trọng thay đổi không.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Tracked {
    hwnd: HWND,
    /// Cửa sổ ứng dụng ngoài đang hiển thị và hình chữ nhật bao trọn màn hình của island.
    spans: bool,
    /// `spans`, đồng thời không viền và không phóng to: tự bản thân nó là toàn màn hình.
    covers: bool,
    on_island_monitor: bool,
}

impl Tracked {
    const NONE: Tracked = Tracked {
        hwnd: HWND(std::ptr::null_mut()),
        spans: false,
        covers: false,
        on_island_monitor: false,
    };
}

pub struct FullscreenWatcher {
    helper: HWND,
    fg_hook: HWINEVENTHOOK,
    appbar: Cell<bool>,
}

impl FullscreenWatcher {
    /// Phải gọi trên UI thread (thread sở hữu vòng lặp thông điệp phân phối
    /// các callback WinEvent và thông điệp AppBar).
    pub fn start(helper: HWND, sink: EventSink) -> windows::core::Result<Self> {
        if current().is_some() {
            return Err(windows::core::Error::new(E_UNEXPECTED, "full-screen watcher already running"));
        }
        let appbar = register_appbar(helper);
        let fg_hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                HMODULE::default(),
                Some(on_win_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if fg_hook.is_invalid() {
            if !appbar {
                return Err(windows::core::Error::new(E_UNEXPECTED, "no AppBar and no foreground hook"));
            }
            crate::pwarn!("fullscreen: foreground hook failed; relying on AppBar notifications");
        }
        let watch = Rc::new(Watch {
            sink,
            pid: unsafe { GetCurrentProcessId() },
            fullscreen: Cell::new(false),
            island: Cell::new(HWND::default()),
            fg: Cell::new(Tracked::NONE),
            culprit: Cell::new(Tracked::NONE),
            thread_hooks: RefCell::new(Vec::new()),
            moves: Cell::new(!appbar),
            busy: Cell::new(false),
            dirty: Cell::new(false),
        });
        let me = Self {
            helper,
            fg_hook,
            appbar: Cell::new(appbar),
        };
        let stored = WATCH.try_with(|w| match w.try_borrow_mut() {
            Ok(mut g) => {
                *g = Some(watch.clone());
                true
            }
            Err(_) => false,
        });
        if !matches!(stored, Ok(true)) {
            // `me` bị drop tại đây, sẽ gỡ bỏ AppBar và hook.
            return Err(windows::core::Error::new(E_UNEXPECTED, "full-screen watcher state unavailable"));
        }
        // NotchNeik có thể khởi động khi đã có cửa sổ ở chế độ toàn màn hình.
        if let Some(on) = reevaluate(&watch, None) {
            watch.sink.send(AppEvent::Fullscreen(on));
        }
        Ok(me)
    }

    /// Callback `WM_APP_APPBAR` của cửa sổ phụ. Chỉ trả về `Some(state)`
    /// khi trạng thái toàn màn hình của màn hình island thay đổi.
    pub fn on_appbar_message(&self, wp: WPARAM, _lp: LPARAM, monitor: isize) -> Option<bool> {
        if wp.0 != ABN_FULLSCREENAPP as usize {
            return None;
        }
        // lParam báo "mở"/"đóng" cho *một* màn hình nào đó; đánh giá lại màn hình của ta.
        let w = current()?;
        let hint = HMONITOR(monitor as *mut core::ffi::c_void);
        let on = reevaluate(&w, Some(hint))?;
        // Xếp trạng thái mới vào hàng đợi sau mọi báo cáo WinEvent còn chờ
        // trong channel, để báo cáo cũ hơn không thể ghi đè nó. App bỏ qua bản
        // lặp lại (chỉ hành động khi trạng thái khác đi).
        w.sink.send(AppEvent::Fullscreen(on));
        Some(on)
    }

    /// Đăng ký lại AppBar sau khi Explorer khởi động lại (`TaskbarCreated`):
    /// shell mới không lưu bản đăng ký cũ.
    pub fn on_taskbar_created(&self) {
        if self.appbar.get() {
            unregister_appbar(self.helper);
        }
        self.appbar.set(register_appbar(self.helper));
        if let Some(w) = current() {
            w.moves.set(!self.appbar.get());
            if let Some(on) = reevaluate(&w, None) {
                w.sink.send(AppEvent::Fullscreen(on));
            }
        }
    }

    /// NotchNeik: đánh giá lại mà không cần tín hiệu đến. Trạng thái
    /// do shell trả về (`QUNS_BUSY` v.v.) có thể đổi âm thầm, và khi
    /// đóng game nó có thể kẹt một lúc ở "toàn màn hình" nếu bên dưới có
    /// trình duyệt đang phóng to (D93).
    pub fn recheck(&self) {
        if let Some(w) = current() {
            if let Some(on) = reevaluate(&w, None) {
                w.sink.send(AppEvent::Fullscreen(on));
            }
        }
    }

    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for FullscreenWatcher {
    fn drop(&mut self) {
        let watch = WATCH
            .try_with(|w| w.try_borrow_mut().ok().and_then(|mut g| g.take()))
            .ok()
            .flatten();
        if let Some(w) = watch {
            // Gỡ mọi hook theo thread.
            drop(w.thread_hooks.take());
        }
        if !self.fg_hook.is_invalid() {
            unsafe {
                let _ = UnhookWinEvent(self.fg_hook);
            }
        }
        if self.appbar.get() {
            unregister_appbar(self.helper);
        }
    }
}

// ------------------------------------------------------------------ AppBar

fn appbar_data(helper: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: helper,
        uCallbackMessage: WM_APP_APPBAR,
        ..Default::default()
    }
}

fn register_appbar(helper: HWND) -> bool {
    let mut abd = appbar_data(helper);
    let ok = unsafe { SHAppBarMessage(ABM_NEW, &mut abd) } != 0;
    if !ok {
        crate::pwarn!("fullscreen: AppBar registration failed; relying on window events");
    }
    ok
}

fn unregister_appbar(helper: HWND) {
    let mut abd = appbar_data(helper);
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
}

// ------------------------------------------------------------------ WinEvents

fn current() -> Option<Rc<Watch>> {
    WATCH.try_with(|w| w.try_borrow().ok().and_then(|g| g.clone())).ok().flatten()
}

unsafe extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    idobject: i32,
    idchild: i32,
    _thread: u32,
    _time: u32,
) {
    // Bộ lọc rẻ nhất trước: sự kiện caret và con trỏ kết thúc ngay tại đây.
    if event != EVENT_SYSTEM_FOREGROUND && (idobject != OBJID_WINDOW.0 || idchild != CHILDID_SELF as i32) {
        return;
    }
    let Some(w) = current() else { return };
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        let fg = w.fg.get();
        let culprit = w.culprit.get();
        let last = if hwnd == fg.hwnd {
            fg
        } else if hwnd == culprit.hwnd {
            culprit
        } else {
            return;
        };
        // Khi kéo cửa sổ sự kiện này bắn mỗi lần chuột nhúc nhích: chỉ thay đổi
        // ảnh hưởng đến quy tắc kiểm tra mới đáng đánh giá lại toàn bộ.
        let mon = island_monitor(&w, None);
        if track(&w, hwnd, mon, monitor_rect(mon).as_ref()) == last {
            return;
        }
    } else if event != EVENT_SYSTEM_FOREGROUND {
        // EVENT_OBJECT_DESTROY ..= EVENT_OBJECT_HIDE: chỉ quan tâm cửa sổ đang giữ.
        if hwnd.is_invalid() || hwnd != w.culprit.get().hwnd {
            return;
        }
    }
    match reevaluate(&w, None) {
        Some(on) => w.sink.send(AppEvent::Fullscreen(on)),
        // Vẫn toàn màn hình, nhưng cửa sổ tiền cảnh mới (game thường tự đặt
        // topmost) có thể nằm trên island: báo lại để app nâng island lên.
        None if event == EVENT_SYSTEM_FOREGROUND && w.fullscreen.get() => w.sink.send(AppEvent::Fullscreen(true)),
        // Bất kỳ cửa sổ tiền cảnh mới nào cũng có thể làm vậy (trình duyệt còn
        // topmost sau F11, công cụ "luôn ở trên cùng").
        None if event == EVENT_SYSTEM_FOREGROUND => w.sink.send(AppEvent::Foreground),
        None => {}
    }
}

/// Các hook vị trí (và hook hủy/ẩn cho cửa sổ toàn màn hình đang giữ)
/// trên một UI thread của tiến trình ngoài.
struct ThreadHooks {
    tid: u32,
    moves: bool,
    life: bool,
    hooks: [HWINEVENTHOOK; 2],
}

impl ThreadHooks {
    fn install(t: Want) -> Option<Self> {
        let hook = |min: u32, max: u32| unsafe {
            SetWinEventHook(
                min,
                max,
                HMODULE::default(),
                Some(on_win_event),
                t.pid,
                t.tid,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        let loc = if t.moves {
            hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)
        } else {
            HWINEVENTHOOK::default()
        };
        // DESTROY..=HIDE bao gồm cả SHOW; callback sẽ lọc theo cửa sổ.
        let gone = if t.life {
            hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE)
        } else {
            HWINEVENTHOOK::default()
        };
        if (t.moves && loc.is_invalid()) || (t.life && gone.is_invalid()) {
            if !WARNED_THREAD_HOOK.swap(true, Ordering::Relaxed) {
                crate::pwarn!("fullscreen: thread hook failed ({})", windows::core::Error::from_win32());
            }
            if loc.is_invalid() && gone.is_invalid() {
                return None;
            }
        }
        Some(Self {
            tid: t.tid,
            moves: t.moves,
            life: t.life,
            hooks: [loc, gone],
        })
    }
}

impl Drop for ThreadHooks {
    fn drop(&mut self) {
        for h in self.hooks {
            if !h.is_invalid() {
                unsafe {
                    let _ = UnhookWinEvent(h);
                }
            }
        }
    }
}

/// Các hook mà một thread ngoài muốn gắn: theo dõi di chuyển cửa sổ (`moves`)
/// và sự kiện đóng của cửa sổ đang che màn hình (`life`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Want {
    tid: u32,
    pid: u32,
    moves: bool,
    life: bool,
}

/// Xác định các hook cần gắn lên thread của cửa sổ tiền cảnh (`fg`) và
/// cửa sổ che màn hình nếu khác (`culprit`); `fg_covers`: cửa sổ tiền cảnh chính là
/// cửa sổ đang che. NotchNeik (O1, D121): chỉ theo dõi di chuyển khi không có
/// thông báo của shell (`moves` là false khi có AppBar): nếu chạy out-of-context,
/// mỗi di chuyển chuột hay con trỏ văn bản của app đó đều đánh thức UI thread
/// (đo được 200-334 lần/giây) dù bộ lọc có bỏ qua. `ABN_FULLSCREENAPP`
/// đã báo sẵn khi nhấn F11 và xem video toàn màn hình.
fn wanted_hooks(fg: Option<(u32, u32)>, culprit: Option<(u32, u32)>, fg_covers: bool, moves: bool) -> Vec<Want> {
    let mut want: Vec<Want> = Vec::with_capacity(2);
    if let Some((tid, pid)) = fg {
        // NotchNeik: nếu là cửa sổ đang che màn hình, theo dõi cả lúc nó đóng, vì khi
        // đóng nó có thể không có cửa sổ nào lên tiền cảnh ngay và sẽ không có
        // thêm `EVENT_SYSTEM_FOREGROUND` (notch sẽ bị ẩn mãi).
        want.push(Want {
            tid,
            pid,
            moves,
            life: fg_covers,
        });
    }
    if let Some((tid, pid)) = culprit {
        match want.iter_mut().find(|t| t.tid == tid) {
            Some(t) => t.life = true,
            None => want.push(Want {
                tid,
                pid,
                moves,
                life: true,
            }),
        }
    }
    want.retain(|t| t.moves || t.life);
    want
}

/// Giữ các hook trên thread của cửa sổ tiền cảnh và cửa sổ toàn màn hình
/// được giữ lại (tối đa hai thread), tái sử dụng hook còn phù hợp.
fn update_thread_hooks(w: &Watch) {
    let fg = w.fg.get().hwnd;
    let culprit = w.culprit.get().hwnd;
    let other = if culprit != fg { foreign_thread(w, culprit) } else { None };
    let want = wanted_hooks(foreign_thread(w, fg), other, culprit == fg && !culprit.is_invalid(), w.moves.get());
    let mut old = w.thread_hooks.take();
    let mut new = Vec::with_capacity(want.len());
    for t in want {
        match old.iter().position(|h| h.tid == t.tid && h.moves == t.moves && h.life == t.life) {
            Some(i) => new.push(old.swap_remove(i)),
            None => new.extend(ThreadHooks::install(t)),
        }
    }
    drop(old); // gỡ hook các thread không còn theo dõi
    w.thread_hooks.replace(new);
}

/// `(thread id, process id)` của cửa sổ thuộc tiến trình khác.
fn foreign_thread(w: &Watch, hwnd: HWND) -> Option<(u32, u32)> {
    if hwnd.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (tid != 0 && pid != w.pid).then_some((tid, pid))
}

// ------------------------------------------------------------------ quy tắc

/// Đánh giá lại và lưu kết quả; chỉ trả về `Some(state)` khi có thay đổi.
/// Các tín hiệu đến trong lúc đang đánh giá (một lệnh gọi OS có thể phân phối
/// thông điệp đã gửi và WinEvent) sẽ đánh dấu bẩn và được gộp vào lần chạy lại.
fn reevaluate(w: &Watch, hint: Option<HMONITOR>) -> Option<bool> {
    if w.busy.replace(true) {
        w.dirty.set(true);
        return None;
    }
    let before = w.fullscreen.get();
    let mut verdict = Verdict::off();
    for _ in 0..MAX_PASSES {
        w.dirty.set(false);
        verdict = evaluate(w, hint);
        if !w.dirty.get() {
            break;
        }
    }
    w.fullscreen.set(verdict.on);
    update_thread_hooks(w);
    w.busy.set(false);
    if verdict.on == before {
        return None;
    }
    if verdict.on {
        let class = if verdict.hwnd.is_invalid() {
            "-".to_string()
        } else {
            class_name(verdict.hwnd)
        };
        crate::pinfo!("fullscreen: {} (window class {class})", verdict.why);
    } else {
        crate::pinfo!("fullscreen: monitor uncovered");
    }
    Some(verdict.on)
}

struct Verdict {
    on: bool,
    why: &'static str,
    /// Cửa sổ quyết định kết quả (class của nó sẽ được ghi vào log).
    hwnd: HWND,
}

impl Verdict {
    fn off() -> Self {
        Self {
            on: false,
            why: "",
            hwnd: HWND::default(),
        }
    }
    fn on(why: &'static str, hwnd: HWND) -> Self {
        Self { on: true, why, hwnd }
    }
}

/// Màn hình của island được tính là toàn màn hình khi:
/// 1. cửa sổ tiền cảnh tự che kín nó: bao trọn màn hình, là cửa sổ ứng dụng
///    ngoài (không phải của ta, không phải desktop hay shell), không có viền và
///    không ở trạng thái phóng to (xem [`is_ordinary_window`]); hoặc
/// 2. shell báo chế độ thuyết trình; hoặc
/// 3. shell báo ứng dụng toàn màn hình (`QUNS_BUSY`) hoặc Direct3D toàn màn
///    hình, và cửa sổ tiền cảnh bao trọn màn hình của island. Các trạng thái đó
///    mang tính toàn hệ thống nên nếu chỉ dựa vào chúng thì island cũng bị ẩn
///    khi có video toàn màn hình trên màn hình *khác*; đòi hỏi cửa sổ tiền cảnh
///    phải bao trọn màn hình này sẽ giữ island ở nơi người dùng làm việc, đồng
///    thời vẫn bắt được các cửa sổ toàn màn hình còn giữ viền hoặc trạng thái
///    phóng to; hoặc
/// 4. tiêu điểm đang ở màn hình khác và cửa sổ làm màn hình này toàn màn hình
///    lần trước vẫn còn che nó.
fn evaluate(w: &Watch, hint: Option<HMONITOR>) -> Verdict {
    let mon = island_monitor(w, hint);
    let rect = monitor_rect(mon);
    let fg = track(w, unsafe { GetForegroundWindow() }, mon, rect.as_ref());
    w.fg.set(fg);
    if fg.covers {
        w.culprit.set(fg);
        return Verdict::on("the foreground window covers the monitor", fg.hwnd);
    }
    let quns = unsafe { SHQueryUserNotificationState() }.unwrap_or(QUERY_USER_NOTIFICATION_STATE(0));
    if quns == QUNS_PRESENTATION_MODE {
        return Verdict::on("presentation mode", fg.hwnd);
    }
    if fg.spans && fg.on_island_monitor {
        if quns == QUNS_RUNNING_D3D_FULL_SCREEN {
            return Verdict::on("Direct3D full screen", fg.hwnd);
        }
        if quns == QUNS_BUSY {
            return Verdict::on("the shell reports a full-screen app", fg.hwnd);
        }
    }
    let kept = w.culprit.get();
    if !fg.on_island_monitor && !kept.hwnd.is_invalid() && kept.hwnd != fg.hwnd {
        let now = track(w, kept.hwnd, mon, rect.as_ref());
        if now.covers {
            w.culprit.set(now);
            return Verdict::on("a full-screen window stays on this monitor", now.hwnd);
        }
    }
    w.culprit.set(Tracked::NONE);
    Verdict::off()
}

fn track(w: &Watch, hwnd: HWND, mon: HMONITOR, rect: Option<&RECT>) -> Tracked {
    if hwnd.is_invalid() {
        // Không có cửa sổ tiền cảnh (đang chuyển cửa sổ): nó không nằm ở màn hình khác.
        return Tracked {
            on_island_monitor: true,
            ..Tracked::NONE
        };
    }
    let on_island_monitor = unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        m.is_invalid() || mon.is_invalid() || m == mon
    };
    let spans = rect.is_some_and(|r| spans(w, hwnd, r));
    let covers = spans && !is_ordinary_window(hwnd);
    Tracked {
        hwnd,
        spans,
        covers,
        on_island_monitor,
    }
}

/// Đúng khi `hwnd` là cửa sổ ngoài, không phải shell, đang hiển thị và có hình
/// chữ nhật bao trọn hình chữ nhật màn hình `mon` (pixel vật lý: tiến trình
/// nhận thức DPI per-monitor-v2 nên cả hai đều chưa scale).
fn spans(w: &Watch, hwnd: HWND, mon: &RECT) -> bool {
    unsafe {
        if !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() || !contains(&r, mon) {
            return false;
        }
        if hwnd == GetDesktopWindow() || hwnd == GetShellWindow() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == w.pid || is_cloaked(hwnd) {
            return false;
        }
    }
    let class = class_name(hwnd);
    !SHELL_CLASSES.contains(&class.as_str())
}

/// Phóng to hoặc có viền (caption / khung chỉnh cỡ): cửa sổ ứng dụng bình thường.
/// Trên màn hình không có taskbar hoặc taskbar tự ẩn, cửa sổ phóng to phủ hết
/// cả màn hình mà không phải toàn màn hình; trình duyệt, trình phát video và game
/// không viền đều bỏ viền khi vào toàn màn hình.
fn is_ordinary_window(hwnd: HWND) -> bool {
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        IsZoomed(hwnd).as_bool() || style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0
    }
}

fn contains(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

/// Bị DWM ẩn (màn hình ảo khác, ứng dụng UWP bị tạm dừng).
fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    ok.is_ok() && cloaked != 0
}

/// Class của cửa sổ đầu tiên nằm trên island theo thứ tự z-order mà chồng lấn
/// lên nó: đang hiển thị, không bị cloak, không phải của ta, và không phải
/// pop-up hay bề mặt shell (những thứ đó có thể che island thoáng qua). `None`
/// khi island đang ở trên cùng.
pub fn window_above(island: HWND) -> Option<String> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(island, &mut r) }.ok()?;
    let pid = unsafe { GetCurrentProcessId() };
    let mut hwnd = island;
    // Mỗi bước là một lời gọi rẻ; giới hạn chỉ để đề phòng z-order thay đổi trong lúc duyệt.
    for _ in 0..2048 {
        hwnd = unsafe { GetWindow(hwnd, GW_HWNDPREV) }.ok()?;
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || is_cloaked(hwnd) {
            continue;
        }
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut wr) }.is_err()
            || wr.left >= r.right
            || wr.right <= r.left
            || wr.top >= r.bottom
            || wr.bottom <= r.top
        {
            continue;
        }
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        if owner == pid {
            continue;
        }
        let class = class_name(hwnd);
        if SHELL_CLASSES.contains(&class.as_str()) || POPUP_CLASSES.contains(&class.as_str()) {
            continue;
        }
        return Some(class);
    }
    None
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    let n = usize::try_from(n).unwrap_or(0).min(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Màn hình của island: ưu tiên gợi ý từ app (nhánh AppBar), rồi đến màn hình
/// chứa cửa sổ island, cuối cùng là màn hình chính.
fn island_monitor(w: &Watch, hint: Option<HMONITOR>) -> HMONITOR {
    if let Some(h) = hint.filter(|h| monitor_rect(*h).is_some()) {
        return h;
    }
    let island = island_window(w);
    unsafe {
        if !island.is_invalid() {
            let m = MonitorFromWindow(island, MONITOR_DEFAULTTOPRIMARY);
            if !m.is_invalid() {
                return m;
            }
        }
        MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
    }
}

fn monitor_rect(mon: HMONITOR) -> Option<RECT> {
    if mon.is_invalid() {
        return None;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(mon, &mut mi).as_bool() }.then_some(mi.rcMonitor)
}

/// Cửa sổ notch (`NotchNeik.Island` của tiến trình này), được cache lại.
fn island_window(w: &Watch) -> HWND {
    let cached = w.island.get();
    if !cached.is_invalid() && unsafe { IsWindow(cached) }.as_bool() {
        return cached;
    }
    let mut after = HWND::default();
    let found = loop {
        let next = unsafe { FindWindowExW(HWND::default(), after, crate::window::ISLAND_CLASS, PCWSTR::null()) };
        let Ok(h) = next else { break HWND::default() };
        if h.is_invalid() {
            break HWND::default();
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid == w.pid {
            break h;
        }
        after = h;
    };
    w.island.set(found);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_the_appbar_no_hook_follows_every_move() {
        // O1: khi có thông báo từ shell, hook di chuyển (vốn đánh thức UI mỗi khi
        // chuột hoặc con trỏ văn bản của app tiền cảnh nhúc nhích) sẽ không gắn;
        // chỉ theo dõi lúc đóng của cửa sổ đang che màn hình.
        assert!(wanted_hooks(Some((10, 1)), None, false, false).is_empty());
        assert_eq!(
            wanted_hooks(Some((10, 1)), None, true, false),
            vec![Want {
                tid: 10,
                pid: 1,
                moves: false,
                life: true
            }]
        );
        assert_eq!(
            wanted_hooks(Some((10, 1)), Some((20, 2)), false, false),
            vec![Want {
                tid: 20,
                pid: 2,
                moves: false,
                life: true
            }]
        );
    }

    #[test]
    fn without_the_appbar_moves_are_watched_as_before() {
        assert_eq!(
            wanted_hooks(Some((10, 1)), None, false, true),
            vec![Want {
                tid: 10,
                pid: 1,
                moves: true,
                life: false
            }]
        );
        assert_eq!(
            wanted_hooks(Some((10, 1)), Some((20, 2)), false, true),
            vec![
                Want {
                    tid: 10,
                    pid: 1,
                    moves: true,
                    life: false
                },
                Want {
                    tid: 20,
                    pid: 2,
                    moves: true,
                    life: true
                }
            ]
        );
        // Cùng một thread: chỉ một bộ hook, kèm theo dõi lúc đóng.
        assert_eq!(
            wanted_hooks(Some((10, 1)), Some((10, 1)), false, true),
            vec![Want {
                tid: 10,
                pid: 1,
                moves: true,
                life: true
            }]
        );
    }

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn exact_and_overhanging_rects_cover_the_monitor() {
        let mon = r(1920, 0, 4480, 1440);
        assert!(contains(&mon, &mon));
        assert!(contains(&r(1912, -8, 4488, 1448), &mon));
    }

    #[test]
    fn a_rect_short_of_any_edge_does_not_cover() {
        let mon = r(0, 0, 1920, 1080);
        assert!(!contains(&r(0, 0, 1920, 1040), &mon)); // phía trên taskbar
        assert!(!contains(&r(1, 0, 1920, 1080), &mon));
        assert!(!contains(&r(0, 0, 1919, 1080), &mon));
        assert!(!contains(&r(0, 1, 1920, 1080), &mon));
    }
}
