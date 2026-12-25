//! NotchNeik dưới dạng tiện ích bổ sung của Rusty Files, phần cần thiết trên Windows (D141):
//! trình khởi chạy ổn định, gửi lệnh tới phiên bản đang chạy và bản sao
//! của trình khởi chạy. Phần quyết định logic nằm ở `notchneik_core::addon`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use notchneik_core::addon::{pack_version, Layout, Remote, LAUNCHER_NAME};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{CreateProcessW, WaitForSingleObject, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG,
};

use crate::events::WM_APP_REMOTE;
use crate::window::HELPER_CLASS;

/// Các đối số dùng để mở NotchNeik, dành cho `--theme` và `--lang` (D149).
static LAUNCH: OnceLock<Vec<String>> = OnceLock::new();

/// Lưu các đối số khi khởi động (một lần, trong `main`).
pub fn remember_launch(args: &[String]) {
    let _ = LAUNCH.set(args.to_vec());
}

/// Một thiết lập của Rusty Files (`language`, `theme`; D149): đọc từ
/// `settings.toml` vốn luôn được cập nhật, và nếu không đọc được (bản
/// portable, bản Store), lấy từ các đối số mà Rusty Files đã dùng để mở
/// NotchNeik. `None` nếu theo hệ thống hoặc không có Rusty Files. Chỉ đọc.
pub fn rusty_files_setting(key: &str) -> Option<String> {
    let from_file = rusty_files_dir().and_then(|d| std::fs::read_to_string(d.join("settings.toml")).ok());
    let value = match &from_file {
        Some(toml) => notchneik_core::addon::rusty_files_value(toml, key).map(str::to_string),
        None => {
            let flag = if key == "language" {
                "--lang".to_string()
            } else {
                format!("--{key}")
            };
            LAUNCH
                .get()
                .and_then(|a| notchneik_core::addon::launch_value(a, &flag))
                .map(str::to_string)
        }
    };
    notchneik_core::addon::fixed(value.as_deref()).map(str::to_string)
}

/// Thư mục thiết lập của Rusty Files: từ `RUSTYFILES_CONFIG_DIR` (các
/// bản thử nghiệm) hoặc `%APPDATA%\rustyfiles`.
fn rusty_files_dir() -> Option<PathBuf> {
    std::env::var_os("RUSTYFILES_CONFIG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(|a| Path::new(&a).join("rustyfiles")))
}

/// Giao diện (skin) của Rusty Files (D157): chế độ (sáng hoặc tối, kể cả khi
/// theo Windows) và màu nhấn, lấy từ theme của cửa hàng đang dùng, màu riêng
/// hoặc bảng màu Windows. Chỉ đọc: vài KB trên đĩa và hai giá trị registry,
/// khi mở notch hoặc khi Windows báo có thay đổi.
pub fn rusty_skin() -> notchneik_core::rusty_skin::Skin {
    use notchneik_core::addon::rusty_files_value;
    use notchneik_core::rusty_skin::{parse_hex, theme_accent, theme_folder_ok, toml_text, Accents, HyperGlass, Skin};
    let dark = crate::settings_window::windows_dark(false);
    // Nền và các thanh trượt kính mờ của nó, đọc một lần; nếu không có tệp
    // (bản portable, Store), dùng Mica và các giá trị mặc định.
    let toml = rusty_files_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.toml")).ok())
        .unwrap_or_default();
    let num = |key: &str| rusty_files_value(&toml, key).and_then(|v| v.parse::<u8>().ok());
    let hg = HyperGlass {
        frost: num("hg_frost"),
        tint: num("hg_tint"),
        refraction: num("hg_refraction"),
        saturation: num("hg_saturation"),
    };
    let backdrop = rusty_files_value(&toml, "backdrop").unwrap_or("mica");
    let from_theme = rusty_files_setting("theme_folder")
        .filter(|n| theme_folder_ok(n))
        .and_then(|n| rusty_files_dir().map(|d| d.join("themes").join(n).join("theme.toml")))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| toml_text(&b))
        .and_then(|t| theme_accent(&t, dark));
    let own = rusty_files_setting("accent_color").and_then(|c| parse_hex(&c));
    let accents = Accents {
        from_theme,
        own,
        windows: windows_accent_palette(),
    };
    Skin::new(dark, backdrop, hg, accents)
}

/// Các sắc độ màu nhấn của Windows (`Explorer\Accent\AccentPalette`).
fn windows_accent_palette() -> Option<[u32; 7]> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
    let mut raw = [0u8; 32];
    let mut size = raw.len() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(raw.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if ok.is_err() {
        return None;
    }
    notchneik_core::rusty_skin::palette_shades(&raw[..size as usize])
}

/// Phiên bản của tệp exe này, được đóng gói để so sánh.
pub fn my_version() -> u32 {
    pack_version(env!("CARGO_PKG_VERSION"))
}

/// Cách bố trí tệp exe này (chỉ kiểm tra một lần cho mỗi tiến trình).
pub fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| match std::env::current_exe() {
        Ok(exe) => Layout::detect(&exe, |p| std::fs::read_to_string(p).ok()),
        Err(_) => Layout::Standalone,
    })
}

/// Nếu exe này là trình khởi chạy và có phiên bản đã cài để mở, khởi chạy
/// nó với cùng đối số và trả về mã thoát. `None`: khởi động như NotchNeik
/// bình thường.
pub fn delegate_if_launcher(args: &[String]) -> Option<i32> {
    let Layout::Launcher { target, .. } = layout() else { return None };
    let Some(target) = target.as_ref().filter(|t| t.is_file()) else {
        pwarn!("addon: launcher without an installed version; starting as is");
        return None;
    };
    match spawn(target, args) {
        Ok(()) => {
            pinfo!("addon: launcher started the installed version");
            Some(0)
        }
        Err(e) => {
            pwarn!("addon: launcher could not start the installed version ({e}); starting as is");
            None
        }
    }
}

/// Khởi chạy `exe` với `args` (mỗi đối số đặt trong ngoặc kép) và không chờ.
/// Dùng `CreateProcessW` thay vì `std::process::Command` vốn làm exe nặng thêm vài KB.
fn spawn(exe: &Path, args: &[String]) -> windows::core::Result<()> {
    let mut line = format!("\"{}\"", exe.display());
    for a in args {
        line.push_str(&format!(" \"{}\"", a.replace('"', "")));
    }
    let mut wide: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: `wide` còn sống trong suốt lời gọi và kết thúc bằng 0; các handle
    // trả về được đóng ngay sau đó.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            PWSTR(wide.as_mut_ptr()),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

/// Gửi `remote` tới phiên bản đang chạy. `Some(true)` nếu nó sắp thoát (bàn
/// giao hoặc `--quit`), `Some(false)` nếu đã xử lý lệnh, `None` nếu không tìm
/// thấy hoặc không phản hồi.
pub fn signal_running(remote: Remote) -> Option<bool> {
    // SAFETY: các lời gọi Win32 không có con trỏ nào sống quá thời gian gọi.
    unsafe {
        let hwnd = FindWindowW(HELPER_CLASS, PCWSTR::null()).ok()?;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            // Lệnh đến từ một cú nhấp của người dùng (Mở, file exe): phiên bản
            // đang chạy có thể đưa Cài đặt lên trên cùng.
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut result = 0usize;
        let ok = SendMessageTimeoutW(
            hwnd,
            WM_APP_REMOTE,
            WPARAM(remote as usize),
            LPARAM(my_version() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut result),
        );
        (ok.0 != 0).then_some(result == 1)
    }
}

/// `--uninstall` (D151), trước bất kỳ cửa sổ nào: nếu là tiện ích bổ sung,
/// xóa giá trị khóa Run trỏ vào thư mục của nó và đóng phiên bản đang chạy
/// (nó tự lưu khi thoát), chờ tối đa 3 giây để thoát hẳn. Chạy độc lập thì
/// không đụng gì. Trả về mã thoát.
pub fn uninstall() -> i32 {
    let root = match layout() {
        Layout::Addon { root, .. } | Layout::Launcher { root, .. } => root.clone(),
        Layout::Standalone => {
            crate::pinfo!("--uninstall outside Rusty Files' add-ons folder; nothing to do");
            return 0;
        }
    };
    if crate::autostart::forget_inside(&root) {
        crate::pinfo!("uninstall: autostart value removed");
    }
    crate::services::capture_helper::cleanup_on_uninstall();
    if signal_running(Remote::Uninstall).is_some() {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        // SAFETY: chỉ tìm cửa sổ theo tên lớp.
        while unsafe { FindWindowW(HELPER_CLASS, PCWSTR::null()) }.is_ok() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        crate::pinfo!("uninstall: running instance closed");
    }
    0
}

/// Chờ phiên bản đang thoát nhả mutex `handle` (tối đa `ms`). `true` nếu
/// mutex đã thuộc về ta.
pub fn wait_for_mutex(handle: HANDLE, ms: u32) -> bool {
    // SAFETY: `handle` là mutex vừa mở và vẫn đang mở.
    let r = unsafe { WaitForSingleObject(handle, ms) };
    r == WAIT_OBJECT_0 || r == WAIT_ABANDONED
}

/// Ở chế độ tiện ích bổ sung, giữ trình khởi chạy luôn mới: sao chép exe này
/// sang `<root>\notchneik-start.exe` nếu còn thiếu hoặc nội dung khác. Dành cho
/// luồng `autostart` (đọc và ghi khoảng 2 MB). Trả về đường dẫn trình khởi
/// chạy nếu tệp tồn tại sau khi xong.
pub fn refresh_launcher() -> Option<PathBuf> {
    let Layout::Addon { root, .. } = layout() else { return None };
    let exe = std::env::current_exe().ok()?;
    let launcher = root.join(LAUNCHER_NAME);
    if !same_contents(&exe, &launcher) {
        let tmp = root.join(".notchneik-start.tmp");
        let copied = std::fs::copy(&exe, &tmp).and_then(|_| std::fs::rename(&tmp, &launcher));
        match copied {
            Ok(()) => pinfo!("addon: launcher refreshed"),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                // (không thể thay thế trình khởi chạy đang chạy: bản cũ vẫn dùng
                // được, nó chỉ mở phiên bản đã cài)
                pwarn!("addon: launcher not refreshed ({e})");
            }
        }
    }
    launcher.is_file().then_some(launcher)
}

/// Kiểm tra hai tệp có cùng nội dung không (kiểm tra kích thước trước cho nhẹ).
fn same_contents(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(ma), Ok(mb)) if ma.len() == mb.len() => matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y),
        _ => false,
    }
}
