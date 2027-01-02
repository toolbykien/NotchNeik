//! Pin và sự hiện diện của tay cầm Xbox / tay cầm tương thích `Windows.Gaming.Input`:
//! được luồng `notchneik-hidbat` gọi ở mỗi lượt. Các hãng đã được bộ đọc BatTray xử lý
//! (`skip_vendors`) sẽ được bỏ qua để không nhân đôi thiết bị khi thiếu PnP container.

use notchneik_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Link, Source, Via};
use notchneik_core::i18n::Text;
use windows::core::Interface;
use windows::Gaming::Input::{Gamepad, IGameController, RawGameController};
use windows::System::Power::BatteryStatus;

const NAME: Text = Text::new("Xbox controller", "Tay cầm Xbox");

/// Đọc pin tay cầm không dây và liệt kê tay cầm cắm cáp (`Source::Present`).
pub fn read_all(skip_vendors: &[u16]) -> Vec<DeviceReading> {
    let Ok(pads) = Gamepad::Gamepads() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for pad in pads {
        let raw = RawGameController::FromGameController(&pad).ok();
        let maker = raw.as_ref().and_then(|r| r.HardwareVendorId().ok());
        if maker.is_some_and(|m| skip_vendors.contains(&m)) {
            continue;
        }
        let Ok(report) = pad.TryGetBatteryReport() else { continue };
        let full = report.FullChargeCapacityInMilliwattHours().and_then(|v| v.Value()).ok();
        let left = report.RemainingCapacityInMilliwattHours().and_then(|v| v.Value()).ok();
        let charging = report.Status().ok().map(|s| s == BatteryStatus::Charging);
        let battery = percent(left, full).map(|percent| Battery { percent, charging });
        let wired = || pad.cast::<IGameController>().and_then(|c| c.IsWireless()) == Ok(false);
        if battery.is_none() && !wired() {
            continue;
        }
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
            source: if battery.is_some() { Source::Gamepad } else { Source::Present },
            name,
            kind: DeviceKind::Gamepad,
            battery,
            parts: Default::default(),
            asleep: false,
            link: Link {
                via: battery.is_none().then_some(Via::Usb),
                address: None,
            },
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
