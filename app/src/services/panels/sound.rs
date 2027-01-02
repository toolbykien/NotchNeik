//! Đọc và điều khiển thiết bị phát/thu âm thanh mặc định, mức âm lượng & tắt tiếng
//! micro, cùng bộ trộn âm lượng từng ứng dụng (Per-app Volume Mixer).
//!
//! Chuyển thiết bị mặc định dùng giao diện COM `IPolicyConfig` (chính giao diện mà
//! bảng điều khiển âm thanh của Windows sử dụng).

use std::collections::HashMap;
use std::ffi::c_void;

use notchneik_core::panels::{mixer, AppSession, AudioEndpoint, AudioGear, MicInfo, SoundSnapshot};
use windows::core::{Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateExpired, EDataFlow, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PropVariantToUInt32};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

use super::wide;
use policy::IPolicyConfig;

mod policy {
    #![allow(non_snake_case)]

    use std::ffi::c_void;
    use windows::core::{interface, HRESULT};
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: windows::core::IUnknown {
        fn GetMixFormat(&self, id: *const u16, format: *mut *mut c_void) -> HRESULT;
        fn GetDeviceFormat(&self, id: *const u16, default: i32, format: *mut *mut c_void) -> HRESULT;
        fn ResetDeviceFormat(&self, id: *const u16) -> HRESULT;
        fn SetDeviceFormat(&self, id: *const u16, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
        fn GetProcessingPeriod(&self, id: *const u16, default: i32, usual: *mut i64, least: *mut i64) -> HRESULT;
        fn SetProcessingPeriod(&self, id: *const u16, period: *mut i64) -> HRESULT;
        fn GetShareMode(&self, id: *const u16, mode: *mut c_void) -> HRESULT;
        fn SetShareMode(&self, id: *const u16, mode: *mut c_void) -> HRESULT;
        fn GetPropertyValue(&self, id: *const u16, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
        fn SetPropertyValue(&self, id: *const u16, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
        pub fn SetDefaultEndpoint(&self, id: *const u16, role: i32) -> HRESULT;
    }
}

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

const FORM_FACTOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 0,
};

pub fn make_default(id: &str) -> windows::core::Result<()> {
    let id = wide(id);
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        for role in [eMultimedia, eConsole] {
            policy.SetDefaultEndpoint(id.as_ptr(), role.0).ok()?;
        }
    }
    Ok(())
}

pub fn set_mic_level(level: f32) -> windows::core::Result<()> {
    let all = enumerator()?;
    unsafe {
        let v: IAudioEndpointVolume = all.GetDefaultAudioEndpoint(eCapture, eConsole)?.Activate(CLSCTX_ALL, None)?;
        v.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null())?;
        if level > 0.0 {
            let _ = v.SetMute(false, std::ptr::null());
        }
    }
    Ok(())
}

pub fn set_mic_mute(muted: bool) -> windows::core::Result<()> {
    let all = enumerator()?;
    let mut any = false;
    for role in [eConsole, eCommunications] {
        let Ok(dev) = (unsafe { all.GetDefaultAudioEndpoint(eCapture, role) }) else {
            continue;
        };
        if let Ok(v) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) } {
            if unsafe { v.SetMute(muted, std::ptr::null()) }.is_ok() {
                any = true;
            }
        }
    }
    if any {
        Ok(())
    } else {
        Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "no capture endpoint"))
    }
}

fn read_mic(all: &IMMDeviceEnumerator) -> Option<MicInfo> {
    unsafe {
        let v: IAudioEndpointVolume = all
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .ok()?
            .Activate(CLSCTX_ALL, None)
            .ok()?;
        let level = v.GetMasterVolumeLevelScalar().ok()?;
        let mut muted_all = true;
        let mut seen = false;
        for role in [eConsole, eCommunications] {
            if let Ok(d) = all.GetDefaultAudioEndpoint(eCapture, role) {
                if let Ok(ev) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if let Ok(m) = ev.GetMute() {
                        seen = true;
                        muted_all &= m.as_bool();
                    }
                }
            }
        }
        Some(MicInfo {
            level,
            muted: seen && muted_all,
        })
    }
}

fn choices(all: &IMMDeviceEnumerator, flow: EDataFlow) -> Vec<AudioEndpoint> {
    let current = unsafe { all.GetDefaultAudioEndpoint(flow, eConsole) }
        .map(|d| id_of(&d))
        .unwrap_or_default();
    devices(all, flow)
        .iter()
        .map(|d| {
            let id = id_of(d);
            AudioEndpoint {
                name: name_of(d).unwrap_or_default(),
                current: !id.is_empty() && id == current,
                gear: if flow == eCapture { AudioGear::Mic } else { gear_of(d) },
                id,
            }
        })
        .filter(|o| !o.id.is_empty() && !o.name.is_empty())
        .collect()
}

/// Bộ đọc và điều khiển âm lượng từng ứng dụng, lưu đệm tên ứng dụng theo PID.
#[derive(Default)]
pub struct SoundMixer {
    names: HashMap<u32, (String, String)>,
}

impl SoundMixer {
    pub fn read(&mut self) -> Option<SoundSnapshot> {
        let all = enumerator().ok()?;
        let apps = devices(&all, eRender)
            .iter()
            .flat_map(sessions)
            .filter_map(|(pid, volume)| {
                let (name, path) = self.name(pid)?;
                Some(AppSession {
                    name,
                    path,
                    level: unsafe { volume.GetMasterVolume() }.ok()?,
                    muted: unsafe { volume.GetMute() }.is_ok_and(|m| m.as_bool()),
                })
            })
            .collect();
        Some(SoundSnapshot {
            outputs: choices(&all, eRender),
            inputs: choices(&all, eCapture),
            mic: read_mic(&all),
            apps: mixer(apps),
        })
    }

    pub fn set_app_volume(&mut self, app: &str, level: f32) {
        self.each(app, |volume| unsafe {
            let _ = volume.SetMasterVolume(level.clamp(0.0, 1.0), std::ptr::null());
            if level > 0.0 {
                let _ = volume.SetMute(false, std::ptr::null());
            }
        });
    }

    pub fn set_app_mute(&mut self, app: &str, muted: bool) {
        self.each(app, |volume| unsafe {
            let _ = volume.SetMute(muted, std::ptr::null());
        });
    }

    fn each(&mut self, app: &str, f: impl Fn(&ISimpleAudioVolume)) {
        let Ok(all) = enumerator() else { return };
        for (pid, volume) in devices(&all, eRender).iter().flat_map(sessions) {
            if self.name(pid).is_some_and(|n| n.0 == app) {
                f(&volume);
            }
        }
    }

    fn name(&mut self, pid: u32) -> Option<(String, String)> {
        if let Some(n) = self.names.get(&pid) {
            return Some(n.clone());
        }
        let name = program(pid)?;
        self.names.insert(pid, name.clone());
        Some(name)
    }
}

pub(super) fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn devices(all: &IMMDeviceEnumerator, flow: EDataFlow) -> Vec<IMMDevice> {
    unsafe {
        let Ok(list) = all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
            return Vec::new();
        };
        (0..list.GetCount().unwrap_or(0)).filter_map(|i| list.Item(i).ok()).collect()
    }
}

pub(super) fn owned(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

pub(super) fn id_of(d: &IMMDevice) -> String {
    unsafe { d.GetId() }.map(owned).unwrap_or_default()
}

fn name_of(d: &IMMDevice) -> Option<String> {
    unsafe {
        let store = d.OpenPropertyStore(STGM_READ).ok()?;
        let v = store.GetValue(&FRIENDLY_NAME).ok()?;
        PropVariantToStringAlloc(&v).ok().map(owned)
    }
}

fn gear_of(d: &IMMDevice) -> AudioGear {
    let form = unsafe {
        d.OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(&FORM_FACTOR))
            .and_then(|v| PropVariantToUInt32(&v))
    };
    match form {
        Ok(3 | 5 | 6) => AudioGear::Headphones,
        Ok(9) => AudioGear::Screen,
        _ => AudioGear::Speaker,
    }
}

fn sessions(d: &IMMDevice) -> Vec<(u32, ISimpleAudioVolume)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(list) = d
            .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
            .and_then(|m| m.GetSessionEnumerator())
        else {
            return out;
        };
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(s) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else {
                continue;
            };
            if s.GetState() == Ok(AudioSessionStateExpired) || s.IsSystemSoundsSession() == S_OK {
                continue;
            }
            if let (Ok(pid), Ok(volume)) = (s.GetProcessId(), s.cast::<ISimpleAudioVolume>()) {
                if pid != 0 {
                    out.push((pid, volume));
                }
            }
        }
    }
    out
}

pub fn program_path(pid: u32) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(p);
        read.ok()?;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn program(pid: u32) -> Option<(String, String)> {
    let path = program_path(pid)?;
    let stem = std::path::Path::new(&path).file_stem()?.to_string_lossy().into_owned();
    Some((described(&path).unwrap_or(stem), path))
}

pub fn described(path: &str) -> Option<String> {
    let path = wide(path);
    let file = PCWSTR(path.as_ptr());
    unsafe {
        let size = GetFileVersionInfoSizeW(file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u16; (size as usize).div_ceil(2)];
        GetFileVersionInfoW(file, 0, size, data.as_mut_ptr().cast()).ok()?;
        let value = |name: &str| -> Option<(*const u16, usize)> {
            let (name, mut p, mut len) = (wide(name), std::ptr::null_mut::<c_void>(), 0u32);
            let found = VerQueryValueW(data.as_ptr().cast(), PCWSTR(name.as_ptr()), &mut p, &mut len).as_bool();
            (found && !p.is_null() && len > 0).then_some((p as *const u16, len as usize))
        };
        let (t, bytes) = value(r"\VarFileInfo\Translation")?;
        if bytes < 4 {
            return None;
        }
        let (lang, page) = (*t, *t.add(1));
        let (p, len) = value(&format!(r"\StringFileInfo\{lang:04x}{page:04x}\FileDescription"))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        let text = text.trim_matches('\0').trim().to_string();
        (!text.is_empty() && text.chars().count() <= 60).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_executable_file_description() {
        let win = std::env::var("SystemRoot").unwrap();
        assert!(described(&format!(r"{win}\explorer.exe")).is_some_and(|n| !n.contains('\0')));
        assert_eq!(described(r"C:\no_such_file_notchneik.exe"), None);
        assert!(program(std::process::id()).is_some());
    }
}
