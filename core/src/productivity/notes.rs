//! Ghi chú nhanh và liên kết (Quick Notes / Scratchpad & Bookmarks) lưu trong `data.json`.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Số lượng ghi chú tối đa được lưu giữ.
pub const MAX_NOTES: usize = 80;
/// Độ dài tối đa của một ghi chú (tính theo ký tự).
pub const MAX_NOTE_CHARS: usize = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteItem {
    pub id: u64,
    pub text: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub created_at: i64,
}

impl NoteItem {
    /// Trả về `true` nếu nội dung là một liên kết `https://` hoặc `http://`.
    pub fn is_url(&self) -> bool {
        let s = self.text.trim();
        s.starts_with("https://") || s.starts_with("http://")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    next_id: u64,
    pub items: Vec<NoteItem>,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            next_id: 1,
            items: Vec::new(),
        }
    }
}

impl Notes {
    /// Thêm một ghi chú hoặc bookmark mới lên đầu danh sách.
    /// Bỏ qua chuỗi rỗng và tự động cắt còn [`MAX_NOTES`] mục (ưu tiên loại mục cũ chưa ghim).
    pub fn add(&mut self, text: String, now: i64) -> Option<u64> {
        let trimmed: String = text.trim().chars().take(MAX_NOTE_CHARS).collect();
        if trimmed.is_empty() {
            return None;
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.items.insert(
            0,
            NoteItem {
                id,
                text: trimmed,
                pinned: false,
                created_at: now,
            },
        );
        self.trim_overflow();
        Some(id)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|n| n.id != id);
        self.items.len() != before
    }

    pub fn toggle_pin(&mut self, id: u64) -> bool {
        if let Some(item) = self.items.iter_mut().find(|n| n.id == id) {
            item.pinned = !item.pinned;
            return true;
        }
        false
    }

    /// Thứ tự hiển thị: các mục đã ghim ở trên cùng (mới nhất trước), sau đó là các mục chưa ghim.
    pub fn ordered(&self) -> Vec<&NoteItem> {
        let mut out: Vec<&NoteItem> = Vec::with_capacity(self.items.len());
        out.extend(self.items.iter().filter(|n| n.pinned));
        out.extend(self.items.iter().filter(|n| !n.pinned));
        out
    }

    /// Sửa chữa dữ liệu khi đọc từ đĩa: bỏ mục rỗng, đảm bảo `id` duy nhất và `next_id` lớn hơn `max(id)`.
    pub fn sanitize(&mut self) {
        self.items.retain(|n| !n.text.trim().is_empty());
        let mut seen = HashSet::new();
        let mut max_id = self.items.iter().map(|n| n.id).max().unwrap_or(0);
        for item in &mut self.items {
            item.text = item.text.trim().chars().take(MAX_NOTE_CHARS).collect();
            if item.id == 0 || !seen.insert(item.id) {
                max_id += 1;
                item.id = max_id;
                seen.insert(item.id);
            }
        }
        self.next_id = self.next_id.max(max_id + 1).max(1);
        self.trim_overflow();
    }

    fn trim_overflow(&mut self) {
        while self.items.len() > MAX_NOTES {
            if let Some(pos) = self.items.iter().rposition(|n| !n.pinned) {
                self.items.remove(pos);
            } else {
                self.items.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_url_pin_order_and_remove() {
        let mut notes = Notes::default();
        assert_eq!(notes.add("   ".into(), 1), None);

        let a = notes.add("Mua cà phê".into(), 10).unwrap();
        let b = notes.add("https://github.com".into(), 20).unwrap();
        let c = notes.add("http://192.168.1.1".into(), 30).unwrap();

        assert!(!notes.items.iter().find(|n| n.id == a).unwrap().is_url());
        assert!(notes.items.iter().find(|n| n.id == b).unwrap().is_url());
        assert!(notes.items.iter().find(|n| n.id == c).unwrap().is_url());

        assert!(notes.toggle_pin(a));
        let ordered: Vec<u64> = notes.ordered().into_iter().map(|n| n.id).collect();
        assert_eq!(ordered, vec![a, c, b]);

        assert!(notes.remove(b));
        assert!(!notes.remove(999));
        let ordered: Vec<u64> = notes.ordered().into_iter().map(|n| n.id).collect();
        assert_eq!(ordered, vec![a, c]);
    }

    #[test]
    fn sanitize_fixes_empty_and_duplicate_ids() {
        let mut notes = Notes {
            next_id: 1,
            items: vec![
                NoteItem {
                    id: 0,
                    text: "   ".into(),
                    pinned: false,
                    created_at: 0,
                },
                NoteItem {
                    id: 2,
                    text: " first ".into(),
                    pinned: false,
                    created_at: 1,
                },
                NoteItem {
                    id: 2,
                    text: "second".into(),
                    pinned: true,
                    created_at: 2,
                },
            ],
        };
        notes.sanitize();
        assert_eq!(notes.items.len(), 2);
        assert_ne!(notes.items[0].id, notes.items[1].id);
        assert_eq!(notes.items[0].text, "first");
        assert!(notes.next_id > notes.items.iter().map(|n| n.id).max().unwrap());
    }

    #[test]
    fn cap_evicts_oldest_unpinned_first() {
        let mut notes = Notes::default();
        let pinned = notes.add("keep me".into(), 0).unwrap();
        notes.toggle_pin(pinned);
        for i in 1..=(MAX_NOTES + 5) {
            notes.add(format!("note {i}"), i as i64);
        }
        assert_eq!(notes.items.len(), MAX_NOTES);
        assert!(notes.items.iter().any(|n| n.id == pinned));
    }
}
