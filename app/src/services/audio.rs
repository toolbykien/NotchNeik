//! Âm lượng chính (Core Audio): thông báo thay đổi và điều chỉnh từ notch.
//!
//! Một MTA thread riêng giữ `IMMDeviceEnumerator` và
//! `IAudioEndpointVolume` của thiết bị đầu ra mặc định (vai trò console).
//! Thay đổi âm lượng đến từ một thread của audio engine qua
//! [`VolumeCallback::OnNotify`], hàm này chỉ lấy lock ngắn, loại bỏ
//! bản trùng và thiết bị cũ rồi gửi `AppEvent::Volume`.
//! Thay đổi thiết bị mặc định đến qua [`DeviceClient`], chỉ
//! đánh thức thread; thread tự gắn lại vào thiết bị mới
//! (Core Audio cấm đăng ký/hủy đăng ký từ chính các callback của nó) và
//! báo trạng thái mới. `set_volume` đi qua cùng một channel.
//!
//! Chi phí khi rảnh: thread ngủ trong `recv` chặn; không có vòng lặp polling.

use crate::events::{AppEvent, EventSink};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{implement, Result, PCWSTR};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, AUDCLNT_E_DEVICE_INVALIDATED, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

/// Thời gian `Drop` chờ thread hủy đăng ký trước khi tách ra.
const STOP_TIMEOUT: Duration = Duration::from_millis(800);

/// Trình theo dõi âm lượng chính. Khi drop sẽ hủy đăng ký toàn bộ.
pub struct AudioService {
    tx: Sender<Msg>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl AudioService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let client_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("notchneik-audio".into())
            .spawn(move || {
                worker(sink, rx, client_tx);
                let _ = done_tx.send(());
            })
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("audio thread: {e}")))?;
        Ok(Self {
            tx,
            done,
            thread: Some(thread),
        })
    }

    /// Đặt âm lượng chính (0..=1); không bao giờ block.
    pub fn set_volume(&self, level: f32) {
        let _ = self.tx.send(Msg::Set(level));
    }

    /// Tắt tiếng hoặc bật tiếng âm lượng chính; không bao giờ block.
    pub fn set_mute(&self, muted: bool) {
        let _ = self.tx.send(Msg::Mute(muted));
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        let Some(thread) = self.thread.take() else { return };
        match self.done.recv_timeout(STOP_TIMEOUT) {
            // Đã kết thúc (hoặc dừng): join ngay lập tức.
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
            }
            Err(RecvTimeoutError::Timeout) => crate::pwarn!("audio: worker did not stop in time; detaching it"),
        }
    }
}

enum Msg {
    /// Thiết bị đầu ra mặc định (vai trò console hoặc multimedia) đã đổi.
    DefaultChanged,
    /// Đặt âm lượng chính về mức này (0..=1).
    Set(f32),
    /// Tắt tiếng (true) hoặc bật tiếng.
    Mute(bool),
    Shutdown,
}

// ---------------------------------------------------------------------------
// Phát sự kiện: khử trùng lặp và lọc thiết bị cũ, dùng chung với
// các callback COM.

struct GateState {
    /// Tăng lên mỗi lần gắn lại; các callback của thiết bị cũ bị bỏ qua.
    generation: u32,
    /// Báo cáo gần nhất (mức âm lượng theo bước 1/10000, trạng thái tắt tiếng).
    last: Option<(u32, bool)>,
    /// Chưa có báo cáo nào của thế hệ này: báo cáo tiếp theo là của
    /// thiết bị vừa gắn vào, không phải thay đổi do người dùng (D92).
    fresh: bool,
}

impl GateState {
    /// Quyết định có báo `level`/`muted` cho thế hệ `generation` hay không: bỏ qua
    /// nếu đến từ thiết bị cũ hoặc lặp lại báo cáo gần nhất.
    #[cfg(test)]
    fn accept(&mut self, generation: u32, level: f32, muted: bool) -> Option<(f32, bool)> {
        self.accept_user(generation, level, muted).map(|(l, m, _)| (l, m))
    }

    /// Giống [`GateState::accept`], kèm cờ cho biết báo cáo có phải thay đổi từ người dùng
    /// (tất cả trừ báo cáo đầu tiên của mỗi thế hệ).
    fn accept_user(&mut self, generation: u32, level: f32, muted: bool) -> Option<(f32, bool, bool)> {
        let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
        let key = ((level * 10_000.0).round() as u32, muted);
        if self.generation != generation {
            return None;
        }
        let user = !std::mem::take(&mut self.fresh);
        if self.last == Some(key) {
            return None;
        }
        self.last = Some(key);
        Some((level, muted, user))
    }
}

struct Gate {
    sink: EventSink,
    state: Mutex<GateState>,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        // Lock bị poisoned chỉ có nghĩa là thread khác gặp lỗi giữa chừng;
        // hai trường dữ liệu thuần túy vẫn còn ý nghĩa.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bắt đầu một thế hệ mới (trước khi gắn thiết bị khác).
    fn next_generation(&self) -> u32 {
        let mut s = self.lock();
        s.generation = s.generation.wrapping_add(1);
        s.fresh = true;
        s.generation
    }

    /// Báo `level`/`muted` trừ khi đến từ thiết bị cũ hoặc
    /// lặp lại báo cáo cuối. Chi phí thấp: một lần lock, không cấp phát bộ nhớ trên
    /// nhánh trùng lặp. Gửi khi đang giữ lock giúp các báo cáo
    /// giữ đúng thứ tự theo các lần gắn lại.
    fn publish(&self, generation: u32, level: f32, muted: bool) {
        let mut s = self.lock();
        if let Some((level, muted, user)) = s.accept_user(generation, level, muted) {
            self.sink.send(AppEvent::Volume { level, muted, user });
        }
    }
}

// ---------------------------------------------------------------------------
// Các callback COM.

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    gate: Arc<Gate>,
    generation: u32,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: Core Audio truyền null hoặc struct hợp lệ trong suốt
        // lời gọi này; chỉ đọc hai trường.
        if let Some(data) = unsafe { pnotify.as_ref() } {
            self.gate.publish(self.generation, data.fMasterVolume, data.bMuted.as_bool());
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceClient {
    tx: Sender<Msg>,
}

impl IMMNotificationClient_Impl for DeviceClient_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        // Không bao giờ chạm vào Core Audio từ đây: chỉ đánh thức thread.
        if flow == eRender && (role == eConsole || role == eMultimedia) {
            let _ = self.tx.send(Msg::DefaultChanged);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Thread dịch vụ.

/// Tư cách thành viên của thread hiện tại trong một COM apartment.
struct ComApartment {
    initialized: bool,
}

impl ComApartment {
    fn enter_mta() -> Self {
        // S_OK và S_FALSE đều cần CoUninitialize tương ứng; lỗi
        // (ví dụ RPC_E_CHANGED_MODE) không được gọi cân bằng.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_err() {
            crate::pwarn!("audio: CoInitializeEx failed ({hr:?})");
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

/// Thiết bị đang được lắng nghe. Đối tượng callback tồn tại (và được
/// đăng ký) đúng bằng thời gian tồn tại của liên kết này.
struct Binding {
    id: String,
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Binding {
    fn unbind(self) {
        match unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) } {
            // Thiết bị đã rút ra thì không còn nữa, việc đăng ký cũng vậy.
            Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {}
            Err(e) => crate::pwarn!("audio: UnregisterControlChangeNotify failed ({e})"),
            Ok(()) => {}
        }
    }
}

fn worker(sink: EventSink, rx: Receiver<Msg>, client_tx: Sender<Msg>) {
    // Khai báo đầu tiên để được giải phóng cuối cùng, sau mọi đối tượng COM.
    let com = ComApartment::enter_mta();
    if !com.initialized {
        return;
    }

    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => {
            crate::pwarn!("audio: MMDeviceEnumerator unavailable ({e}); volume disabled");
            return;
        }
    };

    let client: IMMNotificationClient = DeviceClient { tx: client_tx }.into();
    let client_registered = match unsafe { enumerator.RegisterEndpointNotificationCallback(&client) } {
        Ok(()) => true,
        Err(e) => {
            crate::pwarn!("audio: default-device notifications unavailable ({e})");
            false
        }
    };

    let gate = Arc::new(Gate {
        sink,
        state: Mutex::new(GateState {
            generation: 0,
            last: None,
            fresh: true,
        }),
    });
    // Báo cáo đầu tiên đóng vai trò trạng thái khởi đầu, app hiển thị không hiện thông báo.
    let mut binding = rebind(&enumerator, &gate, None);

    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Shutdown => break,
            Msg::Set(level) => {
                let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
                if let Some(b) = &binding {
                    // OnNotify mà thao tác này kích hoạt sẽ đi qua cùng Gate.
                    if let Err(e) = unsafe { b.volume.SetMasterVolumeLevelScalar(level, std::ptr::null()) } {
                        crate::pwarn!("audio: setting the volume failed ({e})");
                    }
                    // Giống thanh trượt của Windows: kéo âm lượng lên trên 0
                    // sẽ tự bỏ tắt tiếng.
                    if level > 0.001 {
                        let _ = unsafe { b.volume.SetMute(false, std::ptr::null()) };
                    }
                }
            }
            Msg::Mute(muted) => {
                if let Some(b) = &binding {
                    // Như với mức âm lượng, OnNotify phát sinh đi qua cùng Gate.
                    if let Err(e) = unsafe { b.volume.SetMute(muted, std::ptr::null()) } {
                        crate::pwarn!("audio: setting mute failed ({e})");
                    }
                }
            }
            Msg::DefaultChanged => {
                // Một lần đổi phát sinh một tín hiệu cho mỗi vai trò; xử lý cả đợt trong một lần.
                let mut shutdown = false;
                while let Ok(m) = rx.try_recv() {
                    match m {
                        Msg::Shutdown => {
                            shutdown = true;
                            break;
                        }
                        Msg::Set(_) | Msg::Mute(_) | Msg::DefaultChanged => {}
                    }
                }
                if shutdown {
                    break;
                }
                binding = rebind(&enumerator, &gate, binding);
            }
        }
    }

    if let Some(b) = binding {
        b.unbind();
    }
    if client_registered {
        if let Err(e) = unsafe { enumerator.UnregisterEndpointNotificationCallback(&client) } {
            crate::pwarn!("audio: UnregisterEndpointNotificationCallback failed ({e})");
        }
    }
    // `client`, `enumerator` rồi đến `com` được giải phóng tại đây, theo đúng thứ tự đó.
}

/// Gắn với thiết bị mặc định hiện tại (trừ khi đã gắn với chính nó)
/// và báo trạng thái của nó.
fn rebind(enumerator: &IMMDeviceEnumerator, gate: &Arc<Gate>, current: Option<Binding>) -> Option<Binding> {
    let device = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(d) => d,
        Err(e) => {
            // Không có thiết bị đầu ra nào (tất cả đã ngắt kết nối hoặc bị tắt).
            crate::pinfo!("audio: no default output device ({e})");
            gate.next_generation();
            if let Some(b) = current {
                b.unbind();
            }
            return None;
        }
    };
    let id = device_id(&device);
    if let Some(b) = &current {
        // Cùng một thiết bị (lặp theo vai trò của một lần đổi) và vẫn còn sống.
        // Ngắt và cắm lại nhanh giữ nguyên id nhưng làm đối tượng cũ mất hiệu lực,
        // khi đó lần đọc này sẽ thất bại và được gắn lại bên dưới.
        if !id.is_empty() && b.id == id && unsafe { b.volume.GetMasterVolumeLevelScalar() }.is_ok() {
            return current;
        }
    }

    // Thế hệ mới giúp bỏ qua các callback trễ từ thiết bị cũ.
    let generation = gate.next_generation();
    if let Some(b) = current {
        b.unbind();
    }
    match bind(&device, id, gate, generation) {
        Ok(b) => {
            match unsafe { (b.volume.GetMasterVolumeLevelScalar(), b.volume.GetMute()) } {
                (Ok(level), Ok(muted)) => gate.publish(generation, level, muted.as_bool()),
                (Err(e), _) | (_, Err(e)) => crate::pwarn!("audio: reading the volume failed ({e})"),
            }
            Some(b)
        }
        Err(e) => {
            crate::pwarn!("audio: binding the default output device failed ({e})");
            None
        }
    }
}

fn bind(device: &IMMDevice, id: String, gate: &Arc<Gate>, generation: u32) -> Result<Binding> {
    let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let callback: IAudioEndpointVolumeCallback = VolumeCallback {
        gate: Arc::clone(gate),
        generation,
    }
    .into();
    unsafe { volume.RegisterControlChangeNotify(&callback)? };
    Ok(Binding { id, volume, callback })
}

/// ID của thiết bị ("" nếu không đọc được).
fn device_id(device: &IMMDevice) -> String {
    match unsafe { device.GetId() } {
        Ok(p) if !p.is_null() => {
            // SAFETY: GetId trả về chuỗi kết thúc bằng NUL cấp phát bằng
            // CoTaskMemAlloc thuộc về ta và được giải phóng đúng một lần.
            let id = unsafe { p.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
            id
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_drops_repeats_and_stale_generations() {
        let mut g = GateState {
            generation: 1,
            last: None,
            fresh: false,
        };
        assert_eq!(g.accept(1, 0.5, false), Some((0.5, false)));
        // Báo cáo giống hệt ngay sau đó không lặp lại.
        assert_eq!(g.accept(1, 0.5, false), None);
        // Thay đổi trạng thái tắt tiếng thì có.
        assert_eq!(g.accept(1, 0.5, true), Some((0.5, true)));
        // Thế hệ cũ bị bỏ qua dù mang giá trị khác.
        assert_eq!(g.accept(0, 0.9, false), None);
        // Giá trị bất thường được giới hạn trong khoảng.
        assert_eq!(g.accept(1, 1.7, false), Some((1.0, false)));
        assert_eq!(g.accept(1, f32::NAN, false), Some((0.0, false)));
    }

    #[test]
    fn the_first_report_of_a_device_is_not_the_users() {
        let mut g = GateState {
            generation: 1,
            last: None,
            fresh: true,
        };
        // Giá trị đầu tiên sau khi gắn thiết bị (khởi động hoặc đổi thiết bị mặc định)
        // không phải do người dùng chỉnh: không bật HUD (D92).
        assert!(!g.accept_user(1, 0.5, false).unwrap().2);
        assert!(g.accept_user(1, 0.6, false).unwrap().2);
        // Báo cáo đầu tiên bị trùng sẽ bị bỏ qua nhưng vẫn tiêu thụ cờ fresh.
        g.fresh = true;
        assert_eq!(g.accept_user(1, 0.6, false), None);
        assert!(g.accept_user(1, 0.7, false).unwrap().2);
    }
}
