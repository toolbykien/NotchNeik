//! NotchNeik dưới dạng tiện ích bổ sung của Rusty Files (spec
//! `superpowers/specs/2026-12-21-rustyfiles-portapapeles-design.md`, D141).
//!
//! Rusty Files cài mỗi phiên bản của một tiện ích bổ sung vào
//! `<gốc>\<phiên bản>\<id>.exe` và ghi phiên bản đang dùng vào
//! `<gốc>\installed.json`. Tại đây quyết định, không chạm tới ổ đĩa, cách
//! tệp exe này được bố trí, mục khởi động cùng Windows trỏ đi đâu và phiên
//! bản chạy thứ hai sẽ làm gì.

use std::path::{Path, PathBuf};

/// `id` của NotchNeik trong `addons.json`.
pub const ADDON_ID: &str = "notchneik";
/// Tệp exe mà Rusty Files tìm trong tệp zip: `<id>.exe`.
pub const EXE_NAME: &str = "notchneik.exe";
/// Trình khởi chạy ổn định mà khóa Run trỏ tới ở chế độ tiện ích bổ sung.
pub const LAUNCHER_NAME: &str = "notchneik-start.exe";
/// Tệp của Rusty Files ghi tên phiên bản đã cài.
pub const INSTALLED_FILE: &str = "installed.json";

/// Nội dung trong `installed.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    pub exe: String,
}

/// Đọc `installed.json` với cùng các kiểm tra như Rusty Files: một phiên
/// bản gồm chữ cái, chữ số, `.`, `-` hoặc `_`, và một tệp exe không chứa thư mục.
pub fn parse_installed(text: &str) -> Option<Installed> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let version = v.get("version")?.as_str()?.to_string();
    let exe = v.get("exe")?.as_str()?.to_string();
    (valid_version(&version) && !exe.is_empty() && !exe.contains(['/', '\\', ':'])).then_some(Installed { version, exe })
}

/// Kiểm tra giống `valid_version` của Rusty Files.
fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && v.split('.').all(|part| !part.is_empty())
}

/// Kiểm tra tên tệp của `p` có phải `name` không, không phân biệt hoa thường.
fn named(p: &Path, name: &str) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
}

/// Vị trí đặt tệp exe này.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Một bản NotchNeik độc lập (bộ cài đặt, bản build phát triển).
    Standalone,
    /// Phiên bản `version` do Rusty Files cài đặt trong `root`.
    Addon { root: PathBuf, version: String },
    /// Trình khởi chạy của `root`; `target` là tệp exe của phiên bản đã cài,
    /// nếu `installed.json` có ghi.
    Launcher { root: PathBuf, target: Option<PathBuf> },
}

impl Layout {
    /// Xác định bố cục của `exe`. `read` trả về nội dung của một tệp (tệp
    /// `installed.json` tương ứng), hoặc `None` nếu không đọc được.
    pub fn detect(exe: &Path, read: impl Fn(&Path) -> Option<String>) -> Layout {
        let Some(dir) = exe.parent() else { return Layout::Standalone };
        if named(exe, LAUNCHER_NAME) {
            let target = read(&dir.join(INSTALLED_FILE))
                .and_then(|t| parse_installed(&t))
                .map(|i| dir.join(&i.version).join(&i.exe));
            return Layout::Launcher {
                root: dir.to_path_buf(),
                target,
            };
        }
        if !named(exe, EXE_NAME) {
            return Layout::Standalone;
        }
        let (Some(root), Some(version)) = (dir.parent(), dir.file_name().map(|n| n.to_string_lossy().into_owned())) else {
            return Layout::Standalone;
        };
        match read(&root.join(INSTALLED_FILE)).and_then(|t| parse_installed(&t)) {
            Some(_) if valid_version(&version) => Layout::Addon {
                root: root.to_path_buf(),
                version,
            },
            _ => Layout::Standalone,
        }
    }

    /// NotchNeik có đang chạy dưới dạng tiện ích bổ sung (hoặc trình khởi chạy của nó) không.
    pub fn is_addon(&self) -> bool {
        !matches!(self, Layout::Standalone)
    }

    /// Khóa Run phải trỏ tới đâu: tới trình khởi chạy ở chế độ tiện ích bổ
    /// sung, hoặc tới chính tệp exe nếu không.
    pub fn run_target(&self, exe: &Path) -> PathBuf {
        match self {
            Layout::Standalone => exe.to_path_buf(),
            Layout::Addon { root, .. } | Layout::Launcher { root, .. } => root.join(LAUNCHER_NAME),
        }
    }
}

/// Giá trị khóa Run cho một exe: đường dẫn nằm trong dấu ngoặc kép.
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Đường dẫn từ giá trị khóa Run (có hoặc không có ngoặc kép, bỏ tham số).
pub fn run_value_path(value: &str) -> Option<PathBuf> {
    let v = value.trim();
    let path = match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => v.split(' ').next()?,
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Có cần ghi lại giá trị Run hiện đang đặt là `current` hay không. Ở chế độ
/// tiện ích bổ sung, ghi lại nếu nó không trỏ tới `wanted`; nếu không, chỉ
/// ghi lại khi nó trỏ tới một exe không còn tồn tại (bản build phát triển
/// không chiếm quyền khởi động của NotchNeik đã cài).
pub fn should_rewrite_run(current: &str, wanted: &Path, addon: bool, exists: impl Fn(&Path) -> bool) -> bool {
    let Some(path) = run_value_path(current) else { return true };
    if addon {
        !path.to_string_lossy().eq_ignore_ascii_case(&wanted.to_string_lossy())
    } else {
        !exists(&path)
    }
}

/// Chuyển phiên bản `X.Y.Z[-gì đó]` thành số có thể so sánh: ba phần số đầu
/// tiên (giống `newer` của Rusty Files), mỗi phần 10 bit.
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

/// Yêu cầu mà phiên bản chạy thứ hai gửi tới phiên bản đang chạy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    /// Không có tham số (nút Mở của Rusty Files).
    Open = 1,
    /// `--settings`.
    Settings = 2,
    /// `--quit`.
    Quit = 3,
    /// `--uninstall`: trước khi thư mục bị xóa, dọn những gì đã để lại bên
    /// ngoài thư mục đó (giá trị trong khóa Run) và đóng tiến trình đang chạy (D151).
    Uninstall = 4,
}

impl Remote {
    /// Lệnh được yêu cầu bởi các tham số.
    /// Kiểm tra toàn bộ tham số: Rusty Files đặt `--theme` và `--lang` ở phía trước (D149).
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

/// Hành động mà tiến trình đang chạy thực hiện với một lệnh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Mở Cài đặt (hoặc đưa lên phía trước).
    OpenSettings,
    /// Lưu và thoát.
    Quit,
}

/// Cách xử lý lệnh `remote` từ phiên bản `sender` (theo `pack_version`) khi
/// tiến trình hiện tại là `mine`. Mở bằng phiên bản mới hơn là bàn giao: bản
/// cũ thoát để bản mới khởi chạy.
pub fn reply(remote: Remote, sender: u32, mine: u32) -> Reply {
    match remote {
        Remote::Open if sender > mine => Reply::Quit,
        Remote::Open | Remote::Settings => Reply::OpenSettings,
        Remote::Quit | Remote::Uninstall => Reply::Quit,
    }
}

/// Giá trị khóa Run có trỏ vào bên trong `root` — thư mục tiện ích bổ sung
/// sắp bị xóa — hay không (D151): khi gỡ cài đặt chỉ xóa mục đó, không bao
/// giờ xóa mục của một bản NotchNeik cài riêng.
pub fn run_value_inside(value: &str, root: &Path) -> bool {
    let Some(path) = run_value_path(value) else { return false };
    let p = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    let mut r = root.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    if !r.ends_with('\\') {
        r.push('\\');
    }
    p.starts_with(&r)
}

/// Giá trị của `key` trong `settings.toml` của Rusty Files, bỏ dấu ngoặc kép:
/// chỉ đọc phần đầu tệp, trước bảng đầu tiên, nơi lưu `language` và `theme` (D147, D149).
pub fn rusty_files_value<'a>(toml: &'a str, key: &str) -> Option<&'a str> {
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            return None;
        }
        let Some(rest) = line.strip_prefix(key) else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        return Some(value.trim().trim_matches('"').trim());
    }
    None
}

/// Giá trị của `--name x` (hoặc `--name=x`) trong các tham số mà Rusty
/// Files dùng để mở một tiện ích bổ sung: `--theme system|light|dark|black`
/// và `--lang system|en|vi|vi-VN|…` (D149).
pub fn launch_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().map(String::as_str).filter(|v| !v.starts_with("--"));
        }
        if let Some(v) = a.strip_prefix(name).and_then(|r| r.strip_prefix('=')) {
            return Some(v);
        }
    }
    None
}

/// Giá trị cố định mà Rusty Files đặt cho một tùy chọn: `None` nếu theo hệ thống.
pub fn fixed(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("system"))
}

/// Giao diện của Rusty Files có phải tối không: `dark` và `black` là có,
/// `light` là không; giá trị khác (hoặc `system`) thì theo Windows (D149).
pub fn theme_is_dark(theme: &str) -> Option<bool> {
    match theme.to_ascii_lowercase().as_str() {
        "dark" | "black" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

/// Giá trị cần ghi vào khóa Run khi khởi động (D148). Khi chạy độc lập, lần
/// khởi động đầu tiên ghi theo cài đặt (mặc định bật, D40). Khi là tiện ích
/// bổ sung của Rusty Files thì không bao giờ tự ghi: tác giả không cho phép
/// tiện ích tự khởi động cùng Windows mà không hỏi; sẽ hỏi ngay trên notch.
pub fn autostart_at_start(first_run: bool, addon: bool, wanted: bool) -> Option<bool> {
    (!addon && first_run).then_some(wanted)
}

/// Có cần hỏi "Khởi động NotchNeik cùng Windows?" không (D148): ở chế độ
/// tiện ích bổ sung, khi người dùng chưa trả lời và chưa bật tự khởi động.
pub fn should_ask_autostart(addon: bool, asked: bool, enabled: bool) -> bool {
    addon && !asked && !enabled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(files: &'static [(&'static str, &'static str)]) -> impl Fn(&Path) -> Option<String> {
        move |p: &Path| files.iter().find(|(n, _)| Path::new(n) == p).map(|(_, t)| t.to_string())
    }

    const ROOT: &str = r"C:\u\AppData\Local\rustyfiles-addons\notchneik";

    #[test]
    fn rustyfiles_hands_its_look_and_language() {
        let toml = "theme = \"black\"\nlanguage = \"vi-VN\"\n[columns]\ntheme = \"light\"\n";
        assert_eq!(rusty_files_value(toml, "theme"), Some("black"));
        assert_eq!(rusty_files_value(toml, "language"), Some("vi-VN"));
        assert_eq!(
            rusty_files_value("[a]\ntheme = \"dark\"", "theme"),
            None,
            "không lấy bên trong bảng"
        );
        assert_eq!(rusty_files_value("theme_folder = \"x\"\n", "theme"), None);
        let args: Vec<String> = ["--theme", "dark", "--lang", "vi-VN"].iter().map(|s| s.to_string()).collect();
        assert_eq!(launch_value(&args, "--theme"), Some("dark"));
        assert_eq!(launch_value(&args, "--lang"), Some("vi-VN"));
        assert_eq!(launch_value(&["--lang=en".to_string()], "--lang"), Some("en"));
        assert_eq!(launch_value(&["--lang".to_string(), "--settings".to_string()], "--lang"), None);
        assert_eq!(fixed(Some("system")), None);
        assert_eq!(fixed(Some("")), None);
        assert_eq!(fixed(Some("tr")), Some("tr"));
        assert_eq!(theme_is_dark("black"), Some(true));
        assert_eq!(theme_is_dark("Light"), Some(false));
        assert_eq!(theme_is_dark("system"), None);
    }

    #[test]
    fn the_portable_and_test_copies_of_rustyfiles_count_too() {
        // Với `RUSTYFILES_CONFIG_DIR` hoặc bản portable, Rusty Files cài
        // vào `<dữ liệu>\addons\notchneik` (đã kiểm tra với bộ cài đặt, D151).
        let root = r"C:\p\cfg\addons\notchneik";
        let files: &'static [(&'static str, &'static str)] = &[(
            r"C:\p\cfg\addons\notchneik\installed.json",
            r#"{"version":"0.2.0","exe":"notchneik.exe"}"#,
        )];
        let got = Layout::detect(&Path::new(root).join(r"0.2.0\notchneik.exe"), reader(files));
        assert_eq!(
            got,
            Layout::Addon {
                root: PathBuf::from(root),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn uninstall_removes_only_a_run_value_inside_the_add_on() {
        let root = Path::new(ROOT);
        assert!(run_value_inside(&format!("\"{ROOT}\\notchneik-start.exe\""), root));
        assert!(run_value_inside(
            &format!("\"{}\\0.2.0\\notchneik.exe\"", ROOT.to_uppercase()),
            root
        ));
        assert!(
            !run_value_inside(r#""C:\u\AppData\Local\Programs\NotchNeik\notchneik.exe""#, root),
            "NotchNeik khác"
        );
        assert!(
            !run_value_inside(&format!("\"{ROOT}-otro\\notchneik.exe\""), root),
            "thư mục có tên dài hơn"
        );
        assert!(!run_value_inside("", root));
        assert_eq!(Remote::from_args(&["--uninstall".to_string()]), Remote::Uninstall);
        assert_eq!(reply(Remote::Uninstall, 0, 0), Reply::Quit);
        assert_eq!(Remote::from_code(4), Some(Remote::Uninstall));
    }

    #[test]
    fn the_order_is_found_after_rustyfiles_arguments() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Remote::from_args(&a(&["--theme", "dark", "--lang", "en"])), Remote::Open);
        assert_eq!(
            Remote::from_args(&a(&["--theme", "dark", "--lang", "en", "--settings"])),
            Remote::Settings
        );
        assert_eq!(Remote::from_args(&a(&["--quit"])), Remote::Quit);
        assert_eq!(Remote::from_args(&a(&[])), Remote::Open);
    }

    #[test]
    fn as_an_add_on_it_never_starts_with_windows_unasked() {
        assert_eq!(autostart_at_start(true, false, true), Some(true), "chạy độc lập, lần đầu sẽ bật");
        assert_eq!(autostart_at_start(false, false, true), None, "sau đó chỉ đọc");
        assert_eq!(autostart_at_start(true, true, true), None, "tiện ích bổ sung: không đụng tới");
        assert!(should_ask_autostart(true, false, false));
        assert!(!should_ask_autostart(true, true, false), "đã trả lời rồi");
        assert!(!should_ask_autostart(true, false, true), "đã tự khởi động cùng Windows");
        assert!(!should_ask_autostart(false, false, false), "chạy độc lập không hỏi");
    }

    #[test]
    fn installed_json_is_read_like_rustyfiles() {
        let i = parse_installed(r#"{"version":"0.2.0","exe":"notchneik.exe"}"#).unwrap();
        assert_eq!(
            i,
            Installed {
                version: "0.2.0".into(),
                exe: "notchneik.exe".into()
            }
        );
        assert!(
            parse_installed(r#"{"version":"0.2.0","exe":"..\\evil.exe"}"#).is_none(),
            "không được chứa thư mục"
        );
        assert!(
            parse_installed(r#"{"version":"0..2","exe":"notchneik.exe"}"#).is_none(),
            "phần rỗng"
        );
        assert!(parse_installed(r#"{"version":"0.2 0","exe":"notchneik.exe"}"#).is_none());
        assert!(parse_installed(r#"{"version":"","exe":"notchneik.exe"}"#).is_none());
        assert!(parse_installed("basura").is_none());
    }

    #[test]
    fn a_versioned_exe_with_installed_json_is_the_addon() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchneik.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchneik\installed.json",
            r#"{"version":"0.2.0","exe":"notchneik.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Addon {
                root: PathBuf::from(ROOT),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn an_older_version_still_running_is_the_addon_too() {
        // Rusty Files đã cập nhật khi NotchNeik đang chạy: installed.json đã
        // ghi phiên bản mới, nhưng bản này vẫn là một tiện ích bổ sung.
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchneik.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchneik\installed.json",
            r#"{"version":"0.3.0","exe":"notchneik.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Addon {
                root: PathBuf::from(ROOT),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn without_installed_json_it_is_standalone() {
        let exe = PathBuf::from(r"C:\Program Files\NotchNeik\notchneik.exe");
        assert_eq!(Layout::detect(&exe, |_| None), Layout::Standalone);
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchneik.exe");
        assert_eq!(Layout::detect(&exe, |_| None), Layout::Standalone);
        let dev = PathBuf::from(r"D:\dev\notchneik\target\release\notchneik.exe");
        assert_eq!(
            Layout::detect(&dev, |_| Some("{}".into())),
            Layout::Standalone,
            "installed.json không đọc được"
        );
    }

    #[test]
    fn the_launcher_points_at_the_installed_version() {
        let exe = PathBuf::from(ROOT).join("notchneik-start.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchneik\installed.json",
            r#"{"version":"0.3.0","exe":"notchneik.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Launcher {
                root: PathBuf::from(ROOT),
                target: Some(PathBuf::from(ROOT).join("0.3.0").join("notchneik.exe")),
            }
        );
        assert_eq!(
            Layout::detect(&exe, |_| None),
            Layout::Launcher {
                root: PathBuf::from(ROOT),
                target: None
            },
            "không có phiên bản đã cài thì không có gì để khởi chạy"
        );
    }

    #[test]
    fn names_are_matched_without_case() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("NotchNeik.EXE");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchneik\installed.json",
            r#"{"version":"0.2.0","exe":"notchneik.exe"}"#,
        )]);
        assert!(Layout::detect(&exe, read).is_addon());
    }

    #[test]
    fn run_points_at_the_launcher_only_as_an_addon() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchneik.exe");
        let addon = Layout::Addon {
            root: PathBuf::from(ROOT),
            version: "0.2.0".into(),
        };
        assert_eq!(addon.run_target(&exe), PathBuf::from(ROOT).join("notchneik-start.exe"));
        let launcher = Layout::Launcher {
            root: PathBuf::from(ROOT),
            target: None,
        };
        assert_eq!(launcher.run_target(&exe), PathBuf::from(ROOT).join("notchneik-start.exe"));
        let own = PathBuf::from(r"C:\Program Files\NotchNeik\notchneik.exe");
        assert_eq!(Layout::Standalone.run_target(&own), own);
    }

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
        let wanted = PathBuf::from(ROOT).join("notchneik-start.exe");
        let old = format!("\"{ROOT}\\0.1.0\\notchneik.exe\"");
        assert!(
            should_rewrite_run(&old, &wanted, true, |_| true),
            "tiện ích bổ sung: trỏ tới trình khởi chạy"
        );
        assert!(!should_rewrite_run(&run_value(&wanted), &wanted, true, |_| true));
        assert!(
            !should_rewrite_run(&run_value(&wanted).to_uppercase(), &wanted, true, |_| true),
            "Windows không phân biệt hoa thường"
        );
        let installed = r#""C:\Program Files\NotchNeik\notchneik.exe""#;
        let dev = PathBuf::from(r"D:\dev\target\release\notchneik.exe");
        assert!(
            !should_rewrite_run(installed, &dev, false, |_| true),
            "bản phát triển không chiếm quyền"
        );
        assert!(
            should_rewrite_run(installed, &dev, false, |_| false),
            "mục không còn tồn tại thì sửa lại"
        );
    }

    #[test]
    fn versions_pack_like_rustyfiles_compares_them() {
        assert!(pack_version("0.2.0") > pack_version("0.1.9"));
        assert!(pack_version("1.0.0") > pack_version("0.99.99"));
        assert!(pack_version("0.10.0") > pack_version("0.9.0"));
        assert_eq!(pack_version("0.1.0-beta.6"), pack_version("0.1.0"), "hậu tố không tính");
        assert_eq!(pack_version("v0.2.0"), pack_version("0.2.0"));
        assert_eq!(pack_version("basura"), 0);
        assert_eq!(pack_version("5000.0.0"), pack_version("1023.0.0"), "bị giới hạn, không bị tràn");
    }

    #[test]
    fn arguments_name_the_remote_order() {
        let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(Remote::from_args(&a(&[])), Remote::Open);
        assert_eq!(Remote::from_args(&a(&["--settings"])), Remote::Settings);
        assert_eq!(Remote::from_args(&a(&["--quit"])), Remote::Quit);
        assert_eq!(Remote::from_args(&a(&["--otra"])), Remote::Open);
        for r in [Remote::Open, Remote::Settings, Remote::Quit] {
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
    }
}
