//! Âm báo cho bộ đếm giờ: một âm thanh hệ thống (D48), tuân theo lược đồ
//! âm thanh và âm lượng của Windows.

use windows::core::w;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};

/// Âm "Recordatorio" (Lời nhắc) của Windows; nếu lược đồ không có thì phát
/// âm thông báo chung.
pub fn chime() {
    unsafe {
        if !PlaySoundW(w!("Notification.Reminder"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT).as_bool() {
            let _ = PlaySoundW(w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC);
        }
    }
}
