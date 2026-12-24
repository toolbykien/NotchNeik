//! Lịch sử bảng nhớ tạm (spec
//! `superpowers/specs/2026-12-21-rustyfiles-portapapeles-design.md`, 3; D142).
//!
//! Chỉ lưu văn bản. Các mục đã ghim không bị đẩy ra khi danh sách đầy
//! hoặc khi xóa trống. Lưu trên bộ nhớ; với tùy chọn lưu lịch sử sẽ ghi vào
//! `clipboard.json`, tách biệt với `data.json`.

use serde::{Deserialize, Serialize};

/// Số lượng tối đa các mục chưa ghim.
pub const MAX_ITEMS: usize = 50;
/// Số lượng tối đa các mục đã ghim.
pub const MAX_PINNED: usize = 20;
/// Số ký tự tối đa mỗi mục (phần vượt quá sẽ bị cắt).
pub const MAX_CHARS: usize = 16_000;
/// Số ký tự tối đa trên dòng hiển thị.
pub const LINE_CHARS: usize = 120;
/// Phiên bản của `clipboard.json`.
pub const VERSION: u32 = 1;

/// Siêu dữ liệu của ảnh lưu trong lịch sử bảng nhớ tạm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipImageMeta {
    pub width: u32,
    pub height: u32,
    /// Mã băm FNV-1a 64-bit của pixel RGBA để loại trùng lặp.
    pub hash: u64,
}

/// Một mục.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: u64,
    pub text: String,
    /// Thời điểm được sao chép lần cuối (giây Unix).
    pub at: i64,
    #[serde(default)]
    pub pinned: bool,
    /// Dòng hiển thị (`line_of(text)` hoặc kích thước ảnh); không được lưu.
    #[serde(skip)]
    pub line: String,
    /// Thông tin ảnh nếu đây là mục hình ảnh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ClipImageMeta>,
}

impl Clip {
    pub fn is_image(&self) -> bool {
        self.image.is_some()
    }
}

/// Lịch sử: mục mới nhất đứng đầu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipHistory {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub items: Vec<Clip>,
    #[serde(default)]
    pub next_id: u64,
}

impl Default for ClipHistory {
    fn default() -> Self {
        Self {
            version: VERSION,
            items: Vec::new(),
            next_id: 1,
        }
    }
}

/// Văn bản của một mục trên một dòng: các khoảng trắng và xuống dòng liên tiếp
/// được gộp thành một dấu cách, bỏ hai đầu, và cắt bằng "…".
pub fn line_of(text: &str) -> String {
    let mut out = String::new();
    let mut n = 0usize;
    let mut cut = false;
    for word in text.split_whitespace() {
        for ch in (!out.is_empty()).then_some(' ').into_iter().chain(word.chars()) {
            if n == LINE_CHARS {
                cut = true;
                break;
            }
            out.push(ch);
            n += 1;
        }
        if cut {
            break;
        }
    }
    if cut {
        out.pop();
        out.push('…');
    }
    out
}

/// Phần được giữ lại của văn bản đã sao chép: cắt còn `MAX_CHARS` ký tự,
/// hoặc `None` nếu trống hay chỉ toàn khoảng trắng.
pub fn keepable(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(MAX_CHARS) {
        Some((at, _)) => text[..at].to_string(),
        None => text.to_string(),
    })
}

impl ClipHistory {
    /// Ghi lại văn bản được sao chép tại `now`. Mục đã có sẽ lên đầu (giữ nguyên
    /// trạng thái ghim). Trả về id của nó, hoặc `None` nếu không lưu (trống).
    pub fn add(&mut self, text: &str, now: i64) -> Option<u64> {
        let text = keepable(text)?;
        if let Some(pos) = self.items.iter().position(|c| !c.is_image() && c.text == text) {
            let mut clip = self.items.remove(pos);
            clip.at = now;
            let id = clip.id;
            self.items.insert(0, clip);
            return Some(id);
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let line = line_of(&text);
        self.items.insert(
            0,
            Clip {
                id,
                text,
                at: now,
                pinned: false,
                line,
                image: None,
            },
        );
        self.trim();
        Some(id)
    }

    /// Ghi lại một ảnh được sao chép tại `now`. Ảnh trùng (`width`, `height`,
    /// `hash`) sẽ lên đầu (giữ nguyên `id` và trạng thái ghim).
    pub fn add_image(&mut self, width: u32, height: u32, hash: u64, now: i64) -> Option<u64> {
        if width == 0 || height == 0 {
            return None;
        }
        let meta = ClipImageMeta { width, height, hash };
        if let Some(pos) = self.items.iter().position(|c| c.image == Some(meta)) {
            let mut clip = self.items.remove(pos);
            clip.at = now;
            let id = clip.id;
            self.items.insert(0, clip);
            return Some(id);
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.items.insert(
            0,
            Clip {
                id,
                text: String::new(),
                at: now,
                pinned: false,
                line: format!("{width}×{height}"),
                image: Some(meta),
            },
        );
        self.trim();
        Some(id)
    }

    /// Giới hạn các mục chưa ghim ở mức `MAX_ITEMS` và các mục đã ghim ở mức `MAX_PINNED`
    /// (phần dư là các mục cũ nhất sẽ bị bỏ ghim).
    fn trim(&mut self) {
        let mut pinned = 0;
        for c in self.items.iter_mut() {
            if c.pinned {
                pinned += 1;
                if pinned > MAX_PINNED {
                    c.pinned = false;
                }
            }
        }
        let mut loose = 0;
        self.items.retain(|c| {
            if c.pinned {
                return true;
            }
            loose += 1;
            loose <= MAX_ITEMS
        });
    }

    pub fn get(&self, id: u64) -> Option<&Clip> {
        self.items.iter().find(|c| c.id == id)
    }

    /// Ghim hoặc bỏ ghim một mục. `false` nếu không tìm thấy hoặc đã đủ
    /// `MAX_PINNED` mục được ghim.
    pub fn set_pinned(&mut self, id: u64, pinned: bool) -> bool {
        let full = self.pinned_count() >= MAX_PINNED;
        match self.items.iter_mut().find(|c| c.id == id) {
            Some(c) if c.pinned == pinned => true,
            Some(_) if pinned && full => false,
            Some(c) => {
                c.pinned = pinned;
                true
            }
            None => false,
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|c| c.id != id);
    }

    /// Xóa các mục chưa ghim.
    pub fn clear_unpinned(&mut self) {
        self.items.retain(|c| c.pinned);
    }

    pub fn pinned_count(&self) -> usize {
        self.items.iter().filter(|c| c.pinned).count()
    }

    /// Các mục theo thứ tự hiển thị trên trang: các mục đã ghim ở trên, sau đó
    /// là phần còn lại; trong mỗi nhóm, mới nhất đứng trước. Không cấp phát mới.
    pub fn ordered(&self) -> impl Iterator<Item = &Clip> {
        self.items
            .iter()
            .filter(|c| c.pinned)
            .chain(self.items.iter().filter(|c| !c.pinned))
    }

    /// Sửa dữ liệu đọc từ đĩa: bỏ mục trống và trùng, cắt bớt văn bản,
    /// giới hạn số lượng, tạo lại các dòng hiển thị và cấp lại id trùng hoặc bằng 0.
    pub fn sanitize(&mut self) {
        let mut seen_text = std::collections::HashSet::new();
        let mut seen_img = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        let mut next = self.next_id.max(1);
        for c in &self.items {
            next = next.max(c.id.saturating_add(1));
        }
        self.items.retain_mut(|c| {
            if let Some(meta) = c.image {
                if meta.width == 0 || meta.height == 0 {
                    return false;
                }
                if !seen_img.insert((meta.width, meta.height, meta.hash)) {
                    return false;
                }
                c.text.clear();
                c.line = format!("{}×{}", meta.width, meta.height);
            } else {
                let Some(text) = keepable(&c.text) else { return false };
                if !seen_text.insert(text.clone()) {
                    return false;
                }
                c.text = text;
                c.line = line_of(&c.text);
            }
            if c.id == 0 || !ids.insert(c.id) {
                c.id = next;
                next += 1;
                ids.insert(c.id);
            }
            true
        });
        self.next_id = next;
        self.version = VERSION;
        self.trim();
    }
}

/// Khoảng thời gian từ lúc sao chép cho cột bên phải: "ahora", "5 min",
/// "2 h", "ayer", "3 d" ("now" và "yesterday" trong tiếng Anh; "vừa xong", "5 phút",
/// "2 giờ", "hôm qua", "3 ngày" trong tiếng Việt).
pub fn age_label(now: i64, at: i64) -> String {
    let secs = (now - at).max(0);
    match secs {
        s if s < 60 => crate::t!("ahora", "now", "vừa xong").to_string(),
        s if s < 3600 => {
            let m = s / 60;
            crate::tf!("{m} min", "{m} min", "{m} phút")
        }
        s if s < 86_400 => {
            let h = s / 3600;
            crate::tf!("{h} h", "{h} h", "{h} giờ")
        }
        s if s < 2 * 86_400 => crate::t!("ayer", "yesterday", "hôm qua").to_string(),
        s => {
            let d = s / 86_400;
            crate::tf!("{d} d", "{d} d", "{d} ngày")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_collapse_whitespace_and_are_cut() {
        assert_eq!(line_of("  hola\n\n  mundo\t!  "), "hola mundo !");
        let long = "a".repeat(LINE_CHARS + 10);
        let l = line_of(&long);
        assert_eq!(l.chars().count(), LINE_CHARS);
        assert!(l.ends_with('…'));
        assert_eq!(line_of(&"é".repeat(LINE_CHARS)), "é".repeat(LINE_CHARS), "vừa khít: không cắt");
    }

    #[test]
    fn blank_text_is_not_kept_and_long_text_is_cut() {
        assert_eq!(keepable(""), None);
        assert_eq!(keepable(" \r\n\t "), None);
        assert_eq!(keepable("x").as_deref(), Some("x"));
        assert_eq!(keepable(" x ").as_deref(), Some(" x "), "được lưu nguyên văn như khi sao chép");
        let big = "ñ".repeat(MAX_CHARS + 5);
        assert_eq!(keepable(&big).unwrap().chars().count(), MAX_CHARS);
    }

    #[test]
    fn newest_first_and_no_repeats() {
        let mut h = ClipHistory::default();
        let a = h.add("uno", 10).unwrap();
        let b = h.add("dos", 20).unwrap();
        assert_ne!(a, b);
        assert_eq!(h.items[0].text, "dos");
        assert_eq!(h.items[0].line, "dos");
        assert_eq!(h.add("uno", 30), Some(a), "mục trùng vẫn giữ nguyên id");
        assert_eq!(h.items.len(), 2);
        assert_eq!(h.items[0].text, "uno");
        assert_eq!(h.items[0].at, 30);
        assert_eq!(h.add("   ", 40), None);
        assert_eq!(h.items.len(), 2);
    }

    #[test]
    fn a_full_list_drops_the_oldest_unpinned() {
        let mut h = ClipHistory::default();
        let first = h.add("primero", 0).unwrap();
        assert!(h.set_pinned(first, true));
        let second = h.add("segundo", 1).unwrap();
        for i in 0..MAX_ITEMS {
            h.add(&format!("t{i}"), 2 + i as i64);
        }
        assert!(h.get(first).is_some(), "mục đã ghim được giữ lại");
        assert!(h.get(second).is_none(), "mục chưa ghim cũ nhất bị đẩy ra");
        assert_eq!(h.items.iter().filter(|c| !c.pinned).count(), MAX_ITEMS);
    }

    #[test]
    fn a_repeated_pinned_copy_stays_pinned() {
        let mut h = ClipHistory::default();
        let id = h.add("fija", 0).unwrap();
        h.set_pinned(id, true);
        h.add("otra", 1);
        h.add("fija", 2);
        assert!(h.get(id).unwrap().pinned);
    }

    #[test]
    fn pins_have_a_limit() {
        let mut h = ClipHistory::default();
        let ids: Vec<u64> = (0..=MAX_PINNED).map(|i| h.add(&format!("p{i}"), i as i64).unwrap()).collect();
        for id in &ids[..MAX_PINNED] {
            assert!(h.set_pinned(*id, true));
        }
        assert!(!h.set_pinned(ids[MAX_PINNED], true), "đã đạt giới hạn MAX_PINNED");
        assert!(h.set_pinned(ids[0], false));
        assert!(h.set_pinned(ids[MAX_PINNED], true));
        assert!(!h.set_pinned(999, true), "mục không tồn tại");
    }

    #[test]
    fn pinned_come_first_in_the_page() {
        let mut h = ClipHistory::default();
        let a = h.add("a", 0).unwrap();
        h.add("b", 1);
        h.add("c", 2);
        h.set_pinned(a, true);
        let order: Vec<&str> = h.ordered().map(|c| c.text.as_str()).collect();
        assert_eq!(order, ["a", "c", "b"]);
    }

    #[test]
    fn clearing_keeps_the_pinned() {
        let mut h = ClipHistory::default();
        let a = h.add("a", 0).unwrap();
        h.add("b", 1);
        h.set_pinned(a, true);
        h.clear_unpinned();
        assert_eq!(h.items.len(), 1);
        h.remove(a);
        assert!(h.items.is_empty());
    }

    #[test]
    fn what_is_read_from_disk_is_repaired() {
        let json = r#"{"version":1,"next_id":2,"items":[
            {"id":1,"text":"hola\nmundo","at":5,"pinned":true},
            {"id":1,"text":"otra","at":4},
            {"id":0,"text":"  ","at":3},
            {"id":7,"text":"hola\nmundo","at":2}
        ]}"#;
        let mut h: ClipHistory = serde_json::from_str(json).unwrap();
        h.sanitize();
        let texts: Vec<&str> = h.items.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["hola\nmundo", "otra"], "không có mục trống hay trùng");
        assert_eq!(h.items[0].line, "hola mundo");
        assert_ne!(h.items[0].id, h.items[1].id, "id không được trùng");
        assert!(h.items.iter().all(|c| c.id != 0 && c.id < h.next_id));
        let id = h.add("nueva", 9).unwrap();
        assert_eq!(h.items.iter().filter(|c| c.id == id).count(), 1);
    }

    #[test]
    fn too_many_on_disk_are_trimmed() {
        let mut h = ClipHistory::default();
        for i in 0..(MAX_ITEMS + MAX_PINNED + 10) {
            h.items.push(Clip {
                id: i as u64 + 1,
                text: format!("t{i}"),
                at: 0,
                pinned: i < MAX_PINNED + 5,
                line: String::new(),
                image: None,
            });
        }
        h.sanitize();
        assert_eq!(h.pinned_count(), MAX_PINNED);
        assert!(h.items.iter().filter(|c| !c.pinned).count() <= MAX_ITEMS);
    }

    #[test]
    fn ages_read_naturally() {
        assert_eq!(age_label(100, 100), "ahora");
        assert_eq!(age_label(100, 50), "ahora");
        assert_eq!(age_label(1000, 1000 - 5 * 60), "5 min");
        assert_eq!(age_label(10_000, 10_000 - 2 * 3600), "2 h");
        assert_eq!(age_label(200_000, 200_000 - 30 * 3600), "ayer");
        assert_eq!(age_label(1_000_000, 1_000_000 - 3 * 86_400), "3 d");
        assert_eq!(age_label(0, 100), "ahora", "đồng hồ bị chạy ngược");
    }

    #[test]
    fn ages_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::En);
        assert_eq!(age_label(100, 90), "now");
        assert_eq!(age_label(1_000_000, 1_000_000 - 90_000), "yesterday");
    }

    #[test]
    fn image_clips_dedup_and_coexist_with_text() {
        let mut h = ClipHistory::default();
        assert_eq!(h.add_image(0, 10, 123, 1), None);
        assert_eq!(h.add_image(10, 0, 123, 1), None);
        let t1 = h.add("hello", 10).unwrap();
        let img1 = h.add_image(100, 50, 0xABCD, 20).unwrap();
        assert_ne!(t1, img1);
        assert!(h.get(img1).unwrap().is_image());
        assert_eq!(h.get(img1).unwrap().line, "100×50");
        assert!(h.set_pinned(img1, true));
        let img2 = h.add_image(200, 100, 0x1234, 30).unwrap();
        assert_ne!(img1, img2);
        // Thêm lại ảnh 1 sẽ đưa lên đầu và giữ nguyên id + trạng thái ghim.
        assert_eq!(h.add_image(100, 50, 0xABCD, 40), Some(img1));
        assert_eq!(h.items[0].id, img1);
        assert!(h.items[0].pinned);
        assert_eq!(h.items[0].at, 40);
        // Thêm văn bản rỗng không làm trùng với mục ảnh có text="".
        assert_eq!(h.add("   ", 50), None);
        assert_eq!(h.items.len(), 3);
    }

    #[test]
    fn image_clips_round_trip_and_sanitize() {
        let mut h = ClipHistory::default();
        let t = h.add("text clip", 1).unwrap();
        let i = h.add_image(64, 32, 42, 2).unwrap();
        let json = serde_json::to_string(&h).unwrap();
        // Mục văn bản không cần xuất trường "image".
        let mut parsed: ClipHistory = serde_json::from_str(&json).unwrap();
        parsed.sanitize();
        assert_eq!(parsed.get(t).unwrap().image, None);
        assert_eq!(
            parsed.get(i).unwrap().image,
            Some(ClipImageMeta {
                width: 64,
                height: 32,
                hash: 42
            })
        );
        assert_eq!(parsed.get(i).unwrap().line, "64×32");
        // Ảnh trùng hoặc kích thước 0 trên đĩa bị loại bỏ; JSON cũ không có trường image vẫn đọc được.
        let legacy = r#"{"version":1,"next_id":5,"items":[
            {"id":1,"text":"old text","at":10},
            {"id":2,"text":"","at":11,"image":{"width":0,"height":10,"hash":1}},
            {"id":3,"text":"ignored","at":12,"image":{"width":8,"height":8,"hash":7}},
            {"id":4,"text":"","at":13,"image":{"width":8,"height":8,"hash":7}}
        ]}"#;
        let mut h2: ClipHistory = serde_json::from_str(legacy).unwrap();
        h2.sanitize();
        assert_eq!(h2.items.len(), 2);
        assert_eq!(h2.items[0].text, "old text");
        assert!(h2.items[1].is_image());
        assert_eq!(h2.items[1].text, "");
        assert_eq!(h2.items[1].line, "8×8");
    }
}
