//! Dữ liệu người dùng bền vững và đọc/ghi JSON an toàn.
//!
//! Việc đọc không bao giờ âm thầm làm mất dữ liệu và không khiến lần ghi sau
//! phá hủy tệp mà nó không đọc được:
//!
//! * Tệp bị hỏng (lỗi JSON hoặc UTF-8) được dời sang một tên duy nhất
//!   `<stem>.corrupt-<unix>.json`, và bản sao lưu tốt gần nhất `<stem>.bak.json`
//!   sẽ được dùng nếu phân tích được ([`LoadOutcome::Recovered`]).
//! * Tệp tồn tại nhưng tạm thời không đọc được (xung đột chia sẻ, thiếu quyền,
//!   ổ mạng) sẽ được giữ nguyên và báo về [`LoadOutcome::Unreadable`]. Bên gọi
//!   không được ghi đè lên tệp đó ([`LoadOutcome::writable`]).
//!
//! Việc ghi sẽ tạo `<name>.tmp`, xả xuống đĩa, giữ tệp cũ thành
//! `<stem>.bak.json` rồi đổi tên tệp tạm đè lên đích, nên tệp đích luôn là
//! bản cũ hoặc bản mới hoàn chỉnh.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Phiên bản lược đồ của `data.json`. 2: nhật ký uống nước (`water`).
/// 3: tác vụ (`todo`). 4: `repeat_day` trong tác vụ và đọc khoan dung (D66).
/// 5: Shelf (`shelf`, D81).
pub const STORE_VERSION: u32 = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub version: u32,
    /// Trang mở gần nhất, để quay lại khi khởi động.
    pub last_page: String,
    /// Các lần uống nước trong những ngày gần đây (`water::KEEP_DAYS`).
    pub water: Vec<crate::water::WaterEntry>,
    /// Các tác vụ và danh sách của chúng (D57).
    pub todo: crate::todo::Todo,
    /// Những gì đã đặt trong Shelf (D81).
    pub shelf: crate::shelf::Shelf,
    /// Ghi chú nhanh và liên kết bookmark.
    pub notes: crate::notes::Notes,
    /// Dữ liệu học tốc độ hao pin thực tế của các thiết bị không dây.
    pub drain: crate::devices::Drain,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            last_page: String::new(),
            water: Vec::new(),
            todo: crate::todo::Todo::default(),
            shelf: crate::shelf::Shelf::default(),
            notes: crate::notes::Notes::default(),
            drain: crate::devices::Drain::default(),
        }
    }
}

impl Store {
    /// Nâng cấp `data.json` từ phiên bản cũ lên phiên bản hiện tại. Từ 1 lên 2
    /// thêm `water`, từ 2 lên 3 thêm `todo` (với danh sách Personal), từ 3 lên 4
    /// thêm `repeat_day` (rỗng: "Every month" lấy lại ngày của tác vụ) và từ 4
    /// lên 5 thêm `shelf` (rỗng); serde tự điền sẵn các trường này. Ngoài ra
    /// còn sửa chữa các tác vụ, Shelf và ghi chú bị chỉnh tay.
    pub fn migrated(mut self) -> Self {
        if self.version < STORE_VERSION {
            self.version = STORE_VERSION;
        }
        self.todo.sanitize();
        self.shelf.sanitize();
        self.notes.sanitize();
        self
    }

    /// Được ghi bởi một phiên bản ứng dụng mới hơn: vẫn đọc, nhưng không ghi
    /// đè lên (giống `settings.json`, D22).
    pub fn from_a_newer_version(&self) -> bool {
        self.version > STORE_VERSION
    }
}

/// Kết quả [`load_json`] tìm thấy trên đĩa.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadOutcome {
    /// Đã đọc và phân tích tệp thành công.
    Loaded,
    /// Chưa có tệp nào; trả về giá trị mặc định.
    Missing,
    /// Tệp bị hỏng. Đã dời sang bên cạnh và dùng bản sao lưu (nếu đọc được)
    /// hoặc giá trị mặc định. Có thể ghi đè an toàn lên đường dẫn này.
    Recovered(String),
    /// Tệp tồn tại nhưng không đọc được, hoặc bị hỏng mà không dời được sang
    /// bên cạnh. Đã giữ nguyên tệp; không được ghi đè trong phiên này.
    Unreadable(String),
}

impl LoadOutcome {
    /// Có thể ghi đè an toàn lên đường dẫn vừa đọc không (chỉ false với `Unreadable`).
    pub fn writable(&self) -> bool {
        !matches!(self, LoadOutcome::Unreadable(_))
    }

    /// Mô tả sự cố dễ đọc cho người dùng, nếu có.
    pub fn message(&self) -> Option<&str> {
        match self {
            LoadOutcome::Recovered(m) | LoadOutcome::Unreadable(m) => Some(m),
            LoadOutcome::Loaded | LoadOutcome::Missing => None,
        }
    }
}

/// Phân tích chuỗi JSON, chấp nhận BOM UTF-8 ở đầu (Notepad hay thêm vào).
pub fn parse_json<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

/// Đọc JSON từ `path`; xem tài liệu mô-đun và [`LoadOutcome`] về cách xử lý
/// tệp thiếu, hỏng và không đọc được.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> (T, LoadOutcome) {
    let problem = match fs::read(path) {
        Ok(bytes) => match std::str::from_utf8(&bytes) {
            Ok(text) => match parse_json::<T>(text) {
                Ok(v) => return (v, LoadOutcome::Loaded),
                Err(e) => e,
            },
            Err(e) => format!("not valid UTF-8: {e}"),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (T::default(), LoadOutcome::Missing),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => e.to_string(),
        Err(e) => {
            let msg = format!(
                "could not read {} ({e}); left it untouched and will not save over it",
                path.display()
            );
            return (T::default(), LoadOutcome::Unreadable(msg));
        }
    };
    recover(path, &problem)
}

/// Nhánh xử lý tệp hỏng: dùng bản sao lưu nếu đọc được, rồi dời tệp hỏng sang bên.
fn recover<T: DeserializeOwned + Default>(path: &Path, problem: &str) -> (T, LoadOutcome) {
    let backup = backup_path(path);
    let restored = read_parsed::<T>(&backup);
    match set_aside(path, unix_now()) {
        Ok(aside) => match restored {
            Some(v) => {
                let msg = format!(
                    "{} was damaged ({problem}); moved it to {} and restored from backup {}",
                    path.display(),
                    aside.display(),
                    backup.display()
                );
                (v, LoadOutcome::Recovered(msg))
            }
            None => {
                let msg = format!(
                    "{} was damaged ({problem}) and there is no usable backup; moved it to {} and started fresh",
                    path.display(),
                    aside.display()
                );
                (T::default(), LoadOutcome::Recovered(msg))
            }
        },
        Err(e) => {
            // Nếu không giữ lại được bản hỏng, lần ghi sau sẽ phá hủy bản duy nhất còn lại.
            let what = if restored.is_some() { "using the backup" } else { "using defaults" };
            let msg = format!(
                "{} was damaged ({problem}) and could not be moved aside ({e}); {what}, left the file untouched and will not save over it",
                path.display()
            );
            (restored.unwrap_or_default(), LoadOutcome::Unreadable(msg))
        }
    }
}

fn read_parsed<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    parse_json(std::str::from_utf8(&bytes).ok()?).ok()
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// `dir/<stem><suffix>` nằm cạnh `path`.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.file_stem().map(|s| s.to_os_string()).unwrap_or_else(|| "data".into());
    name.push(suffix);
    path.with_file_name(name)
}

/// `dir/<file name>.tmp`: duy nhất cho từng đích và có đuôi `.tmp` để bước
/// dọn dẹp bộ nhớ đệm có thể xóa.
fn tmp_path(path: &Path) -> PathBuf {
    let mut name: OsString = path.file_name().map(|s| s.to_os_string()).unwrap_or_else(|| "data".into());
    name.push(".tmp");
    path.with_file_name(name)
}

/// Nơi [`save_json_atomic`] lưu phiên bản trước: `<stem>.bak.json`.
pub fn backup_path(path: &Path) -> PathBuf {
    sibling(path, ".bak.json")
}

/// Dời tệp hỏng sang `<stem>.corrupt-<unix>[-n].json`, không bao giờ ghi đè
/// bản cũ. Tên được giữ chỗ trước bằng cờ tạo độc quyền để thao tác đổi tên
/// chỉ thay thế tệp rỗng tạm của ta. Nếu không đổi tên được (đang mở nơi khác),
/// chuyển sang sao chép.
fn set_aside(path: &Path, unix: u64) -> io::Result<PathBuf> {
    let aside = reserve_aside_name(path, unix)?;
    match fs::rename(path, &aside) {
        Ok(()) => Ok(aside),
        Err(rename_err) => match fs::copy(path, &aside) {
            Ok(_) => Ok(aside),
            Err(_) => {
                let _ = fs::remove_file(&aside);
                Err(rename_err)
            }
        },
    }
}

fn reserve_aside_name(path: &Path, unix: u64) -> io::Result<PathBuf> {
    for n in 0..10_000u32 {
        let suffix = if n == 0 {
            format!(".corrupt-{unix}.json")
        } else {
            format!(".corrupt-{unix}-{n}.json")
        };
        let candidate = sibling(path, &suffix);
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => {
                drop(file);
                return Ok(candidate);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            // Vd. thư mục trùng tên sẽ báo "access denied" trên Windows.
            Err(_) if candidate.exists() => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free name to move the damaged file to",
    ))
}

/// Ghi JSON bền vững và nguyên tử: ghi `<name>.tmp`, xả xuống đĩa, sao lưu
/// tệp hiện tại sang `<stem>.bak.json` (cố gắng hết mức), rồi đổi tên tệp tạm
/// đè lên đích.
pub fn save_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_json(path, value, Kind::UserEdited)
}

/// Tương tự [`save_json_atomic`] nhưng nén gọn: dành cho tệp app ghi lại thường
/// xuyên và không ai chỉnh tay (`data.json`, O17). Giảm một nửa dung lượng mỗi lần ghi.
pub fn save_json_compact_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_json(path, value, Kind::AppData)
}

/// Nguyên tử và nén gọn, không tạo bản sao `.bak.json` và không xả xuống đĩa:
/// dành cho bộ nhớ đệm có thể tái tạo (vd. lời bài hát, O33). Sập ứng dụng đúng
/// lúc chỉ mất một mục chứ không bao giờ làm hỏng tệp (tệp tạm + đổi tên).
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_json(path, value, Kind::Cache)
}

/// Cách thức ghi một tệp JSON (O17, O33).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Định dạng đẹp, bền vững và có sao lưu: tệp người dùng có thể chỉnh tay.
    UserEdited,
    /// Nén gọn, bền vững và có sao lưu: dữ liệu người dùng.
    AppData,
    /// Nén gọn, không xả đĩa, không sao lưu: có thể tái tạo.
    Cache,
}

/// Tương tự [`save_json_compact_atomic`] cho JSON đã tuần tự hóa: bền vững,
/// nguyên tử và có bản sao `.bak.json` (bên gọi so sánh byte với lần ghi trước
/// để bỏ qua các lần ghi giống hệt nhau, O16).
pub fn save_bytes_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(path, bytes, true)
}

/// Ghi nguyên tử các `bytes` thô vào `path` (tệp tạm + đổi tên), không sao lưu.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(path, bytes, false)
}

fn write_json<T: Serialize>(path: &Path, value: &T, kind: Kind) -> io::Result<()> {
    let json = if kind == Kind::UserEdited {
        serde_json::to_vec_pretty(value)
    } else {
        serde_json::to_vec(value)
    }
    .map_err(io::Error::other)?;
    write_file(path, &json, kind != Kind::Cache, kind != Kind::Cache)
}

fn write_atomic(path: &Path, bytes: &[u8], backup: bool) -> io::Result<()> {
    write_file(path, bytes, backup, true)
}

fn write_file(path: &Path, bytes: &[u8], backup: bool, durable: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)?;
        }
    }
    let tmp = tmp_path(path);
    if let Err(e) = write_synced(&tmp, bytes, durable) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if backup {
        backup_existing(path);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if durable {
        sync_parent_dir(path);
    }
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8], durable: bool) -> io::Result<()> {
    let mut f = File::create(path)?;
    f.write_all(bytes)?;
    if durable {
        f.sync_all()?;
    }
    Ok(())
}

/// Giữ tệp hiện tại làm `<stem>.bak.json` qua tệp tạm để việc sao lưu bị gián
/// đoạn không bao giờ để lại bản ghi dở. Liên kết cứng không tốn công sao chép
/// (O15): thao tác đổi tên kế tiếp thay tên đích, nội dung cũ vẫn còn dưới tên
/// sao lưu. Ở nơi không hỗ trợ liên kết (FAT), dùng sao chép. Cố gắng hết mức.
fn backup_existing(path: &Path) {
    if !path.is_file() {
        return;
    }
    let bak = backup_path(path);
    let tmp = tmp_path(&bak);
    let _ = fs::remove_file(&tmp);
    let kept = fs::hard_link(path, &tmp).is_ok() || fs::copy(path, &tmp).is_ok();
    let ok = kept && fs::rename(&tmp, &bak).is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
}

/// Đảm bảo thao tác đổi tên được bền vững khi hệ điều hành cho phép đồng bộ thư mục.
#[cfg(unix)]
fn sync_parent_dir(path: &Path) {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("notchneik-core-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Các tệp trong `d` có tên chứa `.corrupt-`, đã sắp xếp.
    fn corrupt_files(d: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().contains(".corrupt-"))
            .collect();
        v.sort();
        v
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn sample(n: u32) -> Store {
        Store {
            version: STORE_VERSION,
            last_page: format!("page {n}"),
            ..Default::default()
        }
    }

    #[test]
    fn missing_is_default() {
        let d = tmpdir("missing");
        let p = d.join("store.json");
        let (s, outcome): (Store, _) = load_json(&p);
        assert_eq!(outcome, LoadOutcome::Missing);
        assert!(outcome.writable());
        assert!(outcome.message().is_none());
        assert_eq!(s, Store::default());
        // Chỉ có bản sao lưu không làm sống lại tệp người dùng đã xóa.
        save_json_atomic(&backup_path(&p), &sample(1)).unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert_eq!(outcome, LoadOutcome::Missing);
        assert_eq!(s, Store::default());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_json_without_backup_is_moved_aside() {
        let d = tmpdir("corrupt");
        let p = d.join("store.json");
        fs::write(&p, "{not json").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
        assert!(outcome.writable());
        assert!(outcome.message().unwrap().contains("started fresh"));
        assert_eq!(s, Store::default());
        assert!(!p.exists());
        let aside = corrupt_files(&d);
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read_to_string(&aside[0]).unwrap(), "{not json");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn empty_file_counts_as_damaged() {
        let d = tmpdir("empty");
        let p = d.join("store.json");
        fs::write(&p, "").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)));
        assert_eq!(s, Store::default());
        assert_eq!(corrupt_files(&d).len(), 1);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn invalid_utf8_is_recovered_and_moved_aside() {
        let d = tmpdir("utf8");
        let p = d.join("store.json");
        let bad: &[u8] = b"{\"last_page\":\"\xff\xfe\"}";
        fs::write(&p, bad).unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
        assert!(outcome.message().unwrap().contains("UTF-8"));
        assert_eq!(s, Store::default());
        assert!(!p.exists());
        let aside = corrupt_files(&d);
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read(&aside[0]).unwrap(), bad);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn backup_is_used_when_main_file_is_corrupt() {
        let d = tmpdir("usebak");
        let p = d.join("store.json");
        save_json_atomic(&p, &sample(1)).unwrap();
        save_json_atomic(&p, &sample(2)).unwrap();
        fs::write(&p, "{\"last_page\": [trunc").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
        assert!(outcome.writable());
        assert!(outcome.message().unwrap().contains("restored from backup"));
        assert_eq!(s, sample(1));
        assert!(!p.exists());
        assert_eq!(corrupt_files(&d).len(), 1);
        // Bản sao lưu vẫn giữ nguyên cho tới khi có tệp chính mới thay thế.
        save_json_atomic(&p, &s).unwrap();
        let (bak, _): (Store, _) = load_json(&backup_path(&p));
        assert_eq!(bak, sample(1));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn damaged_backup_falls_back_to_default() {
        let d = tmpdir("badbak");
        let p = d.join("settings.json");
        fs::write(&p, "nope").unwrap();
        fs::write(backup_path(&p), "also nope").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)));
        assert_eq!(s, Store::default());
        assert!(backup_path(&p).exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn unique_aside_names_never_overwrite() {
        let d = tmpdir("unique");
        let p = d.join("store.json");
        fs::write(d.join("store.corrupt-123.json"), "earliest").unwrap();
        fs::write(&p, "second").unwrap();
        let a = set_aside(&p, 123).unwrap();
        assert_eq!(a, d.join("store.corrupt-123-1.json"));
        fs::write(&p, "third").unwrap();
        let b = set_aside(&p, 123).unwrap();
        assert_eq!(b, d.join("store.corrupt-123-2.json"));
        assert_eq!(fs::read_to_string(d.join("store.corrupt-123.json")).unwrap(), "earliest");
        assert_eq!(fs::read_to_string(&a).unwrap(), "second");
        assert_eq!(fs::read_to_string(&b).unwrap(), "third");
        assert!(!p.exists());

        // Hai lần đọc tệp hỏng liên tiếp đều giữ lại cả hai bản.
        fs::write(&p, "fourth {").unwrap();
        let _: (Store, _) = load_json(&p);
        fs::write(&p, "fifth {").unwrap();
        let _: (Store, _) = load_json(&p);
        let contents: Vec<String> = corrupt_files(&d).iter().map(|f| fs::read_to_string(f).unwrap()).collect();
        assert_eq!(contents.len(), 5);
        assert!(contents.contains(&"fourth {".to_string()));
        assert!(contents.contains(&"fifth {".to_string()));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn unreadable_is_left_in_place_and_not_writable() {
        let d = tmpdir("unreadable");
        // Đặt một thư mục ngay tại đường dẫn tệp: đọc sẽ thất bại, nhưng không
        // phải với NotFound hay InvalidData.
        let p = d.join("store.json");
        fs::create_dir_all(&p).unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Unreadable(_)), "{outcome:?}");
        assert!(!outcome.writable());
        assert!(outcome.message().is_some());
        assert_eq!(s, Store::default());
        assert!(p.is_dir());
        assert!(corrupt_files(&d).is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn data_saves_are_compact_and_keep_their_backup() {
        // O17: data.json được ghi lại thường xuyên và không ai chỉnh tay.
        let d = tmpdir("compact");
        let (pretty, compact) = (d.join("pretty.json"), d.join("compact.json"));
        save_json_atomic(&pretty, &sample(1)).unwrap();
        save_json_compact_atomic(&compact, &sample(1)).unwrap();
        save_json_compact_atomic(&compact, &sample(2)).unwrap();
        let (cur, outcome): (Store, _) = load_json(&compact);
        assert_eq!((cur, outcome), (sample(2), LoadOutcome::Loaded));
        let (bak, _): (Store, _) = load_json(&backup_path(&compact));
        assert_eq!(bak, sample(1));
        let (p, c) = (fs::read(&pretty).unwrap(), fs::read(&backup_path(&compact)).unwrap());
        assert!(c.len() < p.len() && !c.contains(&b'\n'), "không thụt lề và không xuống dòng");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cache_writes_are_compact_without_backup_or_leftovers() {
        let d = tmpdir("cache");
        let p = d.join("entry.json");
        write_json_atomic(&p, &sample(1)).unwrap();
        write_json_atomic(&p, &sample(2)).unwrap();
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(2));
        assert_eq!(names(&d), vec!["entry.json".to_string()]);
        assert!(!fs::read(&p).unwrap().contains(&b'\n'));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn save_creates_backup_of_previous_version() {
        let d = tmpdir("mkbak");
        let p = d.join("store.json");
        save_json_atomic(&p, &sample(1)).unwrap();
        assert!(!backup_path(&p).exists(), "nothing to back up on the first save");
        save_json_atomic(&p, &sample(2)).unwrap();
        assert_eq!(backup_path(&p), d.join("store.bak.json"));
        let (bak, outcome): (Store, _) = load_json(&backup_path(&p));
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(bak, sample(1));
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(2));
        // Không còn tệp tạm nào sót lại.
        assert_eq!(names(&d), vec!["store.bak.json".to_string(), "store.json".to_string()]);
        // Bản sao lưu là một liên kết cứng (O15): lần lưu tiếp theo sẽ thay
        // thế nó bằng phiên bản trước đó, không đụng tới bản mới.
        save_json_atomic(&p, &sample(3)).unwrap();
        let (bak, _): (Store, _) = load_json(&backup_path(&p));
        assert_eq!(bak, sample(2));
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(3));
        assert_eq!(names(&d), vec!["store.bak.json".to_string(), "store.json".to_string()]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn write_without_backup() {
        let d = tmpdir("nobak");
        let p = d.join("cache").join("abc.json");
        write_json_atomic(&p, &sample(1)).unwrap();
        write_json_atomic(&p, &sample(2)).unwrap();
        assert_eq!(names(&d.join("cache")), vec!["abc.json".to_string()]);
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(2));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn parse_json_tolerates_bom() {
        let s: Store = parse_json("\u{feff}{\"last_page\":\"water\"}").unwrap();
        assert_eq!(s.last_page, "water");
        assert!(parse_json::<Store>("{").is_err());
        let d = tmpdir("bom");
        let p = d.join("settings.json");
        fs::write(&p, "\u{feff}{\"last_page\":\"tasks\"}").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(s.last_page, "tasks");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn outcome_helpers() {
        assert!(LoadOutcome::Loaded.writable());
        assert!(LoadOutcome::Missing.writable());
        assert!(LoadOutcome::Recovered("r".into()).writable());
        assert!(!LoadOutcome::Unreadable("u".into()).writable());
        assert_eq!(LoadOutcome::Recovered("r".into()).message(), Some("r"));
        assert_eq!(LoadOutcome::Unreadable("u".into()).message(), Some("u"));
        assert_eq!(LoadOutcome::Loaded.message(), None);
    }

    #[test]
    fn sidecar_names() {
        let p = Path::new("dir").join("settings.json");
        assert_eq!(backup_path(&p), Path::new("dir").join("settings.bak.json"));
        assert_eq!(tmp_path(&p), Path::new("dir").join("settings.json.tmp"));
        assert_eq!(sibling(&p, ".corrupt-5.json"), Path::new("dir").join("settings.corrupt-5.json"));
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_default_loaded() {
        let dir = std::env::temp_dir().join(format!("notchneik-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");
        std::fs::write(&p, b"{ not json").unwrap();
        let (v, out): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(v.version, STORE_VERSION);
        assert!(matches!(out, LoadOutcome::Recovered(_)), "{out:?}");
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".corrupt-"))
            .collect();
        assert_eq!(kept.len(), 1, "the damaged file is kept under a .corrupt- name");
        assert_eq!(std::fs::read(dir.join(&kept[0])).unwrap(), b"{ not json");
    }

    #[test]
    fn atomic_save_round_trips() {
        let dir = std::env::temp_dir().join(format!("notchneik-store-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("data.json");
        save_json_atomic(
            &p,
            &Store {
                version: 7,
                last_page: "water".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let (v, out): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(v.version, 7);
        assert_eq!(v.last_page, "water");
        assert!(out.writable());
        assert!(!dir.join("data.json.tmp").exists());
    }

    #[test]
    fn v1_store_migrates_to_current() {
        let v: Store = parse_json(r#"{"version":1,"last_page":"water"}"#).unwrap();
        let v = v.migrated();
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.last_page, "water");
        assert!(v.water.is_empty());
    }

    #[test]
    fn v2_store_migrates_to_current() {
        let v: Store = parse_json(
            r#"{"version":2,"last_page":"todo","water":[{"at":{"year":2026,"month":10,"day":28,"hour":9,"minute":0,"second":0},"ml":250}]}"#,
        )
        .unwrap();
        let v = v.migrated();
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.last_page, "todo");
        assert_eq!(v.water.len(), 1);
        assert_eq!(v.todo.lists.len(), 1);
        assert!(v.todo.tasks.is_empty());
    }

    #[test]
    fn migration_repairs_the_task_list() {
        let v: Store = parse_json(r#"{"version":3,"todo":{"tasks":[{"id":4,"title":"a","list":7}],"lists":[]}}"#).unwrap();
        let v = v.migrated();
        assert_eq!(v.todo.lists.len(), 1);
        assert_eq!(v.todo.tasks[0].list, v.todo.lists[0].id);
        assert_eq!(v.todo.next_id, 5);
    }

    #[test]
    fn v3_store_migrates_to_v4() {
        let v: Store =
            parse_json(r#"{"version":3,"todo":{"tasks":[{"id":1,"title":"Rent","date":"2026-10-31","repeat":"monthly"}]}}"#).unwrap();
        let v = v.migrated();
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.todo.tasks[0].repeat, crate::todo::Repeat::Monthly);
        assert_eq!(v.todo.tasks[0].repeat_day, Some(31));
        assert_eq!(v.todo.lists.len(), 1);
    }

    #[test]
    fn v4_store_migrates_to_v5() {
        let v: Store = parse_json(
            r#"{"version":4,"last_page":"todo","water":[{"at":{"year":2026,"month":10,"day":28,"hour":9,"minute":0,"second":0},"ml":250}],"todo":{"tasks":[{"id":1,"title":"a"}]}}"#,
        )
        .unwrap();
        let v = v.migrated();
        assert_eq!(v.version, 5);
        assert_eq!(v.last_page, "todo");
        assert_eq!(v.water.len(), 1);
        assert_eq!(v.todo.tasks.len(), 1);
        assert!(v.shelf.items.is_empty());
        assert_eq!(v.shelf.next_id, 1);
    }

    #[test]
    fn newer_store_is_read_only() {
        let v: Store = parse_json(r#"{"version":6}"#).unwrap();
        assert!(v.from_a_newer_version());
        assert!(!Store::default().from_a_newer_version());
    }

    #[test]
    fn todo_round_trips() {
        use crate::datetime::{Date, LocalDateTime};
        let dir = tmpdir("todo");
        let p = dir.join("data.json");
        let now = LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 9,
            minute: 30,
            second: 0,
        };
        let mut s = Store::default();
        let a = s.todo.add("Dentist", Some(Date::of(&now)), now).unwrap();
        s.todo.set_time(a, Some(555));
        s.todo.set_note(a, "bring the card");
        s.todo.add("Someday", None, now).unwrap();
        save_json_atomic(&p, &s).unwrap();
        let (back, _): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(back, s);
        let text = fs::read_to_string(&p).unwrap();
        assert!(text.contains("\"2026-10-28\"") && text.contains("\"violet\""), "{text}");
    }

    #[test]
    fn water_round_trips() {
        let dir = tmpdir("water");
        let p = dir.join("data.json");
        let at = crate::datetime::LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 9,
            minute: 30,
            second: 0,
        };
        let s = Store {
            water: vec![crate::water::WaterEntry { at, ml: 250 }, crate::water::WaterEntry { at, ml: 500 }],
            ..Default::default()
        };
        save_json_atomic(&p, &s).unwrap();
        let (back, _): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(back, s);
    }
}
