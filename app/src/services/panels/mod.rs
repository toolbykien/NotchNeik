//! Dịch vụ nền cho Bảng điều khiển nhanh (Quick Control Panels).
//!
//! Luồng `notchneik-panel` chỉ tồn tại trong lúc một Panel đang mở và tự kết thúc
//! ngay khi đóng Panel, đảm bảo tiêu tốn **0% CPU & 0 luồng** khi người dùng đóng Notch.

pub mod bt;
pub mod net;
pub mod sound;
pub mod toggles;

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use notchneik_core::panels::{coalesce_actions, PanelAction, PanelKind, PanelSnapshot};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::events::{AppEvent, EventSink};

pub(super) enum Msg {
    Act(PanelAction),
    Look,
    Quit,
}

/// Luồng điều phối Panel đang mở; khi bị drop sẽ tự gửi `Msg::Quit`.
pub struct PanelService {
    tx: Sender<Msg>,
    asked: u32,
}

impl PanelService {
    pub fn start(kind: PanelKind, sink: EventSink) -> Option<Self> {
        let every = match kind {
            PanelKind::Sound => Duration::from_millis(1200),
            PanelKind::Network => Duration::from_millis(2400),
        };
        let (tx, rx) = mpsc::channel();
        let bell = tx.clone();
        let work = move || {
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            {
                let mut source = Source::open(kind, bell);
                let mut last: Option<PanelSnapshot> = None;
                let mut done = 0u32;
                let mut fresh = true;
                let mut first_read = true;
                loop {
                    if let Some(snap) = source.read().filter(|s| fresh || last.as_ref() != Some(s)) {
                        last = Some(snap.clone());
                        sink.send(AppEvent::Panel { snapshot: snap, done });
                    }
                    fresh = false;
                    let wait = if std::mem::take(&mut first_read) && kind == PanelKind::Network {
                        Duration::from_millis(5)
                    } else {
                        source.soon().unwrap_or(every)
                    };
                    let first = match rx.recv_timeout(wait) {
                        Ok(Msg::Act(a)) => Some(a),
                        Ok(Msg::Look) => {
                            fresh = true;
                            None
                        }
                        Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => continue,
                    };
                    let mut all = Vec::from_iter(first);
                    let mut quit = false;
                    while let Ok(m) = rx.try_recv() {
                        match m {
                            Msg::Act(a) => all.push(a),
                            Msg::Look => fresh = true,
                            Msg::Quit => quit = true,
                        }
                    }
                    done += all.len() as u32;
                    if !all.is_empty() {
                        fresh = true;
                    }
                    for act in coalesce_actions(all) {
                        source.act(&act);
                    }
                    if quit {
                        break;
                    }
                }
            }
            if com {
                unsafe { CoUninitialize() };
            }
        };
        match std::thread::Builder::new().name("notchneik-panel".into()).spawn(work) {
            Ok(_) => Some(Self { tx, asked: 0 }),
            Err(e) => {
                crate::pwarn!("panel: failed to spawn worker ({e})");
                None
            }
        }
    }

    pub fn ask(&mut self, act: PanelAction) {
        if self.tx.send(Msg::Act(act)).is_ok() {
            self.asked += 1;
        }
    }

    pub fn is_current(&self, done: u32) -> bool {
        done >= self.asked
    }
}

impl Drop for PanelService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
    }
}

enum Source {
    Sound(sound::SoundMixer),
    Network(net::NetController),
}

impl Source {
    fn open(kind: PanelKind, bell: Sender<Msg>) -> Self {
        match kind {
            PanelKind::Sound => Source::Sound(sound::SoundMixer::default()),
            PanelKind::Network => Source::Network(net::NetController::open(bell)),
        }
    }

    fn soon(&self) -> Option<Duration> {
        match self {
            Source::Network(n) => n.soon(),
            Source::Sound(_) => None,
        }
    }

    fn read(&mut self) -> Option<PanelSnapshot> {
        match self {
            Source::Sound(m) => m.read().map(PanelSnapshot::Sound),
            Source::Network(n) => Some(PanelSnapshot::Network(n.read())),
        }
    }

    fn act(&mut self, act: &PanelAction) {
        let res: Result<(), String> = match (self, act) {
            (Source::Sound(_), PanelAction::SetOutput(id) | PanelAction::SetInput(id)) => {
                sound::make_default(id).map_err(|e| e.to_string())
            }
            (Source::Sound(_), PanelAction::SetMicLevel(l)) => sound::set_mic_level(*l).map_err(|e| e.to_string()),
            (Source::Sound(_), PanelAction::SetMicMute(m)) => sound::set_mic_mute(*m).map_err(|e| e.to_string()),
            (Source::Sound(m), PanelAction::SetAppVolume(app, l)) => {
                m.set_app_volume(app, *l);
                Ok(())
            }
            (Source::Sound(m), PanelAction::SetAppMute(app, on)) => {
                m.set_app_mute(app, *on);
                Ok(())
            }
            (Source::Network(_), PanelAction::SetWifi(on)) => net::switch_radio(true, *on),
            (Source::Network(_), PanelAction::SetBluetooth(on)) => net::switch_radio(false, *on),
            (Source::Network(_), PanelAction::SetAirplane(on)) => net::set_airplane(*on),
            (Source::Network(_), PanelAction::SetDarkMode(on)) => toggles::set_dark_mode(*on),
            (Source::Network(_), PanelAction::SetNightLight(on)) => toggles::set_night_light(*on),
            (Source::Network(_), PanelAction::SetPowerMode(mode)) => toggles::set_power_mode(*mode),
            (Source::Network(n), PanelAction::ScanWifi) => {
                n.scan();
                Ok(())
            }
            (Source::Network(n), PanelAction::JoinWifi(ssid)) => n.join(ssid),
            (Source::Network(n), PanelAction::JoinWifiWith { ssid, secret }) => {
                n.join_with(ssid, secret);
                Ok(())
            }
            (Source::Network(n), PanelAction::LeaveWifi) => n.leave(),
            (Source::Network(_), PanelAction::LinkBtAudio { address, on }) => bt::link(address, *on),
            _ => Ok(()),
        };
        if let Err(e) = res {
            crate::pwarn!("panel: action rejected ({e})");
        }
    }
}

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
