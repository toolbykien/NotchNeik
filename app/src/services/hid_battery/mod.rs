//! Pin và sự hiện diện của các thiết bị HID / 2.4 GHz / có dây:
//! luồng `notchneik-hidbat` ngủ chờ trên channel và chạy một lượt khi khởi động,
//! khi thiết bị gắn vào/rút ra, khi thiết bị tự thức dậy, khi app yêu cầu (mở notch,
//! quay lại từ chế độ ngủ) và định kỳ mỗi `POLL_EVERY_S`.
//!
//! Các bộ đọc chạy tuần tự để không tranh chấp cùng một interface HID:
//! 1. Logitech HID++ đa khe (`hidpp`)
//! 2. Bộ đọc 2.4 GHz / có dây BatTray (`wireless`)
//! 3. Bảng HID nội bộ & HID Battery chuẩn (`table`)
//! 4. Tay cầm `Windows.Gaming.Input` (`gamepad`)
//! 5. Thiết bị ngoại vi không có cảm biến pin (`plain`)

pub mod hid;
pub mod hidpp;
mod plain;
pub mod table;
mod wireless;

use crate::events::{AppEvent, EventSink};
use notchneik_core::devices::schedule::{look_again, next_round, wake_round, SETTLE_S};
use notchneik_core::devices::{DeviceId, DeviceReading, Source};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_2,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
};
use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;

/// Thời gian chờ bổ sung sau khi thiết bị vừa gắn vào (phòng thiết bị thức dậy chậm).
const ARRIVAL_RETRY: Duration = Duration::from_secs(4);
/// Khi dừng, thời gian chờ thread hoàn tất truy vấn đang chạy.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

enum Msg {
    Refresh,
    Arrival,
    Wake,
    Stop,
}

pub struct HidBatteryService {
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    notify: Option<HCMNOTIFICATION>,
    gamepad_added: Option<windows::Foundation::EventRegistrationToken>,
    gamepad_removed: Option<windows::Foundation::EventRegistrationToken>,
    notify_ctx: *mut Sender<Msg>,
}

// SAFETY: `notify_ctx` chỉ được đọc bởi hàm callback Windows và giải phóng sau khi
// `CM_Unregister_Notification` chờ mọi callback đang chạy kết thúc.
unsafe impl Send for HidBatteryService {}

fn plan_wait(now_s: f64, last_round_s: Option<f64>, any_polled: bool, wake_s: Option<f64>) -> Option<Duration> {
    let at = next_round(last_round_s, now_s, any_polled)
        .into_iter()
        .chain(wake_s)
        .reduce(f64::min)?;
    Some(Duration::from_secs_f64((at - now_s).max(0.0)))
}

unsafe extern "system" fn on_notify(
    _h: HCMNOTIFICATION,
    ctx: *const core::ffi::c_void,
    action: CM_NOTIFY_ACTION,
    _data: *const CM_NOTIFY_EVENT_DATA,
    _size: u32,
) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL {
        // SAFETY: `ctx` sống cho tới khi hủy đăng ký.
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
        let stop = Arc::new(AtomicBool::new(false));
        let (wake_tx, stopped) = (tx.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("notchneik-hidbat".into())
            .spawn(move || {
                super::background_thread();
                run(sink, rx, wake_tx, stopped);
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
        // SAFETY: bộ lọc hợp lệ trong lời gọi; ngữ cảnh sống tới `Drop`.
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
            stop,
            done,
            thread: Some(thread),
            notify,
            gamepad_added,
            gamepad_removed,
            notify_ctx,
        })
    }

    /// Yêu cầu chạy một lượt quét ngay.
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
            // SAFETY: đăng ký thuộc sở hữu của ta; chờ các callback đang chạy.
            let _ = unsafe { CM_Unregister_Notification(h) };
        }
        // SAFETY: không còn callback nào dùng nữa.
        drop(unsafe { Box::from_raw(self.notify_ctx) });
        self.stop.store(true, Ordering::Relaxed);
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

fn run(sink: EventSink, rx: Receiver<Msg>, tx: Sender<Msg>, stop: Arc<AtomicBool>) {
    let start = Instant::now();
    let secs = || start.elapsed().as_secs_f64();
    // SAFETY: thoát MTA apartment khi thread kết thúc.
    let com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let mut reader = table::Reader::default();
    let mut logitech = hidpp::Logitech::default();
    let mut wireless = wireless::Wireless::new(stop.clone(), move || {
        let _ = tx.send(Msg::Wake);
    });
    let mut sent: HashMap<(DeviceId, Source), DeviceReading> = HashMap::new();
    let mut answered: HashSet<String> = HashSet::new();
    let mut last_round: Option<f64> = None;
    let mut any_polled = false;
    let mut arrival: Option<f64> = None;
    let mut arrival_retry: Option<f64> = None;
    let mut wake: Option<f64> = None;
    let mut full_reset = false;
    let mut due = true;
    let mut changed = secs();
    let mut look: Option<f64> = None;
    loop {
        if due {
            due = false;
            let from_arrival = arrival.take().is_some();
            wake = None;
            if full_reset {
                full_reset = false;
                reader.reset();
                logitech.reset();
            }
            let mut infos = hid::enumerate();
            let (mut readings, logi_polled) = logitech.round(&infos);
            let found = wireless.round(&readings);
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let everyone = infos.clone();
            infos.retain(|i| !found.covers(i));
            let (rest, polled) = reader.round(&infos);
            let pads = super::gamepad::read_all(&found.pad_makers);
            any_polled = polled || logi_polled || !found.readings.is_empty() || pads.iter().any(|p| p.battery.is_some());
            readings.extend(found.readings);
            readings.extend(rest);
            answered.extend(readings.iter().filter_map(|r| r.id.guid()).map(Into::into));
            readings.extend(pads);
            readings.extend(plain::round(&everyone, &answered));
            let done_at = secs();
            last_round = Some(done_at);
            if from_arrival {
                arrival_retry = Some(done_at + ARRIVAL_RETRY.as_secs_f64());
            }
            look = wireless.all_here().map(|here| secs() + look_again(here, secs() - changed));
            for ev in changes(&mut sent, readings) {
                sink.send(ev);
            }
            crate::pinfo!("hid-battery: round, {} devices", sent.len());
        }
        let now = secs();
        let next_arrival = arrival.map(|t| t + SETTLE_S);
        let next_poll = plan_wait(now, last_round, any_polled, wake).map(|d| now + d.as_secs_f64());
        let base_until = [next_arrival, arrival_retry, next_poll]
            .into_iter()
            .flatten()
            .min_by(f64::total_cmp);
        let looking = look.is_some_and(|l| base_until.is_none_or(|b| l < b));
        let wait_until = if looking { look } else { base_until };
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
            Ok(Msg::Arrival) => {
                changed = secs();
                arrival = Some(changed);
            }
            Ok(Msg::Wake) => wake = wake.or_else(|| Some(wake_round(last_round, secs()))),
            Err(RecvTimeoutError::Timeout) if looking => {
                due = wireless.changed();
                if due {
                    changed = secs();
                }
                look = wireless.all_here().map(|here| secs() + look_again(here, secs() - changed));
            }
            Err(RecvTimeoutError::Timeout) => {
                if arrival.is_none() && arrival_retry.is_some_and(|t| secs() + 1e-6 >= t) {
                    arrival_retry = None;
                }
                due = true;
            }
        }
    }
    if com.is_ok() {
        // SAFETY: khởi tạo ở đầu hàm này trên cùng luồng.
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

/// Phát sự kiện `Device` khi có thay đổi và `DeviceGone` khi rút ra. Thiết bị không phản hồi
/// chỉ được gửi ở trạng thái ngủ nếu trước đó từng phản hồi, ngoại trừ `Source::Present`.
fn changes(sent: &mut HashMap<(DeviceId, Source), DeviceReading>, readings: Vec<DeviceReading>) -> Vec<AppEvent> {
    let mut out = Vec::new();
    let mut seen = Vec::with_capacity(readings.len());
    for r in readings {
        let key = (r.id.clone(), r.source);
        seen.push(key.clone());
        if r.battery.is_none() && r.source != Source::Present && !sent.contains_key(&key) {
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
            parts: Default::default(),
            asleep: pct.is_none() && source != Source::Present,
            link: Default::default(),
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
    fn never_answered_is_not_sent_except_present() {
        let mut sent = HashMap::new();
        assert!(changes(&mut sent, vec![r(Source::Vendor, None)]).is_empty());
        assert_eq!(kinds(&changes(&mut sent, vec![r(Source::Present, None)])), ["device Present"]);
    }

    #[test]
    fn waits_until_next_round() {
        assert_eq!(plan_wait(20.0, Some(10.0), true, None), Some(Duration::from_secs(290)));
        assert_eq!(plan_wait(20.0, None, true, None), Some(Duration::ZERO));
        assert_eq!(plan_wait(20.0, Some(10.0), false, None), None);
        assert_eq!(plan_wait(20.0, Some(10.0), true, Some(70.0)), Some(Duration::from_secs(50)));
        assert_eq!(plan_wait(20.0, Some(10.0), false, Some(70.0)), Some(Duration::from_secs(50)));
    }
}
