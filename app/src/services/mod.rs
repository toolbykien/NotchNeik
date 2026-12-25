//! Các dịch vụ: mọi thành phần giao tiếp với Windows bên ngoài luồng UI hoặc
//! qua thông điệp. Mỗi dịch vụ chỉ báo về app thông qua `EventSink`.

pub mod audio;
pub mod backdrop;
pub mod bluetooth;
pub mod brightness;
pub mod capture_helper;
pub mod clipboard;
pub mod discord;
pub mod fullscreen;
pub mod gamepad;
pub mod hid_battery;
pub mod hotkey;
pub mod http;
pub mod imaging;
pub mod keys;
pub mod landrop;
pub mod lyrics;
pub mod media;
pub mod network;
pub mod notifications;
pub mod ocr;
pub mod power;
pub mod recognize;
pub mod recorder;
pub mod screenshot;
pub mod shelf_worker;
pub mod sound;
pub mod telemetry;
pub mod updater;
pub mod weather;

use crate::commands::MediaCmd;
use crate::events::EventSink;
use crate::state::MediaSession;
use notchneik_core::settings::ServiceNeeds;

/// Các dịch vụ có luồng riêng. Mỗi dịch vụ đều tùy chọn: nếu không khởi động
/// được thì ghi log và app vẫn chạy tiếp không có tính năng đó. Những dịch vụ
/// phụ thuộc vào cài đặt sẽ bật/tắt theo `reconcile` (D105): thứ bị tắt sẽ
/// không tốn tài nguyên.
#[derive(Default)]
pub struct Services {
    media: Option<media::MediaService>,
    /// Một bài kiểm thử hiển thị phiên giả lập (D90): dịch vụ thật được
    /// giữ ở trạng thái dừng để không che mất nó hoặc nhận lệnh của nó.
    simulated_media: bool,
    audio: Option<audio::AudioService>,
    lyrics: Option<lyrics::LyricsService>,
    /// Giữ lại để khi thả sẽ gỡ hook bàn phím và dừng luồng của nó.
    keys: Option<keys::KeysService>,
    /// Giữ lại để khi thả sẽ dừng các trình theo dõi và luồng của nó.
    bluetooth: Option<bluetooth::BluetoothService>,
    /// Giữ lại để khi thả sẽ gỡ handler WinRT của nó.
    network: Option<network::NetworkService>,
    /// Pin của các thiết bị HID (luồng và đăng ký sự kiện kết nối của nó).
    hid_battery: Option<hid_battery::HidBatteryService>,
    /// Trạng thái gần nhất đã báo cho Bluetooth về pin thiết bị.
    bt_devices: Option<bool>,
    /// Luồng độ sáng đã khởi động (không dừng được: D97; chỉ tắt tiếng báo).
    brightness_started: bool,
    /// Dịch vụ Thời tiết nền (Open-Meteo).
    weather: Option<weather::WeatherService>,
    /// Thành phố thời tiết gần nhất đã gửi cho dịch vụ.
    weather_city: String,
    /// Dịch vụ giám sát hệ thống CPU / RAM / GPU VRAM / Mạng.
    telemetry: Option<telemetry::TelemetryService>,
    /// Theo dõi toast thông báo ứng dụng Windows qua UI Automation.
    notifications: Option<notifications::NotificationService>,
    /// Theo dõi trạng thái & điều khiển nhanh giọng nói Discord qua WASAPI.
    discord: Option<discord::DiscordService>,
}

/// Luồng hiện tại làm việc nền không gấp (lời bài hát, ảnh thu nhỏ, khóa Run,
/// giải phóng dịch vụ): Windows có thể phân bổ nhân tiết kiệm điện và hạ xung
/// nhịp (EcoQoS, O45). Không bao giờ gọi trên luồng UI, đồng hồ frame, luồng
/// sao chép kính hay các luồng phát HUD.
pub fn background_thread() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadInformation, ThreadPowerThrottling, THREAD_POWER_THROTTLING_CURRENT_VERSION,
        THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
    };
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
    };
    // Trước Windows 10 1709 không tồn tại: giữ nguyên như mặc định.
    let _ = unsafe {
        SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            &state as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        )
    };
}

/// Khởi động một dịch vụ, hoặc ghi log nếu không khởi động được.
fn try_start<T, E: std::fmt::Display>(name: &str, what: &str, r: Result<T, E>) -> Option<T> {
    match r {
        Ok(s) => Some(s),
        Err(e) => {
            crate::pwarn!("{name}: service not started ({e}); {what}");
            None
        }
    }
}

impl Services {
    pub fn start(sink: &EventSink, needs: &ServiceNeeds) -> Self {
        let mut s = Self {
            lyrics: try_start("lyrics", "lyrics disabled", lyrics::LyricsService::start(sink.clone())),
            ..Self::default()
        };
        s.reconcile(needs, sink);
        s
    }

    /// Khởi chạy những gì cài đặt yêu cầu và dừng phần dư thừa.
    pub fn reconcile(&mut self, needs: &ServiceNeeds, sink: &EventSink) {
        fn toggle<T: Send + 'static>(slot: &mut Option<T>, want: bool, name: &str, start: impl FnOnce() -> Option<T>) {
            match (want, slot.is_some()) {
                (true, false) => {
                    *slot = start();
                    if slot.is_some() {
                        crate::pinfo!("services: {name} started");
                    }
                }
                (false, true) => {
                    // O27: giải phóng sẽ phải chờ luồng của nó (Bluetooth tới 1 s,
                    // âm lượng 0,8 s, A18); thực hiện trên một luồng ngắn để
                    // cửa sổ cài đặt không bị đóng băng.
                    if let Some(old) = slot.take() {
                        let spawned = std::thread::Builder::new().name("notchneik-stop".into()).spawn(move || {
                            background_thread();
                            drop(old)
                        });
                        if let Err(e) = spawned {
                            crate::pwarn!("services: no thread to stop {name} on ({e})");
                        }
                    }
                    crate::pinfo!("services: {name} stopped");
                }
                _ => {}
            }
        }
        toggle(&mut self.media, needs.media && !self.simulated_media, "media", || {
            try_start("media", "now playing disabled", media::MediaService::start(sink.clone()))
        });
        toggle(&mut self.audio, needs.audio, "audio", || {
            try_start("audio", "volume disabled", audio::AudioService::start(sink.clone()))
        });
        toggle(&mut self.network, needs.network, "network", || {
            try_start("network", "no internet notices", network::NetworkService::start(sink.clone()))
        });
        toggle(&mut self.bluetooth, needs.bluetooth, "bluetooth", || {
            try_start(
                "bluetooth",
                "no headphone notices",
                bluetooth::BluetoothService::start(sink.clone()),
            )
        });
        match &self.bluetooth {
            // Chỉ cập nhật khi thay đổi (hoặc khi dịch vụ Bluetooth vừa mới khởi động).
            Some(b) if self.bt_devices != Some(needs.devices) => {
                b.set_devices(needs.devices);
                self.bt_devices = Some(needs.devices);
            }
            Some(_) => {}
            None => self.bt_devices = None,
        }
        toggle(&mut self.hid_battery, needs.devices, "hid-battery", || {
            try_start(
                "hid-battery",
                "no device batteries",
                hid_battery::HidBatteryService::start(sink.clone()),
            )
        });
        toggle(&mut self.keys, needs.keys, "keys", || {
            try_start("keys", "no Caps Lock or language HUD", keys::KeysService::start(sink.clone()))
        });
        let city = self.weather_city.clone();
        toggle(&mut self.weather, needs.weather, "weather", || {
            try_start("weather", "weather disabled", weather::WeatherService::start(sink.clone(), city))
        });
        toggle(&mut self.telemetry, needs.telemetry, "telemetry", || {
            try_start("telemetry", "telemetry disabled", telemetry::TelemetryService::start(sink.clone()))
        });
        toggle(&mut self.notifications, needs.app_notifications, "notifications", || {
            try_start(
                "notify",
                "app notifications disabled",
                notifications::NotificationService::start(sink.clone()),
            )
        });
        toggle(&mut self.discord, needs.discord, "discord", || {
            try_start("discord", "discord voice disabled", discord::DiscordService::start(sink.clone()))
        });
        if let Some(l) = &self.lyrics {
            l.set_online(needs.lyrics);
        }
        brightness::set_enabled(needs.brightness);
        if needs.brightness && !self.brightness_started {
            self.brightness_started = true;
            // Không có màn hình tích hợp, WMI không có độ sáng để cung cấp (O26).
            if brightness::has_internal_display() == Some(false) {
                crate::pinfo!("brightness: no built-in screen; no brightness HUD");
            } else if let Err(e) = brightness::start(sink.clone()) {
                crate::pwarn!("brightness: service not started ({e}); no brightness HUD");
            }
        }
    }

    /// Yêu cầu một lượt đọc mức pin của các thiết bị.
    pub fn refresh_devices(&self) {
        if let Some(h) = &self.hid_battery {
            h.refresh();
        }
        if let Some(b) = &self.bluetooth {
            b.refresh_devices();
        }
    }

    /// Cập nhật thành phố thời tiết và báo dịch vụ nếu đang chạy.
    pub fn set_weather_city(&mut self, city: &str) {
        let trimmed = city.trim().to_string();
        if self.weather_city != trimmed {
            self.weather_city = trimmed.clone();
            if let Some(w) = &self.weather {
                w.set_city(&trimmed);
            }
        }
    }

    /// Yêu cầu làm mới dữ liệu Thời tiết ngay.
    pub fn refresh_weather(&self) {
        if let Some(w) = &self.weather {
            w.refresh();
        }
    }

    /// Đảo trạng thái tắt mic mặc định cho Discord.
    pub fn discord_toggle_mute(&self) {
        if let Some(d) = &self.discord {
            d.toggle_mute();
        }
    }

    /// Đảo trạng thái tắt tiếng Discord + tắt mic.
    pub fn discord_toggle_deafen(&self) {
        if let Some(d) = &self.discord {
            d.toggle_deafen();
        }
    }

    /// Dừng dịch vụ phương tiện cho tới khi đóng app: nội dung đang phát sẽ
    /// do các sự kiện kiểm thử cung cấp.
    pub fn simulate_media(&mut self) {
        self.simulated_media = true;
        self.media = None;
    }

    /// Gửi một lệnh tới trình phát đang hoạt động.
    pub fn media_cmd(&self, cmd: MediaCmd) {
        if let Some(m) = &self.media {
            m.send(cmd);
        }
    }

    /// Cập nhật cờ bật/tắt chi tiết của dịch vụ lời bài hát.
    pub fn set_lyrics_options(&self, online: bool, sponsorblock: bool, netease: bool) {
        if let Some(l) = &self.lyrics {
            l.set_options(online, sponsorblock, netease);
        }
    }

    /// Tìm lời bài hát cho phiên hiện tại (yêu cầu mới nhất sẽ thắng).
    /// Trả về false nếu dịch vụ lời bài hát chưa chạy.
    pub fn request_lyrics(&self, session: &MediaSession) -> bool {
        match &self.lyrics {
            Some(l) => {
                l.request(session);
                true
            }
            None => false,
        }
    }

    /// Đặt âm lượng tổng (0..=1).
    pub fn set_volume(&self, level: f32) {
        if let Some(a) = &self.audio {
            a.set_volume(level);
        }
    }

    /// Tắt tiếng hoặc bỏ tắt tiếng âm lượng tổng.
    pub fn set_mute(&self, muted: bool) {
        if let Some(a) = &self.audio {
            a.set_mute(muted);
        }
    }
}
