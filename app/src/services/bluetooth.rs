//! Thiết bị Bluetooth kết nối hoặc ngắt kết nối kèm mức pin; app
//! chỉ thông báo khi thiết bị âm thanh kết nối (D96).
//!
//! Pop-up kết nối/ngắt kết nối Bluetooth kèm mức pin.
//!
//! Hai WinRT `DeviceWatcher` (các endpoint association classic và LE, lọc
//! theo thiết bị đang kết nối) đẩy dữ liệu cho một worker thread. Các handler
//! của watcher chạy trên thread pool và chỉ sao chép vài thuộc tính vào thông
//! điệp. Worker sẽ:
//!
//! * âm thầm ghi nhận các thiết bị tìm thấy trong lần liệt kê ban đầu
//!   (thiết bị đã kết nối sẵn không phải thông tin mới),
//! * gom các endpoint theo device container, để tai nghe dual-mode (endpoint
//!   classic + LE) chỉ tính là một thiết bị và chỉ bật pop-up một lần,
//! * giảm nhiễu khi trạng thái chập chờn: thay đổi đầu tiên của thiết bị được
//!   báo ngay, các thay đổi tiếp theo trong 3 giây được gộp thành một báo cáo
//!   cuối (và bỏ qua nếu thiết bị quay lại trạng thái ban đầu),
//! * tra cứu mức pin (thuộc tính PnP, sau đó đến GATT Battery Service cho LE)
//!   với thời gian chờ có giới hạn, nên thiết bị chậm chỉ làm trễ pop-up tối
//!   đa ~2,5 giây và tra cứu lỗi chỉ đơn giản là không có huy hiệu pin.
//!
//! Chi phí khi rảnh: worker ngủ trong lời gọi `recv` chặn (chỉ có timeout
//! khi còn báo cáo đang chờ hoặc lịch khởi động lại watcher); không có polling.

use crate::events::{AppEvent, EventSink};
use notchneik_core::i18n::Text;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{IInspectable, Interface, Result, GUID, HSTRING};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicUuids, GattCommunicationStatus, GattDeviceService, GattServiceUuids,
};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher, DeviceWatcherStatus,
};
use windows::Foundation::Collections::{IIterable, IMapView};
use windows::Foundation::{
    AsyncOperationCompletedHandler, AsyncStatus, EventRegistrationToken, IAsyncOperation, IPropertyValue, PropertyType, TypedEventHandler,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// Các thay đổi của cùng một thiết bị gần hơn khoảng này sẽ được gộp thành một báo cáo.
const DEBOUNCE: Duration = Duration::from_secs(3);
/// Giới hạn thời gian tổng cho mọi lượt tra cứu của một báo cáo.
const LOOKUP_BUDGET: Duration = Duration::from_millis(2500);
/// Mở đối tượng thiết bị (cục bộ, thường chỉ vài ms).
const OPEN_TIMEOUT: Duration = Duration::from_millis(1000);
/// Truy vấn thuộc tính pin PnP trên container của thiết bị.
const PNP_TIMEOUT: Duration = Duration::from_millis(1500);
/// Đọc GATT Battery Service (các lượt gửi/nhận qua sóng).
const GATT_TIMEOUT: Duration = Duration::from_secs(2);
/// Thời gian `Drop` chờ worker trước khi tách (detach) thread.
const STOP_TIMEOUT: Duration = Duration::from_millis(1000);
/// Số lần khởi động lại watcher bị hủy (độ trễ tăng tuyến tính).
const MAX_RESTARTS: u32 = 5;
const RESTART_DELAY: Duration = Duration::from_secs(5);
/// Đối chiếu định kỳ danh sách thiết bị đang kết nối để không bỏ lỡ sự kiện WinRT.
const SYNC_EVERY: Duration = Duration::from_secs(10);
/// Thử đọc lại pin sau khi thiết bị vừa kết nối nếu Windows chưa kịp cập nhật mức pin.
const BATTERY_RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(3), Duration::from_secs(6), Duration::from_secs(10)];

/// DEVPKEY_Bluetooth_Battery (byte, 0..=100), đặt trên các node PnP của thiết bị.
const PKEY_BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
const PKEY_CONTAINER: &str = "System.Devices.Aep.ContainerId";
const PKEY_CONNECTED: &str = "System.Devices.Aep.IsConnected";
const PKEY_COD_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const PKEY_LE_CATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Category";

/// Các nhóm appearance của Bluetooth LE (appearance >> 6) thuộc thiết bị âm thanh:
/// trình phát nhạc, audio sink, audio source, thiết bị AV, thiết bị âm thanh
/// đeo được (earbuds / tai nghe chụp / tai nghe có mic), máy trợ thính.
const LE_AUDIO_CATEGORIES: [u32; 6] = [0x0A, 0x21, 0x22, 0x25, 0x27, 0x29];

const FALLBACK_NAME: Text = Text::new("Bluetooth device", "Thiết bị Bluetooth");

/// Bộ theo dõi kết nối/ngắt kết nối Bluetooth. Drop sẽ dừng các watcher.
pub struct BluetoothService {
    tx: Sender<Msg>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl BluetoothService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let worker_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("notchneik-bluetooth".into())
            .spawn(move || {
                run(sink, worker_tx, rx);
                let _ = done_tx.send(());
            })
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("bluetooth thread: {e}")))?;
        Ok(Self {
            tx,
            done,
            thread: Some(thread),
        })
    }
}

impl BluetoothService {
    /// Bật hoặc tắt theo dõi pin của các thiết bị (NotchNeik).
    pub fn set_devices(&self, on: bool) {
        let _ = self.tx.send(Msg::SetDevices(on));
    }

    /// Chạy một lượt đọc pin ngay (NotchNeik).
    pub fn refresh_devices(&self) {
        let _ = self.tx.send(Msg::RefreshDevices);
    }
}

impl Drop for BluetoothService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        let Some(thread) = self.thread.take() else { return };
        match self.done.recv_timeout(STOP_TIMEOUT) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
            }
            // Nhiều khả năng đang kẹt trong một lượt tra cứu pin có giới hạn thời gian;
            // dù sao tiến trình cũng đang thoát nên không giữ UI thread bị treo.
            Err(RecvTimeoutError::Timeout) => crate::pwarn!("bluetooth: worker did not stop in time; detaching it"),
        }
    }
}

// ---------------------------------------------------------------------------
// Thông điệp từ các handler của watcher.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Classic,
    Le,
}

impl Kind {
    const ALL: [Kind; 2] = [Kind::Classic, Kind::Le];

    fn index(self) -> usize {
        match self {
            Kind::Classic => 0,
            Kind::Le => 1,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Classic => "classic",
            Kind::Le => "LE",
        }
    }

    fn connected_selector(self) -> Result<HSTRING> {
        match self {
            Kind::Classic => BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected),
            Kind::Le => BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected),
        }
    }

    /// Thuộc tính gợi ý xem thiết bị có phải thiết bị âm thanh hay không.
    fn class_key(self) -> &'static str {
        match self {
            Kind::Classic => PKEY_COD_MAJOR,
            Kind::Le => PKEY_LE_CATEGORY,
        }
    }

    /// Các thuộc tính bổ sung cho watcher, xếp từ đầy đủ nhất đến ít nhất
    /// (các bản Windows cũ có thể từ chối một số tên thuộc tính; khi đó thử lại với ít hơn).
    fn property_sets(self) -> [&'static [&'static str]; 3] {
        match self {
            Kind::Classic => [
                &[PKEY_CONTAINER, PKEY_CONNECTED, PKEY_COD_MAJOR],
                &[PKEY_CONTAINER, PKEY_CONNECTED],
                &[],
            ],
            Kind::Le => [
                &[PKEY_CONTAINER, PKEY_CONNECTED, PKEY_LE_CATEGORY],
                &[PKEY_CONTAINER, PKEY_CONNECTED],
                &[],
            ],
        }
    }
}

/// Một endpoint do watcher báo về.
struct Seen {
    kind: Kind,
    id: String,
    name: String,
    container: Option<GUID>,
    /// Lớp chính CoD (classic) hoặc nhóm appearance (LE).
    class_hint: Option<u32>,
    at: Instant,
}

impl Seen {
    fn read(kind: Kind, info: &DeviceInformation) -> Option<Seen> {
        let id = info.Id().ok()?.to_string_lossy();
        let name = info.Name().map(|n| n.to_string_lossy().trim().to_string()).unwrap_or_default();
        let props = info.Properties().ok();
        let prop_u = |key: &str| props.as_ref().and_then(|p| prop_u32(p, key));
        if props.as_ref().and_then(|p| prop_bool(p, PKEY_CONNECTED)) == Some(false) {
            return None;
        }
        Some(Seen {
            kind,
            id,
            name,
            container: props.as_ref().and_then(|p| prop_guid(p, PKEY_CONTAINER)).filter(usable_container),
            class_hint: prop_u(kind.class_key()).filter(|v| *v != 0),
            at: Instant::now(),
        })
    }
}

enum Msg {
    Added {
        gen: u32,
        seen: Seen,
    },
    /// Một endpoint đã biết kết nối/ngắt kết nối (watcher gỡ bỏ hoặc cập nhật IsConnected).
    Changed {
        gen: u32,
        kind: Kind,
        id: String,
        connected: bool,
        at: Instant,
    },
    Enumerated {
        gen: u32,
        kind: Kind,
    },
    Stopped {
        gen: u32,
        kind: Kind,
        aborted: bool,
    },
    /// Bật hoặc tắt theo dõi pin của các thiết bị (NotchNeik).
    SetDevices(bool),
    /// Chạy một lượt đọc pin ngay (NotchNeik).
    RefreshDevices,
    Shutdown,
}

// ---------------------------------------------------------------------------
// Các watcher.

#[derive(Default)]
struct Tokens {
    added: Option<EventRegistrationToken>,
    updated: Option<EventRegistrationToken>,
    removed: Option<EventRegistrationToken>,
    completed: Option<EventRegistrationToken>,
    stopped: Option<EventRegistrationToken>,
}

struct Watch {
    watcher: DeviceWatcher,
    tokens: Tokens,
}

impl Watch {
    fn start(kind: Kind, level: usize, gen: u32, tx: &Sender<Msg>) -> Result<Watch> {
        let aqs = kind.connected_selector()?;
        let props = kind.property_sets()[level.min(2)];
        let watcher = if props.is_empty() {
            DeviceInformation::CreateWatcherAqsFilter(&aqs)?
        } else {
            let list = IIterable::<HSTRING>::try_from(props.iter().map(|p| HSTRING::from(*p)).collect::<Vec<_>>())?;
            DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(&aqs, &list)?
        };
        let mut w = Watch {
            watcher,
            tokens: Tokens::default(),
        };
        if let Err(e) = w.subscribe(kind, gen, tx).and_then(|()| w.watcher.Start()) {
            w.stop();
            return Err(e);
        }
        Ok(w)
    }

    fn subscribe(&mut self, kind: Kind, gen: u32, tx: &Sender<Msg>) -> Result<()> {
        let t = tx.clone();
        self.tokens.added = Some(
            self.watcher
                .Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
                    if let Some(seen) = info.as_ref().and_then(|i| Seen::read(kind, i)) {
                        let _ = t.send(Msg::Added { gen, seen });
                    }
                    Ok(())
                }))?,
        );

        let t = tx.clone();
        self.tokens.removed = Some(
            self.watcher
                .Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
                    if let Some(id) = upd.as_ref().and_then(|u| u.Id().ok()) {
                        let _ = t.send(Msg::Changed {
                            gen,
                            kind,
                            id: id.to_string_lossy(),
                            connected: false,
                            at: Instant::now(),
                        });
                    }
                    Ok(())
                }))?,
        );

        // Phòng hờ: một số stack báo kết nối/ngắt kết nối bằng cập nhật
        // IsConnected thay vì gỡ bỏ / thêm lại endpoint.
        let t = tx.clone();
        self.tokens.updated = Some(
            self.watcher
                .Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
                    if let Some(u) = upd {
                        if let Some(connected) = u.Properties().ok().and_then(|p| prop_bool(&p, PKEY_CONNECTED)) {
                            if let Ok(id) = u.Id() {
                                let _ = t.send(Msg::Changed {
                                    gen,
                                    kind,
                                    id: id.to_string_lossy(),
                                    connected,
                                    at: Instant::now(),
                                });
                            }
                        }
                    }
                    Ok(())
                }))?,
        );

        let t = tx.clone();
        self.tokens.completed = Some(
            self.watcher
                .EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
                    let _ = t.send(Msg::Enumerated { gen, kind });
                    Ok(())
                }))?,
        );

        let t = tx.clone();
        self.tokens.stopped = Some(
            self.watcher
                .Stopped(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |w, _| {
                    let aborted = w.as_ref().and_then(|w| w.Status().ok()) == Some(DeviceWatcherStatus::Aborted);
                    let _ = t.send(Msg::Stopped { gen, kind, aborted });
                    Ok(())
                }))?,
        );
        Ok(())
    }

    /// Dừng (nếu đang chạy) và giải phóng các handler (cùng các sender mà chúng giữ).
    fn stop(self) {
        let status = self.watcher.Status().ok();
        if status == Some(DeviceWatcherStatus::Started) || status == Some(DeviceWatcherStatus::EnumerationCompleted) {
            if let Err(e) = self.watcher.Stop() {
                crate::pwarn!("bluetooth: stopping a watcher failed ({e})");
            }
        }
        let w = &self.watcher;
        if let Some(t) = self.tokens.added {
            let _ = w.RemoveAdded(t);
        }
        if let Some(t) = self.tokens.updated {
            let _ = w.RemoveUpdated(t);
        }
        if let Some(t) = self.tokens.removed {
            let _ = w.RemoveRemoved(t);
        }
        if let Some(t) = self.tokens.completed {
            let _ = w.RemoveEnumerationCompleted(t);
        }
        if let Some(t) = self.tokens.stopped {
            let _ = w.RemoveStopped(t);
        }
    }
}

// ---------------------------------------------------------------------------
// Trạng thái worker.

#[derive(Clone)]
struct Endpoint {
    id: String,
    kind: Kind,
    connected: bool,
    class_hint: Option<u32>,
}

struct Device {
    name: String,
    container: Option<GUID>,
    endpoints: Vec<Endpoint>,
    /// Xác định một lần cho mỗi thiết bị và lưu lại (dùng cả khi ngắt kết nối).
    audio: Option<bool>,
    /// Trạng thái kết nối báo lần cuối lên UI (hoặc ghi nhận âm thầm).
    shown: Option<bool>,
    /// Thời điểm báo cáo; `None` = ghi nhận âm thầm, chưa có cửa sổ giảm nhiễu.
    shown_at: Option<Instant>,
    /// Thời điểm đến hạn gửi báo cáo đã giảm nhiễu.
    due: Option<Instant>,
}

impl Device {
    fn connected(&self) -> bool {
        self.endpoints.iter().any(|e| e.connected)
    }
}

/// Dữ liệu cần cho các lượt tra cứu, tách rời khỏi các map của worker.
struct Snapshot {
    container: Option<GUID>,
    endpoints: Vec<Endpoint>,
    audio: Option<bool>,
}

impl Snapshot {
    /// Một endpoint thuộc `kind`, ưu tiên endpoint đang kết nối.
    fn endpoint(&self, kind: Kind) -> Option<&Endpoint> {
        let mut of_kind = self.endpoints.iter().filter(|e| e.kind == kind);
        let first = of_kind.clone().next();
        of_kind.find(|e| e.connected).or(first)
    }
}

#[derive(Default)]
struct Slot {
    watch: Option<Watch>,
    generation: u32,
    enumerated: bool,
    /// Chỉ số trong `Kind::property_sets`.
    level: usize,
    restarts: u32,
    restart_at: Option<Instant>,
}

struct Worker {
    sink: EventSink,
    tx: Sender<Msg>,
    devices: HashMap<String, Device>,
    /// ID endpoint -> khóa thiết bị.
    keys: HashMap<String, String>,
    slots: [Slot; 2],
    /// Pin của các thiết bị (NotchNeik, spec thiết bị 5.3):
    /// đang bật hay tắt, thời điểm lượt tiếp theo và dữ liệu gửi gần nhất.
    devices_on: bool,
    battery_due: Option<Instant>,
    battery_retries: u8,
    sync_due: Option<Instant>,
    battery_sent: HashMap<String, notchneik_core::devices::DeviceReading>,
}

/// Tư cách COM apartment cho thread hiện tại.
struct ComApartment {
    initialized: bool,
}

impl ComApartment {
    fn enter_mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_err() {
            crate::pwarn!("bluetooth: CoInitializeEx failed ({hr:?})");
        }
        Self { initialized: hr.is_ok() }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { CoUninitialize() };
        }
    }
}

fn run(sink: EventSink, tx: Sender<Msg>, rx: Receiver<Msg>) {
    // Khai báo đầu tiên để được drop cuối cùng, sau mọi đối tượng WinRT.
    let com = ComApartment::enter_mta();
    if !com.initialized {
        return;
    }
    let mut w = Worker {
        sink,
        tx,
        devices: HashMap::new(),
        keys: HashMap::new(),
        slots: Default::default(),
        devices_on: false,
        battery_due: None,
        battery_retries: 0,
        sync_due: None,
        battery_sent: HashMap::new(),
    };
    let started = Kind::ALL.iter().filter(|k| w.start_watch(**k)).count();
    if started == 0 {
        crate::pwarn!("bluetooth: no device watcher could start; pop-ups disabled");
        return;
    }

    loop {
        let msg = match w.next_deadline() {
            Some(due) => match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            },
        };
        match msg {
            Some(Msg::Shutdown) => break,
            Some(m) => w.handle(m),
            None => {}
        }
        w.tick(Instant::now());
    }
    w.stop_all();
}

impl Worker {
    fn start_watch(&mut self, kind: Kind) -> bool {
        let slot = &mut self.slots[kind.index()];
        slot.generation = slot.generation.wrapping_add(1);
        slot.enumerated = false;
        for level in slot.level..3 {
            match Watch::start(kind, level, slot.generation, &self.tx) {
                Ok(watch) => {
                    slot.watch = Some(watch);
                    slot.level = level;
                    return true;
                }
                Err(e) => crate::pwarn!("bluetooth: {} watcher (property set {level}) failed to start ({e})", kind.label()),
            }
        }
        false
    }

    fn stop_all(&mut self) {
        for slot in &mut self.slots {
            if let Some(watch) = slot.watch.take() {
                watch.stop();
            }
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let devices = self.devices.values().filter_map(|d| d.due);
        let restarts = self.slots.iter().filter_map(|s| s.restart_at);
        let battery = self.battery_due.filter(|_| self.devices_on);
        devices.chain(restarts).chain(battery).chain(self.sync_due).min()
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Added { gen, seen } => {
                let Some(silent) = self.live(seen.kind, gen) else { return };
                self.on_added(seen, silent);
            }
            Msg::Changed {
                gen,
                kind,
                id,
                connected,
                at,
            } => {
                let Some(silent) = self.live(kind, gen) else { return };
                self.on_changed(&id, connected, at, silent);
            }
            Msg::Enumerated { gen, kind } => {
                if self.live(kind, gen).is_some() {
                    self.slots[kind.index()].enumerated = true;
                    crate::pinfo!("bluetooth: {} watcher ready", kind.label());
                    self.sync_due = Some(Instant::now() + SYNC_EVERY);
                    // Các thiết bị đã kết nối sẵn lúc khởi động: đọc pin của chúng luôn.
                    if self.devices_on {
                        self.battery_due = Some(Instant::now());
                    }
                }
            }
            Msg::SetDevices(on) => {
                self.devices_on = on;
                self.battery_retries = 0;
                if on {
                    self.battery_due = Some(Instant::now());
                } else {
                    self.battery_due = None;
                    for (_, r) in self.battery_sent.drain() {
                        self.sink.send(AppEvent::DeviceGone {
                            id: r.id,
                            source: r.source,
                        });
                    }
                }
            }
            Msg::RefreshDevices => {
                self.sync_connected_snapshot(false);
                self.battery_retries = 0;
                if self.devices_on {
                    self.battery_due = Some(Instant::now());
                }
            }
            Msg::Stopped { gen, kind, aborted } => {
                if self.live(kind, gen).is_some() {
                    self.on_stopped(kind, aborted);
                }
            }
            Msg::Shutdown => {}
        }
    }

    /// `Some(silent)` khi thông điệp đến từ watcher hiện hành của `kind`;
    /// `silent` là true khi lượt liệt kê ban đầu vẫn đang chạy.
    fn live(&self, kind: Kind, gen: u32) -> Option<bool> {
        let slot = &self.slots[kind.index()];
        (slot.watch.is_some() && slot.generation == gen).then_some(!slot.enumerated)
    }

    fn on_added(&mut self, seen: Seen, silent: bool) {
        let key = match self.keys.get(&seen.id) {
            Some(k) => k.clone(),
            None => match &seen.container {
                Some(c) => format!("{c:?}"),
                None => format!("aep:{}", seen.id),
            },
        };
        let dev = self.devices.entry(key.clone()).or_insert_with(|| Device {
            name: String::new(),
            container: None,
            endpoints: Vec::new(),
            audio: None,
            shown: None,
            shown_at: None,
            due: None,
        });
        let was = dev.connected();
        // Endpoint classic mang tên hiển thị cho người dùng; tên LE chỉ là dự phòng.
        if !seen.name.is_empty() && (dev.name.is_empty() || seen.kind == Kind::Classic) {
            dev.name = seen.name;
        }
        dev.container = dev.container.or(seen.container);
        match dev.endpoints.iter_mut().find(|e| e.id == seen.id) {
            Some(e) => {
                e.connected = true;
                e.class_hint = seen.class_hint.or(e.class_hint);
            }
            None => dev.endpoints.push(Endpoint {
                id: seen.id.clone(),
                kind: seen.kind,
                connected: true,
                class_hint: seen.class_hint,
            }),
        }
        self.keys.insert(seen.id, key.clone());
        self.transition(&key, was, seen.at, silent);
    }

    /// Chỉ dành cho endpoint đã biết (endpoint lạ khi kết nối sẽ đến qua
    /// `Added` kèm tên của nó).
    fn on_changed(&mut self, id: &str, connected: bool, at: Instant, silent: bool) {
        let Some(key) = self.keys.get(id).cloned() else { return };
        let Some(dev) = self.devices.get_mut(&key) else { return };
        let was = dev.connected();
        let Some(e) = dev.endpoints.iter_mut().find(|e| e.id == id) else {
            return;
        };
        e.connected = connected;
        self.transition(&key, was, at, silent);
    }

    fn on_stopped(&mut self, kind: Kind, aborted: bool) {
        let slot = &mut self.slots[kind.index()];
        if let Some(watch) = slot.watch.take() {
            watch.stop();
        }
        if !slot.enumerated && slot.level < 2 {
            // Watcher chết trước khi liệt kê xong; có thể một thuộc tính yêu cầu
            // gây lỗi trên bản Windows này. Lần sau sẽ yêu cầu ít hơn.
            slot.level += 1;
        }
        slot.enumerated = false;
        crate::pwarn!(
            "bluetooth: {} watcher {}",
            kind.label(),
            if aborted { "aborted" } else { "stopped" }
        );

        // Các endpoint của watcher này giờ không rõ trạng thái; lần khởi động lại
        // sẽ âm thầm ghi nhận lại các endpoint đang kết nối.
        for dev in self.devices.values_mut() {
            let mut changed = false;
            for e in dev.endpoints.iter_mut().filter(|e| e.kind == kind && e.connected) {
                e.connected = false;
                changed = true;
            }
            if changed {
                dev.shown = Some(dev.connected());
                dev.shown_at = None;
                dev.due = None;
            }
        }

        self.schedule_restart(kind);
    }

    fn schedule_restart(&mut self, kind: Kind) {
        let slot = &mut self.slots[kind.index()];
        if slot.restarts < MAX_RESTARTS {
            slot.restarts += 1;
            slot.restart_at = Some(Instant::now() + RESTART_DELAY * slot.restarts);
        } else {
            crate::pwarn!("bluetooth: {} watcher keeps failing; giving up", kind.label());
        }
    }

    /// Áp dụng thay đổi kết nối có thể xảy ra của thiết bị `key` (`was` là
    /// trạng thái trước khi cập nhật endpoint) có áp dụng giảm nhiễu.
    fn transition(&mut self, key: &str, was: bool, at: Instant, silent: bool) {
        let Some(dev) = self.devices.get_mut(key) else { return };
        let now = dev.connected();
        if now == was {
            return;
        }
        if silent {
            dev.shown = Some(now);
            dev.shown_at = None;
            dev.due = None;
            return;
        }
        match dev.shown_at {
            Some(t) if at.saturating_duration_since(t) < DEBOUNCE => {
                // Trong cửa sổ giảm nhiễu: gửi một báo cáo cuối khi hết hạn.
                dev.due = Some(t + DEBOUNCE);
            }
            _ => {
                dev.due = None;
                if dev.shown != Some(now) {
                    self.report(key, now, at);
                }
            }
        }
    }

    /// Phát các báo cáo giảm nhiễu và khởi động lại watcher khi đến hạn.
    fn tick(&mut self, now: Instant) {
        let due: Vec<String> = self
            .devices
            .iter()
            .filter(|(_, d)| d.due.is_some_and(|t| t <= now))
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            let Some(dev) = self.devices.get_mut(&key) else { continue };
            dev.due = None;
            let connected = dev.connected();
            if dev.shown != Some(connected) {
                self.report(&key, connected, now);
            }
        }
        if self.sync_due.is_some_and(|t| t <= now) {
            self.sync_connected_snapshot(false);
        }
        if self.devices_on && self.battery_due.is_some_and(|t| t <= now) {
            self.battery_round(now);
        }
        for kind in Kind::ALL {
            let slot = &mut self.slots[kind.index()];
            if slot.restart_at.is_some_and(|t| t <= now) {
                slot.restart_at = None;
                if self.start_watch(kind) {
                    crate::pinfo!("bluetooth: {} watcher restarted", kind.label());
                } else {
                    self.schedule_restart(kind);
                }
            }
        }
    }

    /// Đối chiếu trực tiếp các thiết bị Bluetooth đang kết nối qua WinRT AQS
    /// để bắt kịp các kết nối/ngắt kết nối bị lỡ từ `DeviceWatcher` và xác minh
    /// trạng thái kết nối thực tế (tránh báo thiết bị đã ngắt).
    fn sync_connected_snapshot(&mut self, silent: bool) {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(4);
        for kind in Kind::ALL {
            let Ok(aqs) = kind.connected_selector() else { continue };
            let level = self.slots[kind.index()].level.min(2);
            let props = kind.property_sets()[level];
            let list = if props.is_empty() {
                None
            } else {
                IIterable::<HSTRING>::try_from(props.iter().map(|p| HSTRING::from(*p)).collect::<Vec<_>>()).ok()
            };
            let found = match list {
                Some(ref p) => wait(deadline, || {
                    DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&aqs, p)
                })
                .or_else(|| wait(deadline, || DeviceInformation::FindAllAsyncAqsFilter(&aqs))),
                None => wait(deadline, || DeviceInformation::FindAllAsyncAqsFilter(&aqs)),
            };
            let Some(collection) = found else { continue };
            let n = collection.Size().unwrap_or(0);
            let mut found_ids = HashSet::with_capacity(n as usize);
            for i in 0..n {
                let Ok(info) = collection.GetAt(i) else { continue };
                if let Some(seen) = Seen::read(kind, &info) {
                    if is_actually_connected(kind, &seen.id, soon(OPEN_TIMEOUT, deadline)) {
                        found_ids.insert(seen.id.clone());
                        self.on_added(seen, silent);
                    }
                }
            }
            let disconnected: Vec<String> = self
                .devices
                .values()
                .flat_map(|d| d.endpoints.iter())
                .filter(|e| e.kind == kind && e.connected && !found_ids.contains(&e.id))
                .map(|e| e.id.clone())
                .collect();
            for id in disconnected {
                self.on_changed(&id, false, now, silent);
            }
        }
        self.sync_due = Some(Instant::now() + SYNC_EVERY);
    }

    /// Tra cứu chi tiết (có giới hạn thời gian) và gửi sự kiện pop-up.
    fn report(&mut self, key: &str, connected: bool, at: Instant) {
        let Some(dev) = self.devices.get(key) else { return };
        let snap = Snapshot {
            container: dev.container,
            endpoints: dev.endpoints.clone(),
            audio: dev.audio,
        };
        if connected && !snapshot_is_connected(&snap.endpoints, Instant::now() + OPEN_TIMEOUT) {
            if let Some(dev) = self.devices.get_mut(key) {
                for e in &mut dev.endpoints {
                    e.connected = false;
                }
                dev.shown = Some(false);
                dev.due = None;
            }
            if let Some(r) = self.battery_sent.remove(key) {
                self.sink.send(AppEvent::DeviceGone {
                    id: r.id,
                    source: r.source,
                });
            }
            return;
        }
        let (mut audio, battery) = describe(&snap, connected);

        let Some(dev) = self.devices.get_mut(key) else { return };
        let name = if dev.name.is_empty() {
            FALLBACK_NAME.to_string()
        } else {
            dev.name.clone()
        };
        if audio.is_none() && kind_from(false, &name) == notchneik_core::devices::DeviceKind::Headset {
            audio = Some(true);
        }
        if audio.is_some() {
            dev.audio = audio;
        }
        dev.shown = Some(connected);
        dev.shown_at = Some(at);
        let audio = audio.unwrap_or(false);
        crate::pinfo!(
            "bluetooth: device {} (audio {audio}, battery {})",
            if connected { "connected" } else { "disconnected" },
            battery.map_or_else(|| "unknown".to_string(), |b| format!("{b}%"))
        );
        if !connected {
            if let Some(r) = self.battery_sent.remove(key) {
                self.sink.send(AppEvent::DeviceGone {
                    id: r.id,
                    source: r.source,
                });
            }
        } else if self.devices_on {
            self.battery_retries = 0;
            let dev_kind = kind_from(audio, &name);
            let bt_addr = audio
                .then(|| dev.endpoints.iter().find_map(|e| super::panels::bt::address_of(&e.id)))
                .flatten()
                .or_else(|| {
                    if !audio {
                        return None;
                    }
                    dev.container
                        .as_ref()
                        .and_then(|g| super::panels::bt::audio_address_by_container(&braced(g)).map(|(a, _)| a))
                });
            if battery.is_some() || dev_kind != notchneik_core::devices::DeviceKind::Other {
                let r = notchneik_core::devices::DeviceReading {
                    id: device_id(key, dev.container),
                    source: notchneik_core::devices::Source::Bluetooth,
                    name: name.clone(),
                    kind: dev_kind,
                    battery: battery.map(|pct| notchneik_core::devices::Battery {
                        percent: pct,
                        charging: None,
                    }),
                    parts: Default::default(),
                    asleep: false,
                    link: notchneik_core::devices::Link {
                        via: Some(notchneik_core::devices::Via::Bluetooth),
                        address: bt_addr,
                    },
                };
                if self.battery_sent.get(key) != Some(&r) {
                    self.battery_sent.insert(key.to_string(), r.clone());
                    self.sink.send(AppEvent::Device(r));
                }
            }
            if battery.is_some() {
                self.battery_due = Some(Instant::now() + Duration::from_secs_f64(notchneik_core::devices::schedule::POLL_EVERY_S));
            } else {
                self.battery_due = Some(Instant::now() + Duration::from_secs(2));
            }
        }
        self.sink.send(AppEvent::Bluetooth {
            name,
            connected,
            battery,
            audio,
        });
    }

    /// Đọc pin của các thiết bị đang kết nối (với các giới hạn thời gian như thường lệ) và gửi
    /// những gì thay đổi; thiết bị đã ngắt thì gửi `DeviceGone`. Lượt tiếp theo sau
    /// `POLL_EVERY_S` nếu còn ít nhất một thiết bị kết nối (spec thiết bị, 5.3).
    fn battery_round(&mut self, now: Instant) {
        use notchneik_core::devices::{Battery, DeviceKind, DeviceReading, Link, Source, Via};
        let connected: Vec<String> = self.devices.iter().filter(|(_, d)| d.connected()).map(|(k, _)| k.clone()).collect();
        let mut seen = Vec::new();
        let mut any_missing = false;
        let mut any_with_battery = false;
        for key in &connected {
            let Some(dev) = self.devices.get(key) else { continue };
            let snap = Snapshot {
                container: dev.container,
                endpoints: dev.endpoints.clone(),
                audio: dev.audio,
            };
            if !snapshot_is_connected(&snap.endpoints, Instant::now() + OPEN_TIMEOUT) {
                if let Some(dev) = self.devices.get_mut(key) {
                    for e in &mut dev.endpoints {
                        e.connected = false;
                    }
                    dev.shown = Some(false);
                }
                continue;
            }
            let (audio, battery) = describe(&snap, true);
            let Some(dev) = self.devices.get_mut(key) else { continue };
            if audio.is_some() {
                dev.audio = audio;
            }
            let is_audio = audio.or(dev.audio).unwrap_or(false);
            let dev_kind = kind_from(is_audio, &dev.name);
            if battery.is_none() {
                any_missing = true;
                if dev_kind == DeviceKind::Other {
                    continue;
                }
            } else {
                any_with_battery = true;
            }
            let bt_addr = is_audio
                .then(|| dev.endpoints.iter().find_map(|e| super::panels::bt::address_of(&e.id)))
                .flatten()
                .or_else(|| {
                    if !is_audio {
                        return None;
                    }
                    dev.container
                        .as_ref()
                        .and_then(|g| super::panels::bt::audio_address_by_container(&braced(g)).map(|(a, _)| a))
                });
            let r = DeviceReading {
                id: device_id(key, dev.container),
                source: Source::Bluetooth,
                name: if dev.name.is_empty() {
                    FALLBACK_NAME.to_string()
                } else {
                    dev.name.clone()
                },
                kind: dev_kind,
                battery: battery.map(|pct| Battery {
                    percent: pct,
                    charging: None,
                }),
                parts: Default::default(),
                asleep: false,
                link: Link {
                    via: Some(Via::Bluetooth),
                    address: bt_addr,
                },
            };
            seen.push(key.clone());
            if self.battery_sent.get(key) != Some(&r) {
                self.battery_sent.insert(key.clone(), r.clone());
                self.sink.send(AppEvent::Device(r));
            }
        }
        let gone: Vec<String> = self.battery_sent.keys().filter(|k| !seen.contains(k)).cloned().collect();
        for key in gone {
            if let Some(r) = self.battery_sent.remove(&key) {
                self.sink.send(AppEvent::DeviceGone {
                    id: r.id,
                    source: r.source,
                });
            }
        }
        let poll = Duration::from_secs_f64(notchneik_core::devices::schedule::POLL_EVERY_S);
        if any_missing && (self.battery_retries as usize) < BATTERY_RETRY_DELAYS.len() {
            let delay = BATTERY_RETRY_DELAYS[self.battery_retries as usize];
            self.battery_retries += 1;
            self.battery_due = Some(now + delay);
        } else if any_with_battery {
            self.battery_retries = 0;
            self.battery_due = Some(now + poll);
        } else {
            self.battery_due = None;
        }
    }
}

/// ID của một thiết bị Bluetooth: container của nó, cùng định dạng
/// với HID (`{GUID}` viết hoa), để gộp chung lại (D139).
fn device_id(key: &str, container: Option<GUID>) -> notchneik_core::devices::DeviceId {
    match container {
        Some(g) => notchneik_core::devices::DeviceId::container(&format!("{{{g:?}}}").to_uppercase(), None),
        None => notchneik_core::devices::DeviceId(format!("bt:{key}")),
    }
}

/// Loại của một thiết bị Bluetooth: thiết bị âm thanh là tai nghe; nếu không thì
/// đoán theo tên (lớp thiết bị của Windows chỉ báo là "thiết bị ngoại vi").
pub(crate) fn kind_from(audio: bool, name: &str) -> notchneik_core::devices::DeviceKind {
    use notchneik_core::devices::DeviceKind;
    if audio {
        return DeviceKind::Headset;
    }
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["mouse", "mx master", "trackball"]) {
        DeviceKind::Mouse
    } else if has(&["keyboard", "keys"]) {
        DeviceKind::Keyboard
    } else if has(&["controller", "gamepad", "dualsense", "dualshock", "joy-con"]) {
        DeviceKind::Gamepad
    } else if has(&["buds", "headphone", "headset", "airpods"]) {
        DeviceKind::Headset
    } else {
        DeviceKind::Other
    }
}

// ---------------------------------------------------------------------------
// Tra cứu (chỉ trên worker thread; mọi thao tác chờ đều có giới hạn thời gian).

/// `(audio, battery)` cho một báo cáo. Chỉ đọc pin khi kết nối.
fn describe(dev: &Snapshot, connected: bool) -> (Option<bool>, Option<u8>) {
    let deadline = Instant::now() + LOOKUP_BUDGET;
    let mut audio = dev.audio.or_else(|| audio_from_hints(&dev.endpoints));
    let mut battery = None;

    if audio.is_none() {
        if let Some(ep) = dev.endpoint(Kind::Classic) {
            audio = classic_is_audio(&ep.id, soon(OPEN_TIMEOUT, deadline));
        }
    }
    let mut le_probed = false;
    if connected {
        if let Some(ep) = dev.endpoint(Kind::Le).filter(|e| e.connected) {
            let probe = le_probe(&ep.id, true, audio.is_none(), soon(GATT_TIMEOUT, deadline));
            le_probed = true;
            audio = audio.or(probe.audio);
            battery = probe.battery;
        }
        if battery.is_none() {
            if let Some(c) = &dev.container {
                battery = pnp_battery(c, soon(PNP_TIMEOUT, deadline));
            }
        }
    }
    if audio.is_none() && !le_probed {
        if let Some(ep) = dev.endpoint(Kind::Le) {
            let probe = le_probe(&ep.id, false, true, soon(GATT_TIMEOUT, deadline));
            audio = audio.or(probe.audio);
        }
    }
    (audio, battery)
}

/// `Some(true)` nếu có bất kỳ endpoint nào có lớp âm thanh, `Some(false)` nếu
/// mọi endpoint đều rõ lớp và không cái nào là âm thanh, ngược lại là `None`.
fn audio_from_hints(endpoints: &[Endpoint]) -> Option<bool> {
    let mut all_known = !endpoints.is_empty();
    for e in endpoints {
        match e.class_hint {
            Some(h) if is_audio_class(e.kind, h) => return Some(true),
            Some(_) => {}
            None => all_known = false,
        }
    }
    all_known.then_some(false)
}

fn is_audio_class(kind: Kind, hint: u32) -> bool {
    match kind {
        // Mã major class, hoặc giá trị Class of Device thô (major ở bit 8..=12).
        Kind::Classic => {
            let major = if hint > 0x1F { (hint >> 8) & 0x1F } else { hint };
            major == BluetoothMajorClass::AudioVideo.0 as u32
        }
        Kind::Le => LE_AUDIO_CATEGORIES.contains(&hint),
    }
}

/// Thiết bị classic: lớp chính Class of Device.
fn classic_is_audio(id: &str, deadline: Instant) -> Option<bool> {
    let dev = wait(deadline, || BluetoothDevice::FromIdAsync(&HSTRING::from(id)))?;
    let major = dev.ClassOfDevice().and_then(|c| c.MajorClass());
    let _ = dev.Close();
    major
        .ok()
        .filter(|m| *m != BluetoothMajorClass::Miscellaneous)
        .map(|m| m == BluetoothMajorClass::AudioVideo)
}

/// Mức pin do Windows lưu giữ trên bất kỳ node PnP nào của thiết bị.
fn pnp_battery(container: &GUID, deadline: Instant) -> Option<u8> {
    let aqs = HSTRING::from(format!("System.Devices.ContainerId:=\"{}\"", braced(container)));
    let props = IIterable::<HSTRING>::try_from(vec![HSTRING::from(PKEY_BATTERY)]).ok()?;
    let nodes = wait(deadline, || {
        DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&aqs, &props, DeviceInformationKind::Device)
    })?;
    let n = nodes.Size().ok()?;
    (0..n).find_map(|i| {
        let p = nodes.GetAt(i).ok()?.Properties().ok()?;
        prop_u32(&p, PKEY_BATTERY).filter(|v| *v <= 100).map(|v| v as u8)
    })
}

#[derive(Default)]
struct LeProbe {
    audio: Option<bool>,
    battery: Option<u8>,
}

/// Kiểm tra trạng thái kết nối thực tế của endpoint qua WinRT để loại bỏ thiết bị ảo/đã ngắt.
fn is_actually_connected(kind: Kind, id: &str, deadline: Instant) -> bool {
    match kind {
        Kind::Classic => {
            let Some(dev) = wait(deadline, || BluetoothDevice::FromIdAsync(&HSTRING::from(id))) else {
                return false;
            };
            let ok = dev.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected);
            let _ = dev.Close();
            ok
        }
        Kind::Le => {
            let Some(dev) = wait(deadline, || BluetoothLEDevice::FromIdAsync(&HSTRING::from(id))) else {
                return false;
            };
            let ok = dev.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected);
            let _ = dev.Close();
            ok
        }
    }
}

fn snapshot_is_connected(endpoints: &[Endpoint], deadline: Instant) -> bool {
    endpoints
        .iter()
        .filter(|e| e.connected)
        .any(|e| is_actually_connected(e.kind, &e.id, soon(OPEN_TIMEOUT, deadline)))
}

/// Thiết bị LE: nhóm appearance và/hoặc mức pin qua GATT.
fn le_probe(id: &str, want_battery: bool, want_audio: bool, deadline: Instant) -> LeProbe {
    let mut out = LeProbe::default();
    let Some(dev) = wait(deadline, || BluetoothLEDevice::FromIdAsync(&HSTRING::from(id))) else {
        return out;
    };
    if dev.ConnectionStatus().ok() != Some(BluetoothConnectionStatus::Connected) {
        let _ = dev.Close();
        return out;
    }
    if want_audio {
        out.audio = dev
            .Appearance()
            .and_then(|a| a.Category())
            .ok()
            .filter(|c| *c != 0)
            .map(|c| is_audio_class(Kind::Le, u32::from(c)));
    }
    if want_battery {
        out.battery = gatt_battery(&dev, deadline);
    }
    let _ = dev.Close();
    out
}

/// Battery Service 0x180F / Battery Level 0x2A19.
fn gatt_battery(dev: &BluetoothLEDevice, deadline: Instant) -> Option<u8> {
    let service_uuid = GattServiceUuids::Battery().ok()?;
    let level_uuid = GattCharacteristicUuids::BatteryLevel().ok()?;
    let mut found = None;
    for mode in [BluetoothCacheMode::Cached, BluetoothCacheMode::Uncached] {
        // Sau khi hết giờ, lần `wait` tiếp theo sẽ trả về ngay (deadline đã qua).
        let Some(result) = wait(deadline, || dev.GetGattServicesForUuidWithCacheModeAsync(service_uuid, mode)) else {
            continue;
        };
        if result.Status().ok() != Some(GattCommunicationStatus::Success) {
            continue;
        }
        let Ok(services) = result.Services() else { continue };
        let n = services.Size().unwrap_or(0);
        for i in 0..n {
            let Ok(service) = services.GetAt(i) else { continue };
            if found.is_none() {
                found = read_battery_level(&service, level_uuid, deadline);
            }
            // Mỗi đối tượng service giữ một tham chiếu phiên GATT.
            let _ = service.Close();
        }
        if n > 0 {
            break;
        }
    }
    found
}

fn read_battery_level(service: &GattDeviceService, level_uuid: GUID, deadline: Instant) -> Option<u8> {
    let chars = wait(deadline, || {
        service.GetCharacteristicsForUuidWithCacheModeAsync(level_uuid, BluetoothCacheMode::Cached)
    })?;
    if chars.Status().ok()? != GattCommunicationStatus::Success {
        return None;
    }
    let list = chars.Characteristics().ok()?;
    if list.Size().ok()? == 0 {
        return None;
    }
    let characteristic = list.GetAt(0).ok()?;
    let read = wait(deadline, || {
        characteristic.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
    })?;
    if read.Status().ok()? != GattCommunicationStatus::Success {
        return None;
    }
    let value = read.Value().ok()?;
    if value.Length().ok()? == 0 {
        return None;
    }
    let level = DataReader::FromBuffer(&value).ok()?.ReadByte().ok()?;
    (level <= 100).then_some(level)
}

/// Chạy thao tác bất đồng bộ WinRT và chờ tới `deadline` (hủy nếu quá hạn).
/// Chỉ chặn worker thread đang gọi.
fn wait<T, F>(deadline: Instant, start: F) -> Option<T>
where
    T: windows::core::RuntimeType + 'static,
    F: FnOnce() -> Result<IAsyncOperation<T>>,
{
    let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
    let op = start().ok()?;
    let (tx, rx) = mpsc::channel();
    let handler = AsyncOperationCompletedHandler::<T>::new(move |_, status| {
        let _ = tx.send(status);
        Ok(())
    });
    if op.SetCompleted(&handler).is_err() {
        let _ = op.Cancel();
        return None;
    }
    match rx.recv_timeout(left) {
        Ok(AsyncStatus::Completed) => op.GetResults().ok(),
        Ok(_) => None,
        Err(_) => {
            let _ = op.Cancel();
            None
        }
    }
}

/// `now + limit`, nhưng không bao giờ vượt quá `deadline`.
fn soon(limit: Duration, deadline: Instant) -> Instant {
    (Instant::now() + limit).min(deadline)
}

// ---------------------------------------------------------------------------
// Các hàm hỗ trợ thuộc tính.

fn prop_value(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<IPropertyValue> {
    let key = HSTRING::from(key);
    if !map.HasKey(&key).unwrap_or(false) {
        return None;
    }
    // Thuộc tính tồn tại nhưng rỗng sẽ trả về null, ở đây thành Err.
    map.Lookup(&key).ok()?.cast::<IPropertyValue>().ok()
}

fn prop_u32(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<u32> {
    let v = prop_value(map, key)?;
    match v.Type().ok()? {
        PropertyType::UInt8 => v.GetUInt8().ok().map(u32::from),
        PropertyType::UInt16 => v.GetUInt16().ok().map(u32::from),
        PropertyType::UInt32 => v.GetUInt32().ok(),
        PropertyType::Int16 => v.GetInt16().ok().and_then(|x| u32::try_from(x).ok()),
        PropertyType::Int32 => v.GetInt32().ok().and_then(|x| u32::try_from(x).ok()),
        _ => None,
    }
}

fn prop_bool(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<bool> {
    let v = prop_value(map, key)?;
    (v.Type().ok()? == PropertyType::Boolean).then(|| v.GetBoolean().ok()).flatten()
}

fn prop_guid(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<GUID> {
    let v = prop_value(map, key)?;
    (v.Type().ok()? == PropertyType::Guid).then(|| v.GetGuid().ok()).flatten()
}

/// Chỉ nhận container thiết bị thực (không phải "none" hay của máy cục bộ).
fn usable_container(g: &GUID) -> bool {
    const LOCAL_MACHINE: GUID = GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff);
    *g != GUID::zeroed() && *g != LOCAL_MACHINE
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, định dạng mà AQS yêu cầu.
fn braced(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchneik_core::devices::DeviceKind;

    #[test]
    fn audio_is_headset() {
        assert_eq!(kind_from(true, "Anything"), DeviceKind::Headset);
        assert_eq!(kind_from(false, "MX Master 3S"), DeviceKind::Mouse);
        assert_eq!(kind_from(false, "Keyboard K380"), DeviceKind::Keyboard);
        assert_eq!(kind_from(false, "Xbox Wireless Controller"), DeviceKind::Gamepad);
        assert_eq!(kind_from(false, "Galaxy Buds2"), DeviceKind::Headset);
        assert_eq!(kind_from(false, "Speaker"), DeviceKind::Other);
    }

    #[test]
    fn container_id_matches_the_hid_format() {
        let g = GUID::from_u128(0x87db2639_a446_5f4e_84d0_aa1453664f6f);
        assert_eq!(device_id("k", Some(g)).0, "ctr:{87DB2639-A446-5F4E-84D0-AA1453664F6F}");
        assert_eq!(device_id("k", None).0, "bt:k");
    }
}
