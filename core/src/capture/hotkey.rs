//! Chuẩn hóa, phân tích và định dạng tổ hợp phím tắt toàn cục.

/// Trạng thái khả dụng của một tổ hợp phím tắt trên hệ thống.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyStatus {
    /// Đã đăng ký thành công / sẵn sàng sử dụng.
    Available,
    /// Đang bị ứng dụng khác chiếm.
    Occupied,
}

/// Tổ hợp phím đã phân tích.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub key: String,
}

/// Các phím có thể dùng độc lập không cần Ctrl/Alt/Shift.
pub fn is_standalone_key(key: &str) -> bool {
    let k = key.trim().to_ascii_lowercase();
    matches!(
        k.as_str(),
        "f1" | "f2"
            | "f3"
            | "f4"
            | "f5"
            | "f6"
            | "f7"
            | "f8"
            | "f9"
            | "f10"
            | "f11"
            | "f12"
            | "prtsc"
            | "printscreen"
            | "snapshot"
            | "insert"
            | "delete"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
    )
}

fn normalize_key_name(raw: &str) -> Option<String> {
    let k = raw.trim().to_ascii_lowercase();
    if k.is_empty() {
        return None;
    }
    let mapped = match k.as_str() {
        "printscreen" | "snapshot" | "prtsc" | "print" | "prtscr" | "prtsrc" => "prtsc",
        "return" => "enter",
        "ins" => "insert",
        "del" => "delete",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        "esc" | "escape" => return None,
        other => other,
    };
    if mapped.len() == 1 {
        let b = mapped.as_bytes()[0];
        if b.is_ascii_alphanumeric() || matches!(b, b',' | b'.' | b'/' | b';' | b'\'' | b'[' | b']' | b'\\' | b'-' | b'=' | b'`') {
            return Some(mapped.to_string());
        }
        return None;
    }
    if is_standalone_key(mapped) || matches!(mapped, "space" | "tab" | "enter" | "backspace") {
        Some(mapped.to_string())
    } else {
        None
    }
}

/// Chuẩn hóa chuỗi tổ hợp phím về dạng `ctrl+alt+shift+<key>` (chữ thường).
/// Chuyển `mod` thành `ctrl` trên Windows. Trả về `None` nếu chuỗi rỗng hoặc không hợp lệ.
pub fn normalize_combo(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key: Option<String> = None;

    for tok in trimmed.split('+') {
        let t = tok.trim().to_ascii_lowercase();
        if t.is_empty() {
            continue;
        }
        match t.as_str() {
            "ctrl" | "control" | "mod" => ctrl = true,
            "alt" | "menu" => alt = true,
            "shift" => shift = true,
            "meta" | "win" | "super" | "cmd" => {
                // Không dùng phím Win cho hotkey người dùng để tránh xung đột hệ thống.
                return None;
            }
            other => {
                let norm = normalize_key_name(other)?;
                if key.is_some() {
                    return None;
                }
                key = Some(norm);
            }
        }
    }

    let key = key?;
    if !ctrl && !alt && !shift && !is_standalone_key(&key) {
        return None;
    }

    let mut parts = Vec::with_capacity(4);
    if ctrl {
        parts.push("ctrl");
    }
    if alt {
        parts.push("alt");
    }
    if shift {
        parts.push("shift");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

/// Phân tích chuỗi phím tắt dạng `"ctrl+shift+s"` hoặc `"prtsc"`.
pub fn parse_hotkey_combo(raw: &str) -> Option<ParsedHotkey> {
    let norm = normalize_combo(raw)?;
    let mut parts = norm.split('+');
    let key = parts.next_back()?.to_string();
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    for tok in parts {
        match tok {
            "ctrl" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            _ => {}
        }
    }
    Some(ParsedHotkey {
        ctrl,
        alt,
        shift,
        meta: false,
        key,
    })
}

/// Định dạng chuỗi phím tắt để hiển thị đẹp trên UI (`"ctrl+shift+s"` → `"Ctrl + Shift + S"`).
pub fn format_combo_display(raw: &str) -> String {
    let Some(norm) = normalize_combo(raw) else {
        return String::new();
    };
    norm.split('+')
        .map(|tok| match tok {
            "ctrl" => "Ctrl".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "prtsc" => "PrtSc".to_string(),
            "pageup" => "PgUp".to_string(),
            "pagedown" => "PgDn".to_string(),
            "insert" => "Ins".to_string(),
            "delete" => "Del".to_string(),
            "home" => "Home".to_string(),
            "end" => "End".to_string(),
            "space" => "Space".to_string(),
            "tab" => "Tab".to_string(),
            "enter" => "Enter".to_string(),
            "backspace" => "Backspace".to_string(),
            k if k.starts_with('f') && k.len() <= 3 => k.to_ascii_uppercase(),
            k if k.len() == 1 => k.to_ascii_uppercase(),
            k => k.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_orders_modifiers() {
        assert_eq!(normalize_combo("Shift+Ctrl+S"), Some("ctrl+shift+s".into()));
        assert_eq!(normalize_combo("mod+alt+a"), Some("ctrl+alt+a".into()));
        assert_eq!(normalize_combo("PrintScreen"), Some("prtsc".into()));
        assert_eq!(normalize_combo("F12"), Some("f12".into()));
        assert_eq!(normalize_combo("  "), None);
        assert_eq!(normalize_combo("s"), None);
        assert_eq!(normalize_combo("ctrl+"), None);
        assert_eq!(normalize_combo("win+s"), None);
    }

    #[test]
    fn parses_and_formats_combos() {
        let p = parse_hotkey_combo("alt+ctrl+s").unwrap();
        assert!(p.ctrl && p.alt && !p.shift && !p.meta);
        assert_eq!(p.key, "s");
        assert_eq!(format_combo_display("ctrl+shift+s"), "Ctrl + Shift + S");
        assert_eq!(format_combo_display("snapshot"), "PrtSc");
        assert_eq!(format_combo_display("f9"), "F9");
        assert_eq!(format_combo_display(""), "");
    }
}
