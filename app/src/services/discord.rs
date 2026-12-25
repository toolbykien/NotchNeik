//! Dịch vụ theo dõi trạng thái & điều khiển nhanh giọng nói Discord qua WASAPI
//! (không cần cấu hình OAuth2 / RPC).

use crate::events::{AppEvent, EventSink};
use crate::state::DiscordVoiceState;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{Interface, Result, PWSTR};
use windows::Win32::Foundation::{CloseHandle, E_FAIL};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

const POLL_EVERY: Duration = Duration::from_millis(800);
const SPEAKING_PEAK_THRESHOLD: f32 = 0.02;

enum Msg {
    ToggleMute,
    ToggleDeafen,
    Shutdown,
}

pub struct DiscordService {
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

impl DiscordService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notchneik-discord".into())
            .spawn(move || worker(sink, rx))
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("discord thread: {e}")))?;
        Ok(Self { tx, thread: Some(thread) })
    }

    pub fn toggle_mute(&self) {
        let _ = self.tx.send(Msg::ToggleMute);
    }

    pub fn toggle_deafen(&self) {
        let _ = self.tx.send(Msg::ToggleDeafen);
    }
}

impl Drop for DiscordService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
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

fn worker(sink: EventSink, rx: Receiver<Msg>) {
    super::background_thread();
    let _com = ComMta::enter();
    let Ok(enumerator) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }) else {
        crate::pwarn!("discord: MMDeviceEnumerator unavailable");
        return;
    };

    let mut last_sent: Option<DiscordVoiceState> = None;
    loop {
        let state = poll_state(&enumerator);
        if last_sent != Some(state) {
            last_sent = Some(state);
            sink.send(AppEvent::DiscordVoice(state));
        }

        match rx.recv_timeout(POLL_EVERY) {
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Msg::ToggleMute) => {
                toggle_mic_mute(&enumerator);
                let updated = poll_state(&enumerator);
                if last_sent != Some(updated) {
                    last_sent = Some(updated);
                    sink.send(AppEvent::DiscordVoice(updated));
                }
            }
            Ok(Msg::ToggleDeafen) => {
                let target_deaf = !last_sent.unwrap_or_default().deafened;
                set_deafen(&enumerator, target_deaf);
                let updated = poll_state(&enumerator);
                if last_sent != Some(updated) {
                    last_sent = Some(updated);
                    sink.send(AppEvent::DiscordVoice(updated));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn default_capture(enumerator: &IMMDeviceEnumerator) -> Option<IMMDevice> {
    unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications) }
        .or_else(|_| unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) })
        .ok()
}

fn default_render(enumerator: &IMMDeviceEnumerator) -> Option<IMMDevice> {
    unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .or_else(|_| unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eCommunications) })
        .ok()
}

fn is_discord_pid(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) };
    unsafe {
        let _ = CloseHandle(h);
    }
    if ok.is_err() || len == 0 {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
    let file = path.rsplit('\\').next().unwrap_or(&path);
    matches!(file, "discord.exe" | "discordptb.exe" | "discordcanary.exe")
}

fn poll_state(enumerator: &IMMDeviceEnumerator) -> DiscordVoiceState {
    let mut st = DiscordVoiceState::default();

    if let Some(cap) = default_capture(enumerator) {
        if let Ok(vol) = unsafe { cap.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) } {
            st.muted = unsafe { vol.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
        }
        if let Ok(mgr) = unsafe { cap.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) } {
            if let Ok(sessions) = unsafe { mgr.GetSessionEnumerator() } {
                let count = unsafe { sessions.GetCount() }.unwrap_or(0);
                for i in 0..count {
                    let Ok(ctrl) = (unsafe { sessions.GetSession(i) }) else {
                        continue;
                    };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
                    if !is_discord_pid(pid) {
                        continue;
                    }
                    st.running = true;
                    if unsafe { ctrl.GetState() }.ok() == Some(AudioSessionStateActive) {
                        st.in_voice = true;
                        if let Ok(meter) = ctrl.cast::<IAudioMeterInformation>() {
                            let peak = unsafe { meter.GetPeakValue() }.unwrap_or(0.0);
                            if !st.muted && peak > SPEAKING_PEAK_THRESHOLD {
                                st.speaking = true;
                            }
                        }
                    }
                }
            }
        }
        if st.in_voice && !st.muted && !st.speaking {
            if let Ok(meter) = unsafe { cap.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) } {
                let peak = unsafe { meter.GetPeakValue() }.unwrap_or(0.0);
                if peak > SPEAKING_PEAK_THRESHOLD {
                    st.speaking = true;
                }
            }
        }
    }

    if let Some(ren) = default_render(enumerator) {
        if let Ok(mgr) = unsafe { ren.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) } {
            if let Ok(sessions) = unsafe { mgr.GetSessionEnumerator() } {
                let count = unsafe { sessions.GetCount() }.unwrap_or(0);
                for i in 0..count {
                    let Ok(ctrl) = (unsafe { sessions.GetSession(i) }) else {
                        continue;
                    };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
                    if !is_discord_pid(pid) {
                        continue;
                    }
                    st.running = true;
                    if let Ok(svol) = ctrl.cast::<ISimpleAudioVolume>() {
                        if unsafe { svol.GetMute() }.map(|b| b.as_bool()).unwrap_or(false) {
                            st.deafened = true;
                        }
                    }
                }
            }
        }
    }

    st
}

fn toggle_mic_mute(enumerator: &IMMDeviceEnumerator) {
    let Some(cap) = default_capture(enumerator) else { return };
    if let Ok(vol) = unsafe { cap.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) } {
        let cur = unsafe { vol.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
        let _ = unsafe { vol.SetMute(!cur, std::ptr::null()) };
    }
}

fn set_deafen(enumerator: &IMMDeviceEnumerator, deaf: bool) {
    if let Some(ren) = default_render(enumerator) {
        if let Ok(mgr) = unsafe { ren.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) } {
            if let Ok(sessions) = unsafe { mgr.GetSessionEnumerator() } {
                let count = unsafe { sessions.GetCount() }.unwrap_or(0);
                for i in 0..count {
                    let Ok(ctrl) = (unsafe { sessions.GetSession(i) }) else {
                        continue;
                    };
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
                    if is_discord_pid(pid) {
                        if let Ok(svol) = ctrl.cast::<ISimpleAudioVolume>() {
                            let _ = unsafe { svol.SetMute(deaf, std::ptr::null()) };
                        }
                    }
                }
            }
        }
    }
    if let Some(cap) = default_capture(enumerator) {
        if let Ok(vol) = unsafe { cap.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) } {
            let _ = unsafe { vol.SetMute(deaf, std::ptr::null()) };
        }
    }
}
