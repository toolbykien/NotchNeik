//! Ô nhập văn bản một dòng (spec trình lập lịch, 6.6): văn bản, con trỏ và
//! vùng chọn, hoàn toàn tách khỏi hiển thị. Ứng dụng đo vị trí từng ký tự và
//! vẽ; ở đây quyết định từng phím và thao tác nhấn chuột làm gì.

/// Hướng di chuyển con trỏ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Home,
    End,
}

/// Văn bản của một ô nhập cùng con trỏ và vùng chọn (từ `anchor` đến `caret`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    chars: Vec<char>,
    caret: usize,
    anchor: usize,
    max_chars: usize,
    /// Các điểm dừng hợp lệ của con trỏ (một mục cho mỗi ranh giới): tránh rơi
    /// vào giữa một emoji ghép (D71). Nếu `None`, mọi ranh giới đều hợp lệ.
    stops: Option<Vec<bool>>,
}

impl TextEdit {
    /// Tạo ô nhập với `text` (đã làm sạch và cắt theo `max_chars`), con trỏ ở
    /// cuối và không có vùng chọn.
    pub fn new(text: &str, max_chars: usize) -> Self {
        let mut e = Self {
            chars: Vec::new(),
            caret: 0,
            anchor: 0,
            max_chars,
            stops: None,
        };
        e.set_text(text);
        e
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Vị trí con trỏ, tính theo số ký tự.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Vùng chọn (bắt đầu, kết thúc), hoặc `None` nếu rỗng.
    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.anchor != self.caret).then(|| (self.anchor.min(self.caret), self.anchor.max(self.caret)))
    }

    /// Các điểm dừng hợp lệ của con trỏ, một mục cho mỗi ranh giới (`cluster_starts`).
    /// Danh sách khác độ dài sẽ bị bỏ qua; mọi thay đổi văn bản đều xóa nó cho
    /// tới frame tiếp theo.
    pub fn set_stops(&mut self, starts: Vec<bool>) {
        self.stops = (starts.len() == self.chars.len() + 1).then_some(starts);
    }

    fn allowed(&self, i: usize) -> bool {
        self.stops.as_ref().is_none_or(|s| s.get(i).copied().unwrap_or(true))
    }

    /// Ranh giới hợp lệ liền trước `i` (0 nếu không có).
    fn prev_stop(&self, i: usize) -> usize {
        (0..i).rev().find(|j| self.allowed(*j)).unwrap_or(0)
    }

    /// Ranh giới hợp lệ liền sau `i` (cuối chuỗi nếu không có).
    fn next_stop(&self, i: usize) -> usize {
        (i + 1..=self.chars.len()).find(|j| self.allowed(*j)).unwrap_or(self.chars.len())
    }

    /// Trả về `i`, hoặc nếu rơi vào giữa một cụm thì trả về điểm đầu cụm đó
    /// (điểm gần nhất theo trục x: bên trong một cụm, mọi ranh giới đều có cùng
    /// tọa độ x với điểm đầu cụm).
    fn snap(&self, i: usize) -> usize {
        let i = i.min(self.chars.len());
        if self.allowed(i) {
            i
        } else {
            self.prev_stop(i)
        }
    }

    /// Trang đã thay đổi văn bản: đưa con trỏ về cuối, bỏ vùng chọn.
    pub fn set_text(&mut self, s: &str) {
        self.chars = clean(s).chars().take(self.max_chars).collect();
        self.caret = self.chars.len();
        self.anchor = self.caret;
        self.stops = None;
    }

    /// Gõ hoặc dán `s` thay cho vùng chọn: làm sạch và chèn phần còn vừa chỗ.
    /// Trả về việc văn bản có thay đổi hay không.
    pub fn insert(&mut self, s: &str) -> bool {
        let removed = self.remove_selection();
        let room = self.max_chars.saturating_sub(self.chars.len());
        let add: Vec<char> = clean(s).chars().take(room).collect();
        let n = add.len();
        self.chars.splice(self.caret..self.caret, add);
        self.caret += n;
        self.anchor = self.caret;
        if n > 0 {
            self.stops = None;
        }
        removed || n > 0
    }

    /// Backspace: xóa vùng chọn, hoặc phần ngay trước con trỏ (trọn một emoji ghép).
    pub fn backspace(&mut self) -> bool {
        if self.remove_selection() {
            return true;
        }
        if self.caret == 0 {
            return false;
        }
        let from = self.prev_stop(self.caret);
        self.chars.drain(from..self.caret);
        self.caret = from;
        self.anchor = from;
        self.stops = None;
        true
    }

    /// Delete: xóa vùng chọn, hoặc phần ngay sau con trỏ (trọn một emoji ghép).
    pub fn delete(&mut self) -> bool {
        if self.remove_selection() {
            return true;
        }
        if self.caret >= self.chars.len() {
            return false;
        }
        let to = self.next_stop(self.caret);
        self.chars.drain(self.caret..to);
        self.stops = None;
        true
    }

    /// Di chuyển con trỏ; với `extend` (Shift) thì vùng chọn mở rộng từ điểm neo.
    /// Khi không giữ `extend` mà đang có vùng chọn, Trái và Phải thu gọn vùng
    /// chọn về đầu hoặc cuối vùng chọn.
    pub fn move_caret(&mut self, m: Motion, extend: bool) {
        let to = match (m, self.selection(), extend) {
            (Motion::Left, Some((a, _)), false) => a,
            (Motion::Right, Some((_, b)), false) => b,
            (Motion::Left, ..) => self.prev_stop(self.caret),
            (Motion::Right, ..) => self.next_stop(self.caret),
            (Motion::Home, ..) => 0,
            (Motion::End, ..) => self.chars.len(),
        };
        self.place(to, extend);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.chars.len();
    }

    pub fn selected_text(&self) -> String {
        match self.selection() {
            Some((a, b)) => self.chars[a..b].iter().collect(),
            None => String::new(),
        }
    }

    /// Ctrl+X: xóa vùng chọn và trả về nội dung đã cắt.
    pub fn cut(&mut self) -> Option<String> {
        let s = self.selected_text();
        self.remove_selection().then_some(s)
    }

    /// Nhấn chuột tại ký tự `idx`; với `extend` (Shift) thì vùng chọn kéo dài từ điểm neo.
    pub fn place(&mut self, idx: usize, extend: bool) {
        self.caret = self.snap(idx);
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Kéo chuột khi đang nhấn giữ: con trỏ đi theo chuột, điểm neo giữ nguyên.
    pub fn drag_to(&mut self, idx: usize) {
        self.caret = self.snap(idx);
    }

    fn remove_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            return false;
        };
        self.chars.drain(a..b);
        self.caret = a;
        self.anchor = a;
        self.stops = None;
        true
    }
}

/// Các điểm dừng hợp lệ của con trỏ: tại các ranh giới ký tự bắt đầu một cụm
/// của DirectWrite (`clusters`, độ dài từng cụm theo UTF-16, `Canvas::text_clusters`),
/// không nằm bên trong emoji ghép (❤️, tông màu da, ZWJ). Các cụm không phụ thuộc
/// chiều chữ, nên trong tiếng Do Thái hay Ả Rập mỗi chữ cái vẫn là một điểm dừng
/// (D71, D76). Nếu không khớp với văn bản, mọi ranh giới đều hợp lệ.
pub fn cluster_starts(text: &str, clusters: &[u16]) -> Vec<bool> {
    let bounds = utf16_boundaries(text);
    let all = vec![true; bounds.len()];
    let mut starts = Vec::with_capacity(clusters.len() + 1);
    let mut at = 0u32;
    starts.push(at);
    for len in clusters {
        at += u32::from(*len);
        starts.push(at);
    }
    if bounds.last() != starts.last() {
        return all;
    }
    bounds.iter().map(|b| starts.binary_search(b).is_ok()).collect()
}

/// Chuẩn hóa chuỗi đưa vào ô một dòng: ký tự xuống dòng, dấu tách dòng và đoạn
/// (U+2028, U+2029) và tab chuyển thành dấu cách (`"\r\n"` thành một dấu cách),
/// các ký tự điều khiển khác bị loại bỏ.
pub fn clean(s: &str) -> String {
    s.replace("\r\n", " ")
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// Chỉ số UTF-16 của từng ranh giới ký tự trong `s` (nhiều hơn số ký tự 1
/// phần tử): DirectWrite đếm theo UTF-16.
pub fn utf16_boundaries(s: &str) -> Vec<u32> {
    let mut out = Vec::with_capacity(s.len() + 1);
    let mut at = 0u32;
    out.push(0);
    for c in s.chars() {
        at += c.len_utf16() as u32;
        out.push(at);
    }
    out
}

/// Ranh giới ký tự gần `x` nhất (`stops`: tọa độ x của từng ranh giới).
pub fn index_at_x(stops: &[f32], x: f32) -> usize {
    let mut best = 0;
    for (i, s) in stops.iter().enumerate() {
        if (s - x).abs() < (stops[best] - x).abs() {
            best = i;
        }
    }
    best
}

/// Lề chừa giữa con trỏ và cạnh ô khi cuộn văn bản.
pub const SCROLL_MARGIN: f32 = 8.0;

/// Độ cuộn ngang giữ con trỏ (tại `caret_x`) nằm trong vùng hiển thị của ô
/// rộng `view_w` với nội dung rộng `content_w`, thay đổi ít nhất có thể so với `scroll`.
pub fn scroll_to_show(caret_x: f32, scroll: f32, view_w: f32, content_w: f32) -> f32 {
    let max = (content_w + SCROLL_MARGIN - view_w).max(0.0);
    let s = if caret_x - scroll > view_w - SCROLL_MARGIN {
        caret_x - view_w + SCROLL_MARGIN
    } else if caret_x - scroll < SCROLL_MARGIN {
        caret_x - SCROLL_MARGIN
    } else {
        scroll
    };
    s.clamp(0.0, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_cleans_newlines_and_respects_max() {
        let mut e = TextEdit::new("", 10);
        assert!(e.insert("uno\r\ndos\tx"));
        assert_eq!(e.text(), "uno dos x");
        assert_eq!(e.caret(), 9);
        assert!(e.insert("abcdef"));
        assert_eq!(e.text(), "uno dos xa");
        assert!(!e.insert("z"));
        assert_eq!(e.text(), "uno dos xa");
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut e = TextEdit::new("hola mundo", 200);
        e.select_all();
        assert!(e.insert("x"));
        assert_eq!(e.text(), "x");
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn shift_arrows_extend_and_plain_arrows_collapse() {
        let mut e = TextEdit::new("abcd", 200);
        e.move_caret(Motion::Left, true);
        e.move_caret(Motion::Left, true);
        assert_eq!(e.selection(), Some((2, 4)));
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 2);
        assert_eq!(e.selection(), None);
        e.move_caret(Motion::Right, true);
        assert_eq!(e.selection(), Some((2, 3)));
        e.move_caret(Motion::Right, false);
        assert_eq!(e.caret(), 3);
        assert_eq!(e.selection(), None);
        e.move_caret(Motion::Home, true);
        assert_eq!(e.selection(), Some((0, 3)));
        e.move_caret(Motion::End, false);
        assert_eq!(e.caret(), 4);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn backspace_and_delete_remove_the_selection_first() {
        let mut e = TextEdit::new("abcd", 200);
        e.place(1, false);
        e.drag_to(3);
        assert!(e.backspace());
        assert_eq!(e.text(), "ad");
        assert_eq!(e.caret(), 1);
        e.move_caret(Motion::End, false);
        assert!(!e.delete());
        assert!(e.backspace());
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn cut_returns_the_selected_text() {
        let mut e = TextEdit::new("hola mundo", 200);
        e.place(0, false);
        e.drag_to(4);
        assert_eq!(e.selected_text(), "hola");
        assert_eq!(e.cut(), Some("hola".to_string()));
        assert_eq!(e.text(), " mundo");
        assert_eq!(e.cut(), None);
    }

    #[test]
    fn shift_click_extends_from_the_anchor() {
        let mut e = TextEdit::new("abcdef", 200);
        e.place(1, false);
        e.place(4, true);
        assert_eq!(e.selection(), Some((1, 4)));
        e.place(2, false);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn set_text_moves_the_caret_to_the_end() {
        let mut e = TextEdit::new("hola", 200);
        e.select_all();
        e.set_text("xy");
        assert_eq!(e.text(), "xy");
        assert_eq!(e.caret(), 2);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn new_cuts_to_max_and_cleans() {
        let e = TextEdit::new("a\nbcdef", 4);
        assert_eq!(e.text(), "a bc");
        assert_eq!(e.len(), 4);
        assert!(!e.is_empty());
        assert_eq!(clean("x\u{7}y\r\nz"), "xy z");
    }

    #[test]
    fn utf16_boundaries_count_surrogate_pairs() {
        assert_eq!(utf16_boundaries("a😀b"), vec![0, 1, 3, 4]);
        assert_eq!(utf16_boundaries(""), vec![0]);
        assert_eq!(utf16_boundaries("ñ"), vec![0, 1]);
    }

    #[test]
    fn index_at_x_picks_the_nearest_boundary() {
        let stops = [0.0, 10.0, 20.0, 30.0];
        assert_eq!(index_at_x(&stops, -5.0), 0);
        assert_eq!(index_at_x(&stops, 4.0), 0);
        assert_eq!(index_at_x(&stops, 6.0), 1);
        assert_eq!(index_at_x(&stops, 26.0), 3);
        assert_eq!(index_at_x(&stops, 99.0), 3);
    }

    #[test]
    fn scroll_keeps_the_caret_in_view() {
        assert_eq!(scroll_to_show(50.0, 0.0, 100.0, 300.0), 0.0);
        assert_eq!(scroll_to_show(150.0, 0.0, 100.0, 300.0), 58.0);
        // Nằm trong khung nhìn và xa hai mép: không dịch chuyển.
        assert_eq!(scroll_to_show(100.0, 58.0, 100.0, 300.0), 58.0);
        // Cách mép trái 2 px: lùi vừa đủ để chừa lề.
        assert_eq!(scroll_to_show(60.0, 58.0, 100.0, 300.0), 52.0);
        assert_eq!(scroll_to_show(20.0, 58.0, 100.0, 300.0), 12.0);
        for caret in [0.0, 40.0, 80.0] {
            assert_eq!(scroll_to_show(caret, 30.0, 100.0, 80.0), 0.0);
        }
    }

    #[test]
    fn cursor_skips_the_inside_of_a_cluster() {
        // "a" và "❤️" (trái tim + bộ chọn biến thể): ranh giới 2 rơi vào giữa
        // emoji: DirectWrite trả về hai cụm, độ dài 1 và 2 đơn vị UTF-16.
        let stops = cluster_starts("a\u{2764}\u{FE0F}", &[1, 2]);
        assert_eq!(stops, vec![true, true, false, true]);
        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 1);
        e.move_caret(Motion::Right, true);
        assert_eq!(e.selection(), Some((1, 3)));

        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        assert!(e.backspace());
        assert_eq!(e.text(), "a");

        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        e.place(2, false);
        assert_eq!(e.caret(), 1);
        e.drag_to(2);
        assert_eq!(e.caret(), 1);
        assert!(e.delete());
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn right_to_left_letters_are_one_stop_each() {
        // Trong tiếng Do Thái, tọa độ x của ranh giới giảm dần; mỗi chữ cái là một cụm riêng.
        let text = "Call \u{05D0}\u{05DE}\u{05D0} now";
        assert_eq!(cluster_starts(text, &[1; 12]), vec![true; 13]);
        let mut e = TextEdit::new("\u{05E9}\u{05DC}\u{05D5}\u{05DD}", 200);
        e.set_stops(cluster_starts(&e.text(), &[1, 1, 1, 1]));
        assert!(e.backspace());
        assert_eq!(e.text(), "\u{05E9}\u{05DC}\u{05D5}");
    }

    #[test]
    fn clusters_count_utf16_units() {
        // 😀 gồm hai đơn vị UTF-16 và chỉ một ký tự: một cụm độ dài 2.
        assert_eq!(cluster_starts("a\u{1F600}b", &[1, 2, 1]), vec![true; 4]);
        // Emoji gia đình ZWJ (phụ nữ, ZWJ, bé gái): 5 đơn vị, 3 ký tự, một cụm.
        assert_eq!(cluster_starts("\u{1F469}\u{200D}\u{1F467}", &[5]), vec![true, false, false, true]);
        // Các cụm không khớp với văn bản (DirectWrite lỗi): chấp nhận tất cả.
        assert_eq!(cluster_starts("ab", &[]), vec![true; 3]);
        assert_eq!(cluster_starts("ab", &[1, 5]), vec![true; 3]);
        assert_eq!(cluster_starts("", &[]), vec![true]);
    }

    #[test]
    fn stops_are_dropped_after_an_edit() {
        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(cluster_starts("a\u{2764}\u{FE0F}", &[1, 2]));
        assert!(e.insert("b"));
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 3);
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 2);
        // Danh sách ranh giới khác độ dài bị bỏ qua.
        e.set_stops(vec![true; 2]);
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 1);
    }

    #[test]
    fn line_and_paragraph_separators_become_spaces() {
        assert_eq!(clean("a\u{2028}b\u{2029}c"), "a b c");
    }
}
