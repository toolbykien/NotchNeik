//! Ngăn chặn chuỗi chưa được dịch lọt vào mã nguồn (D147): quét mã của ứng dụng
//! và báo lỗi nếu thấy chuỗi ký tự có dấu đặc trưng ngoài `t!`, `tf!` và
//! `Text::new`, ngoài chú thích và ngoài các bài kiểm thử.

use std::path::{Path, PathBuf};

/// Các chuỗi không phải văn bản giao diện: từ khóa tìm trong dữ liệu Windows
/// trả về, không phải chuỗi hiển thị.
const ALLOWED: &[(&str, &str)] = &[("services/bluetooth.rs", "ratón")];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Mã nguồn không tính phần kiểm thử: phần đứng trước `#[cfg(test)]` đầu tiên.
fn without_tests(src: &str) -> &str {
    src.find("#[cfg(test)]").map_or(src, |i| &src[..i])
}

/// Các chuỗi ký tự nằm ngoài chú thích và ngoài các lệnh gọi dịch thuật,
/// kèm theo số dòng của chúng.
fn bare_literals(src: &str) -> Vec<(usize, String)> {
    let b: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut line = 1;
    let mut i = 0;
    // Độ sâu dấu ngoặc đơn bên trong lệnh gọi dịch thuật (0: ở ngoài).
    let mut inside = 0usize;
    let starts_call = |i: usize| -> Option<usize> {
        for pat in ["t!(", "tf!(", "Text::new("] {
            let p: Vec<char> = pat.chars().collect();
            if b[i..].starts_with(&p) {
                let before = if i == 0 { ' ' } else { b[i - 1] };
                if !before.is_alphanumeric() && before != '_' {
                    return Some(p.len());
                }
            }
        }
        None
    };
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                if b[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == '\'' && b.get(i + 2) == Some(&'\'') {
            // Một ký tự đơn lẻ như '(' hoặc '"'.
            i += 3;
        } else if c == '\'' && b.get(i + 1) == Some(&'\\') {
            while i < b.len() && !(b[i] == '\'' && i > 0 && b[i - 1] != '\\') {
                i += 1;
            }
            i += 1;
        } else if c == 'r' && (b.get(i + 1) == Some(&'"') || b.get(i + 1) == Some(&'#')) && (i == 0 || !b[i - 1].is_alphanumeric()) {
            // r"..." hoặc r#"..."#.
            let mut j = i + 1;
            let mut hashes = 0;
            while b.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if b.get(j) != Some(&'"') {
                i += 1;
                continue;
            }
            let start = j + 1;
            let mut k = start;
            loop {
                if k >= b.len() {
                    break;
                }
                if b[k] == '"' && (0..hashes).all(|h| b.get(k + 1 + h) == Some(&'#')) {
                    break;
                }
                k += 1;
            }
            let s: String = b[start..k.min(b.len())].iter().collect();
            if inside == 0 {
                out.push((line, s.clone()));
            }
            line += s.matches('\n').count();
            i = k + 1 + hashes;
        } else if c == '"' {
            let mut k = i + 1;
            while k < b.len() && b[k] != '"' {
                if b[k] == '\\' {
                    k += 1;
                }
                k += 1;
            }
            let s: String = b[i + 1..k.min(b.len())].iter().collect();
            if inside == 0 {
                out.push((line, s.clone()));
            }
            line += s.matches('\n').count();
            i = k + 1;
        } else if inside == 0 {
            if let Some(n) = starts_call(i) {
                inside = 1;
                i += n;
            } else {
                i += 1;
            }
        } else {
            if c == '(' {
                inside += 1;
            } else if c == ')' {
                inside -= 1;
            }
            i += 1;
        }
    }
    out
}

fn looks_non_english(s: &str) -> bool {
    s.chars().any(|c| {
        "áéíóúñÁÉÍÓÚÑ¿¡ăâđêôơưĂÂĐÊÔƠƯàèìòùỳÀÈÌÒÙỲảẻỉỏủỷẢẺỈỎỦỶãẽĩõũỹÃẼĨÕŨỸạẹịọụỵẠẸỊỌỤỴấầẩẫậẤẦẨẪẬắằẳẵặẮẰẲẴẶếềểễệẾỀỂỄỆốồổỗộỐỒỔỖỘớờởỡợỚỜỞỠỢứừửữựỨỪỬỮỰ"
            .contains(c)
    })
}

#[test]
fn every_localized_text_has_all_languages() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    let mut bad = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if rel == "i18n_guard.rs" || rel == "tests.rs" || rel.ends_with("/tests.rs") {
            continue;
        }
        let src = std::fs::read_to_string(f).unwrap();
        for (line, s) in bare_literals(without_tests(&src)) {
            let allowed = ALLOWED.iter().any(|(file, word)| rel == *file && s == *word);
            if looks_non_english(&s) && !allowed {
                bad.push(format!("{rel}:{line}: \"{s}\""));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "các chuỗi chưa được dịch (hãy dùng t!, tf! hoặc Text::new):\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_guard_sees_through_comments_and_calls() {
    let src = "// \"comentario\"\nlet a = t!(\"Sí\", \"Yes\", \"Có\");\nlet b = Text::new(\n    \"Atrás\",\n    \"Back\",\n    \"Quay lại\",\n);\nlet c = tf!(\"{n} más\", \"{n} more\", \"Thêm {n}\", n = f(1));\nlet d = \"sólo\";\nlet e = '(';\nlet f = \"ok\";";
    let found: Vec<(usize, String)> = bare_literals(src).into_iter().filter(|(_, s)| looks_non_english(s)).collect();
    assert_eq!(found, vec![(9, "sólo".to_string())]);
}
