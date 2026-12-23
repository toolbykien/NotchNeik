//! Ai chiếm notch đóng khi trùng nhau giữa lời nhắc (uống nước,
//! "Time's up"), thông báo hệ thống (sạc, tai nghe, mạng) và một HUD
//! (âm lượng, độ sáng, Caps Lock, ngôn ngữ). Đây là bảng ở mục 6.1 của
//! thiết kế thông báo và HUD (D88).

/// Loại HUD: hai HUD cùng loại sẽ gộp thành một và đặt lại bộ đếm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudTag {
    Volume,
    Brightness,
    CapsLock,
    Language,
}

/// Nội dung đang hiển thị khi notch đóng.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    Nothing,
    Reminder,
    System,
    Hud(HudTag),
}

/// Sự kiện vừa tới.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incoming {
    Reminder,
    System,
    Hud(HudTag),
}

/// Cách xử lý sự kiện vừa tới.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Hiển thị ngay; nếu đang có thông báo hệ thống hoặc HUD thì thay thế.
    Show,
    /// Chờ trong hàng đợi (chỉ dành cho lời nhắc).
    Wait,
    /// Bỏ qua: chỉ là tin tức tức thời.
    Drop,
    /// Là cùng HUD đang hiển thị: cập nhật giá trị mới và chạy lại 1,5 giây.
    Restart,
}

/// Quy tắc ở mục 6.1. `blocked` nghĩa là "notch đang mở (trang, Lời bài hát
/// hoặc trình lập lịch) hoặc đang toàn màn hình": trong cả hai trường hợp,
/// lời nhắc sẽ chờ và các sự kiện khác bị bỏ qua.
pub fn arrive(blocked: bool, showing: Showing, incoming: Incoming) -> Verdict {
    match (incoming, showing) {
        (Incoming::Reminder, Showing::Nothing) if !blocked => Verdict::Show,
        (Incoming::Reminder, _) => Verdict::Wait,
        _ if blocked => Verdict::Drop,
        (_, Showing::Reminder) => Verdict::Drop,
        (Incoming::System, Showing::Hud(_)) => Verdict::Drop,
        (Incoming::Hud(a), Showing::Hud(b)) if a == b => Verdict::Restart,
        _ => Verdict::Show,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HudTag::*;

    #[test]
    fn a_reminder_waits_while_blocked_or_anything_shows() {
        assert_eq!(arrive(true, Showing::Nothing, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::Reminder, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::System, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::Hud(Volume), Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::Nothing, Incoming::Reminder), Verdict::Show);
    }

    #[test]
    fn system_news_never_waits() {
        assert_eq!(arrive(true, Showing::Nothing, Incoming::System), Verdict::Drop);
        assert_eq!(arrive(false, Showing::Reminder, Incoming::System), Verdict::Drop);
        assert_eq!(arrive(false, Showing::Hud(CapsLock), Incoming::System), Verdict::Drop);
        assert_eq!(arrive(false, Showing::System, Incoming::System), Verdict::Show);
        assert_eq!(arrive(false, Showing::Nothing, Incoming::System), Verdict::Show);
    }

    #[test]
    fn a_hud_replaces_news_and_other_huds() {
        assert_eq!(arrive(true, Showing::Nothing, Incoming::Hud(Volume)), Verdict::Drop);
        assert_eq!(arrive(false, Showing::Reminder, Incoming::Hud(Volume)), Verdict::Drop);
        assert_eq!(arrive(false, Showing::System, Incoming::Hud(Volume)), Verdict::Show);
        assert_eq!(arrive(false, Showing::Nothing, Incoming::Hud(Volume)), Verdict::Show);
        assert_eq!(arrive(false, Showing::Hud(Brightness), Incoming::Hud(Volume)), Verdict::Show);
        assert_eq!(arrive(false, Showing::Hud(Volume), Incoming::Hud(Volume)), Verdict::Restart);
    }
}
