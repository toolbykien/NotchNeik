//! Trạng thái pin và sạc (`GetSystemPowerStatus`) cùng thông báo thay đổi.

use crate::state::PowerState;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Power::{GetSystemPowerStatus, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;

pub fn query() -> PowerState {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return PowerState::default();
    }
    from_status(s.BatteryFlag, s.BatteryLifePercent, s.ACLineStatus)
}

/// `BatteryFlag`: 128 = không có pin, 255 = không rõ, bit 8 = đang sạc.
/// `ACLineStatus`: 1 = đang cắm sạc (0 = không cắm, 255 = không rõ).
pub fn from_status(flag: u8, percent: u8, ac_line: u8) -> PowerState {
    let has_battery = flag != 128 && flag != 255 && percent <= 100;
    PowerState {
        has_battery,
        percent: has_battery.then_some(percent),
        charging: has_battery && (flag & 8) != 0,
        ac_online: ac_line == 1,
    }
}

/// Yêu cầu Windows gửi `WM_POWERBROADCAST` tới `hwnd` khi nguồn điện hoặc
/// phần trăm pin thay đổi.
pub fn register(hwnd: HWND) {
    unsafe {
        for guid in [&GUID_ACDC_POWER_SOURCE, &GUID_BATTERY_PERCENTAGE_REMAINING] {
            if let Err(e) = RegisterPowerSettingNotification(HANDLE(hwnd.0), guid, DEVICE_NOTIFY_WINDOW_HANDLE) {
                crate::pwarn!("RegisterPowerSettingNotification failed: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_line_is_the_charger_not_the_charge_bit() {
        // Đã cắm sạc và pin đầy: Windows tắt bit "đang sạc" (hoặc bật/tắt
        // theo giới hạn sạc 80 %), nhưng bộ sạc vẫn đang được cắm.
        let full = from_status(1, 100, 1);
        assert!(full.ac_online && !full.charging);
        let charging = from_status(1 | 8, 64, 1);
        assert!(charging.ac_online && charging.charging);
        let battery = from_status(1, 64, 0);
        assert!(!battery.ac_online && !battery.charging);
        // ACLineStatus 255: không rõ, coi như không cắm sạc.
        assert!(!from_status(1, 64, 255).ac_online);
    }

    #[test]
    fn battery_flags_decode() {
        assert_eq!(
            from_status(128, 255, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(255, 255, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(1, 70, 0),
            PowerState {
                has_battery: true,
                percent: Some(70),
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(8 | 1, 70, 0),
            PowerState {
                has_battery: true,
                percent: Some(70),
                charging: true,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(0, 101, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
    }
}
