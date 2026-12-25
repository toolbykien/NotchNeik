//! Biểu tượng vùng thông báo (khay hệ thống) và menu của nó (cũng mở khi nhấp chuột phải lên notch).

use crate::events::WM_APP_TRAY;
use notchneik_core::settings::Settings;
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Tray {
    hwnd: HWND,
}

impl Tray {
    pub fn add(hwnd: HWND) -> Result<Tray> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            // Yêu cầu kích thước biểu tượng nhỏ để Windows chọn khung hình 16-24 px
            // trong tệp .ico; LoadIconW lấy khung 32 px rồi thu nhỏ lại.
            let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            let icon = LoadImageW(hinst, PCWSTR(1 as _), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .or_else(|_| LoadIconW(hinst, PCWSTR(1 as _)))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_APP_TRAY,
                hIcon: icon,
                ..Default::default()
            };
            let tip: Vec<u16> = format!("NotchNeik {}", env!("CARGO_PKG_VERSION")).encode_utf16().collect();
            nid.szTip[..tip.len()].copy_from_slice(&tip);
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                return Err(windows::core::Error::from_win32());
            }
        }
        Ok(Tray { hwnd })
    }

    pub fn remove(self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCmd {
    /// Chụp ảnh màn hình ngay.
    Capture,
    /// Quay video MP4 toàn màn hình ngay.
    RecordVideo,
    /// Dừng và lưu phiên quay video MP4 hiện tại.
    StopRecord,
    /// Mở cửa sổ cài đặt (D106).
    Settings,
    /// Khởi động cùng Windows: đặt sang giá trị này.
    Autostart(bool),
    /// Linh vật ở trạng thái nghỉ (D102).
    Mascot(bool),
    /// Notch thu gọn thành một vạch 150×6 (D102).
    Minimal(bool),
    Exit,
}

#[derive(Debug, PartialEq)]
pub enum MenuItem {
    Item { label: String, cmd: MenuCmd, checked: bool },
    Separator,
}

fn item(label: &str, cmd: MenuCmd, checked: bool) -> MenuItem {
    MenuItem::Item {
        label: label.to_string(),
        cmd,
        checked,
    }
}

/// Menu (theo ngôn ngữ đang bật, D147): Cài đặt…, Khởi động cùng Windows
/// (đánh dấu theo `autostart`, lấy từ khóa Run hoặc trong khi chờ đọc thì từ
/// thiết lập), Linh vật, Tối giản và Thoát (D102, D111).
pub fn menu_items(s: &Settings, autostart: Option<bool>, recording: bool) -> Vec<MenuItem> {
    let on = autostart.unwrap_or(s.autostart);
    let rec_item = if recording {
        item(
            notchneik_core::t!("Stop recording", "Dừng quay màn hình"),
            MenuCmd::StopRecord,
            false,
        )
    } else {
        item(
            notchneik_core::t!("Record screen video", "Quay video màn hình"),
            MenuCmd::RecordVideo,
            false,
        )
    };
    vec![
        item(notchneik_core::t!("Take screenshot", "Chụp màn hình"), MenuCmd::Capture, false),
        rec_item,
        item(notchneik_core::t!("Settings\u{2026}", "Cài đặt\u{2026}"), MenuCmd::Settings, false),
        MenuItem::Separator,
        item(
            notchneik_core::t!("Start with Windows", "Khởi động cùng Windows"),
            MenuCmd::Autostart(!on),
            on,
        ),
        item(notchneik_core::t!("Mascot", "Linh vật"), MenuCmd::Mascot(!s.mascot), s.mascot),
        item(notchneik_core::t!("Minimal", "Tối giản"), MenuCmd::Minimal(!s.minimal), s.minimal),
        MenuItem::Separator,
        item(notchneik_core::t!("Quit", "Thoát"), MenuCmd::Exit, false),
    ]
}

fn build(menu: HMENU, items: &[MenuItem], cmds: &mut Vec<MenuCmd>) {
    for it in items {
        unsafe {
            match it {
                MenuItem::Item { label, cmd, checked } => {
                    cmds.push(*cmd);
                    let id = cmds.len();
                    let w: Vec<u16> = label.encode_utf16().chain(Some(0)).collect();
                    let flags = MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
                }
                MenuItem::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
        }
    }
}

/// Hiển thị menu tại `pt` (tọa độ pixel màn hình); trả về lệnh được chọn.
pub fn show_menu(owner: HWND, pt: POINT, items: &[MenuItem]) -> Option<MenuCmd> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let mut cmds = Vec::new();
        build(menu, items, &mut cmds);
        // Cần thiết để menu đóng lại khi nhấp ra ngoài; sau đó ứng dụng trước đó
        // sẽ nhận lại tiêu điểm.
        let prev = GetForegroundWindow();
        let _ = SetForegroundWindow(owner);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, owner, None);
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let idx = chosen.0 as usize;
        let cmd = if idx == 0 { None } else { cmds.get(idx - 1).copied() };
        if !prev.is_invalid() && prev != owner && IsWindow(prev).as_bool() && GetForegroundWindow() == owner {
            let _ = SetForegroundWindow(prev);
        }
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_starts_with_settings() {
        let items = menu_items(&Settings::default(), None, false);
        assert_eq!(items[0], item("Take screenshot", MenuCmd::Capture, false));
        assert_eq!(items[1], item("Record screen video", MenuCmd::RecordVideo, false));
        assert_eq!(items[2], item("Settings\u{2026}", MenuCmd::Settings, false));
        assert_eq!(items[3], MenuItem::Separator);
        assert_eq!(items.len(), 9);
    }

    #[test]
    fn menu_has_autostart_mascot_minimal_then_exit() {
        let s = Settings::default();
        let items = &menu_items(&s, None, false)[4..];
        assert_eq!(items.len(), 5);
        assert_eq!(
            items[0],
            item("Start with Windows", MenuCmd::Autostart(false), true),
            "on by default, so clicking turns it off"
        );
        assert_eq!(items[1], item("Mascot", MenuCmd::Mascot(false), true));
        assert_eq!(items[2], item("Minimal", MenuCmd::Minimal(true), false));
        assert_eq!(items[3], MenuItem::Separator);
        assert_eq!(items[4], item("Quit", MenuCmd::Exit, false));
    }

    #[test]
    fn the_menu_speaks_english_too() {
        let _en = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::En);
        let labels: Vec<String> = menu_items(&Settings::default(), None, false)
            .into_iter()
            .filter_map(|i| match i {
                MenuItem::Item { label, .. } => Some(label),
                MenuItem::Separator => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Take screenshot",
                "Record screen video",
                "Settings\u{2026}",
                "Start with Windows",
                "Mascot",
                "Minimal",
                "Quit"
            ]
        );
    }

    #[test]
    fn the_menu_speaks_vietnamese_too() {
        let _vi = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::Vi);
        let labels: Vec<String> = menu_items(&Settings::default(), None, false)
            .into_iter()
            .filter_map(|i| match i {
                MenuItem::Item { label, .. } => Some(label),
                MenuItem::Separator => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Chụp màn hình",
                "Quay video màn hình",
                "Cài đặt\u{2026}",
                "Khởi động cùng Windows",
                "Linh vật",
                "Tối giản",
                "Thoát"
            ]
        );
    }

    #[test]
    fn the_run_key_wins_over_the_settings() {
        let s = Settings::default();
        let items = menu_items(&s, Some(false), false);
        assert_eq!(items[4], item("Start with Windows", MenuCmd::Autostart(true), false));
    }

    #[test]
    fn menu_switches_record_item_to_stop_while_recording() {
        {
            let _en = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::En);
            let items = menu_items(&Settings::default(), None, true);
            assert_eq!(items[1], item("Stop recording", MenuCmd::StopRecord, false));
        }
        {
            let _vi = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::Vi);
            let items = menu_items(&Settings::default(), None, true);
            assert_eq!(items[1], item("Dừng quay màn hình", MenuCmd::StopRecord, false));
        }
    }
}
