//! Mất và khôi phục Internet (spec thông báo và HUD, 6.4; D95): sự kiện
//! `NetworkStatusChanged` của WinRT, chạy trên thread pool, kiểm tra mức
//! kết nối của hồ sơ Internet và gửi về app. Không gửi yêu cầu mạng nào:
//! Windows đã biết sẵn có Internet hay không.

use crate::events::{AppEvent, EventSink};
use windows::Foundation::EventRegistrationToken;
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler};

pub struct NetworkService {
    token: EventRegistrationToken,
}

impl NetworkService {
    /// Đăng ký nhận thay đổi mạng và gửi trạng thái hiện tại (app lưu lại
    /// mà không hiện thông báo).
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let s = sink.clone();
        let handler = NetworkStatusChangedEventHandler::new(move |_| {
            let (online, wifi) = snapshot();
            s.send(AppEvent::Network { online, wifi });
            Ok(())
        });
        let token = NetworkInformation::NetworkStatusChanged(&handler)?;
        // Lần đầu chạy trên luồng ngắn: luồng UI không chờ WinRT.
        let _ = std::thread::Builder::new().name("notchneik-network".into()).spawn(move || {
            crate::services::background_thread();
            let (online, wifi) = snapshot();
            sink.send(AppEvent::Network { online, wifi });
        });
        Ok(Self { token })
    }
}

impl Drop for NetworkService {
    fn drop(&mut self) {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.token);
    }
}

/// Kiểm tra xem có Internet hay không (`InternetAccess`, hoặc
/// `ConstrainedInternetAccess`: captive portal hoặc probe lỗi sau VPN vẫn
/// tính là đã kết nối) và tên Wi-Fi nếu kết nối qua Wi-Fi. Không có hồ sơ: không có Internet.
fn snapshot() -> (bool, Option<String>) {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return (false, None);
    };
    let online = profile
        .GetNetworkConnectivityLevel()
        .is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess || l == NetworkConnectivityLevel::ConstrainedInternetAccess);
    let wifi = profile
        .IsWlanConnectionProfile()
        .unwrap_or(false)
        .then(|| profile.WlanConnectionProfileDetails().and_then(|d| d.GetConnectedSsid()).ok())
        .flatten()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    (online, wifi)
}
