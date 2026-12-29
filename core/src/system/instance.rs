//! Hỗ trợ chạy đơn phiên bản (single-instance), lệnh điều khiển từ xa và
//! kiểm tra đường dẫn khóa `Run` cho ứng dụng NotchNeik độc lập.

use std::path::{Path, PathBuf};

/// Giá trị khóa `Run` cho một tệp exe: đường dẫn nằm trong dấu ngoặc kép.
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Đường dẫn trích từ giá trị khóa `Run` (có hoặc không có ngoặc kép, bỏ tham số).
pub fn run_value_path(value: &str) -> Option<PathBuf> {
    let v = value.trim();
    let path = match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => v.split(' ').next()?,
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn is_cargo_dev_exe(p: &Path) -> bool {
    let lower = p.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    lower.contains("\\target\\debug\\") || lower.contains("\\target\\release\\")
}

/// Có cần ghi lại giá trị `Run` hiện đang đặt là `current` hay không. Với bản
/// phát hành thật (không nằm trong `target\`), ghi lại nếu không trỏ tới `wanted`;
/// bản build phát triển chỉ ghi lại khi đường dẫn cũ không còn tồn tại để không
/// chiếm quyền NotchNeik đã cài.
pub fn should_rewrite_run(current: &str, wanted: &Path, exists: impl Fn(&Path) -> bool) -> bool {
    let Some(path) = run_value_path(current) else { return true };
    if !is_cargo_dev_exe(wanted) {
        !path.to_string_lossy().eq_ignore_ascii_case(&wanted.to_string_lossy())
    } else {
        !exists(&path)
    }
}

/// Đóng gói phiên bản `X.Y.Z` (hoặc `vX.Y.Z`) thành số `u32` để so sánh.
pub fn pack_version(v: &str) -> u32 {
    let mut parts = v
        .trim()
        .trim_start_matches('v')
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse::<u32>().unwrap_or(0).min(1023));
    let mut next = || parts.next().unwrap_or(0);
    let (a, b, c) = (next(), next(), next());
    (a << 20) | (b << 10) | c
}

/// Yêu cầu mà tiến trình thứ hai gửi tới tiến trình NotchNeik đang chạy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Open = 1,
    /// `--settings`.
    Settings = 2,
    /// `--quit`.
    Quit = 3,
    /// `--uninstall`: gỡ khóa `Run`, dọn tiến trình phụ và đóng bản đang chạy.
    Uninstall = 4,
}

impl Remote {
    pub fn from_args(args: &[String]) -> Remote {
        if args.iter().any(|a| a == "--uninstall") {
            Remote::Uninstall
        } else if args.iter().any(|a| a == "--quit") {
            Remote::Quit
        } else if args.iter().any(|a| a == "--settings" || a.starts_with("--settings=")) {
            Remote::Settings
        } else {
            Remote::Open
        }
    }

    pub fn from_code(code: usize) -> Option<Remote> {
        [Remote::Open, Remote::Settings, Remote::Quit, Remote::Uninstall]
            .into_iter()
            .find(|r| *r as usize == code)
    }
}

/// Hành động mà tiến trình đang chạy thực hiện với một lệnh từ xa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Mở Cài đặt (hoặc đưa lên phía trước).
    OpenSettings,
    /// Lưu và thoát.
    Quit,
}

/// Cách xử lý lệnh `remote` từ phiên bản `sender` (theo `pack_version`) khi
/// tiến trình hiện tại là `mine`. Mở bằng phiên bản mới hơn sẽ bàn giao: bản
/// cũ thoát để bản mới tiếp quản.
pub fn reply(remote: Remote, sender: u32, mine: u32) -> Reply {
    match remote {
        Remote::Open if sender > mine => Reply::Quit,
        Remote::Open | Remote::Settings => Reply::OpenSettings,
        Remote::Quit | Remote::Uninstall => Reply::Quit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_values_are_quoted_paths() {
        let p = PathBuf::from(r"C:\a b\notchneik.exe");
        assert_eq!(run_value(&p), r#""C:\a b\notchneik.exe""#);
        assert_eq!(run_value_path(r#""C:\a b\notchneik.exe""#), Some(p.clone()));
        assert_eq!(run_value_path(r#""C:\a b\notchneik.exe" --tray"#), Some(p));
        assert_eq!(
            run_value_path(r"C:\n\notchneik.exe --x"),
            Some(PathBuf::from(r"C:\n\notchneik.exe"))
        );
        assert_eq!(run_value_path("  "), None);
    }

    #[test]
    fn the_run_value_is_healed_only_when_it_should() {
        let installed = r#""C:\Program Files\NotchNeik\notchneik.exe""#;
        let dev = PathBuf::from(r"D:\dev\target\release\notchneik.exe");
        assert!(!should_rewrite_run(installed, &dev, |_| true), "bản phát triển không chiếm quyền");
        assert!(should_rewrite_run(installed, &dev, |_| false), "mục không còn tồn tại thì sửa lại");
        let moved = PathBuf::from(r"C:\NotchNeik.exe");
        assert!(
            should_rewrite_run(installed, &moved, |_| true),
            "chuyển exe cài đặt sang thư mục mới phải tự cập nhật khóa Run"
        );
        assert!(
            !should_rewrite_run(r#""C:\NotchNeik.exe""#, &moved, |_| true),
            "đã trỏ đúng exe hiện tại thì không ghi lại"
        );
        assert!(
            !should_rewrite_run(r#""C:\NOTCHNEIK.EXE""#, &moved, |_| true),
            "Windows không phân biệt hoa thường"
        );
    }

    #[test]
    fn versions_pack_in_order() {
        assert!(pack_version("0.2.0") > pack_version("0.1.9"));
        assert!(pack_version("1.0.0") > pack_version("0.99.99"));
        assert!(pack_version("0.10.0") > pack_version("0.9.0"));
        assert_eq!(pack_version("0.1.0-beta.6"), pack_version("0.1.0"), "hậu tố không tính");
        assert_eq!(pack_version("v0.2.0"), pack_version("0.2.0"));
        assert_eq!(pack_version("invalid"), 0);
        assert_eq!(pack_version("5000.0.0"), pack_version("1023.0.0"), "bị giới hạn, không bị tràn");
    }

    #[test]
    fn arguments_name_the_remote_order() {
        let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(Remote::from_args(&a(&[])), Remote::Open);
        assert_eq!(Remote::from_args(&a(&["--settings"])), Remote::Settings);
        assert_eq!(Remote::from_args(&a(&["--quit"])), Remote::Quit);
        assert_eq!(Remote::from_args(&a(&["--uninstall"])), Remote::Uninstall);
        assert_eq!(Remote::from_args(&a(&["--other"])), Remote::Open);
        for r in [Remote::Open, Remote::Settings, Remote::Quit, Remote::Uninstall] {
            assert_eq!(Remote::from_code(r as usize), Some(r));
        }
        assert_eq!(Remote::from_code(0), None);
        assert_eq!(Remote::from_code(99), None);
    }

    #[test]
    fn opening_a_newer_version_takes_over() {
        let (old, new) = (pack_version("0.2.0"), pack_version("0.3.0"));
        assert_eq!(reply(Remote::Open, new, old), Reply::Quit, "bàn giao");
        assert_eq!(reply(Remote::Open, old, old), Reply::OpenSettings);
        assert_eq!(reply(Remote::Open, old, new), Reply::OpenSettings, "bản cũ không đuổi bản mới");
        assert_eq!(reply(Remote::Settings, new, old), Reply::OpenSettings);
        assert_eq!(reply(Remote::Quit, old, new), Reply::Quit);
        assert_eq!(reply(Remote::Uninstall, old, new), Reply::Quit);
    }
}
