//! Những yêu cầu mà các trang và menu gửi tới ứng dụng; `app.rs` sẽ thực thi chúng sau mỗi khung hình.

use crate::pages::PageKind;
use notchneik_core::datetime::Date;
use notchneik_core::pomodoro::Phase;
use notchneik_core::todo::{ListColor, Repeat};

/// Các lệnh gửi tới trình phát đang hoạt động.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    /// Nhảy tới vị trí này, tính bằng giây.
    Seek(f64),
}

/// Các lệnh cho Pomodoro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PomodoroCmd {
    /// Bắt đầu hoặc tạm dừng.
    Toggle,
    /// Quay lại đầu pha hiện tại, ở trạng thái dừng.
    Reset,
    /// Chuyển sang pha này, ở trạng thái dừng.
    SetPhase(Phase),
    /// Điều chỉnh thời lượng pha hiện tại hoặc thời gian còn lại (tính bằng phút).
    Adjust(i32),
}

/// Các lệnh cho Timer đếm ngược tự do và Stopwatch bấm giờ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClockCmd {
    Choose(notchneik_core::stopclock::Choice),
    ToggleTimer,
    ResetTimer,
    Snooze(u32),
    SetMinutes(u32),
    Turn(f32),
    ToggleWatch,
    ResetWatch,
}

/// Các lệnh thao tác với tác vụ (`data.json`, `store.todo`).
#[derive(Clone, Debug, PartialEq)]
pub enum TodoCmd {
    /// Một tác vụ mới với tiêu đề này, trong ngày này hoặc ở mục "No date".
    Add {
        title: String,
        date: Option<Date>,
    },
    /// Đánh dấu hoàn thành (với tác vụ lặp: đánh dấu hôm nay và chuyển sang ngày kế tiếp).
    Check(u64),
    /// Mở lại; với tác vụ lặp, bỏ dấu hoàn thành của ngày đó (D68).
    Uncheck(u64, Date),
    SetTitle(u64, String),
    SetDate(u64, Option<Date>),
    /// Số phút tính từ nửa đêm, hoặc không có giờ.
    SetTime(u64, Option<u16>),
    SetNote(u64, String),
    SetRepeat(u64, Repeat),
    /// Báo lại ("Snooze") thông báo "Time's up": nhắc lại sau 10 phút.
    Snooze(u64),
    SetList(u64, u32),
    Delete(u64),
    /// Một danh sách mới với tên này cho tác vụ này; mở trình chỉnh sửa danh sách của nó.
    AddList {
        for_task: u64,
        name: String,
    },
    RenameList(u32, String),
    RecolorList(u32, ListColor),
    DeleteList(u32),
}

/// Các lệnh thao tác với Shelf (`data.json`, `store.shelf`).
#[derive(Clone, Debug, PartialEq)]
pub enum ShelfCmd {
    /// Gỡ các thẻ này (không bao giờ đụng vào ổ đĩa).
    Remove(Vec<u64>),
    /// Làm trống Shelf.
    Clear,
    /// Mở tệp hoặc thư mục bằng ứng dụng mặc định của nó.
    Open(u64),
    /// Yêu cầu ảnh thu nhỏ của các đường dẫn này nếu chưa yêu cầu.
    WantThumbs(Vec<String>),
    /// Kéo các thẻ này ra ngoài (thao tác kéo thả OLE dạng modal, D85).
    DragOut(Vec<u64>),
    /// Bật/tắt máy chủ LAN Drop và mã QR ngay trong Shelf.
    ToggleLanDrop,
    /// Sao chép địa chỉ URL LAN Drop vào bảng nhớ tạm.
    CopyLanUrl,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    SaveSettings,
    /// Trang Clipboard (D142).
    Clip(ClipCmd),
    /// Ghi chú nhanh & Bookmarks.
    Note(NoteCmd),
    /// Yêu cầu một lượt đọc mức pin mới của các thiết bị.
    RefreshDevices,
    /// Kết nối hoặc ngắt kết nối nhanh một thiết bị Bluetooth Audio từ trang Thiết bị.
    LinkBtDevice {
        address: String,
        on: bool,
    },
    /// Làm mới dữ liệu Thời tiết ngay lập tức.
    RefreshWeather,
    /// Tạm dừng / tiếp tục quay video màn hình.
    RecordTogglePause,
    /// Dừng quay video và lưu lên Kệ tệp.
    RecordStop,
    /// Hủy bản quay video đang chạy và xóa tệp tạm.
    RecordCancel,
    /// Bắt đầu thu 5s âm thanh hệ thống để nhận diện bài hát.
    RecognizeSong,
    /// Đóng thẻ kết quả nhận diện bài hát.
    DismissRecognizedSong,
    /// Sao chép một đoạn văn bản vào clipboard.
    CopyText(String),
    /// Mở đường dẫn URL bằng trình duyệt mặc định.
    OpenUrl(String),
    /// Gửi tới trình phát đang hoạt động.
    Media(MediaCmd),
    /// Đưa cửa sổ của ứng dụng đang phát nhạc ra phía trước (D159).
    ShowMediaWindow,
    /// Âm lượng chính, 0..=1.
    SetVolume(f32),
    /// Tắt tiếng (true) hoặc bỏ tắt tiếng âm lượng chính.
    SetMute(bool),
    /// Bật/tắt `settings.lyrics_mode` và lưu lại.
    ToggleLyricsMode,
    /// Chuyển sang nguồn lời bài hát kế tiếp cho bài đang phát.
    CycleLyricsSource,
    #[allow(dead_code)] // được sử dụng bởi To-do, Nước và Shelf
    SaveStore,
    SetAutostart(bool),
    SetPage(PageKind),
    Pomodoro(PomodoroCmd),
    Clock(ClockCmd),
    /// Đóng thông báo nhanh đang hiển thị.
    DismissPeek,
    /// Ghi nhận một ngụm `settings.water.sip_ml` ngay bây giờ.
    Drink,
    /// Bớt tối đa `settings.water.sip_ml` khỏi nhật ký hôm nay (phòng trường hợp bấm nhầm).
    Undrink,
    /// Bật hoặc tắt lời nhắc uống nước và lưu cài đặt.
    SetWaterReminders(bool),
    Todo(TodoCmd),
    Shelf(ShelfCmd),
    /// Mở trình lập kế hoạch, kèm tác vụ này trong trình chỉnh sửa nếu có.
    OpenPlanner(Option<u64>),
    /// Mở cửa sổ Music Hub độc lập từ nút mở rộng trên trang Nhạc của notch.
    OpenMusicHub,
    /// Mở cửa sổ cài đặt (nút bánh răng ở tiêu đề; D106).
    OpenSettings,
    /// Đóng trình lập kế hoạch và quay lại trang To-do.
    ClosePlanner,
    /// Mở trang xem thời tiết chi tiết từ thẻ Thời tiết trên Tiện ích.
    OpenWeather,
    /// Đóng trang xem thời tiết chi tiết và quay lại trang trước đó.
    CloseWeather,
    /// Mở Bảng điều khiển nhanh (Âm thanh hoặc Mạng & Tác vụ).
    OpenPanel(notchneik_core::panels::PanelKind),
    /// Đóng Bảng điều khiển nhanh và quay lại trang trước đó.
    ClosePanel,
    /// Gửi một hành động tới dịch vụ của Bảng điều khiển nhanh đang mở.
    Panel(notchneik_core::panels::PanelAction),
    /// Mở một trang `ms-settings:` cố định của Windows.
    OpenSettingsUri(crate::platform::shell::SettingsUri),
    /// Ghim hoặc bỏ ghim notch để giữ luôn mở.
    TogglePin,
    Quit,
}

/// Các thao tác cho Ghi chú nhanh & Bookmarks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteCmd {
    Add(String),
    TogglePin(u64),
    Remove(u64),
    OpenUrl(String),
    Copy(String),
    DragOut(String),
}

/// Các thao tác mà trang Clipboard yêu cầu (D142).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipCmd {
    /// Sao chép lại một mục.
    Copy(u64),
    /// Ghim hoặc bỏ ghim mục đó.
    Pin(u64, bool),
    Remove(u64),
    /// Xóa các mục chưa được ghim.
    Clear,
    /// Kéo mục (văn bản hoặc ảnh) ra ngoài ứng dụng khác qua OLE.
    DragOut(u64),
}
