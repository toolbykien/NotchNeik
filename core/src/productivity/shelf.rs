//! Shelf: khay tạm lưu vị trí các tệp và thư mục
//! dưới dạng lối tắt (không bao giờ sao chép tệp hay lưu văn bản; spec
//! `2026-10-28-shelf-design.md`, D81). Phần này chứa mọi logic không chạm Windows:
//! sức chứa, thứ tự, mục trùng, đọc chịu lỗi từ `data.json`,
//! tên, kích thước, vùng chọn và dữ liệu kéo ra ngoài.

use crate::datetime::LocalDateTime;
use crate::todo::{lenient, lenient_list};
use serde::{Deserialize, Serialize};

/// Số mục tối đa trong Shelf (spec 6.2).
pub const MAX_ITEMS: usize = 100;
/// Thời điểm kiểm tra lại xem tệp đã kéo ra còn ở đường dẫn cũ không,
/// tính bằng giây từ lúc kết thúc thao tác kéo (spec 6.3).
pub const RECHECK_S: [f64; 4] = [1.0, 5.0, 20.0, 60.0];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    #[default]
    File,
    Folder,
}

/// Một mục trên Shelf: đường dẫn của tệp hoặc thư mục.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub id: u64,
    #[serde(default, deserialize_with = "lenient")]
    pub kind: ItemKind,
    pub path: String,
    #[serde(default, deserialize_with = "lenient")]
    pub added: LocalDateTime,
}

impl ShelfItem {
    /// Cùng đường dẫn, không phân biệt chữ hoa chữ thường.
    fn is(&self, key: &str) -> bool {
        self.path.to_lowercase() == key
    }
}

/// Dữ liệu lưu trong `data.json` (`store.shelf`). Mới nhất đứng trước.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    #[serde(deserialize_with = "lenient_list")]
    pub items: Vec<ShelfItem>,
    pub next_id: u64,
}

impl Default for Shelf {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
        }
    }
}

/// Kết quả nếu thả nội dung đang kéo vào (spec 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropVerdict {
    /// Vừa: chứa từng này mục.
    Keep(usize),
    /// Không đủ cho tất cả: chỉ còn chỗ cho từng này mục.
    Room(usize),
    /// Hết chỗ.
    Full,
    /// Không có đường dẫn nào.
    Nothing,
}

/// Thông tin luồng nền biết về một đường dẫn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathInfo {
    File(u64),
    Folder,
    Missing,
}

/// Các đường dẫn đầu vào đã loại khoảng trắng hai đầu, bỏ chuỗi rỗng và
/// bỏ trùng trong chính lần kéo đó (không phân biệt hoa thường).
fn clean(paths: &[String]) -> Vec<&str> {
    let mut seen = std::collections::HashSet::new();
    paths
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty() && seen.insert(p.to_lowercase()))
        .collect()
}

impl Shelf {
    pub fn get(&self, id: u64) -> Option<&ShelfItem> {
        self.items.iter().find(|i| i.id == id)
    }

    fn position(&self, path: &str) -> Option<usize> {
        let key = path.to_lowercase();
        self.items.iter().position(|i| i.is(&key))
    }

    /// Kết quả nếu thả `paths`. Chỉ tính đường dẫn mới: mục
    /// đã có sẵn chỉ được đưa sang bên trái. Nếu không đủ chỗ cho tất cả thì không
    /// nhận mục nào (D81).
    pub fn verdict(&self, paths: &[String]) -> DropVerdict {
        let paths = clean(paths);
        if paths.is_empty() {
            return DropVerdict::Nothing;
        }
        let new = paths.iter().filter(|p| self.position(p).is_none()).count();
        let room = MAX_ITEMS.saturating_sub(self.items.len());
        if new <= room {
            DropVerdict::Keep(paths.len())
        } else if room > 0 {
            DropVerdict::Room(room)
        } else {
            DropVerdict::Full
        }
    }

    /// Lưu `paths` dưới dạng tệp (luồng nền sẽ sửa lại thành thư mục
    /// sau), mục đầu tiên nằm bên trái. Trả về số mục mới
    /// (0 nếu không đủ chỗ).
    pub fn add(&mut self, paths: &[String], now: LocalDateTime) -> usize {
        if !matches!(self.verdict(paths), DropVerdict::Keep(_)) {
            return 0;
        }
        let mut front = Vec::new();
        let mut new = 0;
        for p in clean(paths) {
            if let Some(pos) = self.position(p) {
                front.push(self.items.remove(pos));
                continue;
            }
            let id = self.take_id();
            front.push(ShelfItem {
                id,
                kind: ItemKind::File,
                path: p.to_string(),
                added: now,
            });
            new += 1;
        }
        front.append(&mut self.items);
        self.items = front;
        new
    }

    fn take_id(&mut self) -> u64 {
        let used = self.items.iter().map(|i| i.id).max().unwrap_or(0);
        let id = self.next_id.max(used + 1).max(1);
        self.next_id = id + 1;
        id
    }

    pub fn remove(&mut self, ids: &[u64]) -> usize {
        let before = self.items.len();
        self.items.retain(|i| !ids.contains(&i.id));
        before - self.items.len()
    }

    pub fn clear(&mut self) -> usize {
        let n = self.items.len();
        self.items.clear();
        n
    }

    /// Cập nhật xem đường dẫn có phải thư mục không khi luồng nền xác định được (ban đầu
    /// mọi đường dẫn đều vào dưới dạng tệp, D81). Trả về liệu có thay đổi gì không.
    pub fn set_folder(&mut self, id: u64, folder: bool) -> bool {
        let want = if folder { ItemKind::Folder } else { ItemKind::File };
        match self.items.iter_mut().find(|i| i.id == id) {
            Some(i) if i.kind != want => {
                i.kind = want;
                true
            }
            _ => false,
        }
    }

    /// Xóa khỏi Shelf và khỏi `watch` các tệp đã kéo ra mà không còn ở
    /// đường dẫn cũ: đích đến đã di chuyển chúng (spec 6.3, D85).
    pub fn remove_moved(&mut self, watch: &mut Vec<u64>, missing: &[u64]) -> usize {
        let gone: Vec<u64> = watch.iter().copied().filter(|id| missing.contains(id)).collect();
        watch.retain(|id| !gone.contains(id));
        self.remove(&gone)
    }

    /// Sửa dữ liệu từ `data.json` cũ hoặc sửa thủ công: bỏ mục
    /// không có đường dẫn (kể cả mục văn bản từ bản nháp trước) và
    /// mục trùng (giữ mục đầu tiên tức mới nhất), giữ tối đa 100 mục và
    /// đánh lại số các id trùng hoặc bằng 0 (D81).
    pub fn sanitize(&mut self) {
        let mut kept: Vec<ShelfItem> = Vec::new();
        for mut item in std::mem::take(&mut self.items) {
            let path = item.path.trim();
            if path.is_empty() || kept.iter().any(|k| k.is(&path.to_lowercase())) {
                continue;
            }
            item.path = path.to_string();
            kept.push(item);
        }
        kept.truncate(MAX_ITEMS);
        let mut next = kept.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        let mut seen = std::collections::HashSet::new();
        for i in &mut kept {
            if i.id == 0 || !seen.insert(i.id) {
                i.id = next;
                seen.insert(next);
                next += 1;
            }
        }
        self.items = kept;
        self.next_id = self.next_id.max(next).max(1);
    }
}

/// Nhãn hiển thị trên vùng thả.
pub fn drop_label(v: DropVerdict) -> Option<String> {
    Some(match v {
        DropVerdict::Keep(1) => crate::t!("Suelte para guardar 1 elemento", "Drop to keep 1 item", "Thả để lưu 1 mục").to_string(),
        DropVerdict::Keep(n) => crate::tf!("Suelte para guardar {n} elementos", "Drop to keep {n} items", "Thả để lưu {n} mục"),
        DropVerdict::Room(1) => crate::t!("Cabe 1 más", "Only 1 more fits", "Chỉ thêm được 1 mục").to_string(),
        DropVerdict::Room(k) => crate::tf!("Caben {k} más", "Only {k} more fit", "Chỉ thêm được {k} mục"),
        DropVerdict::Full => crate::t!("El estante está lleno", "The shelf is full", "Kệ đã đầy").to_string(),
        DropVerdict::Nothing => return None,
    })
}

/// Phần cuối của đường dẫn ("C:\a\b\informe.pdf" → "informe.pdf"); gốc
/// ổ đĩa được giữ nguyên. Đây là tên hiển thị trên một thẻ.
pub fn path_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() || trimmed.ends_with(':') {
        return path.to_string();
    }
    match trimmed.rsplit(['\\', '/']).next() {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => path.to_string(),
    }
}

/// Kích thước tệp hiển thị trên thẻ: "512 B", "180 KB" (làm tròn
/// lên), "3,2 MB", "120 MB", "1,4 GB" (dấu phẩy thập phân ở tiếng Tây Ban Nha, dấu chấm ở
/// tiếng Anh; D111, D147).
pub fn fmt_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    let scaled = |n: u64, unit: u64, name: &str| {
        let v = n as f64 / unit as f64;
        if v < 9.95 {
            format!("{} {name}", crate::i18n::decimal(v, 1))
        } else {
            format!("{} {name}", v.round() as u64)
        }
    };
    match bytes {
        b if b < KB => format!("{b} B"),
        b if b < MB => format!("{} KB", b.div_ceil(KB)),
        b if b < GB => scaled(b, MB, "MB"),
        b => scaled(b, GB, "GB"),
    }
}

/// Các đường dẫn xuất ra khi kéo các thẻ này, theo đúng thứ tự, bỏ qua các mục
/// bị thiếu (spec 6.3, D85).
pub fn drag_payload(items: &[&ShelfItem], missing: impl Fn(&str) -> bool) -> Vec<String> {
    items.iter().map(|i| i.path.clone()).filter(|p| !missing(p)).collect()
}

/// Chọn nhiều thẻ (spec 6.4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// Đang ở chế độ chọn (nhấp chuột để chọn thay vì mở).
    pub on: bool,
    ids: Vec<u64>,
    /// Mục được chọn gần nhất, làm mốc cho Shift+nhấp chọn theo dải.
    anchor: Option<u64>,
}

impl Selection {
    pub fn toggle(&mut self, id: u64) {
        self.on = true;
        match self.ids.iter().position(|&i| i == id) {
            Some(p) => {
                self.ids.remove(p);
            }
            None => self.ids.push(id),
        }
        self.anchor = Some(id);
    }

    /// Chọn cả dải trong `order` giữa mục chọn gần nhất và `id`.
    pub fn extend_to(&mut self, id: u64, order: &[u64]) {
        let span = self
            .anchor
            .and_then(|a| Some((order.iter().position(|&i| i == a)?, order.iter().position(|&i| i == id)?)));
        let Some((a, b)) = span else {
            self.toggle(id);
            return;
        };
        self.on = true;
        for &i in &order[a.min(b)..=a.max(b)] {
            if !self.ids.contains(&i) {
                self.ids.push(i);
            }
        }
    }

    pub fn contains(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }

    pub fn ids(&self) -> &[u64] {
        &self.ids
    }

    /// Chọn toàn bộ các mục trong `order` và giữ chế độ chọn bật.
    pub fn select_all(&mut self, order: &[u64]) {
        self.on = true;
        self.ids = order.to_vec();
        self.anchor = order.last().copied();
    }

    /// Bỏ chọn toàn bộ nhưng vẫn giữ chế độ chọn bật.
    pub fn clear_selection(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// Kiểm tra mọi mục trong `order` đã được chọn hết hay chưa.
    pub fn is_all_selected(&self, order: &[u64]) -> bool {
        !order.is_empty() && order.iter().all(|id| self.ids.contains(id))
    }

    /// Bỏ các id không còn trong Shelf.
    pub fn retain(&mut self, alive: &[u64]) {
        self.ids.retain(|i| alive.contains(i));
        if self.anchor.is_some_and(|a| !alive.contains(&a)) {
            self.anchor = None;
        }
    }

    pub fn exit(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> LocalDateTime {
        LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 12,
            minute: 0,
            second: 0,
        }
    }

    fn paths(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn shelf_with(n: usize) -> Shelf {
        let mut s = Shelf::default();
        let all: Vec<String> = (0..n).map(|i| format!("C:\\f{i}")).collect();
        s.add(&all, at());
        s
    }

    fn item_paths(s: &Shelf) -> Vec<&str> {
        s.items.iter().map(|i| i.path.as_str()).collect()
    }

    #[test]
    fn dragged_order_is_kept_and_duplicates_move_left() {
        let mut s = Shelf::default();
        assert_eq!(s.add(&paths(&["C:\\b.png"]), at()), 1);
        assert_eq!(s.add(&paths(&["C:\\a.txt", "c:\\B.PNG", "C:\\c.pdf"]), at()), 2);
        assert_eq!(item_paths(&s), vec!["C:\\a.txt", "C:\\b.png", "C:\\c.pdf"]);
        let mut ids: Vec<u64> = s.items.iter().map(|i| i.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
        assert!(s.items.iter().all(|i| i.kind == ItemKind::File));
    }

    #[test]
    fn a_drop_of_known_items_needs_no_room() {
        let s = shelf_with(99);
        let known = paths(&["C:\\f1", "C:\\f2", "C:\\f3", "C:\\new"]);
        assert_eq!(s.verdict(&known), DropVerdict::Keep(4));

        let full = shelf_with(100);
        assert_eq!(full.verdict(&paths(&["C:\\f5", "c:\\F6"])), DropVerdict::Keep(2));
        assert_eq!(full.verdict(&paths(&["C:\\new"])), DropVerdict::Full);

        let mut s = shelf_with(98);
        let three = paths(&["C:\\x", "C:\\y", "C:\\z"]);
        assert_eq!(s.verdict(&three), DropVerdict::Room(2));
        let before = s.clone();
        assert_eq!(s.add(&three, at()), 0);
        assert_eq!(s, before);
    }

    #[test]
    fn blank_and_repeated_paths_in_one_drag_count_once() {
        let s = Shelf::default();
        assert_eq!(s.verdict(&paths(&["  ", ""])), DropVerdict::Nothing);
        assert_eq!(s.verdict(&[]), DropVerdict::Nothing);
        assert_eq!(s.verdict(&paths(&["C:\\a", "c:\\A", " C:\\b "])), DropVerdict::Keep(2));
        let mut s = Shelf::default();
        assert_eq!(s.add(&paths(&["C:\\a", "c:\\A", " C:\\b "]), at()), 2);
        assert_eq!(item_paths(&s), vec!["C:\\a", "C:\\b"]);
    }

    #[test]
    fn labels_follow_the_verdict() {
        // Văn bản cụ thể kiểm tra trong `shelf_verdicts_in_spanish`.
        assert_eq!(drop_label(DropVerdict::Nothing), None);
    }

    #[test]
    fn names_and_sizes() {
        assert_eq!(path_name("C:\\Users\\x\\Factura oct.pdf"), "Factura oct.pdf");
        assert_eq!(path_name("C:\\Projects\\"), "Projects");
        assert_eq!(path_name("D:\\"), "D:\\");
        assert_eq!(path_name("\\\\srv\\share\\a b.docx"), "a b.docx");

        let cases = [
            (0, "0 B"),
            (512, "512 B"),
            (1024, "1 KB"),
            (1025, "2 KB"),
            (184_320, "180 KB"),
            (1_048_576, "1,0 MB"),
            (3_355_443, "3,2 MB"),
            (125_829_120, "120 MB"),
            (1_503_238_553, "1,4 GB"),
        ];
        for (n, want) in cases {
            assert_eq!(fmt_size(n), want, "{n}");
        }
    }

    #[test]
    fn payload_keeps_the_order_and_skips_missing() {
        let s = {
            let mut s = Shelf::default();
            s.add(&paths(&["a", "b", "c"]), at());
            s
        };
        let items: Vec<&ShelfItem> = s.items.iter().collect();
        let missing = |p: &str| p == "b";
        assert_eq!(drag_payload(&items, missing), paths(&["a", "c"]));
        assert!(drag_payload(&items[1..2], missing).is_empty());
    }

    #[test]
    fn selection_toggles_and_extends() {
        let mut sel = Selection::default();
        sel.toggle(2);
        assert!(sel.on);
        assert_eq!(sel.ids(), &[2]);
        sel.extend_to(5, &[1, 2, 3, 4, 5]);
        let mut ids = sel.ids().to_vec();
        ids.sort();
        assert_eq!(ids, vec![2, 3, 4, 5]);
        sel.retain(&[2, 5]);
        assert_eq!(sel.ids(), &[2, 5]);
        sel.exit();
        assert!(!sel.on);
        assert!(sel.ids().is_empty());

        let mut back = Selection::default();
        back.toggle(4);
        back.extend_to(2, &[1, 2, 3, 4, 5]);
        assert!(back.contains(2) && back.contains(3) && back.contains(4));
        assert!(!back.contains(1) && !back.contains(5));
        back.toggle(3);
        assert!(!back.contains(3));

        let mut none = Selection::default();
        none.extend_to(3, &[1, 2, 3]);
        assert_eq!(none.ids(), &[3]);
    }

    #[test]
    fn moved_watch_removes_only_watched_missing_items() {
        let mut s = shelf_with(3);
        let ids: Vec<u64> = s.items.iter().map(|i| i.id).collect();
        let (one, two, three) = (ids[0], ids[1], ids[2]);
        let mut watch = vec![one, two];
        assert_eq!(s.remove_moved(&mut watch, &[two, three]), 1);
        assert_eq!(watch, vec![one]);
        assert!(s.get(two).is_none());
        assert!(s.get(one).is_some() && s.get(three).is_some());
    }

    #[test]
    fn set_folder_fixes_the_kind() {
        let mut s = shelf_with(1);
        let id = s.items[0].id;
        assert!(s.set_folder(id, true));
        assert_eq!(s.get(id).unwrap().kind, ItemKind::Folder);
        assert!(!s.set_folder(id, true));
        assert!(s.set_folder(id, false));
        assert!(!s.set_folder(999, true));
    }

    #[test]
    fn remove_and_clear_count() {
        let mut s = shelf_with(4);
        let ids: Vec<u64> = s.items.iter().map(|i| i.id).collect();
        assert_eq!(s.remove(&[ids[0], ids[2], 999]), 2);
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.clear(), 2);
        assert!(s.items.is_empty());
    }

    #[test]
    fn sanitize_drops_broken_items_and_texts() {
        let json = r#"{"items":[{"id":1,"kind":"file"},{"id":1,"kind":"text","text":"hola"},{"id":0,"kind":"weird","path":"C:\\a"},{"id":4,"kind":"file","path":"c:\\A"},{"id":0,"kind":"folder","path":" C:\\b "},"nonsense"],"next_id":2}"#;
        let mut s: Shelf = serde_json::from_str(json).unwrap();
        s.sanitize();
        assert_eq!(item_paths(&s), vec!["C:\\a", "C:\\b"]);
        assert_eq!(s.items[0].kind, ItemKind::File);
        assert_eq!(s.items[1].kind, ItemKind::Folder);
        let ids: Vec<u64> = s.items.iter().map(|i| i.id).collect();
        assert!(ids.iter().all(|&i| i != 0));
        assert_ne!(ids[0], ids[1]);
        assert!(ids.iter().all(|&i| i < s.next_id));
    }

    #[test]
    fn sanitize_caps_the_shelf() {
        let mut s = shelf_with(100);
        for i in 0..5 {
            s.items.push(ShelfItem {
                id: 1000 + i,
                kind: ItemKind::File,
                path: format!("C:\\extra{i}"),
                added: at(),
            });
        }
        s.sanitize();
        assert_eq!(s.items.len(), MAX_ITEMS);
    }

    #[test]
    fn items_round_trip() {
        let mut s = Shelf::default();
        s.add(&paths(&["C:\\a", "C:\\b"]), at());
        s.set_folder(s.items[1].id, true);
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""kind":"folder""#) && json.contains(r#""kind":"file""#));
        let back: Shelf = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn shelf_verdicts_in_spanish() {
        assert_eq!(drop_label(DropVerdict::Keep(1)).as_deref(), Some("Suelte para guardar 1 elemento"));
        assert_eq!(drop_label(DropVerdict::Keep(3)).as_deref(), Some("Suelte para guardar 3 elementos"));
        assert_eq!(drop_label(DropVerdict::Room(1)).as_deref(), Some("Cabe 1 más"));
        assert_eq!(drop_label(DropVerdict::Room(2)).as_deref(), Some("Caben 2 más"));
        assert_eq!(drop_label(DropVerdict::Full).as_deref(), Some("El estante está lleno"));
    }

    #[test]
    fn the_drop_zone_and_sizes_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::En);
        assert_eq!(drop_label(DropVerdict::Keep(1)).as_deref(), Some("Drop to keep 1 item"));
        assert_eq!(drop_label(DropVerdict::Keep(3)).as_deref(), Some("Drop to keep 3 items"));
        assert_eq!(drop_label(DropVerdict::Room(1)).as_deref(), Some("Only 1 more fits"));
        assert_eq!(drop_label(DropVerdict::Full).as_deref(), Some("The shelf is full"));
        assert_eq!(fmt_size(3_355_443), "3.2 MB");
    }

    #[test]
    fn selection_select_all_and_clear() {
        let mut sel = Selection::default();
        let order = [10u64, 20, 30];
        assert!(!sel.is_all_selected(&order));
        assert!(!sel.is_all_selected(&[]));
        sel.select_all(&order);
        assert!(sel.on);
        assert!(sel.is_all_selected(&order));
        assert_eq!(sel.ids(), &[10, 20, 30]);
        sel.clear_selection();
        assert!(sel.on);
        assert!(sel.ids().is_empty());
        assert!(!sel.is_all_selected(&order));
    }
}
