//! Ghi log tối giản ra tệp: %LOCALAPPDATA%\NotchNeik\notchneik.log (xoay vòng khi vượt quá 1 MB).
//!
//! NotchNeik (O18, O19, D122): tệp chỉ mở một lần chứ không mở mỗi dòng; cũng
//! xoay vòng ngay khi app đang chạy; dòng giống hệt dòng trước không lặp lại
//! (được đếm và ghi "×N" kèm dòng khác tiếp theo); và `pdebug!` chỉ ghi khi
//! bật `NOTCHNEIK_LOG=debug`, không định dạng gì nếu tắt.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Khi vượt quá mức này, tệp log chuyển sang `.old.log` và bắt đầu tệp mới.
const MAX_BYTES: u64 = 1_000_000;

static LOG: Mutex<Option<Log>> = Mutex::new(None);
static DEBUG: AtomicBool = AtomicBool::new(false);

struct Log {
    path: PathBuf,
    file: Option<File>,
    bytes: u64,
    repeat: Repeat,
    /// Các bộ đệm dùng lại: một dòng log không cấp phát bộ nhớ mới (O43).
    key: String,
    line: String,
}

/// Các dòng giống nhau liên tiếp: bao nhiêu dòng đã bị bỏ qua.
#[derive(Default)]
struct Repeat {
    last: String,
    count: u32,
}

impl Repeat {
    /// Nếu `key` lặp lại dòng trước, im lặng bỏ qua (trả về None). Nếu không,
    /// trả về số dòng trước đó đã bị bỏ qua để ghi chú lại trước.
    fn next(&mut self, key: &str) -> Option<u32> {
        if key == self.last {
            self.count += 1;
            return None;
        }
        self.last.clear();
        self.last.push_str(key);
        Some(std::mem::take(&mut self.count))
    }
}

pub fn init(path: PathBuf) {
    DEBUG.store(
        std::env::var("NOTCHNEIK_LOG").is_ok_and(|v| v.eq_ignore_ascii_case("debug")),
        Ordering::Relaxed,
    );
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
        // Các tệp log cũ trước khi đổi tên: không ai đọc hay xoay vòng chúng nữa.
        let _ = fs::remove_file(dir.join("notchi.log"));
        let _ = fs::remove_file(dir.join("stabar.log"));
    }
    let mut log = Log {
        path,
        file: None,
        bytes: 0,
        repeat: Repeat::default(),
        key: String::new(),
        line: String::new(),
    };
    log.open();
    if let Ok(mut g) = LOG.lock() {
        *g = Some(log);
    }
}

impl Log {
    /// Mở tệp để ghi nối tiếp; nếu đã vượt giới hạn thì xoay vòng trước.
    fn open(&mut self) {
        let size = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if size > MAX_BYTES {
            self.file = None;
            let _ = fs::rename(&self.path, self.path.with_extension("old.log"));
        }
        self.bytes = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
    }

    fn put(&mut self, line: &str) {
        if self.file.is_none() {
            self.open();
        }
        let ok = self.file.as_mut().is_some_and(|f| f.write_all(line.as_bytes()).is_ok());
        if !ok {
            // Mở lại ở dòng tiếp theo (tệp có thể đã biến mất).
            self.file = None;
            return;
        }
        self.bytes += line.len() as u64;
        if self.bytes > MAX_BYTES {
            self.file = None;
            self.open();
        }
    }
}

/// Kiểm tra `pdebug!` có đang ghi không (`NOTCHNEIK_LOG=debug`).
pub fn debug_on() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

pub fn write(level: &str, msg: &str) {
    use std::fmt::Write as _;
    let t = crate::clock::local_now();
    let stamp = |s: &mut String| {
        let _ = write!(
            s,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} ",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        );
    };
    if cfg!(debug_assertions) {
        let mut s = String::new();
        stamp(&mut s);
        eprintln!("{s}[{level}] {msg}");
    }
    let Ok(mut g) = LOG.lock() else { return };
    let Some(log) = g.as_mut() else { return };
    // Khóa và dòng nằm trong các bộ đệm tái sử dụng (O43).
    log.key.clear();
    let _ = write!(log.key, "[{level}] {msg}");
    let Some(quiet) = log.repeat.next(&log.key) else { return };
    let mut line = std::mem::take(&mut log.line);
    line.clear();
    if quiet > 0 {
        stamp(&mut line);
        let _ = writeln!(line, "[INFO] (the previous line repeated ×{quiet})");
    }
    stamp(&mut line);
    line.push_str(&log.key);
    line.push('\n');
    log.put(&line);
    log.line = line;
}

#[macro_export]
macro_rules! pinfo {
    ($($t:tt)*) => { $crate::plog::write("INFO", &format!($($t)*)) };
}

#[macro_export]
macro_rules! pwarn {
    ($($t:tt)*) => { $crate::plog::write("WARN", &format!($($t)*)) };
}

#[macro_export]
macro_rules! perror {
    ($($t:tt)*) => { $crate::plog::write("ERROR", &format!($($t)*)) };
}

/// Chi tiết để chẩn đoán: chỉ ghi khi bật `NOTCHNEIK_LOG=debug` (O19). Khi
/// tắt thì không định dạng gì cả.
#[macro_export]
macro_rules! pdebug {
    ($($t:tt)*) => {
        if $crate::plog::debug_on() {
            $crate::plog::write("DEBUG", &format!($($t)*))
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_like_the_previous_is_counted_not_written() {
        let mut r = Repeat::default();
        assert_eq!(r.next("a"), Some(0));
        assert_eq!(r.next("a"), None);
        assert_eq!(r.next("a"), None);
        assert_eq!(r.next("b"), Some(2), "khi gặp dòng khác tiếp theo, báo số dòng đã bỏ qua");
        assert_eq!(r.next("a"), Some(0));
    }

    #[test]
    fn the_log_rotates_while_running() {
        let dir = std::env::temp_dir().join(format!("notchneik-plog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notchneik.log");
        let mut log = Log {
            path: path.clone(),
            file: None,
            bytes: 0,
            repeat: Repeat::default(),
            key: String::new(),
            line: String::new(),
        };
        let line = format!("{}\n", "x".repeat(999));
        for _ in 0..1_100 {
            log.put(&line);
        }
        let old = fs::metadata(path.with_extension("old.log")).map(|m| m.len()).unwrap_or(0);
        let cur = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        assert!(old > MAX_BYTES, "phần cũ đã chuyển sang .old.log");
        assert!(cur < MAX_BYTES, "và tệp log bắt đầu ghi lại từ đầu");
        drop(log);
        let _ = fs::remove_dir_all(&dir);
    }
}
