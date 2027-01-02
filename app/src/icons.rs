//! Biểu tượng vector vẽ trên lưới 24×24 bằng dữ liệu SVG path (tự vẽ gốc).
//!
//! Phần nét viền dùng nét dày 2 đơn vị bo tròn đầu; phần tô đặc là khối liền.
//! Hình học chỉ được phân tích một lần và lưu đệm trong [`crate::gfx::Gfx`].
// Những biểu tượng chưa dùng sẽ được dùng trong các kế hoạch tiếp theo (Âm nhạc, Shelf, cài đặt).
#![allow(dead_code)]

pub const STROKE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Music,
    Lyrics,
    Timer,
    Target,
    Hourglass,
    Coffee,
    Contrast,
    Sunset,
    Plane,
    Leaf,
    Scales,
    Power,
    Devices,
    Wired,
    Usb,
    Laptop,
    Tray,
    ListChecks,
    Check,
    CheckCircle,
    Circle,
    Plus,
    Minus,
    Close,
    Clipboard,
    Copy,
    Calendar,
    Clock,
    Battery,
    Bolt,
    Bluetooth,
    Headphones,
    Volume,
    VolumeLow,
    VolumeMute,
    Pin,
    PinFill,
    Folder,
    File,
    Trash,
    Undo,
    Reset,
    Sliders,
    Open,
    /// Nút Cài đặt trên thanh đầu trang.
    Gear,
    /// Một giọt nước: trang Water.
    Drop,
    /// Dấu chevron: các mũi tên chuyển trang.
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    /// ⤢: mở trình lập kế hoạch.
    Expand,
    /// ⤡: đóng trình lập kế hoạch.
    Collapse,
    /// Wi-Fi: đã có Internet trở lại.
    Wifi,
    /// Wi-Fi gạch chéo: mất Internet.
    WifiOff,
    /// Mặt trời: HUD độ sáng.
    Sun,
    /// Bàn phím: HUD ngôn ngữ.
    Keyboard,
    /// Chuột và tay cầm: pin của các thiết bị (tự vẽ).
    Mouse,
    Gamepad,
    /// ⇪: HUD Caps Lock.
    CapsLock,
    /// Các mục của cửa sổ cài đặt (D108): màn hình, bảng màu,
    /// bốn ô vuông (các trang), chuông (thông báo), khuôn mặt linh vật và "i".
    Monitor,
    Palette,
    Grid,
    Bell,
    Face,
    Info,
    /// Chụp màn hình & công cụ chú thích ảnh chụp.
    Camera,
    Cursor,
    Square,
    ArrowUpRight,
    Slash,
    Pen,
    Highlighter,
    Type,
    Bubble,
    Hash,
    Blur,
    Redo,
    Save,
    ScanText,
    Loupe,
    Search,
    Cloud,
    CloudRain,
    Moon,
    Wind,
    Activity,
    Video,
    Mic,
    MicOff,
    HeadphoneOff,
}

pub struct Part {
    pub d: &'static str,
    pub fill: bool,
}

const fn s(d: &'static str) -> Part {
    Part { d, fill: false }
}

const fn f(d: &'static str) -> Part {
    Part { d, fill: true }
}

const CIRCLE_9: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0";
const SPEAKER: &str = "M4 9.5h3l4.5-4v13L7 14.5H4z";
const WIFI_ARCS: [&str; 3] = [
    "M2.5 9.2a14 14 0 0 1 19 0",
    "M5.8 12.6a9.3 9.3 0 0 1 12.4 0",
    "M9.1 16a4.6 4.6 0 0 1 5.8 0",
];
const WIFI_DOT: &str = "M10.7 19.3a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0";

/// Dựng một lát cắt `&'static [Part]` (khuyến mãi `const` để trả về trực tiếp).
macro_rules! p {
    ($($part:expr),* $(,)?) => {{
        const PARTS: &[Part] = &[$($part),*];
        PARTS
    }};
}

pub fn parts(icon: Icon) -> &'static [Part] {
    use Icon::*;
    match icon {
        Play => p![f("M8 5.6v12.8a1.1 1.1 0 0 0 1.7.93l10-6.4a1.1 1.1 0 0 0 0-1.86l-10-6.4A1.1 1.1 0 0 0 8 5.6z")],
        Pause => p![
            f("M7.2 5h1.6a1.2 1.2 0 0 1 1.2 1.2v11.6a1.2 1.2 0 0 1-1.2 1.2H7.2A1.2 1.2 0 0 1 6 17.8V6.2A1.2 1.2 0 0 1 7.2 5z"),
            f("M15.2 5h1.6a1.2 1.2 0 0 1 1.2 1.2v11.6a1.2 1.2 0 0 1-1.2 1.2h-1.6a1.2 1.2 0 0 1-1.2-1.2V6.2A1.2 1.2 0 0 1 15.2 5z"),
        ],
        Next => p![
            f("M4.5 6.3v11.4a.9.9 0 0 0 1.4.74l8.3-5.7a.9.9 0 0 0 0-1.48L5.9 5.56a.9.9 0 0 0-1.4.74z"),
            f("M17 5.5h1.6a.9.9 0 0 1 .9.9v11.2a.9.9 0 0 1-.9.9H17a.9.9 0 0 1-.9-.9V6.4a.9.9 0 0 1 .9-.9z"),
        ],
        Prev => p![
            f("M19.5 6.3v11.4a.9.9 0 0 1-1.4.74l-8.3-5.7a.9.9 0 0 1 0-1.48l8.3-5.7a.9.9 0 0 1 1.4.74z"),
            f("M5.4 5.5H7a.9.9 0 0 1 .9.9v11.2a.9.9 0 0 1-.9.9H5.4a.9.9 0 0 1-.9-.9V6.4a.9.9 0 0 1 .9-.9z"),
        ],
        Music => p![s("M9 18V5.5l11-2V16"), s("M3 18a3 3 0 1 0 6 0a3 3 0 1 0-6 0"), s("M14 16a3 3 0 1 0 6 0a3 3 0 1 0-6 0")],
        Lyrics => p![
            s("M11 8.5a4.5 4.5 0 1 0 9 0a4.5 4.5 0 1 0-9 0"),
            s("M12.3 5.3l6.4 6.4"),
            s("M11.2 9.7L4.7 17.7a1.15 1.15 0 0 0 1.6 1.6l8-6.5"),
        ],
        Timer => p![s("M4 13a8 8 0 1 0 16 0a8 8 0 1 0-16 0"), s("M12 9v4l2.5 2.5"), s("M10 2.5h4"), s("M19 5.5l1.5 1.5")],
        Target => p![
            s(CIRCLE_9),
            s("M7.5 12a4.5 4.5 0 1 0 9 0a4.5 4.5 0 1 0-9 0"),
            f("M10.7 12a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0"),
        ],
        Hourglass => p![
            s("M6.5 3.5h11"),
            s("M6.5 20.5h11"),
            s("M8 3.5v3.3c0 2.5 4 3.4 4 5.2s-4 2.7-4 5.2v3.3"),
            s("M16 3.5v3.3c0 2.5-4 3.4-4 5.2s4 2.7 4 5.2v3.3"),
        ],
        Contrast => p![s("M3.5 12a8.5 8.5 0 1 0 17 0a8.5 8.5 0 1 0-17 0"), f("M12 3.5a8.5 8.5 0 0 1 0 17z")],
        Sunset => p![
            s("M3 18.5h18"),
            s("M6.5 14.5a5.5 5.5 0 0 1 11 0"),
            s("M12 3.5v2.5"),
            s("M4.3 7.6l1.8 1.8"),
            s("M19.7 7.6l-1.8 1.8"),
        ],
        Plane => p![f(
            "M12 2.5c.9 0 1.5 1 1.5 2.5v4.2l7 4.3v2l-7-2.1v4l2.2 1.7v1.6L12 19.6l-3.7 1.1v-1.6l2.2-1.7v-4l-7 2.1v-2l7-4.3V5c0-1.5.6-2.5 1.5-2.5z"
        )],
        Leaf => p![
            s("M11 20a10 10 0 0 0 10-10 25.9 25.9 0 0 0-1.04-7.281 1 1 0 0 0-1.755-.325C15.833 5.5 13 5.5 9.8 6.1A7 7 0 0 0 11 20"),
            s("M2 21a5 5 0 0 1 2.911-4.544C7.613 15.212 8.351 15.24 11 13"),
        ],
        Scales => p![
            s("M12 3.5V20"),
            s("M7.5 20h9"),
            s("M5.5 6.5h13"),
            s("M2.5 13.5l3-7l3 7"),
            s("M15.5 13.5l3-7l3 7"),
            f("M1.5 13.2h8a4 4 0 0 1-8 0z"),
            f("M14.5 13.2h8a4 4 0 0 1-8 0z"),
        ],
        Power => p![s("M12 3v8.5"), s("M7 6.2a8 8 0 1 0 10 0")],
        Devices => p![
            s("M11.5 17H4A1.5 1.5 0 0 1 2.5 15.5v-7A1.5 1.5 0 0 1 4 7h9"),
            s("M5.8 10.5h.01M8.5 10.5h.01M11.2 10.5h.01"),
            s("M6.3 13.7h4"),
            s("M18 8a3.5 3.5 0 0 1 3.5 3.5v5a3.5 3.5 0 0 1-7 0v-5A3.5 3.5 0 0 1 18 8z"),
            s("M18 11v1.5"),
        ],
        Wired => p![
            s("M15 20l3-3h2a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h2l3 3z"),
            s("M6 8v1.5M10 8v1.5M14 8v1.5M18 8v1.5"),
        ],
        Usb => p![
            s("M5 10h14v5.5a4.5 4.5 0 0 1-4.5 4.5h-5A4.5 4.5 0 0 1 5 15.5z"),
            s("M7.5 10V4h9v6M10.5 6.8v.4M13.5 6.8v.4M12 20v2.5"),
        ],
        Laptop => p![
            s("M6.2 5h11.6a1.4 1.4 0 0 1 1.4 1.4V15H4.8V6.4A1.4 1.4 0 0 1 6.2 5z"),
            s("M2.4 15h19.2v1.4a2.1 2.1 0 0 1-2.1 2.1h-15a2.1 2.1 0 0 1-2.1-2.1z"),
        ],
        Coffee => p![
            s("M5 9h11v5a5 5 0 0 1-5 5h-1a5 5 0 0 1-5-5z"),
            s("M16 10.5h1.5a2.5 2.5 0 0 1 0 5H16"),
            s("M8.5 3.5V6"),
            s("M12 3.5V6"),
        ],
        Tray => p![
            s("M4 13l2.4-7.2a1.6 1.6 0 0 1 1.5-1.1h8.2a1.6 1.6 0 0 1 1.5 1.1L20 13"),
            s("M4 13v5a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5"),
            s("M4 13h4.5l1.5 2.5h4l1.5-2.5H20"),
        ],
        ListChecks => p![
            s("M11 6h9"),
            s("M11 12h9"),
            s("M11 18h9"),
            s("M3.5 6l1.6 1.6L8 4.7"),
            s("M3.5 12l1.6 1.6L8 10.7"),
            s("M4 18h3"),
        ],
        Check => p![s("M5 12.5l4.5 4.5L19 7.5")],
        CheckCircle => p![s(CIRCLE_9), s("M8 12.3l2.8 2.8L16.3 9.5")],
        Circle => p![s(CIRCLE_9)],
        Plus => p![s("M12 5v14"), s("M5 12h14")],
        Minus => p![s("M5 12h14")],
        Close => p![s("M6.5 6.5l11 11"), s("M17.5 6.5l-11 11")],
        Clipboard => p![
            s("M9 3.5h6a1 1 0 0 1 1 1V6a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V4.5a1 1 0 0 1 1-1z"),
            s("M16 5h1.5A1.5 1.5 0 0 1 19 6.5v13a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19.5v-13A1.5 1.5 0 0 1 6.5 5H8"),
        ],
        Copy => p![
            s("M9.5 8.5h9A1.5 1.5 0 0 1 20 10v9.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 8 19.5V10a1.5 1.5 0 0 1 1.5-1.5z"),
            s("M16 8.5v-3A1.5 1.5 0 0 0 14.5 4h-9A1.5 1.5 0 0 0 4 5.5V15a1.5 1.5 0 0 0 1.5 1.5H8"),
        ],
        Calendar => p![
            s("M5.5 5h13A1.5 1.5 0 0 1 20 6.5v12a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-12A1.5 1.5 0 0 1 5.5 5z"),
            s("M4 10h16"),
            s("M8.5 3v4"),
            s("M15.5 3v4"),
        ],
        Clock => p![s(CIRCLE_9), s("M12 7.5V12l3 2")],
        Battery => p![s("M4.5 7h12A1.5 1.5 0 0 1 18 8.5v7a1.5 1.5 0 0 1-1.5 1.5h-12A1.5 1.5 0 0 1 3 15.5v-7A1.5 1.5 0 0 1 4.5 7z"), s("M21 10.5v3")],
        Bolt => p![f("M13.4 2.5L5 13.6h6.2l-1.3 7.9L19 10.4h-6.3z")],
        Bluetooth => p![s("M7 7.5l10 9L12 21V3l5 4.5-10 9")],
        Headphones => p![
            s("M4 18v-5a8 8 0 0 1 16 0v5"),
            s("M4 15.5A1.5 1.5 0 0 1 5.5 14H7a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1H5.5A1.5 1.5 0 0 1 4 19z"),
            s("M20 15.5a1.5 1.5 0 0 0-1.5-1.5H17a1 1 0 0 0-1 1v4.5a1 1 0 0 0 1 1h1.5A1.5 1.5 0 0 0 20 19z"),
        ],
        Volume => p![s(SPEAKER), s("M15 9a4 4 0 0 1 0 6"), s("M17.8 6.5a7.5 7.5 0 0 1 0 11")],
        VolumeLow => p![s(SPEAKER), s("M15 9a4 4 0 0 1 0 6")],
        VolumeMute => p![s(SPEAKER), s("M16 9.5l5 5"), s("M21 9.5l-5 5")],
        Pin => p![s("M9 4h6l-1 5.5 3 3V14H7v-1.5l3-3z"), s("M12 14v6")],
        PinFill => p![f("M9 4h6l-1 5.5 3 3V14H7v-1.5l3-3z"), s("M12 14v6")],
        Folder => p![s("M3.5 7.5A1.5 1.5 0 0 1 5 6h4l2 2h8a1.5 1.5 0 0 1 1.5 1.5v8A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z")],
        File => p![s("M7.5 3H14l5 5v11.5a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 6 19.5v-15A1.5 1.5 0 0 1 7.5 3z"), s("M14 3v5h5")],
        Trash => p![
            s("M4 7h16"),
            s("M9.5 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2"),
            s("M6.5 7l.9 12a1.5 1.5 0 0 0 1.5 1.4h6.2a1.5 1.5 0 0 0 1.5-1.4L17.5 7"),
        ],
        Undo => p![s("M9 14L4.5 9.5 9 5"), s("M4.5 9.5H14a5.5 5.5 0 0 1 0 11h-3")],
        Reset => p![s("M4 12a8 8 0 1 0 2.4-5.7"), s("M4 4v4.5h4.5")],
        Sliders => p![
            s("M4 6h10M18 6h2M16 4v4"),
            s("M4 12h4M12 12h8M10 10v4"),
            s("M4 18h12M20 18h.01M18 16v4"),
        ],
        Open => p![s("M14 4h6v6"), s("M20 4l-9 9"), s("M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10")],
        // Tám răng (đỉnh bán kính 9,5, rãnh bán kính 7) quanh lỗ giữa. Đường viền
        // bắt đầu ở góc răng thay vì giữa đường cong để nét nối không bị nhọn.
        Drop => p![f("M12 2.8s6.6 7 6.6 11.8a6.6 6.6 0 0 1-13.2 0C5.4 9.8 12 2.8 12 2.8z")],
        ChevronLeft => p![s("M14.5 6l-6 6 6 6")],
        Expand => p![s("M14 4h6v6"), s("M20 4l-6 6"), s("M10 20H4v-6"), s("M4 20l6-6")],
        Collapse => p![s("M14 4v6h6"), s("M20 4l-6 6"), s("M4 14h6v6"), s("M4 20l6-6")],
        ChevronRight => p![s("M9.5 6l6 6-6 6")],
        ChevronUp => p![s("M6 14.5l6-6 6 6")],
        ChevronDown => p![s("M6 9.5l6 6 6-6")],
        Wifi => p![s(WIFI_ARCS[0]), s(WIFI_ARCS[1]), s(WIFI_ARCS[2]), f(WIFI_DOT)],
        WifiOff => p![s(WIFI_ARCS[0]), s(WIFI_ARCS[1]), s(WIFI_ARCS[2]), f(WIFI_DOT), s("M4 3.5l16 17")],
        Sun => p![
            s("M8 12a4 4 0 1 0 8 0a4 4 0 1 0-8 0"),
            s("M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2"),
            s("M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"),
        ],
        Keyboard => p![
            s("M4.5 6h15A1.5 1.5 0 0 1 21 7.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 16.5v-9A1.5 1.5 0 0 1 4.5 6z"),
            s("M7 10h.01M10.5 10h.01M14 10h.01M17 10h.01"),
            s("M8 14h8"),
        ],
        CapsLock => p![s("M12 4l7 7.5h-4V15H9v-3.5H5z"), s("M9 19h6")],
        Mouse => p![s("M12 3a5.5 5.5 0 0 1 5.5 5.5v7a5.5 5.5 0 0 1-11 0v-7A5.5 5.5 0 0 1 12 3z"), s("M6.5 10h11M12 3v7")],
        Gamepad => p![
            s("M7.5 7.5h9a4.5 4.5 0 0 1 4.5 4.5v2a3 3 0 0 1-5.3 1.9L14.4 14H9.6l-1.3 1.9A3 3 0 0 1 3 14v-2a4.5 4.5 0 0 1 4.5-4.5z"),
            s("M8 10.5v3M6.5 12h3"),
            s("M15.5 11h.01M17.5 13h.01"),
        ],
        Monitor => p![
            s("M4.5 4.5h15A1.5 1.5 0 0 1 21 6v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 15V6a1.5 1.5 0 0 1 1.5-1.5z"),
            s("M12 16.5v4"),
            s("M8.5 20.5h7"),
        ],
        Palette => p![
            s("M12 3a9 9 0 0 0 0 18c1.1 0 1.8-.7 1.8-1.6c0-.5-.2-.9-.5-1.2c-.3-.3-.5-.7-.5-1.2c0-.9.8-1.7 1.7-1.7h2A4.5 4.5 0 0 0 21 10.8C21 6.5 17 3 12 3z"),
            f("M6.2 12a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0"),
            f("M8.7 7.6a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0"),
            f("M13.7 7.6a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0"),
        ],
        Grid => p![
            s("M5 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z"),
            s("M15 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z"),
            s("M5 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z"),
            s("M15 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z"),
        ],
        Bell => p![s("M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15z"), s("M10 20.5a2 2 0 0 0 4 0")],
        Face => p![
            f("M6.6 9.5a1.9 2.4 0 1 0 3.8 0a1.9 2.4 0 1 0-3.8 0"),
            f("M13.6 9.5a1.9 2.4 0 1 0 3.8 0a1.9 2.4 0 1 0-3.8 0"),
            s("M8.5 16a5 5 0 0 0 7 0"),
        ],
        Info => p![
            s("M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0"),
            s("M12 11v5.5"),
            f("M10.9 7.8a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0-2.2 0"),
        ],
        Camera => p![
            s("M3.5 9A2 2 0 0 1 5.5 7h2.1l1.4-2.2a1 1 0 0 1 .85-.47h4.3a1 1 0 0 1 .85.47L16.4 7h2.1a2 2 0 0 1 2 2v8.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"),
            s("M8.5 13.2a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0-7 0"),
        ],
        Cursor => p![s("M5.5 4l13 5.8-5.6 1.8-2.3 5.7z"), s("M13 11.7l5 5")],
        Square => p![s("M4.5 6.5A2 2 0 0 1 6.5 4.5h11a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2h-11a2 2 0 0 1-2-2z")],
        ArrowUpRight => p![s("M6 18L18 6"), s("M10.5 6H18v7.5")],
        Slash => p![s("M5.5 18.5L18.5 5.5")],
        Pen => p![
            s("M4 20l4.3-.9L19.1 8.3a1.8 1.8 0 0 0 0-2.5l-.9-.9a1.8 1.8 0 0 0-2.5 0L4.9 15.7z"),
            s("M13.5 7.2l3.3 3.3"),
        ],
        Highlighter => p![
            s("M4.5 20h15"),
            s("M9 14.5l6.8-6.8a1.5 1.5 0 0 1 2.1 0l1.4 1.4a1.5 1.5 0 0 1 0 2.1L12.5 18H8.2v-2.8z"),
        ],
        Type => p![s("M5.5 6.5V5h13v1.5"), s("M12 5v14"), s("M9 19h6")],
        Bubble => p![s("M4.5 6.5a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-6.8L6.5 19.5V16a2 2 0 0 1-2-2z")],
        Hash => p![
            s("M3.5 12a8.5 8.5 0 1 0 17 0a8.5 8.5 0 1 0-17 0"),
            s("M12.3 16V8.3l-2 1.4"),
        ],
        Blur => p![
            f("M4.5 4.5h4.2v4.2H4.5z"),
            f("M15.3 4.5h4.2v4.2h-4.2z"),
            f("M9.9 9.9h4.2v4.2H9.9z"),
            f("M4.5 15.3h4.2v4.2H4.5z"),
            f("M15.3 15.3h4.2v4.2h-4.2z"),
            s("M10.4 5h3.2v3.2h-3.2z"),
            s("M5 10.4h3.2v3.2H5z"),
            s("M15.8 10.4H19v3.2h-3.2z"),
            s("M10.4 15.8h3.2V19h-3.2z"),
        ],
        Redo => p![s("M19 9.5l-4-4"), s("M19 9.5l-4 4"), s("M19 9.5H9.5a4.8 4.8 0 0 0 0 9.6H12")],
        Save => p![
            s("M12 4.5v10"),
            s("M8 10.8l4 4 4-4"),
            s("M4.5 16v2.2a1.8 1.8 0 0 0 1.8 1.8h11.4a1.8 1.8 0 0 0 1.8-1.8V16"),
        ],
        ScanText => p![
            s("M4 8.5V6a2 2 0 0 1 2-2h2.5"),
            s("M15.5 4H18a2 2 0 0 1 2 2v2.5"),
            s("M20 15.5V18a2 2 0 0 1-2 2h-2.5"),
            s("M8.5 20H6a2 2 0 0 1-2-2v-2.5"),
            s("M8 9h8"),
            s("M8 12h8"),
            s("M8 15h5"),
        ],
        Loupe => p![
            s("M4.5 11a6.5 6.5 0 1 0 13 0a6.5 6.5 0 1 0-13 0"),
            s("M15.7 15.7L20 20"),
            s("M11 8.5v5"),
            s("M8.5 11h5"),
        ],
        Search => p![
            s("M4.5 11a6.5 6.5 0 1 0 13 0a6.5 6.5 0 1 0-13 0"),
            s("M15.7 15.7L20 20"),
        ],
        Cloud => p![
            s("M7 18h10a4 4 0 0 0 .8-7.9A5.5 5.5 0 0 0 7.2 8.7A3.5 3.5 0 0 0 7 18Z"),
        ],
        Activity => p![
            s("M3 12h4l2.5-6l4 12l2.5-6H21"),
        ],
        Video => p![
            s("M3 7a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"),
            s("M16 10l5-3v10l-5-3Z"),
        ],
        Mic => p![
            s("M9 6a3 3 0 0 1 6 0v6a3 3 0 0 1-6 0Z"),
            s("M5.5 11.5a6.5 6.5 0 0 0 13 0"),
            s("M12 18v3"),
            s("M8.5 21h7"),
        ],
        MicOff => p![
            s("M9 9v3a3 3 0 0 0 5.1 2.1"),
            s("M15 9.3V6a3 3 0 0 0-5.9-.8"),
            s("M5.5 11.5a6.5 6.5 0 0 0 11.2 4.5"),
            s("M18.5 11.5a6.5 6.5 0 0 1-.4 2.2"),
            s("M12 18v3"),
            s("M8.5 21h7"),
            s("M4 4l16 16"),
        ],
        HeadphoneOff => p![
            s("M4 15v-3a8 8 0 0 1 13.7-5.6"),
            s("M19.8 10.6A8 8 0 0 1 20 12v3"),
            s("M4 14h2.5a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5.5A1.5 1.5 0 0 1 4 18.5Z"),
            s("M16.5 16v3a1 1 0 0 0 1 1h1a1.5 1.5 0 0 0 1.5-1.5V15a1 1 0 0 0-1-1h-1"),
            s("M4 4l16 16"),
        ],
        CloudRain => p![
            s("M17.5 15H7a4.5 4.5 0 0 1-.5-8.97A5.5 5.5 0 0 1 17 7.5a3.75 3.75 0 0 1 .5 7.5Z"),
            s("M8 18v2.5"),
            s("M12 18.5V21"),
            s("M16 18v2.5"),
        ],
        Moon => p![s("M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5Z")],
        Wind => p![
            s("M3 8h11a2.5 2.5 0 1 0-2.5-2.5"),
            s("M3 12h15a2.5 2.5 0 1 1-2.5 2.5"),
            s("M3 16h8a2 2 0 1 1-2 2"),
        ],
        Gear => p![
            s("M10.25 5.22L10.43 2.63A9.5 9.5 0 0 1 13.57 2.63L13.75 5.22A7 7 0 0 1 15.55 5.97L17.52 4.27A9.5 9.5 0 0 1 19.73 6.48L18.03 8.45A7 7 0 0 1 18.78 10.25L21.37 10.43A9.5 9.5 0 0 1 21.37 13.57L18.78 13.75A7 7 0 0 1 18.03 15.55L19.73 17.52A9.5 9.5 0 0 1 17.52 19.73L15.55 18.03A7 7 0 0 1 13.75 18.78L13.57 21.37A9.5 9.5 0 0 1 10.43 21.37L10.25 18.78A7 7 0 0 1 8.45 18.03L6.48 19.73A9.5 9.5 0 0 1 4.27 17.52L5.97 15.55A7 7 0 0 1 5.22 13.75L2.63 13.57A9.5 9.5 0 0 1 2.63 10.43L5.22 10.25A7 7 0 0 1 5.97 8.45L4.27 6.48A9.5 9.5 0 0 1 6.48 4.27L8.45 5.97A7 7 0 0 1 10.25 5.22Z"),
            s("M9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0"),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[Icon] = &[
        Icon::Play,
        Icon::Pause,
        Icon::Next,
        Icon::Prev,
        Icon::Music,
        Icon::Lyrics,
        Icon::Timer,
        Icon::Target,
        Icon::Hourglass,
        Icon::Coffee,
        Icon::Contrast,
        Icon::Sunset,
        Icon::Plane,
        Icon::Leaf,
        Icon::Scales,
        Icon::Power,
        Icon::Devices,
        Icon::Wired,
        Icon::Usb,
        Icon::Laptop,
        Icon::Tray,
        Icon::ListChecks,
        Icon::Check,
        Icon::CheckCircle,
        Icon::Circle,
        Icon::Plus,
        Icon::Minus,
        Icon::Close,
        Icon::Clipboard,
        Icon::Copy,
        Icon::Calendar,
        Icon::Clock,
        Icon::Battery,
        Icon::Bolt,
        Icon::Bluetooth,
        Icon::Headphones,
        Icon::Volume,
        Icon::VolumeLow,
        Icon::VolumeMute,
        Icon::Pin,
        Icon::PinFill,
        Icon::Folder,
        Icon::File,
        Icon::Trash,
        Icon::Undo,
        Icon::Reset,
        Icon::Sliders,
        Icon::Open,
        Icon::Gear,
        Icon::Drop,
        Icon::ChevronLeft,
        Icon::Expand,
        Icon::Collapse,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::ChevronDown,
        Icon::Wifi,
        Icon::WifiOff,
        Icon::Sun,
        Icon::Keyboard,
        Icon::Mouse,
        Icon::Gamepad,
        Icon::CapsLock,
        Icon::Monitor,
        Icon::Palette,
        Icon::Grid,
        Icon::Bell,
        Icon::Face,
        Icon::Info,
        Icon::Camera,
        Icon::Cursor,
        Icon::Square,
        Icon::ArrowUpRight,
        Icon::Slash,
        Icon::Pen,
        Icon::Highlighter,
        Icon::Type,
        Icon::Bubble,
        Icon::Hash,
        Icon::Blur,
        Icon::Redo,
        Icon::Save,
        Icon::ScanText,
        Icon::Loupe,
        Icon::Search,
        Icon::Cloud,
        Icon::CloudRain,
        Icon::Moon,
        Icon::Wind,
        Icon::Activity,
        Icon::Video,
        Icon::Mic,
        Icon::MicOff,
        Icon::HeadphoneOff,
    ];

    #[test]
    fn every_icon_parses() {
        for &i in ALL {
            for p in parts(i) {
                notchneik_core::svgpath::parse(p.d).unwrap_or_else(|e| panic!("{i:?}: {}", e.0));
            }
        }
    }
}
