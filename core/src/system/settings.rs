//! Cài đặt của người dùng (mục 5.9 thiết kế tổng thể và 5.5 thiết kế cài đặt):
//! một tệp JSON với giá trị mặc định cho mọi trường bị thiếu, cơ chế đọc
//! khoan dung (giá trị không hợp lệ tự quay về mặc định mà không gạt tệp ra
//! ngoài, D103) và bước làm sạch giúp giới hạn mọi giá trị vượt ngưỡng, để một
//! tệp chỉnh tay không bao giờ làm hỏng ứng dụng.

use crate::glass_prefs::GlassPrefs;
use crate::todo::lenient;
use serde::{Deserialize, Serialize};

pub const SETTINGS_VERSION: u32 = 6;

/// Cài đặt của một loại kính, từng trường một: trường nào không đọc được sẽ
/// lấy mặc định của Kính mờ (`LIQUID = false`) hoặc Kính lỏng (D133).
fn or_glass<'de, D: serde::Deserializer<'de>, const LIQUID: bool>(d: D) -> Result<GlassPrefs, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let style = if LIQUID { Style::Liquid } else { Style::Frost };
    Ok(GlassPrefs::from_value(&v, style))
}

/// Tương tự `lenient`, nhưng giá trị không đọc được sẽ lấy mặc định của chính
/// trường đó (không phải mặc định của kiểu: Pomodoro 0 phút không phải "mặc định").
fn or_bool<'de, D: serde::Deserializer<'de>, const V: bool>(d: D) -> Result<bool, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_bool().unwrap_or(V))
}

fn or_u32<'de, D: serde::Deserializer<'de>, const V: u32>(d: D) -> Result<u32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().map(|n| n.min(u32::MAX as u64) as u32).unwrap_or(V))
}

fn or_i32<'de, D: serde::Deserializer<'de>, const V: i32>(d: D) -> Result<i32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_i64().map(|n| n.clamp(i32::MIN as i64, i32::MAX as i64) as i32).unwrap_or(V))
}

fn or_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().unwrap_or_default().to_string())
}

/// Tên giai đoạn không chứa ký tự xuống dòng hay ký tự điều khiển, tối đa
/// [`PHASE_NAME_MAX`] ký tự. Khoảng trắng vẫn được giữ lại: hàm chạy sau
/// mỗi phím bấm, nếu xóa ngay thì không thể gõ "Descansa la vista"; khoảng
/// trắng hai đầu được cắt khi hiển thị (`pomodoro::phase_name`).
fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(PHASE_NAME_MAX).collect()
}

fn or_u8<'de, D: serde::Deserializer<'de>, const V: u8>(d: D) -> Result<u8, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().map(|n| n.min(u8::MAX as u64) as u8).unwrap_or(V))
}

fn or_scale<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64().map(|n| n as f32).unwrap_or(1.0))
}

fn or_music_border<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64().map(|n| n as f32).unwrap_or(MUSIC_BORDER_DEFAULT))
}

/// Màn hình nơi notch hiển thị.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorChoice {
    /// Màn hình chính của Windows.
    #[default]
    Primary,
    /// Màn hình theo tên thiết bị (`\\.\DISPLAY2`), từ phiên bản 1; vẫn tiếp
    /// tục hỗ trợ đọc.
    Named(String),
    /// Màn hình theo mã định danh thiết bị (không đổi khi cắm lại) kèm tên
    /// lúc đó làm dự phòng (D103).
    Device { id: String, name: String },
}

/// Ngôn ngữ giao diện (D147); nằm trong `i18n`.
pub use crate::i18n::Lang as Language;
/// Loại linh vật khi nghỉ.
pub use crate::mascot::MascotKind;

/// Thời điểm mở notch khi di chuột qua (spec cài đặt, 5.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HoverOpen {
    Fast,
    #[default]
    Normal,
    Slow,
    /// Chỉ mở khi nhấp chuột.
    ClickOnly,
}

impl HoverOpen {
    /// Độ trễ khi mở, hoặc `None` nếu di chuột không mở notch.
    pub fn open_delay_s(self) -> Option<f64> {
        match self {
            HoverOpen::Fast => Some(0.06),
            HoverOpen::Normal => Some(0.12),
            HoverOpen::Slow => Some(0.30),
            HoverOpen::ClickOnly => None,
        }
    }
}

/// Hành động khi nhấp chuột phải lên notch (D135).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RightClick {
    /// Bật/tắt chế độ tối giản (D117).
    #[default]
    Minimal,
    /// Chuyển sang tab tiếp theo đang bật trên notch.
    #[serde(alias = "NextMonitor")]
    NextTab,
}

/// Kiểu giao diện của notch (spec cài đặt, 7; được vẽ ở plan C).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Classic,
    Smoke,
    Frost,
    Liquid,
    Light,
}

impl Style {
    /// Kính mờ và Kính lỏng: các kiểu sao chép nền phía sau (D113).
    pub fn is_glass(self) -> bool {
        matches!(self, Style::Frost | Style::Liquid)
    }
}

/// Vị trí neo của Notch trên màn hình.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotchAnchor {
    #[default]
    TopCenter,
    TopLeft,
    TopRight,
}

/// Tính tọa độ pixel góc trên-trái của cửa sổ surface theo màn hình, vị trí
/// neo và độ lệch kéo thả tự do. Luôn kẹp nằm gọn trong màn hình.
pub fn compute_surface_origin(
    mon: (i32, i32, i32, i32),
    surf: (i32, i32),
    anchor: NotchAnchor,
    offset_px: (i32, i32),
    floating: bool,
) -> (i32, i32) {
    let (ml, mt, mr, mb) = mon;
    let (sw, sh) = surf;
    let mw = (mr - ml).max(sw);
    let raw_x = match anchor {
        NotchAnchor::TopCenter => ml + (mw - sw) / 2 + offset_px.0,
        NotchAnchor::TopLeft => ml + 12 + offset_px.0,
        NotchAnchor::TopRight => mr - sw - 12 + offset_px.0,
    };
    let raw_y = mt + if floating { offset_px.1 } else { 0 };
    let max_x = (mr - sw).max(ml);
    let max_y = (mb - sh).max(mt);
    (raw_x.clamp(ml, max_x), raw_y.clamp(mt, max_y))
}

/// Hình dáng của notch: dính cạnh trên có tai lõm (`Classic`) hoặc viên thuốc
/// nổi tách khỏi cạnh trên màn hình (`Floating`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotchShape {
    #[default]
    Classic,
    Floating,
}

/// Khóa của các trang, theo thứ tự mặc định (trùng với `PageKind::ALL` trong
/// ứng dụng; có test kiểm tra điều này).
pub const PAGE_KEYS: [&str; 8] = ["music", "pomodoro", "water", "shelf", "todo", "devices", "clipboard", "dashboard"];

/// Trang mặc định mỗi khi mở notch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultPage {
    /// Ghi nhớ trang mở gần nhất.
    #[default]
    Remember,
    Music,
    Pomodoro,
    Water,
    Shelf,
    Todo,
    Devices,
    Clipboard,
    Dashboard,
}

impl DefaultPage {
    pub const ALL: [DefaultPage; 9] = [
        DefaultPage::Remember,
        DefaultPage::Music,
        DefaultPage::Pomodoro,
        DefaultPage::Water,
        DefaultPage::Shelf,
        DefaultPage::Todo,
        DefaultPage::Devices,
        DefaultPage::Clipboard,
        DefaultPage::Dashboard,
    ];

    /// Khóa tương ứng trong [`PAGE_KEYS`], hoặc `None` nếu là `Remember`.
    pub fn page_key(self) -> Option<&'static str> {
        match self {
            DefaultPage::Remember => None,
            DefaultPage::Music => Some("music"),
            DefaultPage::Pomodoro => Some("pomodoro"),
            DefaultPage::Water => Some("water"),
            DefaultPage::Shelf => Some("shelf"),
            DefaultPage::Todo => Some("todo"),
            DefaultPage::Devices => Some("devices"),
            DefaultPage::Clipboard => Some("clipboard"),
            DefaultPage::Dashboard => Some("dashboard"),
        }
    }

    pub fn from_page_key(key: &str) -> Option<Self> {
        match key {
            "music" => Some(DefaultPage::Music),
            "pomodoro" => Some(DefaultPage::Pomodoro),
            "water" => Some(DefaultPage::Water),
            "shelf" => Some(DefaultPage::Shelf),
            "todo" => Some(DefaultPage::Todo),
            "devices" => Some(DefaultPage::Devices),
            "clipboard" => Some(DefaultPage::Clipboard),
            "dashboard" => Some(DefaultPage::Dashboard),
            _ => None,
        }
    }
}

/// Thứ tự các trang mà người dùng muốn (D128): một hoán vị của các chỉ số
/// trong [`PAGE_KEYS`]. Lưu dưới dạng danh sách khóa; khóa không nhận diện
/// được sẽ bị bỏ qua và trang bị thiếu sẽ được xếp xuống cuối theo thứ tự mặc
/// định (trang mới tự xuất hiện).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageOrder(pub [u8; PAGE_KEYS.len()]);

impl Default for PageOrder {
    fn default() -> Self {
        let mut a = [0u8; PAGE_KEYS.len()];
        for (i, v) in a.iter_mut().enumerate() {
            *v = i as u8;
        }
        PageOrder(a)
    }
}

impl PageOrder {
    pub fn from_keys<S: AsRef<str>>(keys: &[S]) -> PageOrder {
        let mut seen = Vec::with_capacity(PAGE_KEYS.len());
        for k in keys {
            if let Some(i) = PAGE_KEYS.iter().position(|p| *p == k.as_ref()) {
                if !seen.contains(&(i as u8)) {
                    seen.push(i as u8);
                }
            }
        }
        for i in 0..PAGE_KEYS.len() as u8 {
            if !seen.contains(&i) {
                seen.push(i);
            }
        }
        let mut a = [0u8; PAGE_KEYS.len()];
        a.copy_from_slice(&seen);
        PageOrder(a)
    }

    pub fn keys(&self) -> Vec<&'static str> {
        self.0.iter().map(|i| PAGE_KEYS[*i as usize]).collect()
    }

    /// Đẩy trang ở vị trí `slot` lên (`-1`) hoặc xuống (`+1`).
    pub fn shift(&mut self, slot: usize, by: isize) {
        let to = slot as isize + by;
        if slot < self.0.len() && (0..self.0.len() as isize).contains(&to) {
            self.0.swap(slot, to as usize);
        }
    }
}

impl Serialize for PageOrder {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.keys().serialize(s)
    }
}

impl<'de> Deserialize<'de> for PageOrder {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let keys: Vec<&str> = v
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        Ok(PageOrder::from_keys(&keys))
    }
}

/// Cách hiển thị ngày khi notch đóng (D128).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    /// Thứ ba, 3 tháng 11.
    #[default]
    Full,
    /// Th 3, 3 thg 11.
    Short,
    /// 3 tháng 11.
    DayMonth,
    /// 03/11/2026, ngày ngắn của Windows.
    Numeric,
}

/// Cách hiển thị giờ (D128).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    /// Theo Windows (12 hoặc 24 giờ tùy vùng).
    #[default]
    System,
    /// 22:45.
    H24,
    /// 10:45 CH.
    H12,
}

/// Các trang đang bật và thứ tự của chúng.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub music: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub pomodoro: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub water: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub shelf: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub todo: bool,
    /// Trang Thiết bị (v6): mặc định tắt.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub devices: bool,
    /// Lịch sử bảng nhớ tạm (D142): mặc định bật.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub clipboard: bool,
    /// Trang tổng quan lưới 2 cột Carousel (Widgets).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub dashboard: bool,
    /// Thứ tự các trang (D128).
    pub order: PageOrder,
}

impl Default for PageToggles {
    fn default() -> Self {
        Self {
            music: true,
            pomodoro: true,
            water: true,
            shelf: true,
            todo: true,
            devices: false,
            clipboard: true,
            dashboard: true,
            order: PageOrder::default(),
        }
    }
}

impl PageToggles {
    /// Trang `page` có đang được bật không (`Remember` luôn trả về `true`).
    pub fn is_on(&self, page: DefaultPage) -> bool {
        match page {
            DefaultPage::Remember => true,
            DefaultPage::Music => self.music,
            DefaultPage::Pomodoro => self.pomodoro,
            DefaultPage::Water => self.water,
            DefaultPage::Shelf => self.shelf,
            DefaultPage::Todo => self.todo,
            DefaultPage::Devices => self.devices,
            DefaultPage::Clipboard => self.clipboard,
            DefaultPage::Dashboard => self.dashboard,
        }
    }
}

/// Ngưỡng cảnh báo pin yếu, tính theo %.
pub const LOW_THRESHOLD_RANGE: (u8, u8) = (5, 50);

/// Pin của các thiết bị (spec thiết bị, 6.3 và 7.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceSettings {
    /// Khởi chạy các dịch vụ truy vấn thiết bị.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub enabled: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub in_bar: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub low_alert: bool,
    #[serde(deserialize_with = "or_u8::<_, 15>")]
    pub low_threshold: u8,
    /// Các `DeviceId` mà người dùng đã ẩn.
    #[serde(deserialize_with = "lenient")]
    pub hidden: Vec<String>,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            in_bar: true,
            low_alert: true,
            low_threshold: 15,
            hidden: Vec::new(),
        }
    }
}

/// Các thông báo hệ thống đang bật.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub charger: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub headphones: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub network: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub app_notifications: bool,
}

impl Default for NoticeToggles {
    fn default() -> Self {
        Self {
            charger: true,
            headphones: true,
            network: true,
            app_notifications: true,
        }
    }
}

/// Các HUD đang bật.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub volume: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub brightness: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub caps_lock: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub language: bool,
}

impl Default for HudToggles {
    fn default() -> Self {
        Self {
            volume: true,
            brightness: true,
            caps_lock: true,
            language: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PomodoroSettings {
    #[serde(deserialize_with = "or_u32::<_, 25>")]
    pub focus_min: u32,
    #[serde(deserialize_with = "or_u32::<_, 5>")]
    pub short_min: u32,
    #[serde(deserialize_with = "or_u32::<_, 15>")]
    pub long_min: u32,
    /// Giờ nghỉ tự động bắt đầu.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub auto_breaks: bool,
    /// Notch tự mở 3 giây khi kết thúc một giai đoạn (D47).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub open_on_end: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub sound: bool,
    /// Nghỉ dài sau bấy nhiêu phiên tập trung; 0 = không bao giờ.
    #[serde(deserialize_with = "or_u32::<_, 4>")]
    pub long_every: u32,
    /// Phiên tập trung tự bắt đầu khi hết giờ nghỉ.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub auto_focus: bool,
    /// Phiên tập trung tự bắt đầu khi khởi động NotchNeik (khởi động cùng Windows).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub start_on_launch: bool,
    /// Tên các giai đoạn; rỗng = dùng tên mặc định
    /// (`notchneik_core::pomodoro::phase_name`).
    #[serde(deserialize_with = "or_string")]
    pub focus_name: String,
    #[serde(deserialize_with = "or_string")]
    pub short_name: String,
    #[serde(deserialize_with = "or_string")]
    pub long_name: String,
}

/// Độ dài tối đa cho tên một giai đoạn Pomodoro.
pub const PHASE_NAME_MAX: usize = 24;

impl Default for PomodoroSettings {
    fn default() -> Self {
        Self {
            focus_min: 25,
            short_min: 5,
            long_min: 15,
            auto_breaks: true,
            open_on_end: true,
            sound: true,
            long_every: 4,
            auto_focus: false,
            start_on_launch: false,
            focus_name: String::new(),
            short_name: String::new(),
            long_name: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterSettings {
    #[serde(deserialize_with = "or_u32::<_, 1500>")]
    pub goal_ml: u32,
    #[serde(deserialize_with = "or_u32::<_, 250>")]
    pub sip_ml: u32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub reminders: bool,
    #[serde(deserialize_with = "or_u32::<_, 60>")]
    pub every_min: u32,
    #[serde(deserialize_with = "or_u8::<_, 9>")]
    pub from_hour: u8,
    #[serde(deserialize_with = "or_u8::<_, 18>")]
    pub to_hour: u8,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            goal_ml: 1500,
            sip_ml: 250,
            reminders: true,
            every_min: 60,
            from_hour: 9,
            to_hour: 18,
        }
    }
}

/// Các thông báo "Time's up".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoSettings {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub alerts: bool,
    #[serde(deserialize_with = "or_u32::<_, 10>")]
    pub snooze_min: u32,
}

impl Default for TodoSettings {
    fn default() -> Self {
        Self {
            alerts: true,
            snooze_min: 10,
        }
    }
}

/// Phím tắt chụp màn hình mặc định (ẩn Notch và kèm Notch).
pub const DEFAULT_HOTKEY_CAPTURE: &str = "ctrl+alt+z";
pub const DEFAULT_HOTKEY_WITH_NOTCH: &str = "ctrl+shift+z";

/// Cài đặt chụp màn hình, phím tắt toàn cục và OCR cục bộ.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    /// Phím tắt chụp màn hình (ẩn Notch), vd `"ctrl+alt+z"`. Rỗng để tắt.
    #[serde(deserialize_with = "or_string")]
    pub hotkey_capture: String,
    /// Phím tắt chụp màn hình (kèm Notch), vd `"ctrl+shift+z"`. Rỗng để tắt.
    #[serde(deserialize_with = "or_string")]
    pub hotkey_with_notch: String,
    /// Tự động đưa ảnh chụp đã lưu lên Kệ tệp.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub add_to_shelf: bool,
    /// Ngôn ngữ OCR mặc định: `"auto"`, `"vi"`, `"cjk"`, `"ko"`, `"cyr"`, `"th"`.
    #[serde(deserialize_with = "or_string")]
    pub ocr_lang: String,
    /// Chạy tiến trình phụ nhẹ quyền Admin qua Task Scheduler để phím tắt chụp
    /// bằng 1 phím (như `PrtSc`, `F1..F12`) hoạt động cả trên cửa sổ quyền Admin.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub admin_helper: bool,
    /// Đã từng hỏi cài đặt tiến trình phụ quyền Admin ở lần đầu khởi chạy hay chưa.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub admin_helper_asked: bool,
    /// Bật/tắt quay con trỏ chuột trong video MP4.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub record_cursor: bool,
    /// Bật/tắt khung đỏ báo vùng đang quay (chỉ hiển thị trên màn hình, ẩn khỏi video).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub record_border: bool,
    /// Chất lượng khung hình khi quay video MP4 (`30` hoặc `60` fps).
    #[serde(deserialize_with = "or_u32::<_, 30>")]
    pub record_fps: u32,
    /// Thư mục lưu video MP4 sau khi quay. Rỗng = thư mục Videos mặc định.
    #[serde(deserialize_with = "or_string")]
    pub record_save_dir: String,
    /// Tự động đưa video MP4 đã lưu lên Kệ tệp.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub record_add_to_shelf: bool,
    /// Hiển thị Notch trong video xuất ra khi quay màn hình (tắt để ẩn Notch khỏi video).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub record_show_notch: bool,
    /// Ghi âm thanh hệ thống (WASAPI Loopback) vào video MP4.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub record_system_audio: bool,
    /// Ghi âm Micro mặc định và trộn vào video MP4.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub record_mic_audio: bool,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            hotkey_capture: DEFAULT_HOTKEY_CAPTURE.to_string(),
            hotkey_with_notch: DEFAULT_HOTKEY_WITH_NOTCH.to_string(),
            add_to_shelf: true,
            ocr_lang: "auto".to_string(),
            admin_helper: false,
            admin_helper_asked: false,
            record_cursor: true,
            record_border: true,
            record_fps: 30,
            record_save_dir: String::new(),
            record_add_to_shelf: true,
            record_show_notch: true,
            record_system_audio: true,
            record_mic_audio: false,
        }
    }
}

/// Có tự động hỏi cấp quyền UAC để cài tiến trình phụ chụp màn hình khi khởi động hay không.
/// Chỉ cần thiết khi người dùng gán ít nhất một phím tắt chụp bằng 1 phím đơn.
pub fn should_prompt_admin_helper(simulate: bool, c: &CaptureSettings) -> bool {
    let single_key =
        crate::capture::hotkey::is_single_key_combo(&c.hotkey_capture) || crate::capture::hotkey::is_single_key_combo(&c.hotkey_with_notch);
    !simulate && c.admin_helper && !c.admin_helper_asked && single_key
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub settings_version: u32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub autostart: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub autostart_asked: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub mascot: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub minimal: bool,
    /// Tỷ lệ thu phóng của notch so với Windows: 0.8 ..= 1.6.
    #[serde(deserialize_with = "or_scale")]
    pub scale: f32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub hide_fullscreen: bool,
    /// Ẩn notch khỏi ảnh chụp màn hình, quay màn hình và chia sẻ màn hình với
    /// mọi kiểu giao diện (v3, D117). Hiệu ứng kính chỉ chạy khi bật tùy chọn này (D118).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub hide_in_capture: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub follow_rusty_skin: bool,
    #[serde(deserialize_with = "lenient")]
    pub monitor: MonitorChoice,
    #[serde(deserialize_with = "lenient")]
    pub pomodoro: PomodoroSettings,
    #[serde(deserialize_with = "lenient")]
    pub water: WaterSettings,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lyrics_mode: bool,
    #[serde(deserialize_with = "lenient")]
    pub language: Language,
    /// Người dùng đã tự chọn ngôn ngữ; nếu chưa, lấy theo Windows (plan B).
    /// Trường `language` từ phiên bản 1 được ghi bởi giá trị mặc định (D103).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub language_chosen: bool,
    #[serde(deserialize_with = "lenient")]
    pub pages: PageToggles,
    /// Trang mặc định mỗi khi mở notch (mặc định: ghi nhớ trang cũ).
    #[serde(deserialize_with = "lenient")]
    pub default_page: DefaultPage,
    #[serde(deserialize_with = "lenient")]
    pub notices: NoticeToggles,
    #[serde(deserialize_with = "lenient")]
    pub huds: HudToggles,
    #[serde(deserialize_with = "lenient")]
    pub hover: HoverOpen,
    /// Notch đóng nhô lên nhẹ khi di chuột qua (A4).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lift_on_hover: bool,
    /// Hành động khi nhấp chuột phải lên notch (D135).
    #[serde(deserialize_with = "lenient")]
    pub right_click: RightClick,
    /// Số giây không có thao tác trước khi hiện linh vật (`MASCOT_AFTER_OPTIONS`).
    #[serde(deserialize_with = "or_u32::<_, 90>")]
    pub mascot_after_s: u32,
    /// Linh vật hiển thị khi nghỉ.
    #[serde(deserialize_with = "lenient")]
    pub mascot_kind: MascotKind,
    /// Luôn hiển thị linh vật trên notch đóng thay cho đồng hồ.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub mascot_always: bool,
    /// Tải lời bài hát từ LRCLIB.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lyrics_online: bool,
    /// Tự căn chỉnh đoạn mở đầu / hội thoại MV YouTube qua SponsorBlock.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lyrics_sponsorblock: bool,
    /// Dùng NetEase Cloud Music làm nguồn dự phòng (hỗ trợ CJK, tlyric & YRC).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lyrics_netease: bool,
    /// Hiển thị bản dịch song ngữ ngay dưới dòng lời chính nếu có.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lyrics_translation: bool,
    /// Bộ cân bằng âm thanh (equalizer) trên notch đóng.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub equalizer: bool,
    /// Ảnh thu nhỏ của video đang phát trên notch đóng (D161).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub video_thumb: bool,
    /// Độ dày viền phát sáng theo màu nhạc trên notch đang mở (dp; 0 = tắt).
    #[serde(deserialize_with = "or_music_border")]
    pub music_border_width: f32,
    /// Điều chỉnh bù độ trễ lời bài hát (-50..=50; mỗi đơn vị = 0.1 s vào SYNC_LAG_S).
    #[serde(deserialize_with = "or_i32::<_, 0>")]
    pub lyrics_sync_offset: i32,
    /// Ngày đầy đủ cạnh giờ trên notch đóng (D126).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub clock_date: bool,
    /// Hiển thị tên bài hát đang phát trên notch đóng thay cho ngày giờ.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub closed_song_title: bool,
    /// Hiển thị dòng lời bài hát hiện tại trực tiếp trên notch đóng.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub closed_lyrics: bool,
    /// Cách hiển thị giờ (D128).
    #[serde(deserialize_with = "lenient")]
    pub time_format: TimeFormat,
    /// Cách hiển thị ngày khi notch đóng (D128).
    #[serde(deserialize_with = "lenient")]
    pub date_format: DateFormat,
    #[serde(deserialize_with = "lenient")]
    pub todo: TodoSettings,
    #[serde(deserialize_with = "lenient")]
    pub style: Style,
    /// Hình dáng của notch: dính cạnh trên (`Classic`) hoặc viên thuốc nổi (`Floating`).
    #[serde(deserialize_with = "lenient")]
    pub shape: NotchShape,
    /// Vị trí neo của Notch trên màn hình.
    #[serde(deserialize_with = "lenient")]
    pub anchor: NotchAnchor,
    /// Độ lệch ngang khi kéo thả tự do (dp, -2000..=2000).
    #[serde(deserialize_with = "or_i32::<_, 0>")]
    pub offset_x: i32,
    /// Độ lệch dọc khi kéo thả tự do (dp, 0..=1200).
    #[serde(deserialize_with = "or_i32::<_, 0>")]
    pub offset_y: i32,
    /// Dùng backend DWM Acrylic/HostBackdrop gốc cho Kính mờ (không cần DXGI copy).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub frost_native_backdrop: bool,
    /// Cài đặt của từng loại kính (v5, D133): mỗi loại lưu riêng.
    #[serde(deserialize_with = "or_glass::<_, false>")]
    pub frost_glass: GlassPrefs,
    #[serde(deserialize_with = "or_glass::<_, true>")]
    pub liquid_glass: GlassPrefs,
    /// Pin của các thiết bị không dây (v6).
    #[serde(deserialize_with = "lenient")]
    pub devices: DeviceSettings,
    /// Lưu lịch sử bảng nhớ tạm vào `clipboard.json` (D142); mặc định chỉ
    /// giữ trong bộ nhớ.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub keep_clipboard: bool,
    /// Thư mục lưu tệp nhận từ điện thoại qua LAN Drop. Rỗng = thư mục Downloads mặc định.
    #[serde(deserialize_with = "or_string")]
    pub landrop_save_dir: String,
    /// Trường cũ (1 công tắc chung cho Lịch Âm): chỉ đọc để nâng cấp sang 3 tùy chọn riêng, không ghi lại.
    #[serde(default, skip_serializing, deserialize_with = "or_bool::<_, false>")]
    show_lunar: bool,
    /// Hiển thị Lịch Âm Việt Nam trên Lịch biểu (Planner).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub lunar_planner: bool,
    /// Hiển thị Lịch Âm Việt Nam trên trang Tổng quan (Dashboard).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub lunar_dashboard: bool,
    /// Hiển thị Lịch Âm Việt Nam cạnh ngày giờ khi Notch đóng.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub lunar_closed: bool,
    /// Bật widget Thời tiết (Open-Meteo + tự định vị IP hoặc thành phố chọn sẵn).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub weather_enabled: bool,
    /// Tên thành phố thời tiết tùy chọn (rỗng = tự định vị theo IP).
    #[serde(deserialize_with = "or_string")]
    pub weather_city: String,
    /// Bật giám sát hệ thống CPU / RAM / GPU VRAM / Mạng cho Dashboard.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub telemetry_enabled: bool,
    /// Khóa API AudD tùy chọn làm nguồn dự phòng cho nhận diện bài hát (Shazam là mặc định, không cần khóa).
    #[serde(deserialize_with = "or_string")]
    pub audd_api_key: String,
    /// Cài đặt chụp màn hình, phím tắt toàn cục và OCR cục bộ.
    #[serde(deserialize_with = "lenient")]
    pub capture: CaptureSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            settings_version: SETTINGS_VERSION,
            autostart: true,
            mascot: true,
            minimal: false,
            scale: 1.0,
            hide_fullscreen: true,
            hide_in_capture: false,
            follow_rusty_skin: false,
            monitor: MonitorChoice::Primary,
            pomodoro: PomodoroSettings::default(),
            water: WaterSettings::default(),
            lyrics_mode: true,
            language: Language::En,
            language_chosen: false,
            autostart_asked: false,
            pages: PageToggles::default(),
            default_page: DefaultPage::Remember,
            notices: NoticeToggles::default(),
            huds: HudToggles::default(),
            hover: HoverOpen::Normal,
            lift_on_hover: true,
            right_click: RightClick::Minimal,
            mascot_after_s: 90,
            mascot_kind: MascotKind::Bolitas,
            mascot_always: false,
            lyrics_online: true,
            lyrics_sponsorblock: true,
            lyrics_netease: true,
            lyrics_translation: true,
            equalizer: true,
            video_thumb: true,
            music_border_width: MUSIC_BORDER_DEFAULT,
            lyrics_sync_offset: 0,
            clock_date: false,
            closed_song_title: false,
            closed_lyrics: false,
            time_format: TimeFormat::System,
            date_format: DateFormat::Full,
            todo: TodoSettings::default(),
            style: Style::Classic,
            shape: NotchShape::Classic,
            anchor: NotchAnchor::TopCenter,
            offset_x: 0,
            offset_y: 0,
            frost_native_backdrop: false,
            frost_glass: GlassPrefs::defaults(Style::Frost),
            liquid_glass: GlassPrefs::defaults(Style::Liquid),
            devices: DeviceSettings::default(),
            keep_clipboard: false,
            landrop_save_dir: String::new(),
            show_lunar: false,
            lunar_planner: false,
            lunar_dashboard: false,
            lunar_closed: false,
            weather_enabled: true,
            weather_city: String::new(),
            telemetry_enabled: true,
            audd_api_key: String::new(),
            capture: CaptureSettings::default(),
        }
    }
}

pub const SCALE_MIN: f32 = 0.8;
pub const SCALE_MAX: f32 = 1.6;
pub const MUSIC_BORDER_MIN: f32 = 0.0;
pub const MUSIC_BORDER_MAX: f32 = 5.0;
pub const MUSIC_BORDER_DEFAULT: f32 = 1.5;
pub const LYRICS_SYNC_MIN: i32 = -50;
pub const LYRICS_SYNC_MAX: i32 = 50;
pub const LYRICS_SYNC_STEP_S: f64 = 0.1;
/// Các mốc thời gian chờ trước khi hiện linh vật (spec cài đặt, 5.3).
pub const MASCOT_AFTER_OPTIONS: [u32; 4] = [30, 60, 90, 180];

/// Các dịch vụ cần phải chạy với bộ cài đặt này (spec cài đặt, 5.4; D104):
/// phần nào tắt thì không tốn tài nguyên.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceNeeds {
    /// Các phiên đa phương tiện: trang Nhạc hoặc bộ cân bằng âm thanh.
    pub media: bool,
    /// Âm lượng chính (Core Audio): HUD âm lượng hoặc trang Nhạc (thanh chỉnh
    /// âm lượng của nó) (O29).
    pub audio: bool,
    /// Tải lời bài hát từ LRCLIB.
    pub lyrics: bool,
    /// Trình theo dõi Bluetooth cho thông báo tai nghe.
    pub bluetooth: bool,
    /// Thông báo Internet.
    pub network: bool,
    /// Luồng WMI cho HUD độ sáng.
    pub brightness: bool,
    /// Hook bàn phím cho Caps Lock và ngôn ngữ.
    pub keys: bool,
    /// Các dịch vụ pin thiết bị (HID, tay cầm).
    pub devices: bool,
    /// Trình lắng nghe bảng nhớ tạm (`AddClipboardFormatListener`, D142).
    pub clipboard: bool,
    /// Dịch vụ Thời tiết (chỉ chạy khi bật cả Thời tiết và trang Dashboard).
    pub weather: bool,
    /// Dịch vụ giám sát hệ thống CPU/RAM/GPU/Mạng (chỉ chạy khi bật cả công tắc và Dashboard).
    pub telemetry: bool,
    /// Theo dõi toast thông báo ứng dụng Windows qua UI Automation.
    pub app_notifications: bool,
}

pub fn needs(s: &Settings) -> ServiceNeeds {
    ServiceNeeds {
        media: s.pages.music || s.equalizer || s.closed_song_title || s.closed_lyrics,
        audio: s.huds.volume || s.pages.music,
        lyrics: (s.pages.music || s.closed_lyrics) && s.lyrics_online,
        bluetooth: s.notices.headphones || s.devices.enabled,
        network: s.notices.network,
        brightness: s.huds.brightness,
        keys: s.huds.caps_lock || s.huds.language,
        devices: s.devices.enabled,
        clipboard: s.pages.clipboard,
        weather: s.weather_enabled && s.pages.dashboard,
        telemetry: s.telemetry_enabled && s.pages.dashboard,
        app_notifications: s.notices.app_notifications,
    }
}

/// Màn hình được chọn trong số các màn hình đang kết nối, dạng (id, tên,
/// màn hình chính): ưu tiên theo id, rồi theo tên, rồi màn hình chính (D103).
pub fn choose_monitor<'a>(choice: &MonitorChoice, connected: &'a [(String, String, bool)]) -> Option<&'a (String, String, bool)> {
    let primary = || connected.iter().find(|d| d.2).or_else(|| connected.first());
    match choice {
        MonitorChoice::Primary => primary(),
        MonitorChoice::Named(name) => connected.iter().find(|d| &d.1 == name).or_else(primary),
        MonitorChoice::Device { id, name } => connected
            .iter()
            .find(|d| &d.0 == id)
            .or_else(|| connected.iter().find(|d| &d.1 == name))
            .or_else(primary),
    }
}

/// Màn hình tiếp theo màn hình của notch trong các màn hình đang kết nối
/// (theo thứ tự của Windows, giống số thứ tự trong Cài đặt > Màn hình; từ
/// màn hình cuối quay lại màn hình đầu), hoặc `None` nếu không có màn hình
/// khác (D135).
pub fn next_monitor(choice: &MonitorChoice, connected: &[(String, String, bool)]) -> Option<MonitorChoice> {
    if connected.len() < 2 {
        return None;
    }
    let now = choose_monitor(choice, connected)?;
    let at = connected.iter().position(|d| d == now)?;
    let (id, name, _) = &connected[(at + 1) % connected.len()];
    Some(MonitorChoice::Device {
        id: id.clone(),
        name: name.clone(),
    })
}

impl Settings {
    /// Chọn kiểu giao diện cho notch. Không tự động bật "Ẩn khi chụp màn hình"
    /// khi chọn Kính mờ hoặc Kính lỏng; tùy chọn đó mặc định tắt và chỉ đổi khi
    /// người dùng tự bật.
    pub fn choose_style(&mut self, style: Style) {
        self.style = style;
    }

    /// Cài đặt kính của `style`, nếu là kiểu kính.
    pub fn glass_prefs(&self, style: Style) -> Option<&GlassPrefs> {
        match style {
            Style::Frost => Some(&self.frost_glass),
            Style::Liquid => Some(&self.liquid_glass),
            Style::Classic | Style::Smoke | Style::Light => None,
        }
    }

    pub fn glass_prefs_mut(&mut self, style: Style) -> Option<&mut GlassPrefs> {
        match style {
            Style::Frost => Some(&mut self.frost_glass),
            Style::Liquid => Some(&mut self.liquid_glass),
            Style::Classic | Style::Smoke | Style::Light => None,
        }
    }

    /// Tệp được ghi bởi một phiên bản ứng dụng mới hơn: vẫn đọc được (serde bỏ
    /// qua trường lạ) nhưng không được ghi đè lên.
    pub fn from_a_newer_version(&self) -> bool {
        self.settings_version > SETTINGS_VERSION
    }

    /// Giới hạn những giá trị vượt ngưỡng và cập nhật phiên bản lược đồ
    /// (spec cài đặt, 5.4; D103).
    pub fn sanitized(mut self) -> Self {
        self.settings_version = SETTINGS_VERSION;
        if self.show_lunar {
            if !self.lunar_planner && !self.lunar_dashboard && !self.lunar_closed {
                self.lunar_planner = true;
                self.lunar_dashboard = true;
                self.lunar_closed = true;
            }
            self.show_lunar = false;
        }
        self.frost_glass = self.frost_glass.clamped(Style::Frost);
        self.liquid_glass = self.liquid_glass.clamped(Style::Liquid);
        self.scale = if self.scale.is_finite() {
            self.scale.clamp(SCALE_MIN, SCALE_MAX)
        } else {
            1.0
        };
        self.music_border_width = if self.music_border_width.is_finite() {
            self.music_border_width.clamp(MUSIC_BORDER_MIN, MUSIC_BORDER_MAX)
        } else {
            MUSIC_BORDER_DEFAULT
        };
        self.lyrics_sync_offset = self.lyrics_sync_offset.clamp(LYRICS_SYNC_MIN, LYRICS_SYNC_MAX);
        self.offset_x = self.offset_x.clamp(-2000, 2000);
        self.offset_y = self.offset_y.clamp(0, 1200);
        let p = &mut self.pomodoro;
        p.focus_min = p.focus_min.clamp(1, 120);
        p.short_min = p.short_min.clamp(1, 60);
        p.long_min = p.long_min.clamp(1, 60);
        p.long_every = p.long_every.min(8);
        let d = &mut self.devices;
        d.low_threshold = d.low_threshold.clamp(LOW_THRESHOLD_RANGE.0, LOW_THRESHOLD_RANGE.1);
        let mut seen = Vec::with_capacity(d.hidden.len());
        for id in std::mem::take(&mut d.hidden) {
            if !id.is_empty() && !seen.contains(&id) {
                seen.push(id);
            }
        }
        d.hidden = seen;
        for n in [&mut p.focus_name, &mut p.short_name, &mut p.long_name] {
            *n = clean_name(n);
        }
        let w = &mut self.water;
        w.every_min = w.every_min.clamp(15, 240);
        w.goal_ml = w.goal_ml.clamp(250, 5_000);
        w.sip_ml = w.sip_ml.clamp(50, 1_000);
        w.from_hour = w.from_hour.min(24);
        w.to_hour = w.to_hour.min(24);
        if w.from_hour > w.to_hour {
            std::mem::swap(&mut w.from_hour, &mut w.to_hour);
        }
        if w.from_hour == w.to_hour {
            let d = WaterSettings::default();
            w.from_hour = d.from_hour;
            w.to_hour = d.to_hour;
        }
        self.todo.snooze_min = self.todo.snooze_min.clamp(1, 60);
        self.mascot_after_s = *MASCOT_AFTER_OPTIONS
            .iter()
            .min_by_key(|o| o.abs_diff(self.mascot_after_s))
            .unwrap_or(&90);
        if !self.mascot {
            self.mascot_always = false;
        }
        if self.closed_lyrics && self.closed_song_title {
            self.closed_song_title = false;
        }
        let pg = &self.pages;
        if !(pg.music || pg.pomodoro || pg.water || pg.shelf || pg.todo || pg.devices || pg.clipboard || pg.dashboard) {
            self.pages.music = true;
        }
        self.weather_city = self.weather_city.chars().filter(|c| !c.is_control()).take(64).collect();
        self.audd_api_key = self.audd_api_key.trim().chars().filter(|c| !c.is_control()).take(128).collect();
        if !self.pages.is_on(self.default_page) {
            self.default_page = DefaultPage::Remember;
        }
        let norm_hk = |s: &str| {
            let t = s.trim();
            if t.is_empty() {
                String::new()
            } else {
                crate::capture::hotkey::normalize_combo(t).unwrap_or_default()
            }
        };
        self.capture.hotkey_capture = norm_hk(&self.capture.hotkey_capture);
        self.capture.hotkey_with_notch = norm_hk(&self.capture.hotkey_with_notch);
        if !matches!(self.capture.ocr_lang.as_str(), "auto" | "vi" | "cjk" | "ko" | "cyr" | "th") {
            self.capture.ocr_lang = "auto".to_string();
        }
        self.capture.record_fps = if self.capture.record_fps >= 60 { 60 } else { 30 };
        self.capture.record_save_dir = self
            .capture
            .record_save_dir
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(512)
            .collect();
        self.landrop_save_dir = self.landrop_save_dir.trim().chars().filter(|c| !c.is_control()).take(512).collect();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_admin_helper_defaults_false_and_prompts_only_for_single_key() {
        let def = Settings::default();
        assert_eq!(def.capture.hotkey_capture, "ctrl+alt+z");
        assert_eq!(def.capture.hotkey_with_notch, "ctrl+shift+z");
        assert!(!def.capture.admin_helper);
        assert!(!def.capture.admin_helper_asked);
        assert!(!should_prompt_admin_helper(false, &def.capture));
        assert!(!should_prompt_admin_helper(true, &def.capture));

        // Bật admin_helper với tổ hợp nhiều phím thì không cần tự hỏi UAC.
        let mut multi_on = Settings::default();
        multi_on.capture.admin_helper = true;
        assert!(!should_prompt_admin_helper(false, &multi_on.capture));

        // Chỉ hỏi UAC khi có phím đơn và chưa từng hỏi.
        let mut single_on = Settings::default();
        single_on.capture.admin_helper = true;
        single_on.capture.hotkey_with_notch = "prtsc".to_string();
        assert!(should_prompt_admin_helper(false, &single_on.capture));
        assert!(!should_prompt_admin_helper(true, &single_on.capture));

        let json = serde_json::to_string(&single_on).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert!(back.capture.admin_helper);
        assert!(!back.capture.admin_helper_asked);

        let mut asked_on = single_on;
        asked_on.capture.admin_helper_asked = true;
        assert!(!should_prompt_admin_helper(false, &asked_on.capture));

        let missing: Settings = serde_json::from_str(r#"{}"#).unwrap();
        assert!(!missing.capture.admin_helper);
        assert!(!missing.capture.admin_helper_asked);
        let invalid: Settings = serde_json::from_str(r#"{"capture":{"admin_helper":"yes","admin_helper_asked":123}}"#).unwrap();
        assert!(!invalid.capture.admin_helper);
        assert!(!invalid.capture.admin_helper_asked);
    }

    #[test]
    fn default_page_defaults_round_trips_falls_back_and_sanitizes() {
        assert_eq!(Settings::default().default_page, DefaultPage::Remember);
        for dp in DefaultPage::ALL {
            let mut s = Settings::default();
            s.default_page = dp;
            let json = serde_json::to_string(&s).unwrap();
            let back: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(back.default_page, dp);
            if let Some(k) = dp.page_key() {
                assert!(PAGE_KEYS.contains(&k), "unknown key {k}");
                assert_eq!(DefaultPage::from_page_key(k), Some(dp));
            } else {
                assert_eq!(dp, DefaultPage::Remember);
            }
        }
        let missing: Settings = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(missing.default_page, DefaultPage::Remember);
        let invalid: Settings = serde_json::from_str(r#"{"default_page":"nope"}"#).unwrap();
        assert_eq!(invalid.default_page, DefaultPage::Remember);

        let mut s = Settings::default();
        s.default_page = DefaultPage::Water;
        s.pages.water = false;
        assert_eq!(s.sanitized().default_page, DefaultPage::Remember);
    }

    #[test]
    fn notch_shape_defaults_round_trips_and_falls_back() {
        assert_eq!(Settings::default().shape, NotchShape::Classic);
        for shape in [NotchShape::Classic, NotchShape::Floating] {
            let mut s = Settings::default();
            s.shape = shape;
            let json = serde_json::to_string(&s).unwrap();
            let back: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(back.shape, shape);
        }
        let missing: Settings = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(missing.shape, NotchShape::Classic);
        let invalid: Settings = serde_json::from_str(r#"{"shape":"Nope"}"#).unwrap();
        assert_eq!(invalid.shape, NotchShape::Classic);
    }

    #[test]
    fn mascot_kind_defaults_round_trips_and_falls_back() {
        assert_eq!(Settings::default().mascot_kind, MascotKind::Bolitas);
        for kind in MascotKind::ALL {
            let mut s = Settings::default();
            s.mascot_kind = kind;
            let json = serde_json::to_string(&s).unwrap();
            let back: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(back.mascot_kind, kind);
        }
        let missing: Settings = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(missing.mascot_kind, MascotKind::Bolitas);
        let unknown: Settings = serde_json::from_str(r#"{"mascot_kind":"Unknown"}"#).unwrap();
        assert_eq!(unknown.mascot_kind, MascotKind::Bolitas);
        assert!(!Settings::default().mascot_always);
        let mut s = Settings {
            mascot: false,
            mascot_always: true,
            ..Settings::default()
        };
        s = s.sanitized();
        assert!(!s.mascot_always);
    }

    #[test]
    fn defaults_match_spec() {
        let s = Settings::default();
        assert!(s.video_thumb);
        assert!(!s.closed_song_title);
        assert_eq!(s.music_border_width, MUSIC_BORDER_DEFAULT);
        assert_eq!(
            (
                s.water.goal_ml,
                s.water.sip_ml,
                s.water.every_min,
                s.water.from_hour,
                s.water.to_hour
            ),
            (1500, 250, 60, 9, 18)
        );
        assert_eq!((s.pomodoro.focus_min, s.pomodoro.short_min, s.pomodoro.long_min), (25, 5, 15));
        assert!(s.autostart && s.mascot && s.hide_fullscreen && !s.minimal);
        assert!(!s.hide_in_capture, "notch xuất hiện trong ảnh chụp màn hình trừ khi yêu cầu ẩn");
        assert_eq!(s.scale, 1.0);
        assert_eq!(s.monitor, MonitorChoice::Primary);
        assert_eq!(s.language, Language::En);
        assert!(s.lyrics_mode);
        assert!(!s.lunar_planner && !s.lunar_dashboard && !s.lunar_closed);
    }

    #[test]
    fn legacy_show_lunar_migrates_to_three_toggles() {
        let on: Settings = serde_json::from_str(r#"{"show_lunar":true}"#).unwrap();
        let on = on.sanitized();
        assert!(on.lunar_planner && on.lunar_dashboard && on.lunar_closed);
        let json = serde_json::to_string(&on).unwrap();
        assert!(!json.contains("show_lunar"), "{json}");

        let off: Settings = serde_json::from_str(r#"{"show_lunar":false}"#).unwrap();
        let off = off.sanitized();
        assert!(!off.lunar_planner && !off.lunar_dashboard && !off.lunar_closed);

        let split: Settings = serde_json::from_str(r#"{"lunar_planner":true,"lunar_dashboard":false,"lunar_closed":true}"#).unwrap();
        let split = split.sanitized();
        assert!(split.lunar_planner && !split.lunar_dashboard && split.lunar_closed);
        let round: Settings = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
        assert!(round.lunar_planner && !round.lunar_dashboard && round.lunar_closed);
    }

    #[test]
    fn the_page_order_survives_unknown_repeated_and_missing_keys() {
        let o = PageOrder::from_keys(&["todo", "nope", "music", "todo"]);
        assert_eq!(
            o.keys(),
            ["todo", "music", "pomodoro", "water", "shelf", "devices", "clipboard", "dashboard"]
        );
        let mut s = Settings::default();
        s.pages.order = o;
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            json.contains(r#""order":["todo","music","pomodoro","water","shelf","devices","clipboard","dashboard"]"#),
            "{json}"
        );
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.pages.order, o);
        // Tệp cũ chưa có trường thứ tự sẽ lấy thứ tự mặc định.
        let old: Settings = serde_json::from_str(r#"{"pages": {"music": true}}"#).unwrap();
        assert_eq!(old.pages.order, PageOrder::default());
        let junk: Settings = serde_json::from_str(r#"{"pages": {"order": 7}, "time_format": "Nope"}"#).unwrap();
        assert_eq!(junk.pages.order, PageOrder::default());
        assert_eq!(junk.time_format, TimeFormat::System);
    }

    #[test]
    fn a_page_moves_up_or_down_one_place_and_never_out() {
        let mut o = PageOrder::default();
        o.shift(1, -1);
        assert_eq!(o.keys()[..2], ["pomodoro", "music"]);
        o.shift(0, -1);
        o.shift(7, 1);
        o.shift(9, 1);
        assert_eq!(
            o.keys(),
            ["pomodoro", "music", "water", "shelf", "todo", "devices", "clipboard", "dashboard"]
        );
    }

    #[test]
    fn phase_names_keep_their_spaces_but_not_control_chars_nor_length() {
        let mut s = Settings::default();
        s.pomodoro.focus_name = "Descansa la ".into();
        s.pomodoro.short_name = "a
b	c"
        .into();
        s.pomodoro.long_name = "x".repeat(40);
        s.pomodoro.long_every = 99;
        let s = s.sanitized();
        assert_eq!(s.pomodoro.focus_name, "Descansa la ", "đang được nhập dở");
        assert_eq!(s.pomodoro.short_name, "abc");
        assert_eq!(s.pomodoro.long_name.chars().count(), PHASE_NAME_MAX);
        assert_eq!(s.pomodoro.long_every, 8);
    }

    #[test]
    fn sanitize_clamps_every_number() {
        let mut s = Settings::default();
        s.scale = 3.0;
        s.water.from_hour = 20;
        s.water.to_hour = 8;
        s.water.every_min = 5;
        s.water.goal_ml = 10;
        s.water.sip_ml = 5000;
        s.pomodoro.focus_min = 500;
        s.pomodoro.short_min = 99;
        s.todo.snooze_min = 0;
        s.mascot_after_s = 100;
        s.settings_version = 99;
        let s = s.sanitized();
        assert_eq!(s.scale, 1.6);
        assert_eq!((s.water.from_hour, s.water.to_hour), (8, 20), "hoán đổi cho nhau");
        assert_eq!(s.water.every_min, 15);
        assert_eq!((s.water.goal_ml, s.water.sip_ml), (250, 1000));
        assert_eq!((s.pomodoro.focus_min, s.pomodoro.short_min), (120, 60));
        assert_eq!(s.todo.snooze_min, 1);
        assert_eq!(s.mascot_after_s, 90);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let mut z = Settings::default();
        z.pomodoro.focus_min = 0;
        assert_eq!(z.sanitized().pomodoro.focus_min, 1);
    }

    #[test]
    fn v1_reads_into_v2_without_losing_anything() {
        let json = r#"{"settings_version":1,"minimal":true,"language":"En",
            "pomodoro":{"focus_min":30,"short_min":5,"long_min":15},
            "water":{"goal_ml":2000,"sip_ml":250,"reminders":true,"every_min":60,"from_hour":9,"to_hour":18}}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        let s = s.sanitized();
        assert_eq!((s.pomodoro.focus_min, s.water.goal_ml), (30, 2000));
        assert!(s.minimal);
        assert_eq!(s.pages, PageToggles::default());
        assert!(s.pages.music && s.pages.pomodoro && s.pages.water && s.pages.shelf && s.pages.todo);
        assert!(s.pomodoro.auto_breaks && s.pomodoro.open_on_end && s.pomodoro.sound);
        // Các cài đặt Pomodoro từ trước D126 lấy giá trị mặc định.
        assert_eq!(s.pomodoro.long_every, 4);
        assert!(!s.pomodoro.auto_focus && !s.pomodoro.start_on_launch);
        assert!(s.pomodoro.focus_name.is_empty());
        assert!(!s.language_chosen);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
    }

    #[test]
    fn v2_reads_with_the_notch_in_captures_by_default() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":2,"minimal":true,"style":"Smoke"}"#).unwrap();
        let s = s.sanitized();
        assert!(s.minimal && !s.hide_in_capture);
        assert_eq!(s.style, Style::Smoke);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let glass: Settings = serde_json::from_str(r#"{"settings_version":2,"style":"Liquid"}"#).unwrap();
        assert!(
            !glass.sanitized().hide_in_capture,
            "không tự động ẩn khỏi ảnh chụp dù dùng kiểu kính"
        );
        let on: Settings = serde_json::from_str(r#"{"settings_version":3,"hide_in_capture":true}"#).unwrap();
        assert!(on.hide_in_capture);
        let bad: Settings = serde_json::from_str(r#"{"settings_version":3,"hide_in_capture":"x"}"#).unwrap();
        assert!(!bad.hide_in_capture);
    }

    #[test]
    fn v3_and_v4_keep_hide_in_capture_as_saved() {
        let glass: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Liquid","hide_in_capture":false}"#).unwrap();
        let glass = glass.sanitized();
        assert!(!glass.hide_in_capture);
        assert_eq!(glass.settings_version, SETTINGS_VERSION);
        let glass_absent: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Frost"}"#).unwrap();
        assert!(!glass_absent.sanitized().hide_in_capture);
        let glass_on: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Liquid","hide_in_capture":true}"#).unwrap();
        assert!(glass_on.sanitized().hide_in_capture);
        let plain: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Smoke"}"#).unwrap();
        assert!(!plain.sanitized().hide_in_capture);
        let v4: Settings = serde_json::from_str(r#"{"settings_version":4,"style":"Frost","hide_in_capture":false}"#).unwrap();
        assert!(!v4.sanitized().hide_in_capture);
    }

    #[test]
    fn v4_settings_get_glass_defaults() {
        use crate::glass_prefs::GlassPrefs;
        let s: Settings = serde_json::from_str(r#"{"settings_version":4,"style":"Liquid"}"#).unwrap();
        let s = s.sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert_eq!(s.liquid_glass, GlassPrefs::defaults(Style::Liquid));
        assert_eq!(s.frost_glass, GlassPrefs::defaults(Style::Frost));
        assert_eq!(Settings::default().liquid_glass, GlassPrefs::defaults(Style::Liquid));
        assert_eq!(Settings::default().frost_glass, GlassPrefs::defaults(Style::Frost));
    }

    #[test]
    fn glass_prefs_survive_garbage() {
        use crate::glass_prefs::{GlassPrefs, BLUR};
        let s: Settings =
            serde_json::from_str(r#"{"scale":1.2,"liquid_glass":{"blur":"mucho","rim":1.5,"mode":"Nope"},"frost_glass":{"blur":99}}"#)
                .unwrap();
        let s = s.sanitized();
        let d = GlassPrefs::defaults(Style::Liquid);
        assert_eq!(s.liquid_glass.rim, 1.5);
        assert_eq!(s.liquid_glass.blur, d.blur);
        assert_eq!(s.liquid_glass.mode, d.mode);
        assert_eq!(s.frost_glass.blur, BLUR.max);
        assert_eq!(s.scale, 1.2, "phần còn lại của tệp không bị mất");
        // Không phải object: dùng mặc định mà không làm hỏng quá trình tải.
        let s: Settings = serde_json::from_str(r#"{"liquid_glass":"x","scale":1.1}"#).unwrap();
        assert_eq!(s.liquid_glass, d);
        assert_eq!(s.scale, 1.1);
    }

    #[test]
    fn each_glass_keeps_its_prefs() {
        let mut s = Settings::default();
        s.choose_style(Style::Liquid);
        s.glass_prefs_mut(Style::Liquid).unwrap().blur = 2.0;
        let frost = s.frost_glass;
        s.choose_style(Style::Frost);
        assert_eq!(s.frost_glass, frost);
        assert_eq!(s.glass_prefs(Style::Liquid).unwrap().blur, 2.0);
        assert!(s.glass_prefs(Style::Classic).is_none());
        assert!(s.glass_prefs_mut(Style::Smoke).is_none());
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.liquid_glass.blur, 2.0, "được lưu và đọc lại thành công");
    }

    #[test]
    fn choosing_a_glass_style_does_not_auto_hide_the_notch() {
        let mut s = Settings::default();
        assert!(!s.hide_in_capture);
        s.choose_style(Style::Liquid);
        assert!(s.style == Style::Liquid && !s.hide_in_capture);
        s.choose_style(Style::Frost);
        assert!(s.style == Style::Frost && !s.hide_in_capture);
        s.choose_style(Style::Classic);
        assert!(!s.hide_in_capture);
        s.hide_in_capture = true;
        s.choose_style(Style::Light);
        assert!(s.hide_in_capture);
        s.choose_style(Style::Liquid);
        assert!(s.hide_in_capture);
    }

    #[test]
    fn at_least_one_page_stays_on() {
        let mut s = Settings::default();
        s.pages = PageToggles {
            music: false,
            pomodoro: false,
            water: false,
            shelf: false,
            todo: false,
            devices: false,
            clipboard: false,
            dashboard: false,
            order: PageOrder::default(),
        };
        assert!(s.sanitized().pages.music);
    }

    #[test]
    fn needs_follow_the_toggles() {
        let all = ServiceNeeds {
            media: true,
            audio: true,
            lyrics: true,
            bluetooth: true,
            network: true,
            brightness: true,
            keys: true,
            devices: false,
            clipboard: true,
            weather: true,
            telemetry: true,
            app_notifications: true,
        };
        assert_eq!(needs(&Settings::default()), all);
        let mut s = Settings::default();
        s.pages.music = false;
        assert!(needs(&s).media && !needs(&s).lyrics, "không có Nhạc nhưng vẫn còn bộ cân bằng");
        s.equalizer = false;
        assert!(!needs(&s).media, "chỉ ảnh thu nhỏ không khởi chạy dịch vụ đa phương tiện");
        assert!(s.video_thumb);
        assert!(!s.closed_song_title);
        let mut k = Settings::default();
        k.huds.caps_lock = false;
        k.huds.language = false;
        assert!(!needs(&k).keys);
        k.huds.language = true;
        assert!(needs(&k).keys);
        let mut o = Settings::default();
        o.lyrics_online = false;
        o.notices.headphones = false;
        o.notices.network = false;
        o.huds.brightness = false;
        let n = needs(&o);
        assert!(!n.lyrics && !n.bluetooth && !n.network && !n.brightness && n.media);
        let mut v = Settings::default();
        v.huds.volume = false;
        assert!(needs(&v).audio, "trang Nhạc có điều khiển âm lượng riêng");
        v.pages.music = false;
        assert!(!needs(&v).audio, "không có HUD và không có Nhạc thì không cần dịch vụ âm lượng");
    }

    #[test]
    fn music_border_width_is_clamped() {
        let s = Settings {
            music_border_width: -2.0,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.music_border_width, MUSIC_BORDER_MIN);

        let s = Settings {
            music_border_width: 9.0,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.music_border_width, MUSIC_BORDER_MAX);

        let s = Settings {
            music_border_width: f32::NAN,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.music_border_width, MUSIC_BORDER_DEFAULT);
    }

    #[test]
    fn hover_delays() {
        assert_eq!(HoverOpen::Fast.open_delay_s(), Some(0.06));
        assert_eq!(HoverOpen::Normal.open_delay_s(), Some(0.12));
        assert_eq!(HoverOpen::Slow.open_delay_s(), Some(0.30));
        assert_eq!(HoverOpen::ClickOnly.open_delay_s(), None);
        assert_eq!(Settings::default().hover, HoverOpen::Normal);
    }

    #[test]
    fn a_missing_monitor_falls_back_and_is_kept() {
        let dev = |id: &str, name: &str, primary: bool| (id.to_string(), name.to_string(), primary);
        let want = MonitorChoice::Device {
            id: "A".into(),
            name: r"\.\DISPLAY2".into(),
        };
        let only_b = [dev("B", r"\.\DISPLAY1", true)];
        assert_eq!(choose_monitor(&want, &only_b).unwrap().0, "B");
        let both = [dev("B", r"\.\DISPLAY1", true), dev("A", r"\.\DISPLAY3", false)];
        assert_eq!(choose_monitor(&want, &both).unwrap().0, "A", "theo id dù tên thay đổi");
        let named = MonitorChoice::Named(r"\.\DISPLAY3".into());
        assert_eq!(choose_monitor(&named, &both).unwrap().0, "A");
        assert_eq!(choose_monitor(&MonitorChoice::Primary, &both).unwrap().0, "B");
        assert!(choose_monitor(&MonitorChoice::Primary, &[]).is_none());
    }

    #[test]
    fn right_click_minimizes_by_default_and_reads_leniently() {
        assert_eq!(Settings::default().right_click, RightClick::Minimal);
        let s: Settings = serde_json::from_str(r#"{"right_click":"NextTab"}"#).unwrap();
        assert_eq!(s.right_click, RightClick::NextTab);
        let legacy: Settings = serde_json::from_str(r#"{"right_click":"NextMonitor"}"#).unwrap();
        assert_eq!(legacy.right_click, RightClick::NextTab);
        let s: Settings = serde_json::from_str(r#"{"right_click":"Sideways"}"#).unwrap();
        assert_eq!(s.right_click, RightClick::Minimal);
    }

    #[test]
    fn next_monitor_cycles_through_the_connected_ones() {
        let dev = |id: &str, name: &str, primary: bool| (id.to_string(), name.to_string(), primary);
        let three = [
            dev("A", r"\.\DISPLAY1", true),
            dev("B", r"\.\DISPLAY2", false),
            dev("C", r"\.\DISPLAY3", false),
        ];
        let on = |id: &str, name: &str| MonitorChoice::Device {
            id: id.into(),
            name: name.into(),
        };
        // Từ màn hình chính (hoặc đang theo nó) chuyển sang màn hình tiếp theo trong danh sách.
        assert_eq!(next_monitor(&MonitorChoice::Primary, &three), Some(on("B", r"\.\DISPLAY2")));
        assert_eq!(next_monitor(&on("B", r"\.\DISPLAY2"), &three), Some(on("C", r"\.\DISPLAY3")));
        // Từ màn hình cuối quay lại màn hình đầu.
        assert_eq!(next_monitor(&on("C", r"\.\DISPLAY3"), &three), Some(on("A", r"\.\DISPLAY1")));
        // Màn hình không còn kết nối được coi như màn hình chính.
        assert_eq!(next_monitor(&on("Z", r"\.\DISPLAY9"), &three), Some(on("B", r"\.\DISPLAY2")));
        // Chỉ có một màn hình (hoặc không có) thì không chuyển đi đâu được.
        assert_eq!(next_monitor(&MonitorChoice::Primary, &three[..1]), None);
        assert_eq!(next_monitor(&MonitorChoice::Primary, &[]), None);
    }

    #[test]
    fn an_impossible_value_falls_back_to_default() {
        let s: Settings = serde_json::from_str(
            r#"{"settings_version":2,"hover":"Sideways","style":7,"pomodoro":{"focus_min":"x"},"huds":{"volume":false}}"#,
        )
        .unwrap();
        assert_eq!(s.hover, HoverOpen::Normal);
        assert_eq!(s.style, Style::Classic);
        assert_eq!(s.pomodoro.focus_min, 25);
        assert!(!s.huds.volume && s.huds.brightness);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":1,"minimal":true}"#).unwrap();
        assert!(s.minimal);
        assert_eq!(s.water.goal_ml, 1500);
        assert_eq!(s.monitor, MonitorChoice::Primary);
        assert!(!s.follow_rusty_skin, "tệp cũ không tự theo skin");
        let s: Settings = serde_json::from_str(r#"{"follow_rusty_skin":true}"#).unwrap();
        assert!(s.follow_rusty_skin);
        let s: Settings = serde_json::from_str(r#"{"follow_rusty_skin":"sí"}"#).unwrap();
        assert!(!s.follow_rusty_skin, "giá trị không hợp lệ thì lấy mặc định");
    }

    #[test]
    fn v5_file_keeps_devices_off() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":5,"notices":{"headphones":false}}"#).unwrap();
        let s = s.sanitized();
        assert!(!s.devices.enabled);
        assert!(s.devices.in_bar && s.devices.low_alert);
        assert_eq!(s.devices.low_threshold, 15);
        assert!(!s.pages.devices);
        let n = needs(&s);
        assert!(!n.devices);
        assert_eq!(n.bluetooth, s.notices.headphones);
        assert_eq!(s.settings_version, 6);
    }

    #[test]
    fn v5_order_gets_devices_last() {
        let s: Settings =
            serde_json::from_str(r#"{"settings_version":5,"pages":{"order":["todo","music","pomodoro","water","shelf","apps"]}}"#).unwrap();
        assert_eq!(s.pages.order.keys().first(), Some(&"todo"));
        assert_eq!(s.pages.order.keys().last(), Some(&"dashboard"));
        assert_eq!(s.pages.order.keys()[5], "devices");
    }

    #[test]
    fn compute_surface_origin_handles_all_anchors_and_clamps() {
        let mon = (0, 0, 1920, 1080);
        assert_eq!(
            compute_surface_origin(mon, (400, 100), NotchAnchor::TopCenter, (0, 0), false),
            (760, 0)
        );
        assert_eq!(
            compute_surface_origin(mon, (400, 100), NotchAnchor::TopLeft, (0, 0), false),
            (12, 0)
        );
        assert_eq!(
            compute_surface_origin(mon, (400, 100), NotchAnchor::TopRight, (0, 0), false),
            (1508, 0)
        );
        assert_eq!(
            compute_surface_origin(mon, (400, 100), NotchAnchor::TopLeft, (-999, 50), true),
            (0, 50)
        );
        let legacy: Settings = serde_json::from_str(r#"{"anchor":"BottomCenter"}"#).unwrap();
        assert_eq!(legacy.anchor, NotchAnchor::TopCenter);
    }

    #[test]
    fn a_file_from_the_apps_drawer_era_loads_without_it() {
        // D146: ngăn kéo ứng dụng đã bị gỡ bỏ. Trang, công tắc và danh sách
        // của nó bị bỏ qua khi đọc và không được ghi lại.
        let s: Settings = serde_json::from_str(
            r#"{"settings_version":6,"pages":{"apps":true,"shelf":false,"order":["apps","todo","music"]},
                "apps":{"items":[{"path":"C:\\x\\A.lnk","name":"A"}]}}"#,
        )
        .unwrap();
        let s = s.sanitized();
        assert!(!s.pages.shelf, "các cài đặt trang khác vẫn được giữ lại");
        assert_eq!(s.pages.order.keys()[..2], ["todo", "music"]);
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("apps"), "{json}");
    }

    #[test]
    fn a_file_without_the_clipboard_gets_it_on_and_unsaved() {
        // D142: trang mới mặc định được bật và nằm ở cuối; lịch sử không lưu
        // xuống đĩa cho đến khi được yêu cầu.
        let s: Settings = serde_json::from_str(r#"{"settings_version":6,"pages":{"music":true}}"#).unwrap();
        let s = s.sanitized();
        assert!(s.pages.clipboard);
        assert!(!s.keep_clipboard);
        assert!(needs(&s).clipboard);
        let mut off = s.clone();
        off.pages.clipboard = false;
        assert!(!needs(&off).clipboard, "khi tắt, không có gì lắng nghe bảng nhớ tạm");
        let s: Settings = serde_json::from_str(r#"{"pages":{"clipboard":"x"},"keep_clipboard":3}"#).unwrap();
        assert!(s.pages.clipboard && !s.keep_clipboard, "giá trị không hợp lệ thì lấy mặc định");
    }

    #[test]
    fn threshold_is_clamped() {
        let mut s = Settings::default();
        s.devices.low_threshold = 2;
        assert_eq!(s.clone().sanitized().devices.low_threshold, 5);
        s.devices.low_threshold = 90;
        assert_eq!(s.sanitized().devices.low_threshold, 50);
    }

    #[test]
    fn hidden_ids_are_cleaned() {
        let mut s = Settings::default();
        s.devices.hidden = vec!["ctr:a".into(), "".into(), "ctr:a".into(), "ctr:b".into()];
        assert_eq!(s.sanitized().devices.hidden, vec!["ctr:a".to_string(), "ctr:b".to_string()]);
    }

    #[test]
    fn devices_need_bluetooth() {
        let mut s = Settings::default();
        s.notices.headphones = false;
        s.devices.enabled = true;
        let n = needs(&s);
        assert!(n.devices && n.bluetooth);
    }

    #[test]
    fn round_trip_v6() {
        let mut s = Settings::default();
        s.devices.enabled = true;
        s.devices.hidden = vec!["hid:046D:C52B".into()];
        s.pages.devices = true;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn round_trips_through_json() {
        let mut s = Settings::default();
        s.monitor = MonitorChoice::Named(r"\\.\DISPLAY2".into());
        s.language = Language::Vi;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn a_file_from_a_newer_version_is_recognised() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":7,"future_field":true}"#).unwrap();
        assert!(s.from_a_newer_version());
        assert!(!Settings::default().from_a_newer_version());
        // Làm sạch không xóa bằng chứng trước khi ứng dụng quyết định không ghi.
        assert!(!s.clone().sanitized().from_a_newer_version());
    }

    #[test]
    fn closed_lyrics_defaults_round_trips_and_requests_services() {
        let mut s = Settings::default();
        assert!(!s.closed_lyrics);
        s.pages.music = false;
        s.equalizer = false;
        s.closed_song_title = false;
        s.lyrics_online = true;
        assert!(!needs(&s).media);
        assert!(!needs(&s).lyrics);

        s.closed_lyrics = true;
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert!(back.closed_lyrics);
        assert!(needs(&back).media);
        assert!(needs(&back).lyrics);

        s.lyrics_online = false;
        assert!(needs(&s).media);
        assert!(!needs(&s).lyrics);
    }

    #[test]
    fn closed_song_title_and_closed_lyrics_are_mutually_exclusive() {
        let mut both = Settings::default();
        both.closed_song_title = true;
        both.closed_lyrics = true;
        let sanitized = both.sanitized();
        assert!(sanitized.closed_lyrics);
        assert!(!sanitized.closed_song_title);

        for (title, lyrics) in [(true, false), (false, true), (false, false)] {
            let mut s = Settings::default();
            s.closed_song_title = title;
            s.closed_lyrics = lyrics;
            let back = s.sanitized();
            assert_eq!(back.closed_song_title, title);
            assert_eq!(back.closed_lyrics, lyrics);
        }
    }

    #[test]
    fn lyrics_sync_offset_defaults_round_trips_and_clamps() {
        assert_eq!(LYRICS_SYNC_MIN, -50);
        assert_eq!(LYRICS_SYNC_MAX, 50);
        assert_eq!(Settings::default().lyrics_sync_offset, 0);
        for v in [LYRICS_SYNC_MIN, -5, 0, 7, LYRICS_SYNC_MAX] {
            let mut s = Settings::default();
            s.lyrics_sync_offset = v;
            let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
            assert_eq!(back.lyrics_sync_offset, v);
        }
        let bad: Settings = serde_json::from_str(r#"{"lyrics_sync_offset":"oops"}"#).unwrap();
        assert_eq!(bad.lyrics_sync_offset, 0);
        let mut high = Settings::default();
        high.lyrics_sync_offset = 51;
        assert_eq!(high.sanitized().lyrics_sync_offset, LYRICS_SYNC_MAX);
        let mut low = Settings::default();
        low.lyrics_sync_offset = -51;
        assert_eq!(low.sanitized().lyrics_sync_offset, LYRICS_SYNC_MIN);
    }

    #[test]
    fn record_settings_defaults_and_sanitization() {
        let def = Settings::default();
        assert!(def.capture.record_cursor);
        assert!(def.capture.record_border);
        assert_eq!(def.capture.record_fps, 30);
        assert_eq!(def.capture.record_save_dir, "");
        assert!(def.capture.record_add_to_shelf);
        assert!(def.capture.record_show_notch);
        assert!(def.capture.record_system_audio);
        assert!(!def.capture.record_mic_audio);

        let legacy: Settings = serde_json::from_str(r#"{"capture":{"ocr_lang":"vi"}}"#).unwrap();
        assert!(legacy.capture.record_cursor);
        assert!(legacy.capture.record_border);
        assert_eq!(legacy.capture.record_fps, 30);
        assert_eq!(legacy.capture.record_save_dir, "");
        assert!(legacy.capture.record_add_to_shelf);
        assert!(legacy.capture.record_show_notch);
        assert!(legacy.capture.record_system_audio);
        assert!(!legacy.capture.record_mic_audio);

        let mut s = Settings::default();
        s.capture.record_fps = 15;
        s.capture.record_save_dir = "  C:\\Videos\n\tRec  ".to_string();
        s.capture.record_show_notch = false;
        s.capture.record_system_audio = false;
        s.capture.record_mic_audio = true;
        let mut clean = s.sanitized();
        assert_eq!(clean.capture.record_fps, 30);
        assert_eq!(clean.capture.record_save_dir, "C:\\VideosRec");
        let mut ld = Settings::default();
        assert_eq!(ld.landrop_save_dir, "");
        ld.landrop_save_dir = "  D:\\Phone\n\tDrop  ".to_string();
        let ld_clean = ld.sanitized();
        assert_eq!(ld_clean.landrop_save_dir, "D:\\PhoneDrop");
        assert!(!clean.capture.record_show_notch);
        assert!(!clean.capture.record_system_audio);
        assert!(clean.capture.record_mic_audio);
        let back: Settings = serde_json::from_str(&serde_json::to_string(&clean).unwrap()).unwrap();
        assert!(!back.capture.record_show_notch);
        assert!(!back.capture.record_system_audio);
        assert!(back.capture.record_mic_audio);

        clean.capture.record_fps = 120;
        assert_eq!(clean.sanitized().capture.record_fps, 60);
    }
}
