//! Pin của tay cầm Xbox (spec thiết bị, 5.1):
//! `Windows.Gaming.Input`, không dùng HID. Được thread `notchneik-hidbat` gọi ở mỗi
//! lượt. Danh sách tay cầm tự điền ngay sau lần truy cập đầu tiên,
//! nên lượt đầu tiên có thể chưa thấy tay cầm nào.

use notchneik_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};
use notchneik_core::i18n::Text;
use windows::Gaming::Input::{Gamepad, RawGameController};
use windows::System::Power::BatteryStatus;

const NAME: Text = Text::new("Mando de Xbox", "Xbox controller", "Tay cầm Xbox");

/// Một bản đọc cho mỗi tay cầm đang kết nối có báo pin.
pub fn read_all() -> Vec<DeviceReading> {
    let Ok(pads) = Gamepad::Gamepads() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for pad in pads {
        let Ok(report) = pad.TryGetBatteryReport() else { continue };
        let full = report.FullChargeCapacityInMilliwattHours().and_then(|v| v.Value()).ok();
        let left = report.RemainingCapacityInMilliwattHours().and_then(|v| v.Value()).ok();
        let Some(percent) = percent(left, full) else { continue };
        let charging = report.Status().ok().map(|s| s == BatteryStatus::Charging);
        let raw = RawGameController::FromGameController(&pad).ok();
        let id = raw
            .as_ref()
            .and_then(|r| r.NonRoamableId().ok())
            .map(|s| DeviceId::xbox(&s.to_string()))
            .unwrap_or_else(|| DeviceId::xbox("0"));
        let name = raw
            .and_then(|r| r.DisplayName().ok())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| NAME.to_string());
        out.push(DeviceReading {
            id,
            source: Source::Gamepad,
            name,
            kind: DeviceKind::Gamepad,
            battery: Some(Battery { percent, charging }),
            asleep: false,
        });
    }
    out
}

/// Phần trăm dung lượng còn lại trên dung lượng sạc đầy.
fn percent(left: Option<i32>, full: Option<i32>) -> Option<u8> {
    let (l, f) = (left?, full?);
    (f > 0 && l >= 0).then(|| ((l as i64 * 100 + f as i64 / 2) / f as i64).min(100) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_of_capacity() {
        assert_eq!(percent(Some(500), Some(1000)), Some(50));
        assert_eq!(percent(Some(1200), Some(1000)), Some(100));
        assert_eq!(percent(Some(5), Some(0)), None);
        assert_eq!(percent(None, Some(1000)), None);
    }
}
