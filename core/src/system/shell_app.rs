//! Các ứng dụng trong thư mục "Applications" của Windows (cả ứng dụng từ
//! Store, D131): không có đường dẫn tệp, được mở bằng `shell:AppsFolder\<id>`.
//! Shelf lưu chúng theo dạng này khi kéo từ menu Start.

/// Tiền tố đứng trước id của một ứng dụng trong thư mục "Applications".
pub const APPS_FOLDER: &str = "shell:AppsFolder\\";

/// `path` có phải là ứng dụng trong thư mục "Applications" (`shell:AppsFolder\id`) không.
pub fn is_shell_app(path: &str) -> bool {
    path.len() > APPS_FOLDER.len() && path.get(..APPS_FOLDER.len()).is_some_and(|p| p.eq_ignore_ascii_case(APPS_FOLDER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_shell_apps_folder_path_with_an_id_is_a_shell_app() {
        assert!(is_shell_app(r"shell:AppsFolder\5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"));
        assert!(is_shell_app(r"SHELL:appsfolder\x"));
        assert!(!is_shell_app(r"shell:AppsFolder\"));
        assert!(!is_shell_app(r"C:\x.exe"));
    }
}
