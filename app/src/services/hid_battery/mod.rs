//! Pin của các thiết bị HID (spec thiết bị, 5.1 và 5.3):
//! thread `notchneik-hidbat` ngủ chờ trên channel của nó và chạy một lượt
//! khi khởi động, khi thiết bị gắn vào hoặc rút ra, khi app yêu cầu (mở notch,
//! quay lại từ chế độ ngủ) và mỗi `POLL_EVERY_S` nếu có thiết bị cần hỏi thăm.
//! Chỉ gửi lên UI những gì thay đổi.

pub mod hid;
pub mod hidpp;
pub mod table;

use crate::events::{AppEvent, EventSink};
use notchneik_core::devices::schedule::next_round;
use notchneik_core::devices::{DeviceId, DeviceReading, Source};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_2,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
};
use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;

/// Một receiver xuất hiện nhiều collection cùng lúc: chờ cho ổn định.
const ARRIVAL_SETTLE: Duration = Duration::from_secs(1);
/// Lượt quét bổ sung sau khi thiết bị vừa gắn vào (phòng thiết bị thức dậy chậm).
const ARRIVAL_RETRY: Duration = Duration::from_secs(4);
/// Khi dừng, thời gian chờ thread (có thể đang thực hiện một truy vấn).
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

enum Msg {
    Refresh,
    Arrival,
    Stop,
}

pub struct HidBatteryService {
    tx: Sender<Msg>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    notify: Option<HCMNOTIFICATION>,
    gamepad_added: Option<windows::Foundation::EventRegistrationToken>,
    gamepad_removed: Option<windows::Foundation::EventRegistrationToken>,
    /// `Sender` được hàm callback thông báo của Windows sử dụng (được giải phóng sau khi
    /// hủy đăng ký).
    notify_ctx: *mut Sender<Msg>,
}

// SAFETY: `notify_ctx` chỉ được đọc bởi hàm thông báo và được giải phóng sau khi
// hủy đăng ký, thao tác hủy sẽ chờ các lời gọi đang chạy kết thúc.
unsafe impl Send for HidBatteryService {}

/// Thời gian chờ đến lượt chạy nền tiếp theo; `None` = không giới hạn thời gian.
fn plan_wait(now_s: f64, last_round_s: Option<f64>, any_polled: bool) -> Option<Duration> {
    next_round(last_round_s, now_s, any_polled).map(|t| Duration::from_secs_f64((t - now_s).max(0.0)))
}

unsafe extern "system" fn on_notify(
    _h: HCMNOTIFICATION,
    ctx: *const core::ffi::c_void,
    action: CM_NOTIFY_ACTION,
    _data: *const CM_NOTIFY_EVENT_DATA,
    _size: u32,
) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL {
        // SAFETY: `ctx` là `Sender` tồn tại cho đến khi hủy đăng ký.
        if let Some(tx) = unsafe { (ctx as *const Sender<Msg>).as_ref() } {
            let _ = tx.send(Msg::Arrival);
        }
    }
    0
}

impl HidBatteryService {
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notchneik-hidbat".into())
            .spawn(move || {
                super::background_thread();
                run(sink, rx);
                let _ = done_tx.send(());
            })
            .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("hid-battery thread: {e}")))?;
        let notify_ctx = Box::into_raw(Box::new(tx.clone()));
        let filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            Flags: 0,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            Reserved: 0,
            u: CM_NOTIFY_FILTER_0 {
                DeviceInterface: CM_NOTIFY_FILTER_0_2 {
                    ClassGuid: GUID_DEVINTERFACE_HID,
                },
            },
        };
        let mut h = HCMNOTIFICATION::default();
        // SAFETY: bộ lọc tồn tại trong suốt lời gọi; ngữ cảnh tồn tại đến `Drop`.
        let r = unsafe { CM_Register_Notification(&filter, Some(notify_ctx as *const _), Some(on_notify), &mut h) };
        let notify = if r == CR_SUCCESS {
            Some(h)
        } else {
            crate::pwarn!("hid-battery: no arrival notifications ({})", r.0);
            None
        };
        let gp_tx = tx.clone();
        let gamepad_added = windows::Gaming::Input::Gamepad::GamepadAdded(&windows::Foundation::EventHandler::<
            windows::Gaming::Input::Gamepad,
        >::new(move |_, _| {
            let _ = gp_tx.send(Msg::Arrival);
            Ok(())
        }))
        .ok();
        let gp_tx = tx.clone();
        let gamepad_removed = windows::Gaming::Input::Gamepad::GamepadRemoved(&windows::Foundation::EventHandler::<
            windows::Gaming::Input::Gamepad,
        >::new(move |_, _| {
            let _ = gp_tx.send(Msg::Arrival);
            Ok(())
        }))
        .ok();
        Ok(Self {
            tx,
            done,
            thread: Some(thread),
            notify,
            gamepad_added,
            gamepad_removed,
            notify_ctx,
        })
    }

    /// Yêu cầu chạy một lượt ngay.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }
}

impl Drop for HidBatteryService {
    fn drop(&mut self) {
        if let Some(tok) = self.gamepad_added.take() {
            let _ = windows::Gaming::Input::Gamepad::RemoveGamepadAdded(tok);
        }
        if let Some(tok) = self.gamepad_removed.take() {
            let _ = windows::Gaming::Input::Gamepad::RemoveGamepadRemoved(tok);
        }
        if let Some(h) = self.notify.take() {
            // SAFETY: đăng ký thuộc sở hữu của ta; chờ các thông báo đang chạy.
            let _ = unsafe { CM_Unregister_Notification(h) };
        }
        // SAFETY: không còn thông báo nào dùng nó nữa.
        drop(unsafe { Box::from_raw(self.notify_ctx) });
        let _ = self.tx.send(Msg::Stop);
        let Some(thread) = self.thread.take() else { return };
        match self.done.recv_timeout(STOP_TIMEOUT) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
            }
            Err(RecvTimeoutError::Timeout) => crate::pwarn!("hid-battery: worker did not stop in time; detaching it"),
        }
    }
}

fn run(sink: EventSink, rx: Receiver<Msg>) {
    let start = Instant::now();
    let secs = || start.elapsed().as_secs_f64();
    // `Windows.Gaming.Input` cần thread nằm trong MTA apartment.
    // SAFETY: thoát khỏi nó khi thread kết thúc.
    let com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let mut reader = table::Reader::default();
    let mut logitech = hidpp::Logitech::default();
    let mut sent: HashMap<(DeviceId, Source), DeviceReading> = HashMap::new();
    let mut last_round: Option<f64> = None;
    let mut any_polled = false;
    let mut arrival: Option<f64> = None;
    let mut arrival_retry: Option<f64> = None;
    let mut full_reset = false;
    let mut due = true; // lượt đầu tiên, khi khởi động
    loop {
        if due {
            due = false;
            let from_arrival = arrival.take().is_some();
            if full_reset {
                full_reset = false;
                reader.reset();
                logitech.reset();
            }
            let infos = hid::enumerate();
            let (mut readings, polled) = reader.round(&infos);
            let (logi, logi_polled) = logitech.round(&infos);
            readings.extend(logi);
            let pads = super::gamepad::read_all();
            any_polled = polled || logi_polled || !pads.is_empty();
            readings.extend(pads);
            let done_at = secs();
            last_round = Some(done_at);
            if from_arrival {
                arrival_retry = Some(done_at + ARRIVAL_RETRY.as_secs_f64());
            }
            for ev in changes(&mut sent, readings) {
                sink.send(ev);
            }
            crate::pinfo!("hid-battery: round, {} devices", sent.len());
        }
        let now = secs();
        let next_arrival = arrival.map(|t| t + ARRIVAL_SETTLE.as_secs_f64());
        let next_poll = plan_wait(now, last_round, any_polled).map(|d| now + d.as_secs_f64());
        let wait_until = [next_arrival, arrival_retry, next_poll]
            .into_iter()
            .flatten()
            .min_by(f64::total_cmp);
        let wait = wait_until.map(|t| Duration::from_secs_f64((t - now).max(0.0)));
        let msg = match wait {
            Some(d) => rx.recv_timeout(d),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match msg {
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Msg::Refresh) => {
                due = true;
                full_reset = true;
                arrival_retry = None;
            }
            Ok(Msg::Arrival) => arrival = Some(secs()),
            Err(RecvTimeoutError::Timeout) => {
                if arrival.is_none() && arrival_retry.is_some_and(|t| secs() + 1e-6 >= t) {
                    arrival_retry = None;
                }
                due = true;
            }
        }
    }
    if com.is_ok() {
        // SAFETY: đã vào ở trên, trong chính thread này.
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

/// Những gì cần gửi: các thay đổi và `DeviceGone` cho thiết bị không còn nữa,
/// theo từng thiết bị và nguồn. Thiết bị không phản hồi chỉ được gửi ra
/// (trạng thái ngủ) nếu trước đó từng phản hồi.
fn changes(sent: &mut HashMap<(DeviceId, Source), DeviceReading>, readings: Vec<DeviceReading>) -> Vec<AppEvent> {
    let mut out = Vec::new();
    let mut seen = Vec::with_capacity(readings.len());
    for r in readings {
        let key = (r.id.clone(), r.source);
        seen.push(key.clone());
        if r.battery.is_none() && !sent.contains_key(&key) {
            continue;
        }
        if sent.get(&key) != Some(&r) {
            sent.insert(key, r.clone());
            out.push(AppEvent::Device(r));
        }
    }
    sent.retain(|key, _| {
        let keep = seen.contains(key);
        if !keep {
            out.push(AppEvent::DeviceGone {
                id: key.0.clone(),
                source: key.1,
            });
        }
        keep
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use notchneik_core::devices::{Battery, DeviceKind, Source};

    fn r(source: Source, pct: Option<u8>) -> DeviceReading {
        DeviceReading {
            id: DeviceId("ctr:x".into()),
            source,
            name: "X".into(),
            kind: DeviceKind::Headset,
            battery: pct.map(|percent| Battery { percent, charging: None }),
            asleep: pct.is_none(),
        }
    }

    fn kinds(evs: &[AppEvent]) -> Vec<String> {
        evs.iter()
            .map(|e| match e {
                AppEvent::Device(r) => format!("device {:?}", r.source),
                AppEvent::DeviceGone { source, .. } => format!("gone {source:?}"),
                _ => "other".into(),
            })
            .collect()
    }

    #[test]
    fn two_sources_of_one_device_are_kept_apart() {
        let mut sent = HashMap::new();
        let first = changes(&mut sent, vec![r(Source::Vendor, Some(70)), r(Source::HidStandard, Some(71))]);
        assert_eq!(kinds(&first), ["device Vendor", "device HidStandard"]);
        let again = changes(&mut sent, vec![r(Source::Vendor, Some(70)), r(Source::HidStandard, Some(71))]);
        assert!(again.is_empty(), "{:?}", kinds(&again));
        let mut gone = kinds(&changes(&mut sent, vec![]));
        gone.sort();
        assert_eq!(gone, ["gone HidStandard", "gone Vendor"]);
    }

    #[test]
    fn never_answered_is_not_sent() {
        let mut sent = HashMap::new();
        assert!(changes(&mut sent, vec![r(Source::Vendor, None)]).is_empty());
    }

    #[test]
    fn waits_until_next_round() {
        assert_eq!(plan_wait(20.0, Some(10.0), true), Some(Duration::from_secs(290)));
        assert_eq!(plan_wait(20.0, None, true), Some(Duration::ZERO));
        assert_eq!(plan_wait(20.0, Some(10.0), false), None);
    }
}
