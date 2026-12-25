//! Nội dung đang phát, qua phiên đa phương tiện Windows (GSMTC, `Windows.Media.Control`).
//!
//! Một luồng worker MTA chuyên biệt sở hữu trình quản lý phiên và mọi đối tượng
//! phiên. Các trình xử lý sự kiện WinRT chạy trên luồng thread-pool và chỉ gửi
//! một [`Msg`] tới worker đó; worker gộp các loạt sự kiện liên tiếp thành tối đa
//! một lần làm mới mỗi ~100 ms, đọc phiên được chọn và báo cho luồng giao diện
//! những gì đã thay đổi:
//!
//! * `AppEvent::Media(Some/None)` khi phiên, bản nhạc hoặc nút điều khiển thay đổi,
//! * `AppEvent::MediaTimeline` khi chỉ vị trí / trạng thái phát thay đổi,
//! * `AppEvent::MediaArt` sau khi ảnh bìa album của bản nhạc được giải mã.
//!
//! Các lệnh giao diện (phát/tạm dừng, bài tiếp, tua, …) đi qua cùng kênh, nên
//! luồng giao diện không bao giờ phải chờ GSMTC. GSMTC giao tiếp với tiến trình
//! khác và có thể treo khi trình phát gặp lỗi, nên mọi thao tác bất đồng bộ đều
//! được chờ có giới hạn thời gian (và hủy khi hết hạn), còn lỗi từ phiên đã chết
//! sẽ khiến worker chọn phiên khác.
//!
//! Khi không có thay đổi nào, worker ngủ trong `recv` chặn (tốn 0% CPU).

use crate::commands::MediaCmd;
use crate::events::{AppEvent, EventSink};
use crate::state::MediaSession;
use notchneik_core::nowplaying::{self, Controls as Caps, NothingGrace, UntitledGrace};
use notchneik_core::timeline::{PendingSeek, Timeline};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::{IUnknown, Interface, RuntimeType, HSTRING, PCWSTR};
use windows::Foundation::{
    AsyncOperationCompletedHandler, AsyncStatus, EventRegistrationToken, IAsyncOperation, IReference, TypedEventHandler,
};
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackInfo as PlaybackInfo,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, SessionsChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Media::MediaPlaybackType;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference, InputStreamOptions};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, REGDB_E_CLASSNOTREG};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};

/// Chờ khoảng thời gian này sau sự kiện đầu tiên của một loạt trước khi làm mới.
const COALESCE: Duration = Duration::from_millis(50);
/// Không bao giờ làm mới thường xuyên hơn khoảng này.
const MIN_INTERVAL: Duration = Duration::from_millis(100);
/// Giới hạn thời gian cho một lệnh gọi bất đồng bộ GSMTC.
const OP_TIMEOUT: Duration = Duration::from_secs(2);
/// Giới hạn thời gian khi tạo trình quản lý phiên (khởi động nguội có thể chậm).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_RETRY_MIN: Duration = Duration::from_secs(2);
const CONNECT_RETRY_MAX: Duration = Duration::from_secs(300);
/// Sau một lệnh, gửi lại trạng thái phát thực tế sau khoảng thời gian này để sửa
/// trạng thái phát/tạm dừng lạc quan trên giao diện nếu trình phát bỏ qua lệnh.
const RESYNC_AFTER_CMD: Duration = Duration::from_millis(1200);
/// Một bản nhạc mới không có ảnh bìa sau khoảng thời gian này nghĩa là không có
/// ảnh: một số trình phát công bố ảnh sau tiêu đề một chút.
const NO_ART_AFTER: Duration = Duration::from_millis(1500);
/// Dài hơn mức này (một tuần) không phải thời lượng mà là luồng phát trực tiếp.
const MAX_LENGTH_S: f64 = 7.0 * 86_400.0;
/// Trong khi thao tác tua chờ trình phát báo lại, kiểm tra lại theo chu kỳ này.
const SEEK_RECHECK: Duration = Duration::from_millis(300);
/// Số lần thử lại khi đọc thông tin bản nhạc bị hết thời gian (500 ms, 1 s, 2 s).
const PROPS_RETRIES: u32 = 3;
/// Số lần đọc ảnh bìa mỗi bản nhạc: lần đầu cộng các lần đọc lại khi trình phát
/// thông báo thuộc tính mới cho cùng bản nhạc (một số trình phát gửi ảnh cũ trước).
const ART_READS_PER_TRACK: u8 = 3;
/// Kích thước cạnh ảnh bìa được giải mã: theo kích thước Music vẽ (62 dp) ở tỷ lệ
/// của notch, do giao diện đặt (O31). Mặc định 160 px cho tới khi được cập nhật.
static ART_PX: AtomicU32 = AtomicU32::new(160);

/// Tỷ lệ giao diện (px mỗi DIP) đã thay đổi: ảnh bìa tiếp theo sẽ giải mã theo tỷ lệ này.
pub fn set_art_scale(scale: f32) {
    ART_PX.store(art_px(scale), Ordering::Relaxed);
}

/// Số pixel cho ảnh bìa 62 dp ở tỷ lệ `scale`, nằm trong giới hạn hợp lý.
fn art_px(scale: f32) -> u32 {
    let px = (notchneik_core::music_layout::ART * scale).ceil();
    if px.is_finite() {
        (px as u32).clamp(32, 320)
    } else {
        160
    }
}
const ART_MAX_BYTES: u64 = 16 << 20;
const TICKS_PER_S: f64 = 10_000_000.0;
/// Ảnh chụp dòng thời gian cũ hơn mức này (hoặc từ tương lai) sẽ không được ngoại suy.
const MAX_SNAPSHOT_AGE_TICKS: i64 = 3600 * 10_000_000;
/// Độ lệch vị trí (giây) được chấp nhận trước khi gửi bản cập nhật dòng thời gian.
const POSITION_TOLERANCE_S: f64 = 0.35;
/// Số lần ghi log bước nhảy vị trí cho mỗi bản nhạc (cho biết báo cáo của trình phát
/// ổn định đến đâu; đồng hồ lời bài hát sẽ làm mượt và log cho biết phải chỉnh nhiều cỡ nào).
const TIMELINE_LOGS_PER_TRACK: u32 = 12;

// ------------------------------------------------------------------ dịch vụ

pub struct MediaService {
    tx: Sender<Msg>,
}

impl MediaService {
    /// Khởi chạy worker GSMTC. Trả về ngay; việc kết nối trình quản lý phiên diễn
    /// ra trên luồng worker (và được thử lại ở đó nếu thất bại).
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        std::thread::Builder::new()
            .name("notchneik-media".into())
            .spawn(move || worker_main(sink, worker_tx, rx))
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("media thread: {e}")))?;
        Ok(Self { tx })
    }

    /// Đưa lệnh điều khiển vào hàng đợi; không bao giờ chặn.
    pub fn send(&self, cmd: MediaCmd) {
        let _ = self.tx.send(Msg::Cmd(cmd));
    }
}

impl Drop for MediaService {
    fn drop(&mut self) {
        // Worker tự hủy đăng ký và thoát; không join để luồng giao diện không thể
        // bị kẹt phía sau một lệnh gọi GSMTC đang treo.
        let _ = self.tx.send(Msg::Quit);
    }
}

#[derive(Clone, Debug)]
enum Msg {
    Cmd(MediaCmd),
    SessionsChanged,
    CurrentChanged,
    /// Các sự kiện phiên mang id nội bộ của phiên mà chúng được đăng ký.
    /// Sự kiện thuộc tính / dòng thời gian từ phiên không còn theo dõi sẽ bị bỏ qua;
    /// sự kiện phát lại có ý nghĩa với mọi phiên (trình phát bắt đầu phát có thể giành quyền).
    Props(u64),
    Timeline(u64),
    Playback(u64),
    Quit,
}

fn worker_main(sink: EventSink, tx: Sender<Msg>, rx: Receiver<Msg>) {
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() {
        crate::pwarn!("media: COM init failed ({hr:?}); now playing disabled");
        return;
    }
    {
        let mut w = Worker::new(sink, tx);
        w.run(&rx);
        w.shutdown();
    }
    unsafe { CoUninitialize() };
}

// ------------------------------------------------------------------ hỗ trợ bất đồng bộ

#[derive(Debug)]
enum OpErr {
    Timeout,
    Os(windows::core::Error),
}

impl From<windows::core::Error> for OpErr {
    fn from(e: windows::core::Error) -> Self {
        OpErr::Os(e)
    }
}

impl std::fmt::Display for OpErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpErr::Timeout => f.write_str("timed out"),
            OpErr::Os(e) => write!(f, "{e}"),
        }
    }
}

/// Chờ một thao tác bất đồng bộ WinRT trên luồng worker, bỏ cuộc (và hủy nó)
/// sau `timeout`. Việc hoàn tất được báo qua trình xử lý Completed của thao tác;
/// nếu không gắn được, `Status()` sẽ được thăm dò với khoảng ngủ ngắn tăng dần.
fn wait<T: RuntimeType + 'static>(op: &IAsyncOperation<T>, timeout: Duration) -> Result<T, OpErr> {
    if op.Status()? == AsyncStatus::Started {
        let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
        let on_done = AsyncOperationCompletedHandler::<T>::new(move |_, _| {
            let _ = done_tx.try_send(());
            Ok(())
        });
        if op.SetCompleted(&on_done).is_ok() {
            let _ = done_rx.recv_timeout(timeout);
        } else {
            let deadline = Instant::now() + timeout;
            let mut nap = Duration::from_millis(1);
            while matches!(op.Status(), Ok(AsyncStatus::Started)) && Instant::now() < deadline {
                std::thread::sleep(nap);
                nap = (nap * 2).min(Duration::from_millis(16));
            }
        }
    }
    match op.Status()? {
        AsyncStatus::Completed => Ok(op.GetResults()?),
        AsyncStatus::Error => Err(OpErr::Os(match op.ErrorCode() {
            Ok(hr) => windows::core::Error::from(hr),
            Err(e) => e,
        })),
        AsyncStatus::Canceled => Err(OpErr::Os(windows::core::Error::from(E_ABORT))),
        _ => {
            let _ = op.Cancel();
            Err(OpErr::Timeout)
        }
    }
}

fn run_bool(op: windows::core::Result<IAsyncOperation<bool>>) -> Result<bool, OpErr> {
    wait(&op?, OP_TIMEOUT)
}

/// `windows-rs` báo đối tượng null như một lỗi "rỗng" với mã S_OK.
fn is_null(e: &windows::core::Error) -> bool {
    e.code().is_ok()
}

fn opt<T>(r: windows::core::Result<T>) -> windows::core::Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if is_null(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

fn handler<S: RuntimeType + 'static, A: RuntimeType + 'static>(tx: &Sender<Msg>, msg: Msg) -> TypedEventHandler<S, A> {
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        let _ = tx.send(msg.clone());
        Ok(())
    })
}

/// Định danh COM của một phiên (ổn định chừng nào ta còn giữ tham chiếu).
fn identity(s: &Session) -> usize {
    s.cast::<IUnknown>()
        .map(|u| u.as_raw() as usize)
        .unwrap_or_else(|_| s.as_raw() as usize)
}

fn is_actively_playing(s: &Session, app_id: &str) -> bool {
    let Ok(info) = s.GetPlaybackInfo() else {
        return false;
    };
    let Ok(status) = info.PlaybackStatus() else {
        return false;
    };
    if status != PlaybackStatus::Playing {
        return false;
    }
    let reported = opt(info.PlaybackRate()).ok().flatten().and_then(|r| r.Value().ok());
    let rate = nowplaying::playback_rate(reported, app_id);
    if let Ok(tl) = s.GetTimelineProperties() {
        if let (Ok(start), Ok(end), Ok(pos)) = (tl.StartTime(), tl.EndTime(), tl.Position()) {
            let updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
            let now_mono = crate::clock::mono();
            let t = make_timeline(
                start.Duration,
                end.Duration,
                pos.Duration,
                updated,
                true,
                rate,
                crate::clock::filetime_now(),
                now_mono,
            );
            return session_actively_playing(status, rate, t.position_at(now_mono), t.duration_s);
        }
    }
    session_actively_playing(status, rate, 0.0, 0.0)
}

fn playback_status(s: &Session) -> PlaybackStatus {
    s.GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .unwrap_or(PlaybackStatus::Closed)
}

// ------------------------------------------------------------------ đăng ký sự kiện

/// Trình quản lý phiên cùng hai đăng ký sự kiện của nó.
struct ManagerSub {
    mgr: Manager,
    current: Option<EventRegistrationToken>,
    sessions: Option<EventRegistrationToken>,
}

impl ManagerSub {
    fn new(mgr: Manager, tx: &Sender<Msg>) -> windows::core::Result<Self> {
        let h: TypedEventHandler<Manager, CurrentSessionChangedEventArgs> = handler(tx, Msg::CurrentChanged);
        let current = mgr.CurrentSessionChanged(&h)?;
        let h: TypedEventHandler<Manager, SessionsChangedEventArgs> = handler(tx, Msg::SessionsChanged);
        let sessions = match mgr.SessionsChanged(&h) {
            Ok(t) => t,
            Err(e) => {
                let _ = mgr.RemoveCurrentSessionChanged(current);
                return Err(e);
            }
        };
        Ok(Self {
            mgr,
            current: Some(current),
            sessions: Some(sessions),
        })
    }
}

impl Drop for ManagerSub {
    fn drop(&mut self) {
        if let Some(t) = self.current.take() {
            let _ = self.mgr.RemoveCurrentSessionChanged(t);
        }
        if let Some(t) = self.sessions.take() {
            let _ = self.mgr.RemoveSessionsChanged(t);
        }
    }
}

/// Một phiên mà ta biết đến. Mọi phiên đều báo thay đổi phát lại (để trình phát
/// mới bắt đầu có thể giành quyền); phiên được chọn còn báo thêm thay đổi thuộc
/// tính đa phương tiện và dòng thời gian.
struct Tracked {
    sid: u64,
    session: Session,
    identity: usize,
    aumid: String,
    /// Một lệnh gọi tới phiên này đã thất bại; tạm bỏ qua cho đến khi nó báo thay
    /// đổi phát lại hoặc danh sách phiên thay đổi.
    dead: bool,
    playback: Option<EventRegistrationToken>,
    props: Option<EventRegistrationToken>,
    timeline: Option<EventRegistrationToken>,
}

impl Tracked {
    fn follow(&mut self, tx: &Sender<Msg>) {
        if self.props.is_none() {
            let h: TypedEventHandler<Session, MediaPropertiesChangedEventArgs> = handler(tx, Msg::Props(self.sid));
            match self.session.MediaPropertiesChanged(&h) {
                Ok(t) => self.props = Some(t),
                Err(e) => crate::pwarn!("media: MediaPropertiesChanged subscribe failed ({e})"),
            }
        }
        if self.timeline.is_none() {
            let h: TypedEventHandler<Session, TimelinePropertiesChangedEventArgs> = handler(tx, Msg::Timeline(self.sid));
            match self.session.TimelinePropertiesChanged(&h) {
                Ok(t) => self.timeline = Some(t),
                Err(e) => crate::pwarn!("media: TimelinePropertiesChanged subscribe failed ({e})"),
            }
        }
    }

    fn unfollow(&mut self) {
        // Lỗi là điều bình thường khi trình phát đã thoát; không còn gì để hoàn tác.
        if let Some(t) = self.props.take() {
            let _ = self.session.RemoveMediaPropertiesChanged(t);
        }
        if let Some(t) = self.timeline.take() {
            let _ = self.session.RemoveTimelinePropertiesChanged(t);
        }
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.unfollow();
        if let Some(t) = self.playback.take() {
            let _ = self.session.RemovePlaybackInfoChanged(t);
        }
    }
}

// ------------------------------------------------------------------ dữ liệu

#[derive(Clone, Debug, Default, PartialEq)]
struct Meta {
    app_id: String,
    app_name: String,
    title: String,
    artist: String,
    album: String,
    reported_video: bool,
    /// `title` là tên ứng dụng: trình phát không cung cấp tiêu đề (D160).
    untitled: bool,
}

impl Meta {
    /// Đúng như giao diện hiển thị: phiên không tiêu đề sẽ lấy tên ứng dụng.
    fn named(&self) -> Meta {
        if !self.title.is_empty() {
            return self.clone();
        }
        Meta {
            title: self.app_name.clone(),
            untitled: true,
            ..self.clone()
        }
    }
}

/// Những gì giao diện đang hiển thị (dữ liệu gần nhất đã gửi).
struct Shown {
    meta: Meta,
    caps: Caps,
    timeline: Timeline,
}

#[derive(Default)]
struct ArtState {
    track_key: String,
    /// Mã băm của dữ liệu ảnh bìa gần nhất đã giải mã (hoặc giải mã thất bại).
    hash: Option<u64>,
    reads: u8,
    /// Trình phát đã gỡ ảnh bìa: ảnh đang hiện có thể là của bản nhạc trước.
    /// Sẽ bị xóa nếu không quay lại trong [`NO_ART_AFTER`].
    gone: bool,
}

impl ArtState {
    /// Trình phát hiện không có ảnh bìa. Trả về true khi bắt đầu chờ.
    fn withdrawn(&mut self) -> bool {
        self.hash.is_some() && !std::mem::replace(&mut self.gone, self.hash.is_some())
    }

    /// Trình phát đã có lại ảnh bìa.
    fn back(&mut self) {
        self.gone = false;
    }

    /// Đã hết thời gian chờ: trả về true khi bản nhạc thực sự không có ảnh bìa.
    fn expire(&mut self) -> bool {
        if self.gone {
            self.gone = false;
            self.hash = None;
        }
        self.hash.is_none()
    }
}

/// Thông báo cho giao diện về ảnh bìa: ảnh không giải mã được coi như không có.
fn art_event(key: &str, decoded: Result<crate::gfx::Image, String>) -> AppEvent {
    if let Err(e) = &decoded {
        crate::pwarn!("media: album art could not be decoded ({e})");
    }
    AppEvent::MediaArt {
        track_key: key.to_string(),
        art: decoded.ok(),
    }
}

#[derive(Default)]
struct Props {
    title: String,
    artist: String,
    album: String,
    thumb: Option<IRandomAccessStreamReference>,
    /// Ứng dụng báo rằng đang phát video (D156).
    video: bool,
}

#[derive(Clone, Copy, Default)]
struct Dirty {
    /// Đọc lại danh sách phiên.
    sessions: bool,
    /// Đọc lại thuộc tính đa phương tiện của phiên được chọn.
    props: bool,
    /// Có điều gì đó thay đổi; cần làm mới.
    any: bool,
    /// Phiên đang theo dõi báo vị trí mới (O36).
    timeline: bool,
}

impl Dirty {
    /// Chỉ có vị trí của phiên đang theo dõi thay đổi: không cần chọn lại phiên
    /// hay đọc gì khác ngoài dòng thời gian của nó (O36).
    fn timeline_only(&self) -> bool {
        self.timeline && !self.any && !self.sessions && !self.props
    }
}

// ------------------------------------------------------------------ worker

struct Worker {
    sink: EventSink,
    tx: Sender<Msg>,
    // Khai báo trước `mgr` để các phiên được giải phóng trước.
    sessions: Vec<Tracked>,
    mgr: Option<ManagerSub>,
    next_sid: u64,
    chosen: Option<u64>,

    // Bộ đệm của phiên được chọn.
    meta: Option<Meta>,
    thumb: Option<IRandomAccessStreamReference>,
    start_ticks: i64,
    props_retries: u32,

    shown: Option<Shown>,
    art: ArtState,
    names: HashMap<String, String>,

    dirty: Dirty,
    force_timeline: bool,
    /// Thao tác tua mà trình phát chưa báo lại: các báo cáo cũ hơn được giữ lại.
    pending_seek: Option<PendingSeek>,
    /// Các nút điều khiển trình phát báo lần gần nhất, đúng như đã ghi log (id phiên, nút điều khiển).
    logged_caps: Option<(String, Caps)>,
    /// Số lần nhảy vị trí đã ghi log cho bản nhạc đang hiện cho tới nay.
    timeline_logs: u32,
    refresh_at: Option<Instant>,
    /// Trình phát ngừng báo bản nhạc: bản đang hiện được giữ đến khi hết thời gian
    /// ân hạn (D117), sau đó lần làm mới sẽ quyết định.
    nothing: NothingGrace,
    /// Có nội dung phát không tiêu đề: hiển thị với tên ứng dụng sau khi hết thời gian
    /// ân hạn (D160). Dùng chung `nothing_at`.
    untitled: UntitledGrace,
    /// Thời điểm báo cho giao diện rằng bản nhạc mới không có ảnh bìa (giao diện
    /// giữ bố cục video trước đó cho tới khi đó).
    no_art_at: Option<Instant>,
    /// Thời điểm kiểm tra lại sau khi video trình duyệt kết thúc để tự quay về phiên còn đang phát.
    end_recheck_at: Option<Instant>,
    nothing_at: Option<Instant>,
    last_refresh: Option<Instant>,
    resync_at: Option<Instant>,
    connect_at: Option<Instant>,
    connect_backoff: Duration,
}

impl Worker {
    fn new(sink: EventSink, tx: Sender<Msg>) -> Self {
        Self {
            sink,
            tx,
            sessions: Vec::new(),
            mgr: None,
            next_sid: 1,
            chosen: None,
            meta: None,
            thumb: None,
            start_ticks: 0,
            props_retries: 0,
            shown: None,
            art: ArtState::default(),
            names: HashMap::new(),
            dirty: Dirty::default(),
            force_timeline: false,
            pending_seek: None,
            logged_caps: None,
            timeline_logs: 0,
            refresh_at: None,
            untitled: UntitledGrace::default(),
            no_art_at: None,
            end_recheck_at: None,
            nothing: NothingGrace::default(),
            nothing_at: None,
            last_refresh: None,
            resync_at: None,
            connect_at: None,
            connect_backoff: CONNECT_RETRY_MIN,
        }
    }

    fn run(&mut self, rx: &Receiver<Msg>) {
        self.connect();
        loop {
            let msg = match self.next_deadline() {
                None => match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                },
                Some(at) => {
                    let now = Instant::now();
                    if at <= now {
                        None
                    } else {
                        match rx.recv_timeout(at - now) {
                            Ok(m) => Some(m),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            };
            match msg {
                Some(Msg::Quit) => return,
                Some(m) => self.on_msg(m),
                None => self.on_timers(),
            }
        }
    }

    fn shutdown(&mut self) {
        self.sessions.clear();
        self.mgr = None;
    }

    fn next_deadline(&self) -> Option<Instant> {
        [
            self.refresh_at,
            self.resync_at,
            self.connect_at,
            self.nothing_at,
            self.no_art_at,
            self.end_recheck_at,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Cmd(c) => self.command(c),
            Msg::SessionsChanged => {
                self.dirty.sessions = true;
                self.poke();
            }
            Msg::CurrentChanged => self.poke(),
            Msg::Playback(sid) => {
                // Phiên có báo thay đổi nghĩa là đang hoạt động trở lại.
                if let Some(i) = self.index_of(sid) {
                    self.sessions[i].dead = false;
                }
                self.poke();
            }
            Msg::Props(sid) => {
                if self.chosen == Some(sid) {
                    self.dirty.props = true;
                    self.poke();
                }
            }
            Msg::Timeline(sid) => {
                if self.chosen == Some(sid) {
                    self.dirty.timeline = true;
                    self.schedule(COALESCE);
                }
            }
            Msg::Quit => {}
        }
    }

    fn on_timers(&mut self) {
        let now = Instant::now();
        if self.connect_at.is_some_and(|t| t <= now) {
            self.connect_at = None;
            self.connect();
        }
        if self.resync_at.is_some_and(|t| t <= now) {
            self.resync_at = None;
            self.force_timeline = true;
            self.poke();
        }
        if self.no_art_at.is_some_and(|t| t <= now) {
            self.no_art_at = None;
            if self.art.expire() {
                self.sink.send(AppEvent::MediaArt {
                    track_key: self.art.track_key.clone(),
                    art: None,
                });
            }
        }
        if self.nothing_at.is_some_and(|t| t <= now) {
            // Đã hết thời gian ân hạn: kiểm tra lại; nếu vẫn trống thì coi như không có gì.
            self.nothing_at = None;
            self.poke();
        }
        if self.end_recheck_at.is_some_and(|t| t <= now) {
            self.end_recheck_at = None;
            self.poke();
        }
        if self.refresh_at.is_some_and(|t| t <= Instant::now()) {
            self.refresh_at = None;
            self.refresh();
        }
    }

    fn poke(&mut self) {
        self.dirty.any = true;
        self.schedule(COALESCE);
    }

    /// Yêu cầu làm mới sau `delay`, nhưng không bao giờ sớm hơn MIN_INTERVAL
    /// sau lần làm mới trước. Một lịch làm mới sớm hơn đang chờ sẽ được giữ nguyên.
    fn schedule(&mut self, delay: Duration) {
        let mut at = Instant::now() + delay;
        if let Some(last) = self.last_refresh {
            at = at.max(last + MIN_INTERVAL);
        }
        self.refresh_at = Some(self.refresh_at.map_or(at, |t| t.min(at)));
    }

    // -------------------------------------------------------------- trình quản lý phiên

    fn connect(&mut self) {
        let result = Manager::RequestAsync()
            .map_err(OpErr::from)
            .and_then(|op| wait(&op, CONNECT_TIMEOUT))
            .and_then(|mgr| ManagerSub::new(mgr, &self.tx).map_err(OpErr::from));
        match result {
            Ok(m) => {
                crate::pinfo!("media: watching Windows media sessions");
                self.mgr = Some(m);
                self.connect_backoff = CONNECT_RETRY_MIN;
                self.dirty.sessions = true;
                self.poke();
            }
            Err(OpErr::Os(e)) if e.code() == REGDB_E_CLASSNOTREG => {
                crate::pwarn!("media: Windows media sessions are not available on this system ({e})");
                self.show_nothing();
            }
            Err(e) => {
                crate::pwarn!(
                    "media: could not reach Windows media sessions ({e}); retrying in {}s",
                    self.connect_backoff.as_secs()
                );
                self.show_nothing();
                self.connect_at = Some(Instant::now() + self.connect_backoff);
                self.connect_backoff = (self.connect_backoff * 2).min(CONNECT_RETRY_MAX);
            }
        }
    }

    /// Bản thân trình quản lý phiên gặp lỗi: bỏ tất cả và kết nối lại sau ít giây.
    fn manager_failed(&mut self, e: windows::core::Error) {
        crate::pwarn!("media: session manager failed ({e}); reconnecting");
        self.sessions.clear();
        self.mgr = None;
        self.chosen = None;
        self.reset_chosen_cache();
        self.connect_at = Some(Instant::now() + CONNECT_RETRY_MIN);
    }

    /// Đọc lại danh sách phiên, giữ nguyên đăng ký sự kiện của các phiên đã theo
    /// dõi. Trả về false khi trình quản lý phiên gặp lỗi.
    fn reload_sessions(&mut self) -> bool {
        let Some(mgr) = self.mgr.as_ref().map(|m| m.mgr.clone()) else {
            return false;
        };
        let list = mgr
            .GetSessions()
            .and_then(|v| (0..v.Size()?).map(|i| v.GetAt(i)).collect::<windows::core::Result<Vec<_>>>());
        let list = match list {
            Ok(l) => l,
            Err(e) => {
                self.manager_failed(e);
                return false;
            }
        };
        let mut old = std::mem::take(&mut self.sessions);
        let mut next = Vec::with_capacity(list.len());
        for session in list {
            let id = identity(&session);
            if let Some(pos) = old.iter().position(|t| t.identity == id) {
                // Danh sách phiên đã đổi: cho phiên từng lỗi trước đó thêm một cơ hội.
                let mut t = old.swap_remove(pos);
                t.dead = false;
                next.push(t);
                continue;
            }
            let aumid = session.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
            let sid = self.next_sid;
            self.next_sid += 1;
            let mut t = Tracked {
                sid,
                session,
                identity: id,
                aumid,
                dead: false,
                playback: None,
                props: None,
                timeline: None,
            };
            let h: TypedEventHandler<Session, PlaybackInfoChangedEventArgs> = handler(&self.tx, Msg::Playback(sid));
            match t.session.PlaybackInfoChanged(&h) {
                Ok(tok) => t.playback = Some(tok),
                Err(e) => crate::pwarn!("media: PlaybackInfoChanged subscribe failed ({e})"),
            }
            let name = self.app_name(&t.aumid);
            crate::pinfo!("media: session appeared: {name} ({})", t.aumid);
            next.push(t);
        }
        for t in &old {
            let name = self.app_name(&t.aumid);
            crate::pinfo!("media: session closed: {name}");
        }
        // Giải phóng các phiên còn lại sẽ gỡ bỏ trình xử lý sự kiện của chúng.
        drop(old);
        self.sessions = next;
        true
    }

    fn index_of(&self, sid: u64) -> Option<usize> {
        self.sessions.iter().position(|t| t.sid == sid)
    }

    fn find(&self, s: &Session) -> Option<usize> {
        let id = identity(s);
        if let Some(i) = self.sessions.iter().position(|t| t.identity == id) {
            return Some(i);
        }
        let aumid = s.SourceAppUserModelId().ok()?.to_string();
        self.sessions
            .iter()
            .position(|t| t.aumid == aumid && !t.dead)
            .or_else(|| self.sessions.iter().position(|t| t.aumid == aumid))
    }

    /// Chọn phiên để hiển thị. Trả về `None` cùng `self.mgr == None` nghĩa là
    /// trình quản lý phiên gặp lỗi trong lúc chọn.
    fn choose(&mut self, allow_reload: bool) -> Option<usize> {
        let mgr = self.mgr.as_ref()?.mgr.clone();
        let current = match opt(mgr.GetCurrentSession()) {
            Ok(c) => c,
            Err(e) => {
                self.manager_failed(e);
                return None;
            }
        };
        let mut cur = current.as_ref().and_then(|c| self.find(c));
        if current.is_some() && cur.is_none() && allow_reload {
            // Danh sách đã cũ (sự kiện SessionsChanged chưa kịp gửi tới).
            if !self.reload_sessions() {
                return None;
            }
            cur = current.as_ref().and_then(|c| self.find(c));
        }
        let alive: Vec<bool> = self.sessions.iter().map(|t| !t.dead).collect();
        let playing: Vec<bool> = self
            .sessions
            .iter()
            .map(|t| !t.dead && is_actively_playing(&t.session, &t.aumid))
            .collect();
        let prev = self.chosen.and_then(|sid| self.index_of(sid));
        pick_session(cur, prev, &playing, &alive)
    }

    /// Đặt `idx` làm phiên đang theo dõi. Trả về true khi có sự thay đổi.
    fn set_chosen(&mut self, idx: Option<usize>) -> bool {
        let sid = idx.and_then(|i| self.sessions.get(i)).map(|t| t.sid);
        if sid == self.chosen {
            return false;
        }
        if let Some(old) = self.chosen.and_then(|s| self.index_of(s)) {
            self.sessions[old].unfollow();
        }
        self.chosen = sid;
        self.end_recheck_at = None;
        self.reset_chosen_cache();
        if let Some(i) = idx {
            let tx = self.tx.clone();
            self.sessions[i].follow(&tx);
            let aumid = self.sessions[i].aumid.clone();
            let name = self.app_name(&aumid);
            crate::pinfo!("media: following {name}");
        }
        true
    }

    fn reset_chosen_cache(&mut self) {
        self.meta = None;
        self.thumb = None;
        self.start_ticks = 0;
        self.props_retries = 0;
        self.untitled.titled();
    }

    fn app_name(&mut self, aumid: &str) -> String {
        if let Some(n) = self.names.get(aumid) {
            return n.clone();
        }
        let name = known_app_name(aumid)
            .map(str::to_string)
            .or_else(|| shell_display_name(aumid))
            .unwrap_or_else(|| fallback_app_name(aumid));
        self.names.insert(aumid.to_string(), name.clone());
        name
    }

    // -------------------------------------------------------------- làm mới

    fn refresh(&mut self) {
        self.last_refresh = Some(Instant::now());
        if self.mgr.is_none() {
            // connect() sẽ gọi lại ngay khi trình quản lý phiên sẵn sàng.
            return;
        }
        let d = std::mem::take(&mut self.dirty);
        let force = std::mem::take(&mut self.force_timeline);
        // Chỉ có vị trí mới từ phiên đang theo dõi: chỉ đọc dòng thời gian của nó
        // (O36). Nếu nó đã dừng/kết thúc trong khi có phiên khác, chuyển xuống chọn lại.
        if d.timeline_only() && self.meta.is_some() {
            if let Some(i) = self.chosen.and_then(|sid| self.index_of(sid)) {
                let still_active = self.sessions.len() <= 1 || is_actively_playing(&self.sessions[i].session, &self.sessions[i].aumid);
                if still_active && self.read_and_publish(i, false, false, force).is_ok() {
                    return;
                }
            }
        }
        if d.sessions && !self.reload_sessions() {
            return;
        }
        let mut allow_reload = !d.sessions;
        for _ in 0..3 {
            let idx = self.choose(allow_reload);
            allow_reload = false;
            if self.mgr.is_none() {
                return;
            }
            let changed = self.set_chosen(idx);
            let Some(i) = idx else {
                // Một số trình phát tạm gỡ phiên của mình trong chốc lát giữa các bài.
                self.show_nothing_soon();
                return;
            };
            match self.read_and_publish(i, d.props || changed, d.props, force) {
                Ok(()) => return,
                Err(e) => {
                    // Trình phát bị sập hoặc mất kết nối. Windows sẽ sớm gỡ phiên đó
                    // (SessionsChanged); cho tới khi đó hãy bỏ qua nó.
                    let aumid = self.sessions[i].aumid.clone();
                    let name = self.app_name(&aumid);
                    crate::pinfo!("media: {name} session stopped responding ({e}); picking another");
                    self.sessions[i].dead = true;
                }
            }
        }
        self.set_chosen(None);
        self.show_nothing();
    }

    /// Đọc phiên được chọn và gửi phần đã thay đổi. Trả về `Err` nghĩa là phiên
    /// không còn dùng được (trình phát bị sập / mất kết nối).
    fn read_and_publish(&mut self, i: usize, need_props: bool, explicit_props: bool, force: bool) -> windows::core::Result<()> {
        let session = self.sessions[i].session.clone();
        let mut fresh_props = false;
        if need_props || self.meta.is_none() {
            match read_props(&session) {
                Ok(p) => {
                    let app_id = self.sessions[i].aumid.clone();
                    // O35: không lấy trang web từ trình duyệt (duyệt cửa sổ và đọc
                    // lại sau 1,5 s) hay làm gì khác: tên ứng dụng chỉ ghi log (D23).
                    let app_name = self.app_name(&app_id);
                    // Lần đọc lại bị mất loại nội dung sẽ không biến video trở lại thành bài hát.
                    let was_video = self
                        .meta
                        .as_ref()
                        .is_some_and(|m| m.reported_video && !p.title.is_empty() && m.title == p.title && m.artist == p.artist);
                    self.meta = Some(Meta {
                        app_id,
                        app_name,
                        title: p.title,
                        artist: p.artist,
                        album: p.album,
                        reported_video: p.video || was_video,
                        untitled: false,
                    });
                    self.thumb = p.thumb;
                    self.props_retries = 0;
                    fresh_props = true;
                }
                Err(OpErr::Timeout) => {
                    self.retry_props();
                    if self.meta.is_none() {
                        // Không giữ hiển thị bài của ứng dụng khác (các nút bấm giờ đây
                        // sẽ điều khiển ứng dụng này).
                        let aumid = &self.sessions[i].aumid;
                        if self.shown.as_ref().is_some_and(|s| &s.meta.app_id != aumid) {
                            self.show_nothing();
                        }
                        return Ok(());
                    }
                }
                Err(OpErr::Os(e)) => return Err(e),
            }
        }

        let info = session.GetPlaybackInfo()?;
        let playing = match info.PlaybackStatus()? {
            PlaybackStatus::Playing => true,
            // Được báo thoáng qua giữa các bài: giữ trạng thái hiện tại để giao diện
            // không bị nháy sang tạm dừng.
            PlaybackStatus::Changing => self.shown.as_ref().is_some_and(|s| s.timeline.playing),
            _ => false,
        };
        let reported = opt(info.PlaybackRate()).ok().flatten().and_then(|r| r.Value().ok());
        let rate = nowplaying::playback_rate(reported, &self.sessions[i].aumid);
        let tl = session.GetTimelineProperties()?;
        let start = tl.StartTime()?.Duration;
        let end = tl.EndTime()?.Duration;
        let pos = tl.Position()?.Duration;
        let updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
        let now = crate::clock::mono();
        let mut timeline = make_timeline(start, end, pos, updated, playing, rate, crate::clock::filetime_now(), now);
        // Thực hiện trước khi tính toán nút điều khiển: thời lượng trống cũng sẽ tắt
        // khả năng tua và thay thế cả thẻ.
        let same_track = self
            .shown
            .as_ref()
            .filter(|s| self.meta.as_ref().is_some_and(|m| m.named() == s.meta));
        if let Some(filled) = same_track
            .map(|s| timeline.or_length_of(&s.timeline, now))
            .filter(|f| *f != timeline)
        {
            if self.timeline_logs < TIMELINE_LOGS_PER_TRACK {
                self.timeline_logs += 1;
                let app = self.meta.as_ref().map_or("", |m| m.app_name.as_str());
                crate::pinfo!(
                    "media: {app} reported no track length at {:.1} s; keeping {:.0} s",
                    filled.position_at(now),
                    filled.duration_s
                );
            }
            timeline = filled;
        }
        self.start_ticks = start;
        let reported = read_caps(&info);
        let aumid = &self.sessions[i].aumid;
        if self.logged_caps.as_ref().is_none_or(|(id, c)| id != aumid || *c != reported) {
            let on = |b: bool| if b { "on" } else { "off" };
            crate::pinfo!(
                "media: {} reports Previous {}, Next {}, play/pause {}, seeking {}",
                self.names.get(aumid).map_or(aumid.as_str(), String::as_str),
                on(reported.prev),
                on(reported.next),
                on(reported.play_pause),
                on(reported.seek)
            );
            self.logged_caps = Some((aumid.clone(), reported));
        }
        let caps = nowplaying::notch_controls(reported, timeline.has_duration());

        self.end_recheck_at = if self.sessions.len() > 1 && nowplaying::is_browser(aumid) && timeline.playing && timeline.duration_s > 0.0 {
            let rem = timeline.duration_s - timeline.position_at(now);
            (0.0..3600.0)
                .contains(&rem)
                .then(|| Instant::now() + Duration::from_secs_f64((rem + 0.5).max(0.5)))
        } else {
            None
        };

        self.publish(caps, timeline, fresh_props, explicit_props, force);
        Ok(())
    }

    fn retry_props(&mut self) {
        if self.props_retries < PROPS_RETRIES {
            let delay = Duration::from_millis(500) * (1 << self.props_retries);
            self.props_retries += 1;
            crate::pwarn!(
                "media: player did not return track info in time; retrying in {} ms",
                delay.as_millis()
            );
            self.dirty.props = true;
            self.dirty.any = true;
            self.schedule(delay);
        } else {
            crate::pwarn!("media: player keeps timing out; waiting for its next change");
        }
    }

    fn publish(&mut self, caps: Caps, timeline: Timeline, fresh_props: bool, explicit_props: bool, force: bool) {
        let Some(raw) = self.meta.as_ref() else { return };
        let meta = raw.named();
        if meta.untitled {
            // Khi chuyển bài, phần lớn trình phát báo tiêu đề rỗng trước; nội dung
            // vẫn tiếp tục phát mà không có tiêu đề sẽ hiển thị với tên ứng dụng.
            let now = crate::clock::mono();
            let shown = self.shown.as_ref().is_some_and(|s| s.meta.untitled && s.meta.app_id == meta.app_id);
            if !self.untitled.untitled(now, timeline.playing, shown) {
                if self.shown.as_ref().is_some_and(|s| s.meta.app_id != meta.app_id) {
                    // Các nút đã trỏ tới ứng dụng này: thẻ không thể là của ứng dụng khác.
                    self.show_nothing();
                } else {
                    self.show_nothing_soon();
                }
                if let Some(at) = self.untitled.deadline() {
                    let at = Instant::now() + Duration::from_secs_f64((at - now).max(0.0));
                    self.nothing_at = Some(self.nothing_at.map_or(at, |t| t.min(at)));
                }
                return;
            }
        } else {
            self.untitled.titled();
        }
        self.nothing.something();
        self.nothing_at = None;
        let key = MediaSession::make_track_key(&meta.title, &meta.artist, &meta.album);
        if self.art.track_key != key {
            self.art = ArtState {
                track_key: key.clone(),
                ..Default::default()
            };
            self.no_art_at = Some(Instant::now() + NO_ART_AFTER);
        }
        match self.shown.as_mut() {
            Some(s) if s.meta == meta && s.caps == caps => {
                let now = crate::clock::mono();
                if self.pending_seek.is_some_and(|p| p.holds(&timeline, now)) {
                    // Sau khi tua, thanh tiến trình hiển thị vị trí vừa thả; báo cáo từ
                    // trước lúc tua sẽ kéo nó lùi lại trong thoáng chốc.
                    self.schedule(SEEK_RECHECK);
                } else {
                    let settled = self.pending_seek.take();
                    if let Some(p) = settled.filter(|p| p.expired(now)) {
                        crate::pinfo!(
                            "media: {} did not move to {:.1} s (it reports {:.1} s)",
                            meta.app_name,
                            p.target_s(),
                            timeline.position_at(now)
                        );
                    }
                    if s.timeline.playing && timeline.playing && self.timeline_logs < TIMELINE_LOGS_PER_TRACK {
                        let jump = timeline.position_at(now) - s.timeline.position_at(now);
                        if jump.abs() >= 0.05 {
                            self.timeline_logs += 1;
                            crate::pdebug!(
                                "media: {} position report moved {:+.0} ms at {:.1} s",
                                meta.app_name,
                                jump * 1000.0,
                                timeline.position_at(now)
                            );
                        }
                    }
                    // Khi thao tác tua đã ổn định, giao diện nhận dòng thời gian thực của
                    // trình phát, ngay cả khi nó khớp với giá trị đã gửi trước khi tua.
                    if force || settled.is_some() || timeline_differs(&s.timeline, &timeline, now) {
                        s.timeline = timeline;
                        self.sink.send(AppEvent::MediaTimeline {
                            track_key: key.clone(),
                            timeline,
                        });
                    }
                }
            }
            _ => {
                self.pending_seek = None;
                if self.shown.as_ref().is_none_or(|s| s.meta != meta) {
                    crate::pinfo!(
                        "media: {} plays \"{}\" by \"{}\" ({:.0} s)",
                        meta.app_name,
                        if meta.untitled { "(no title)" } else { meta.title.as_str() },
                        meta.artist,
                        timeline.duration_s
                    );
                }
                self.sink.send(AppEvent::Media(Some(MediaSession {
                    app_id: meta.app_id.clone(),
                    app_name: meta.app_name.clone(),
                    title: meta.title.clone(),
                    artist: meta.artist.clone(),
                    album: meta.album.clone(),
                    art: None,
                    art_color: None,
                    timeline,
                    can_prev: caps.prev,
                    can_next: caps.next,
                    can_play_pause: caps.play_pause,
                    can_seek: caps.seek,
                    reported_video: meta.reported_video,
                    untitled: meta.untitled,
                    video_pending: false,
                    track_key: key.clone(),
                })));
                self.shown = Some(Shown { meta, caps, timeline });
                self.timeline_logs = 0;
            }
        }
        // Phiên không tiêu đề được hiển thị một lúc sau khi thuộc tính của nó được đọc.
        if fresh_props || self.art.reads == 0 {
            self.update_art(&key, explicit_props);
        }
    }

    /// Theo trình phát hiện tại thì không có gì đang phát: giữ bản nhạc đang hiển thị
    /// trong [`nowplaying::NOTHING_GRACE_S`] phòng khi bài tiếp theo sắp tới, rồi mới
    /// hiển thị trống (D117).
    fn show_nothing_soon(&mut self) {
        let now = crate::clock::mono();
        if self.nothing.nothing(now, self.shown.is_some()) {
            self.show_nothing();
        } else if let Some(at) = self.nothing.deadline() {
            if self.nothing_at.is_none() {
                self.nothing_at = Some(Instant::now() + Duration::from_secs_f64((at - now).max(0.0)));
            }
        }
    }

    fn show_nothing(&mut self) {
        self.nothing.something();
        self.nothing_at = None;
        if self.shown.take().is_some() {
            self.sink.send(AppEvent::Media(None));
        }
        self.art = ArtState::default();
        self.no_art_at = None;
        self.pending_seek = None;
    }

    /// Đọc + giải mã ảnh bìa một lần mỗi bản nhạc; đọc lại (và chỉ giải mã khi dữ liệu
    /// khác đi) khi trình phát thông báo thuộc tính mới cho cùng bản nhạc, vì một số
    /// trình phát gửi ảnh cũ trước.
    fn update_art(&mut self, key: &str, explicit_props: bool) {
        let Some(thumb) = self.thumb.clone() else {
            if explicit_props && self.art.withdrawn() {
                self.no_art_at = Some(Instant::now() + NO_ART_AFTER);
            }
            return;
        };
        self.art.back();
        // Các mục không tiêu đề dùng chung một khóa: giới hạn này sẽ làm giữ lại ảnh đầu tiên.
        let untitled = self.shown.as_ref().is_some_and(|s| s.meta.untitled);
        if (self.art.reads >= ART_READS_PER_TRACK && !untitled) || (self.art.hash.is_some() && !explicit_props) {
            return;
        }
        self.art.reads = self.art.reads.saturating_add(1);
        let bytes = match read_stream_bytes(&thumb) {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => return,
            Err(e) => {
                crate::pwarn!("media: album art could not be read ({e})");
                return;
            }
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        let hash = h.finish();
        if self.art.hash == Some(hash) {
            return;
        }
        self.art.hash = Some(hash);
        let decoded = crate::services::imaging::decode_art(&bytes, ART_PX.load(Ordering::Relaxed));
        self.sink.send(art_event(key, decoded));
    }

    // -------------------------------------------------------------- lệnh điều khiển

    fn command(&mut self, cmd: MediaCmd) {
        let Some(i) = self.chosen.and_then(|sid| self.index_of(sid)) else {
            return;
        };
        let session = self.sessions[i].session.clone();
        let result = match &cmd {
            MediaCmd::PlayPause => toggle_play_pause(&session),
            MediaCmd::Next => run_bool(session.TrySkipNextAsync()),
            MediaCmd::Prev => run_bool(session.TrySkipPreviousAsync()),
            MediaCmd::Seek(s) => {
                if !s.is_finite() {
                    return;
                }
                let duration = self.shown.as_ref().map_or(0.0, |sh| sh.timeline.duration_s);
                let secs = if duration > 0.0 { s.clamp(0.0, duration) } else { s.max(0.0) };
                let result = self.session_seek(&session, secs);
                self.pending_seek = matches!(result, Ok(true)).then(|| PendingSeek::new(secs, crate::clock::mono()));
                result
            }
        };
        match result {
            Ok(true) => {}
            Ok(false) => crate::pinfo!("media: player declined {cmd:?}"),
            Err(OpErr::Timeout) => crate::pwarn!("media: {cmd:?} timed out"),
            Err(OpErr::Os(e)) => {
                crate::pwarn!("media: {cmd:?} failed ({e})");
                self.dirty.sessions = true;
                self.poke();
            }
        }
        // Trình phát thường không báo khi từ chối hoặc chỉ thực hiện một phần thay đổi;
        // gửi lại trạng thái thực tế sau ít giây để cập nhật lạc quan trên giao diện không bị kẹt.
        self.resync_at = Some(Instant::now() + RESYNC_AFTER_CMD);
    }

    fn session_seek(&self, session: &Session, secs: f64) -> Result<bool, OpErr> {
        let ticks = ((secs * TICKS_PER_S).round() as i64).saturating_add(self.start_ticks);
        run_bool(session.TryChangePlaybackPositionAsync(ticks))
    }
}

fn toggle_play_pause(session: &Session) -> Result<bool, OpErr> {
    if run_bool(session.TryTogglePlayPauseAsync())? {
        return Ok(true);
    }
    // Một số trình phát chỉ hỗ trợ lệnh phát và tạm dừng riêng biệt.
    if playback_status(session) == PlaybackStatus::Playing {
        run_bool(session.TryPauseAsync())
    } else {
        run_bool(session.TryPlayAsync())
    }
}

// ------------------------------------------------------------------ đọc dữ liệu

fn clean(s: windows::core::Result<HSTRING>) -> String {
    s.map(|h| {
        h.to_string()
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string()
    })
    .unwrap_or_default()
}

fn read_props(session: &Session) -> Result<Props, OpErr> {
    let op = session.TryGetMediaPropertiesAsync()?;
    let p = match wait(&op, OP_TIMEOUT) {
        Ok(p) => p,
        // Chưa công bố thuộc tính (vào lúc này): coi như bản nhạc rỗng.
        Err(OpErr::Os(e)) if is_null(&e) => return Ok(Props::default()),
        Err(e) => return Err(e),
    };
    // Báo cáo từ một trong hai nguồn đều được tính; thiếu hoặc lỗi coi như "không".
    let is_video =
        |t: windows::core::Result<IReference<MediaPlaybackType>>| t.and_then(|t| t.Value()).is_ok_and(|t| t == MediaPlaybackType::Video);
    let video = is_video(p.PlaybackType()) || is_video(session.GetPlaybackInfo().and_then(|i| i.PlaybackType()));
    let mut artist = clean(p.Artist());
    if artist.is_empty() {
        artist = clean(p.AlbumArtist());
    }
    Ok(Props {
        title: clean(p.Title()),
        artist,
        album: clean(p.AlbumTitle()),
        thumb: opt(p.Thumbnail()).ok().flatten(),
        video,
    })
}

fn read_caps(info: &PlaybackInfo) -> Caps {
    let Ok(c) = info.Controls() else { return Caps::default() };
    let f = |r: windows::core::Result<bool>| r.unwrap_or(false);
    Caps {
        prev: f(c.IsPreviousEnabled()),
        next: f(c.IsNextEnabled()),
        play_pause: f(c.IsPlayPauseToggleEnabled()) || f(c.IsPlayEnabled()) || f(c.IsPauseEnabled()),
        seek: f(c.IsPlaybackPositionEnabled()),
    }
}

/// Đọc luồng ảnh bìa thành mảng byte bằng `DataReader`.
fn read_stream_bytes(r: &IRandomAccessStreamReference) -> Result<Vec<u8>, OpErr> {
    let stream = wait(&r.OpenReadAsync()?, OP_TIMEOUT)?;
    let size = stream.Size().unwrap_or(0);
    let result = (|| -> Result<Vec<u8>, OpErr> {
        if size > ART_MAX_BYTES {
            return Err(OpErr::Os(windows::core::Error::new(
                E_FAIL,
                format!("thumbnail too large ({size} bytes)"),
            )));
        }
        let reader = DataReader::CreateDataReader(&stream)?;
        let mut out = Vec::new();
        if size > 0 {
            let got = wait(&reader.LoadAsync(size as u32)?.cast::<IAsyncOperation<u32>>()?, OP_TIMEOUT)?;
            out.resize(got as usize, 0);
            reader.ReadBytes(&mut out)?;
        } else {
            // Không rõ độ dài: đọc theo từng khối cho tới khi hết luồng.
            reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
            loop {
                let got = wait(&reader.LoadAsync(64 * 1024)?.cast::<IAsyncOperation<u32>>()?, OP_TIMEOUT)?;
                if got == 0 {
                    break;
                }
                let at = out.len();
                out.resize(at + got as usize, 0);
                reader.ReadBytes(&mut out[at..])?;
                if out.len() as u64 > ART_MAX_BYTES {
                    return Err(OpErr::Os(windows::core::Error::new(E_FAIL, "thumbnail too large")));
                }
            }
        }
        Ok(out)
    })();
    // Trình đọc (đã được giải phóng ở trên) chỉ giữ tham chiếu; cần tự đóng luồng.
    let _ = stream.Close();
    result
}

/// Tên hiển thị của ứng dụng đã cài từ thư mục Apps của shell.
pub(crate) fn shell_display_name(aumid: &str) -> Option<String> {
    if aumid.is_empty() {
        return None;
    }
    let path = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None::<&IBindCtx>).ok()?;
        let p = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        if p.is_null() {
            return None;
        }
        let name = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        name.map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(aumid))
    }
}

// ------------------------------------------------------------------ logic thuần túy

/// Kiểm tra một phiên có thực sự đang phát hay không (loại trừ trình duyệt
/// đứng yên với `rate == 0` hoặc video đã chạy hết đến cuối thời lượng).
fn session_actively_playing(status: PlaybackStatus, rate: f64, pos_s: f64, dur_s: f64) -> bool {
    if status != PlaybackStatus::Playing || rate <= 0.0 {
        return false;
    }
    if dur_s > 0.0 && pos_s >= dur_s - 0.35 {
        return false;
    }
    true
}

/// Chọn phiên hiện tại, trừ khi nó không phát trong khi phiên khác đang phát (khi đó
/// ưu tiên phiên đang phát, giữ lựa chọn trước nếu phiên đó vẫn đang phát).
/// Không bao giờ chọn phiên đã chết.
fn pick_session(current: Option<usize>, previous: Option<usize>, playing: &[bool], alive: &[bool]) -> Option<usize> {
    let ok = |i: &usize| alive.get(*i).copied().unwrap_or(false);
    let is_playing = |i: &usize| playing.get(*i).copied().unwrap_or(false);
    let current = current.filter(ok);
    let previous = previous.filter(ok);
    if let Some(c) = current.filter(is_playing) {
        return Some(c);
    }
    if let Some(p) = previous.filter(is_playing) {
        return Some(p);
    }
    if let Some(i) = (0..playing.len()).find(|i| ok(i) && is_playing(i)) {
        return Some(i);
    }
    current.or(previous).or_else(|| (0..alive.len()).find(ok))
}

/// Chuyển ảnh chụp dòng thời gian GSMTC (tick 100 ns) sang đồng hồ đơn điệu của ta.
#[allow(clippy::too_many_arguments)]
fn make_timeline(
    start: i64,
    end: i64,
    position: i64,
    last_updated_ft: i64,
    playing: bool,
    rate: f64,
    now_ft: i64,
    now_mono: f64,
) -> Timeline {
    let length_s = end.saturating_sub(start) as f64 / TICKS_PER_S;
    // Luồng phát trực tiếp có thể báo thời lượng "vô tận": coi như không rõ độ dài.
    let duration_s = if end > start && length_s <= MAX_LENGTH_S { length_s } else { 0.0 };
    let mut position_s = position.saturating_sub(start).max(0) as f64 / TICKS_PER_S;
    if duration_s > 0.0 {
        position_s = position_s.min(duration_s);
    }
    let age_ticks = if last_updated_ft > 0 {
        now_ft.saturating_sub(last_updated_ft)
    } else {
        0
    };
    let age_s = if (0..=MAX_SNAPSHOT_AGE_TICKS).contains(&age_ticks) {
        age_ticks as f64 / TICKS_PER_S
    } else {
        0.0
    };
    let rate = notchneik_core::timeline::usable_rate(rate);
    Timeline {
        position_s,
        duration_s,
        sampled_at: now_mono - age_s,
        playing,
        rate,
    }
}

/// Có cần gửi dòng thời gian mới cho giao diện hay không (các ngoại suy không lệch
/// sẽ bị bỏ qua để trình phát báo liên tục không đánh thức giao diện).
fn timeline_differs(a: &Timeline, b: &Timeline, now: f64) -> bool {
    a.playing != b.playing
        || (a.rate - b.rate).abs() > 0.01
        || (a.duration_s - b.duration_s).abs() > 0.5
        || (a.position_at(now) - b.position_at(now)).abs() > POSITION_TOLERANCE_S
}

/// YouTube Music được cài dưới dạng ứng dụng web của trình duyệt.
const YT_MUSIC_CRX: &str = "cinhimbnkkaeohfgghhklpknlkffjgod";

/// Các mảnh AUMID viết thường → tên thân thiện (lấy mục khớp đầu tiên).
const KNOWN_APPS: &[(&str, &str)] = &[
    (YT_MUSIC_CRX, "YouTube Music"),
    ("youtube-music", "YouTube Music"),
    ("youtubemusic", "YouTube Music"),
    ("ytmdesktop", "YouTube Music"),
    ("spotify", "Spotify"),
    ("zunemusic", "Media Player"),
    ("vlc", "VLC"),
    ("msedge", "Edge"),
    ("microsoftedge", "Edge"),
    ("brave", "Brave"),
    ("opera", "Opera"),
    ("firefox", "Firefox"),
    ("chrome", "Chrome"),
];

fn known_app_name(aumid: &str) -> Option<&'static str> {
    let id = aumid.trim().to_ascii_lowercase();
    // Firefox đăng ký chuỗi băm hex 16 ký tự của đường dẫn cài đặt làm AUMID.
    if id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some("Firefox");
    }
    // Các ứng dụng web trình duyệt khác ("Chrome._crx_<id>"): để shell đặt tên.
    if id.contains("_crx_") && !id.contains(YT_MUSIC_CRX) {
        return None;
    }
    KNOWN_APPS.iter().find(|(k, _)| id.contains(k)).map(|(_, v)| *v)
}

/// Suy đoán tên tốt nhất có thể từ chính AUMID: `C:\…\foo.exe` → "Foo",
/// `Publisher.AppName_8wekyb3d8bbwe!App` → "App Name".
fn fallback_app_name(aumid: &str) -> String {
    let id = aumid.trim();
    if let Some(p) = id.to_ascii_lowercase().find("_crx_") {
        if let Some(browser) = id.get(..p).and_then(known_app_name) {
            return browser.to_string();
        }
    }
    let mut s = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let packaged = s.contains('!');
    if let Some(p) = s.find('!') {
        s = &s[..p];
    }
    // Tên họ gói: Name_<mã nhà phát hành 13 ký tự>.
    if let Some((name, publisher)) = s.rsplit_once('_') {
        if publisher.len() == 13 && publisher.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
            s = name;
        }
    }
    if s.len() >= 4 && s.get(s.len() - 4..).is_some_and(|ext| ext.eq_ignore_ascii_case(".exe")) {
        s = &s[..s.len() - 4];
    }
    // "Publisher.AppName" / id dạng DNS đảo ngược → lấy đoạn cuối cùng.
    if let Some(last) = s.rsplit('.').next().filter(|x| !x.is_empty()) {
        s = last;
    }
    let mut name = String::with_capacity(s.len() + 4);
    let mut prev_lower = false;
    for c in s.chars() {
        if packaged && prev_lower && c.is_uppercase() {
            name.push(' ');
        }
        prev_lower = c.is_lowercase();
        name.push(c);
    }
    if !name.chars().any(char::is_uppercase) {
        let mut cs = name.chars();
        if let Some(first) = cs.next() {
            name = first.to_uppercase().chain(cs).collect();
        }
    }
    let name = name.trim().to_string();
    if name.is_empty() {
        notchneik_core::t!("Media", "Đa phương tiện").to_string()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_report_alone_takes_the_short_path() {
        let only = Dirty {
            timeline: true,
            ..Default::default()
        };
        assert!(only.timeline_only());
        for other in [
            Dirty { any: true, ..only },
            Dirty { props: true, ..only },
            Dirty { sessions: true, ..only },
        ] {
            assert!(!other.timeline_only(), "khi có cờ khác, cần chạy lượt đầy đủ");
        }
        assert!(!Dirty::default().timeline_only());
    }

    #[test]
    fn the_album_art_is_decoded_at_the_size_it_is_drawn() {
        assert_eq!(art_px(1.0), 62);
        assert_eq!(art_px(1.5), 93);
        assert_eq!(art_px(2.5), 155);
        assert_eq!(art_px(0.1), 32);
        assert_eq!(art_px(f32::NAN), 160);
    }

    #[test]
    fn known_players() {
        assert_eq!(known_app_name("Spotify.exe"), Some("Spotify"));
        assert_eq!(known_app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), Some("Spotify"));
        assert_eq!(known_app_name("Chrome"), Some("Chrome"));
        assert_eq!(known_app_name("MSEdge"), Some("Edge"));
        assert_eq!(known_app_name("308046B0AF4A39CB"), Some("Firefox"));
        assert_eq!(known_app_name("firefox.exe"), Some("Firefox"));
        assert_eq!(known_app_name("Brave"), Some("Brave"));
        assert_eq!(known_app_name("Opera"), Some("Opera"));
        assert_eq!(
            known_app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            Some("Media Player")
        );
        assert_eq!(known_app_name("VideoLAN.VLC"), Some("VLC"));
        assert_eq!(known_app_name("com.github.th-ch.youtube-music"), Some("YouTube Music"));
        assert_eq!(
            known_app_name("Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod"),
            Some("YouTube Music")
        );
        assert_eq!(known_app_name("Chrome._crx_abcdefabcdefabcdefabcdefabcdefab"), None);
        assert_eq!(known_app_name("SomePlayer.exe"), None);
    }

    #[test]
    fn fallback_names() {
        assert_eq!(fallback_app_name("foobar2000.exe"), "Foobar2000");
        assert_eq!(fallback_app_name("MusicBee.EXE"), "MusicBee");
        assert_eq!(fallback_app_name(r"C:\Program Files\Tool\player.exe"), "Player");
        assert_eq!(fallback_app_name("Contoso.GrooveBox_1a2b3c4d5e6f7!App"), "Groove Box");
        assert_eq!(fallback_app_name("Chrome._crx_abcdefabcdefabcdefabcdefabcdefab"), "Chrome");
        assert_eq!(fallback_app_name("MSEdge._crx_abcdefabcdefabcdefabcdefabcdefab"), "Edge");
        assert_eq!(fallback_app_name("com.example.tunes"), "Tunes");
        assert_eq!(fallback_app_name(""), "Media");
        {
            let _vi = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::Vi);
            assert_eq!(fallback_app_name(""), "Đa phương tiện");
        }
        assert_eq!(fallback_app_name("über.exe"), "Über");
    }

    #[test]
    fn picks_current_unless_another_plays() {
        let alive = [true, true, true];
        assert_eq!(pick_session(Some(0), None, &[true, true, false], &alive), Some(0));
        assert_eq!(pick_session(Some(0), None, &[false, false, true], &alive), Some(2));
        assert_eq!(pick_session(Some(0), Some(1), &[false, true, true], &alive), Some(1));
        assert_eq!(pick_session(Some(0), Some(1), &[false, false, false], &alive), Some(0));
        assert_eq!(pick_session(None, Some(1), &[false, false, false], &alive), Some(1));
        assert_eq!(pick_session(None, None, &[false, false, false], &alive), Some(0));
        assert_eq!(pick_session(None, None, &[], &[]), None);
    }

    #[test]
    fn skips_dead_sessions() {
        assert_eq!(pick_session(Some(0), None, &[false, false], &[false, true]), Some(1));
        assert_eq!(pick_session(Some(0), Some(0), &[false], &[false]), None);
    }

    #[test]
    fn finished_or_stalled_session_is_not_actively_playing() {
        assert!(session_actively_playing(PlaybackStatus::Playing, 1.0, 12.0, 60.0));
        assert!(session_actively_playing(PlaybackStatus::Playing, 1.0, 12.0, 0.0), "live stream");
        assert!(!session_actively_playing(PlaybackStatus::Paused, 1.0, 12.0, 60.0));
        assert!(!session_actively_playing(PlaybackStatus::Playing, 0.0, 12.0, 60.0), "rate zero");
        assert!(
            !session_actively_playing(PlaybackStatus::Playing, 1.0, 59.8, 60.0),
            "reached end of video"
        );
    }

    #[test]
    fn timeline_from_ticks() {
        let now_ft = 133_000_000_000_000_000;
        // Ở giây thứ 30 của bài dài 200 s, lấy mẫu cách đây 2 s, đang phát.
        let t = make_timeline(
            0,
            200 * 10_000_000,
            30 * 10_000_000,
            now_ft - 2 * 10_000_000,
            true,
            1.0,
            now_ft,
            50.0,
        );
        assert!((t.duration_s - 200.0).abs() < 1e-9);
        assert!((t.position_s - 30.0).abs() < 1e-9);
        assert!((t.position_at(50.0) - 32.0).abs() < 1e-6);
        assert!(t.playing);
    }

    #[test]
    fn a_withdrawn_thumbnail_is_dropped_only_if_it_stays_away() {
        let mut art = ArtState::default();
        assert!(art.expire(), "bài chưa từng có ảnh bìa");
        art.hash = Some(7);
        assert!(!art.expire(), "đang có ảnh");
        // Trình phát gỡ ảnh đi: ảnh đang thấy là của bài trước đó.
        assert!(art.withdrawn());
        assert!(!art.withdrawn(), "thời hạn chỉ đặt một lần");
        art.back();
        assert!(!art.expire(), "đã quay lại kịp lúc");
        art.withdrawn();
        assert!(art.expire());
        assert_eq!(art.hash, None, "nếu quay lại sau đó, sẽ hiển thị lại");
    }

    #[test]
    fn a_thumbnail_that_fails_to_decode_says_there_is_none() {
        let AppEvent::MediaArt { track_key, art } = art_event("k", crate::services::imaging::decode_art(b"nada", 64)) else {
            panic!("nhận được sự kiện khác");
        };
        assert_eq!(track_key, "k");
        assert!(art.is_none());
    }

    #[test]
    fn an_untitled_session_takes_the_app_name() {
        let raw = Meta {
            app_id: "MSEdge".into(),
            app_name: "Edge".into(),
            ..Default::default()
        };
        let named = raw.named();
        assert_eq!((named.title.as_str(), named.untitled), ("Edge", true));
        assert_eq!(named.named(), named, "đã có tên rồi thì không đổi");
        let song = Meta {
            title: "Edge".into(),
            ..raw
        };
        assert_ne!(song.named(), named, "bài hát trùng tên không phải là cùng một thứ");
    }

    #[test]
    fn timeline_clamps_bad_ages_and_offsets() {
        let now_ft = 133_000_000_000_000_000;
        // Ảnh chụp từ tương lai: không ngoại suy.
        let t = make_timeline(0, 0, 10 * 10_000_000, now_ft + 50 * 10_000_000, true, 1.0, now_ft, 10.0);
        assert_eq!(t.sampled_at, 10.0);
        assert_eq!(t.duration_s, 0.0);
        // Cũ hơn hai giờ: không ngoại suy.
        let t = make_timeline(0, 600 * 10_000_000, 0, now_ft - 7200 * 10_000_000, true, 1.0, now_ft, 10.0);
        assert_eq!(t.sampled_at, 10.0);
        // Chưa đặt thời gian cập nhật, mốc bắt đầu khác 0, tốc độ phát vô lý.
        let t = make_timeline(5 * 10_000_000, 65 * 10_000_000, 15 * 10_000_000, 0, false, f64::NAN, now_ft, 1.0);
        assert!((t.position_s - 10.0).abs() < 1e-9);
        assert!((t.duration_s - 60.0).abs() < 1e-9);
        assert_eq!(t.rate, 1.0);
        // Luồng phát trực tiếp có độ dài phi lý (trình duyệt): coi như không rõ độ dài.
        let t = make_timeline(0, i64::MAX, 60 * 10_000_000, 0, true, 1.0, now_ft, 1.0);
        assert_eq!((t.duration_s, t.position_s), (0.0, 60.0));
        // Vị trí vượt quá cuối bài được kẹp lại.
        let t = make_timeline(0, 60 * 10_000_000, 90 * 10_000_000, 0, false, 1.0, now_ft, 1.0);
        assert_eq!(t.position_s, 60.0);
    }

    #[test]
    fn timeline_dedup() {
        let a = Timeline::new(10.0, 200.0, 100.0, true);
        // Cùng vị trí ngoại suy, lấy mẫu muộn hơn.
        let b = Timeline::new(15.0, 200.0, 105.0, true);
        assert!(!timeline_differs(&a, &b, 106.0));
        let c = Timeline::new(15.0, 200.0, 100.0, true);
        assert!(timeline_differs(&a, &c, 106.0));
        let d = Timeline { playing: false, ..a };
        assert!(timeline_differs(&a, &d, 100.0));
    }
}
