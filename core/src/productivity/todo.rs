//! Tác vụ (spec trình lập lịch, 6.5): mô hình dữ liệu của `data.json` v4,
//! gồm ngày, giờ, danh sách, ghi chú và lặp lại, cùng các thao tác xử lý.
//! Giá trị bất hợp lệ khi sửa thủ công sẽ được đọc thành giá trị mặc định (D66).

use crate::datetime::{at_minute, Date, LocalDateTime};
use crate::geom::{palette, Color};
use crate::recur::Rule;
use crate::textedit::clean;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

/// Độ dài tối đa của tiêu đề và ghi chú, tính theo ký tự.
pub const MAX_TITLE: usize = 200;
pub const MAX_NOTE: usize = 300;
/// Số tác vụ đang mở tối đa; tác vụ đã xong không tính và không bị xóa.
pub const MAX_OPEN: usize = 200;
/// Số danh sách tối đa và độ dài tối đa của tên danh sách (D67).
pub const MAX_LISTS: usize = 8;
pub const MAX_LIST_NAME: usize = 30;
/// Thời gian hoãn (Snooze) của thông báo "Time's up" (spec 6.4).
pub const SNOOZE_MIN: i64 = 10;

/// Đọc một trường và nếu giá trị không hợp lệ (ngày không tồn tại, số
/// quá lớn, tên không nhận dạng được), dùng giá trị mặc định thay vì
/// từ chối cả tệp (D66).
pub(crate) fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

/// Danh sách mà từng phần tử được đọc độc lập: phần tử lỗi
/// tự bị bỏ qua chứ không làm hỏng cả danh sách; giá trị không phải mảng
/// sẽ thành rỗng (D77).
pub(crate) fn lenient_list<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::Array(items) => items.into_iter().filter_map(|i| serde_json::from_value(i).ok()).collect(),
        _ => Vec::new(),
    })
}

/// Tần suất lặp lại của một tác vụ (spec 6.3, kế hoạch B).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    Weekdays,
    Weekly,
    Monthly,
}

impl Repeat {
    pub const ALL: [Repeat; 5] = [Repeat::Never, Repeat::Daily, Repeat::Weekdays, Repeat::Weekly, Repeat::Monthly];

    /// Tên hiển thị trong trình chỉnh sửa.
    pub fn label(self) -> &'static str {
        match self {
            Repeat::Never => crate::t!("Nunca", "Never", "Không lặp"),
            Repeat::Daily => crate::t!("Cada día", "Every day", "Hằng ngày"),
            Repeat::Weekdays => crate::t!("Entre semana", "Weekdays", "Ngày làm việc"),
            Repeat::Weekly => crate::t!("Cada semana", "Every week", "Hằng tuần"),
            Repeat::Monthly => crate::t!("Cada mes", "Every month", "Hằng tháng"),
        }
    }
}

/// Màu sắc của các danh sách.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListColor {
    Sky,
    Coral,
    Mint,
    Sun,
    #[default]
    Violet,
}

impl ListColor {
    pub const ALL: [ListColor; 5] = [ListColor::Sky, ListColor::Coral, ListColor::Mint, ListColor::Sun, ListColor::Violet];

    pub fn color(self) -> Color {
        match self {
            ListColor::Sky => palette::TASK_SKY,
            ListColor::Coral => palette::TASK_CORAL,
            ListColor::Mint => palette::TASK_MINT,
            ListColor::Sun => palette::TASK_SUN,
            ListColor::Violet => palette::TASK_VIOLET,
        }
    }
}

/// Một danh sách tác vụ (Cá nhân, Công việc…).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoList {
    pub id: u32,
    pub name: String,
    #[serde(deserialize_with = "lenient")]
    pub color: ListColor,
}

/// Một tác vụ. Không có ngày sẽ vào "No date"; có giờ sẽ phát thông báo (kế hoạch B).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    #[serde(deserialize_with = "lenient")]
    pub id: u64,
    pub title: String,
    #[serde(deserialize_with = "lenient")]
    pub date: Option<Date>,
    /// Số phút tính từ nửa đêm.
    #[serde(deserialize_with = "lenient")]
    pub time: Option<u16>,
    #[serde(deserialize_with = "lenient")]
    pub list: u32,
    pub note: String,
    #[serde(deserialize_with = "lenient")]
    pub repeat: Repeat,
    /// Ngày trong tháng mà "Every month" quay về (tháng ngắn ngày dùng ngày
    /// cuối tháng); nếu thiếu, lấy theo ngày của `date` (D66).
    #[serde(deserialize_with = "lenient")]
    pub repeat_day: Option<u8>,
    #[serde(deserialize_with = "lenient")]
    pub done: bool,
    #[serde(deserialize_with = "lenient")]
    pub done_at: Option<LocalDateTime>,
    /// Những ngày mà tác vụ lặp lại đã được hoàn thành.
    #[serde(deserialize_with = "lenient_list")]
    pub completions: Vec<Date>,
    #[serde(deserialize_with = "lenient")]
    pub snoozed_until: Option<LocalDateTime>,
    /// Thời điểm thông báo đã phát.
    #[serde(deserialize_with = "lenient")]
    pub alerted: Option<LocalDateTime>,
    #[serde(deserialize_with = "lenient")]
    pub created: LocalDateTime,
}

impl Task {
    /// Thời điểm báo "Time's up": cuối khoảng hoãn nếu đang hoãn; nếu không,
    /// đúng ngày và giờ của tác vụ (D70).
    pub fn alert_moment(&self) -> Option<LocalDateTime> {
        self.snoozed_until.or_else(|| Some(at_minute(self.date?, self.time?)))
    }

    /// Quy tắc lặp lại của tác vụ, nếu có lặp và có ngày.
    pub fn rule(&self) -> Option<Rule> {
        let anchor = self.date.filter(|_| self.repeat != Repeat::Never)?;
        Some(Rule {
            repeat: self.repeat,
            anchor,
            month_day: self.repeat_day.unwrap_or(anchor.day),
        })
    }
}

/// Toàn bộ tác vụ và danh sách.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Todo {
    pub tasks: Vec<Task>,
    pub lists: Vec<TodoList>,
    pub next_id: u64,
}

impl Default for Todo {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            lists: vec![personal()],
            next_id: 1,
        }
    }
}

/// Danh sách luôn tồn tại: Personal, màu tím.
fn personal() -> TodoList {
    TodoList {
        id: 1,
        name: "Personal".into(),
        color: ListColor::Violet,
    }
}

/// Số phút trong một ngày: giờ hợp lệ phải nhỏ hơn giá trị này.
const DAY_MINUTES: u16 = 24 * 60;

/// Tiêu đề chuẩn hóa để lưu: một dòng, không khoảng trắng thừa liên tiếp hay ở
/// hai đầu, cắt tối đa `MAX_TITLE` ký tự (D57).
fn tidy_title(s: &str) -> String {
    clean(s)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TITLE)
        .collect()
}

/// Ghi chú chuẩn hóa để lưu: một dòng, bỏ khoảng trắng hai đầu và
/// cắt tối đa `MAX_NOTE` ký tự.
fn tidy_note(s: &str) -> String {
    clean(s).trim().chars().take(MAX_NOTE).collect()
}

/// Tên danh sách: xử lý như tiêu đề, cắt tối đa `MAX_LIST_NAME` ký tự.
fn tidy_list_name(s: &str) -> String {
    tidy_title(s).chars().take(MAX_LIST_NAME).collect()
}

impl Todo {
    /// Sửa dữ liệu từ `data.json` chỉnh sửa thủ công: có ít nhất một
    /// danh sách, tác vụ thuộc danh sách tồn tại, tiêu đề và ghi chú trong
    /// giới hạn, giờ hợp lệ và `next_id` lớn hơn mọi id hiện có.
    pub fn sanitize(&mut self) {
        if self.lists.is_empty() {
            self.lists.push(personal());
        }
        let first = self.lists[0].id;
        let lists: Vec<u32> = self.lists.iter().map(|l| l.id).collect();
        for t in &mut self.tasks {
            if !lists.contains(&t.list) {
                t.list = first;
            }
            t.title = tidy_title(&t.title);
            t.note = tidy_note(&t.note);
            if t.time.is_some_and(|m| m >= DAY_MINUTES) {
                t.time = None;
            }
            if t.repeat_day.is_some_and(|d| !(1..=31).contains(&d)) {
                t.repeat_day = None;
            }
            // Tác vụ hằng tháng chưa có ngày trong tháng (v3 hoặc sửa tay) sẽ lấy từ
            // ngày của nó: nếu không, sẽ bị lệch sau tháng ngắn đầu tiên (D77).
            if t.repeat == Repeat::Monthly && t.repeat_day.is_none() {
                t.repeat_day = t.date.map(|d| d.day);
            }
            for m in [&mut t.done_at, &mut t.snoozed_until, &mut t.alerted] {
                if m.is_some_and(|m| !m.is_valid()) {
                    *m = None;
                }
            }
        }
        // Id trùng hoặc bằng 0: gán các id trống tiếp theo theo thứ tự (D66).
        let mut next = self.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        let mut seen = std::collections::HashSet::new();
        for t in &mut self.tasks {
            if t.id == 0 || !seen.insert(t.id) {
                t.id = next;
                seen.insert(next);
                next += 1;
            }
        }
        self.next_id = self.next_id.max(next).max(1);
    }

    /// Tạo danh sách mới. `None` nếu tên rỗng hoặc đã đủ `MAX_LISTS`.
    pub fn add_list(&mut self, name: &str, color: ListColor) -> Option<u32> {
        let name = tidy_list_name(name);
        if name.is_empty() || self.lists.len() >= MAX_LISTS {
            return None;
        }
        let id = self.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
        self.lists.push(TodoList { id, name, color });
        Some(id)
    }

    /// Đổi tên danh sách; tên rỗng sẽ bị bỏ qua.
    pub fn rename_list(&mut self, id: u32, name: &str) -> bool {
        let name = tidy_list_name(name);
        match self.lists.iter_mut().find(|l| l.id == id) {
            Some(l) if !name.is_empty() => {
                l.name = name;
                true
            }
            _ => false,
        }
    }

    pub fn recolor_list(&mut self, id: u32, color: ListColor) -> bool {
        self.lists.iter_mut().find(|l| l.id == id).map(|l| l.color = color).is_some()
    }

    /// Có thể xóa mọi danh sách đang có trừ danh sách mặc định (D67).
    pub fn can_delete_list(&self, id: u32) -> bool {
        id != self.default_list() && self.lists.iter().any(|l| l.id == id)
    }

    /// Xóa danh sách; các tác vụ trong đó được chuyển về danh sách mặc định.
    pub fn delete_list(&mut self, id: u32) -> bool {
        if !self.can_delete_list(id) {
            return false;
        }
        let default = self.default_list();
        for t in self.tasks.iter_mut().filter(|t| t.list == id) {
            t.list = default;
        }
        self.lists.retain(|l| l.id != id);
        true
    }

    /// Chuyển tác vụ sang một danh sách tồn tại.
    pub fn set_list(&mut self, task: u64, list: u32) -> bool {
        if !self.lists.iter().any(|l| l.id == list) {
            return false;
        }
        self.task_mut(task).map(|t| t.list = list).is_some()
    }

    /// Màu cho danh sách mới: chọn màu đầu tiên chưa danh sách nào dùng; nếu
    /// đã dùng hết, lấy màu kế tiếp theo vòng.
    pub fn next_free_color(&self) -> ListColor {
        ListColor::ALL
            .into_iter()
            .find(|c| self.lists.iter().all(|l| l.color != *c))
            .unwrap_or(ListColor::ALL[self.lists.len() % ListColor::ALL.len()])
    }

    /// Danh sách mặc định: danh sách đầu tiên.
    pub fn default_list(&self) -> u32 {
        self.lists.first().map_or(1, |l| l.id)
    }

    /// Danh sách `id`, hoặc danh sách đầu tiên nếu không tồn tại.
    pub fn list(&self, id: u32) -> &TodoList {
        static FALLBACK: std::sync::OnceLock<TodoList> = std::sync::OnceLock::new();
        self.lists
            .iter()
            .find(|l| l.id == id)
            .or(self.lists.first())
            .unwrap_or_else(|| FALLBACK.get_or_init(personal))
    }

    pub fn task(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    fn task_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// Số tác vụ chưa hoàn thành.
    pub fn open_count(&self) -> usize {
        self.tasks.iter().filter(|t| !t.done).count()
    }

    /// Tạo tác vụ mới trong danh sách mặc định. `None` nếu tiêu đề
    /// rỗng hoặc đã có đủ `MAX_OPEN` tác vụ đang mở.
    pub fn add(&mut self, title: &str, date: Option<Date>, now: LocalDateTime) -> Option<u64> {
        let title = tidy_title(title);
        if title.is_empty() || self.open_count() >= MAX_OPEN {
            return None;
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let list = self.default_list();
        self.tasks.push(Task {
            id,
            title,
            date,
            list,
            created: now,
            ..Default::default()
        });
        Some(id)
    }

    /// Đánh dấu tác vụ hoàn thành tại `now`. Tác vụ lặp sẽ ghi nhận hôm nay vào
    /// `completions` và chuyển sang lần xuất hiện tiếp theo sau ngày muộn hơn
    /// giữa ngày của nó và hôm nay (spec 6.3, D68).
    pub fn check(&mut self, id: u64, now: LocalDateTime) -> bool {
        let today = Date::of(&now);
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        match t.rule() {
            Some(rule) => {
                t.completions.push(today);
                let from = t.date.map_or(today, |d| d.max(today));
                t.date = Some(rule.next_after(from));
                t.snoozed_until = None;
            }
            None => {
                t.done = true;
                t.done_at = Some(now);
            }
        }
        true
    }

    /// Mở lại tác vụ. Tác vụ đã xong (kể cả khi đặt lặp sau đó) sẽ
    /// trở lại trạng thái mở. Với tác vụ lặp, bỏ dấu hoàn thành của `day` (`false`
    /// nếu không có); nếu đó là lần cuối, hoàn tác bước nhảy và đưa tác vụ về
    /// lần xuất hiện trước; nếu không, chỉ sửa lịch sử (D76). Mở lại
    /// (hoặc quay về lần xuất hiện trước) sẽ xóa hoãn; chỉ sửa lịch sử
    /// thì không (D77).
    pub fn uncheck(&mut self, id: u64, day: Date) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        let rule = t.rule();
        if t.done || rule.is_none() {
            t.done = false;
            t.done_at = None;
            t.snoozed_until = None;
            return true;
        }
        let Some(i) = t.completions.iter().position(|d| *d == day) else {
            return false;
        };
        t.completions.remove(i);
        if let (Some(rule), Some(date)) = (rule, t.date) {
            if t.completions.iter().all(|d| *d <= day) {
                t.date = Some(rule.prev_before(date));
                // Quay về lần xuất hiện khác: thời gian hoãn cũ không còn giá trị. Nếu chỉ
                // sửa lịch sử, lần hoãn hôm nay vẫn giữ nguyên (D77).
                t.snoozed_until = None;
            }
        }
        true
    }

    /// Đặt lặp lại. Nếu chưa có ngày, ngày sẽ là hôm nay; lặp hằng tháng
    /// ghi nhớ ngày trong tháng; nếu ngày không khớp quy tắc ("Weekdays" vào
    /// cuối tuần), chuyển sang lần xuất hiện kế tiếp (spec 6.3, D68).
    pub fn set_repeat(&mut self, id: u64, repeat: Repeat, today: Date) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        // Giữ nguyên kiểu lặp: không đổi gì (ngày 31 hằng tháng không tụt xuống 30, D77).
        if t.repeat == repeat {
            return true;
        }
        t.repeat = repeat;
        if repeat == Repeat::Never {
            t.repeat_day = None;
            return true;
        }
        let date = *t.date.get_or_insert(today);
        t.repeat_day = (repeat == Repeat::Monthly).then_some(date.day);
        if let Some(rule) = t.rule().filter(|r| !r.occurs_on(date)) {
            t.date = Some(rule.next_after(date));
        }
        true
    }

    /// Đổi tiêu đề; nếu sau khi chuẩn hóa bị rỗng thì không áp dụng.
    pub fn set_title(&mut self, id: u64, title: &str) -> bool {
        let title = tidy_title(title);
        match self.task_mut(id) {
            Some(t) if !title.is_empty() => {
                t.title = title;
                true
            }
            _ => false,
        }
    }

    /// Đổi ngày. Tác vụ hằng tháng sẽ quay về ngày đó trong tháng; bỏ ngày thì
    /// tác vụ lặp sẽ ngừng lặp (D68). Xóa trạng thái hoãn (D70).
    pub fn set_date(&mut self, id: u64, date: Option<Date>) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        // Cùng một ngày: không đổi gì (D77).
        if t.date == date {
            return true;
        }
        t.date = date;
        t.snoozed_until = None;
        match date {
            Some(d) if t.repeat == Repeat::Monthly => t.repeat_day = Some(d.day),
            None => {
                t.repeat = Repeat::Never;
                t.repeat_day = None;
            }
            _ => {}
        }
        true
    }

    /// Đổi giờ (số phút tính từ nửa đêm); giờ không hợp lệ sẽ bị xóa.
    /// Xóa trạng thái hoãn (D70).
    pub fn set_time(&mut self, id: u64, time: Option<u16>) -> bool {
        let Some(t) = self.task_mut(id) else {
            return false;
        };
        t.time = time.filter(|m| *m < DAY_MINUTES);
        t.snoozed_until = None;
        true
    }

    /// Các tác vụ đến hạn báo tại `now` (spec 6.4, D70): đang mở, có
    /// thời điểm báo trong hôm nay đã tới và chưa từng báo; tác vụ
    /// ngày khác không báo. Xếp theo thứ tự quá hạn.
    pub fn due_alerts(&self, now: &LocalDateTime) -> Vec<(u64, LocalDateTime)> {
        let today = Date::of(now);
        let mut v: Vec<(u64, LocalDateTime)> = self
            .tasks
            .iter()
            .filter(|t| !t.done)
            .filter_map(|t| Some((t.id, t.alert_moment()?, t.alerted)))
            .filter(|(_, m, alerted)| Date::of(m) == today && m <= now && *alerted != Some(*m))
            .map(|(id, m, _)| (id, m))
            .collect();
        v.sort_by_key(|(id, m)| (*m, *id));
        v
    }

    /// Kiểm tra thông báo đang chờ của `id` còn hiệu lực không (D76): tác vụ
    /// vẫn mở và thời điểm báo khớp với lần đã báo. Đánh dấu xong (kể cả
    /// tác vụ lặp nhảy sang ngày khác), đổi ngày hay giờ, hoặc xóa
    /// tác vụ đều làm mất hiệu lực.
    pub fn alert_pending(&self, id: u64) -> bool {
        self.task(id)
            .is_some_and(|t| !t.done && t.alerted.is_some() && t.alert_moment() == t.alerted)
    }

    /// Ghi nhận đã báo cho thời điểm `at`: khởi động lại sẽ không báo lặp lại.
    pub fn mark_alerted(&mut self, id: u64, at: LocalDateTime) -> bool {
        self.task_mut(id).map(|t| t.alerted = Some(at)).is_some()
    }

    /// Snooze: thông báo quay lại sau `now` đúng `SNOOZE_MIN` phút (tròn
    /// phút).
    pub fn snooze(&mut self, id: u64, now: &LocalDateTime) -> bool {
        self.snooze_for(id, now, SNOOZE_MIN)
    }

    /// Snooze trong `minutes` phút (cài đặt "Snooze", D105).
    pub fn snooze_for(&mut self, id: u64, now: &LocalDateTime, minutes: i64) -> bool {
        let mut at = now.add_minutes(minutes);
        at.second = 0;
        self.task_mut(id).map(|t| t.snoozed_until = Some(at)).is_some()
    }

    /// Sau khi đổi ngày, giờ hoặc lặp lại: nếu thời điểm báo đã qua
    /// thì coi như đã báo; đặt một giờ trong quá khứ sẽ không báo (D70).
    pub fn settle_alert(&mut self, id: u64, now: &LocalDateTime) {
        if let Some(t) = self.task_mut(id) {
            if let Some(m) = t.alert_moment().filter(|m| m <= now) {
                t.alerted = Some(m);
            }
        }
    }

    pub fn set_note(&mut self, id: u64, note: &str) -> bool {
        let note = tidy_note(note);
        self.task_mut(id).map(|t| t.note = note).is_some()
    }

    pub fn delete(&mut self, id: u64) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        self.tasks.len() != before
    }
}

/// Phân tích chuỗi nhập ở ô trang To-do (spec 6.1): trả về tiêu đề và
/// cờ vào "No date" nếu bắt đầu bằng `-`. `None` nếu không còn tiêu đề.
pub fn parse_quick_add(s: &str) -> Option<(String, bool)> {
    let s = s.trim();
    let (rest, no_date) = match s.strip_prefix('-') {
        Some(rest) => (rest, true),
        None => (s, false),
    };
    let title = tidy_title(rest);
    (!title.is_empty()).then_some((title, no_date))
}

// ---------------------------------------------------------------- chế độ xem

/// Nguồn tạo ra một mục trong ngày. Lịch hẹn từ các ứng dụng khác
/// (giai đoạn 6 của lộ trình) sẽ được thêm vào như một nguồn khác.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntrySource {
    Task(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryState {
    Open,
    /// Đang mở và có ngày trước ngày đang xem.
    Overdue(Date),
    Done,
    /// Một lần xuất hiện tương lai của tác vụ lặp, được suy ra (D69).
    Projected,
}

/// Một hàng trong danh sách ngày, sẵn sàng để vẽ.
#[derive(Clone, Debug, PartialEq)]
pub struct DayEntry<'a> {
    pub source: EntrySource,
    pub title: &'a str,
    pub time: Option<u16>,
    pub color: ListColor,
    pub state: EntryState,
}

/// Dấu hiệu lịch đánh dấu trên một ngày.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayMark {
    /// Màu của tác vụ mở đầu tiên có ngày đó.
    pub dot: Option<ListColor>,
    /// Nếu không có `dot`: màu của lần xuất hiện tương lai đầu tiên trong ngày đó (D69).
    pub ghost: Option<ListColor>,
    /// Ngày đó có việc đã hoàn thành.
    pub did: bool,
}

/// Kiểm tra tác vụ có hoàn thành vào ngày `day` không: xong vào ngày đó,
/// hoặc được đánh dấu hoàn thành ngày đó nếu có lặp.
fn did_on(t: &Task, day: Date) -> bool {
    (t.done && t.done_at.as_ref().map(Date::of) == Some(day)) || t.completions.contains(&day)
}

/// Thứ tự trong một ngày: ưu tiên tác vụ có giờ (theo giờ), sau đó
/// các tác vụ còn lại theo id (thứ tự tạo).
fn in_day_order(t: &Task) -> (u16, u64) {
    (t.time.unwrap_or(u16::MAX), t.id)
}

impl Todo {
    fn entry<'a>(&'a self, t: &'a Task, state: EntryState) -> DayEntry<'a> {
        DayEntry {
            source: EntrySource::Task(t.id),
            title: &t.title,
            time: t.time,
            color: self.list(t.list).color,
            state,
        }
    }

    /// Các tác vụ mở có ngày `day`, theo thứ tự trong ngày.
    fn open_on(&self, day: Date) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| !t.done && t.date == Some(day)).collect();
        v.sort_by_key(|t| in_day_order(t));
        v
    }

    /// Các tác vụ hoàn thành vào ngày `day`, mỗi tác vụ một lần: tác vụ có giờ
    /// hoàn thành xếp mới nhất trước; sau đó là tác vụ lặp đánh dấu ngày đó, theo id.
    fn done_on(&self, day: Date) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| did_on(t, day)).collect();
        v.sort_by_key(|t| (std::cmp::Reverse(t.done_at.filter(|_| t.done)), t.id));
        v
    }

    /// Các tác vụ lặp đang mở có lần xuất hiện suy ra vào `day`, sau
    /// ngày hiện tại của chúng, theo thứ tự trong ngày.
    fn projected_on(&self, day: Date) -> Vec<&Task> {
        let mut v: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|t| !t.done && t.date.is_some_and(|d| d < day) && t.rule().is_some_and(|r| r.occurs_on(day)))
            .collect();
        v.sort_by_key(|t| in_day_order(t));
        v
    }

    /// Danh sách hôm nay (spec 6.1): quá hạn (theo ngày, giờ và id), việc hôm nay có
    /// giờ, việc hôm nay không giờ và việc đã xong hôm nay, mới nhất trước.
    pub fn today_view(&self, today: Date) -> Vec<DayEntry<'_>> {
        let mut overdue: Vec<&Task> = self.tasks.iter().filter(|t| !t.done && t.date.is_some_and(|d| d < today)).collect();
        overdue.sort_by_key(|t| (t.date, in_day_order(t)));
        let mut out: Vec<DayEntry> = overdue
            .into_iter()
            .map(|t| self.entry(t, EntryState::Overdue(t.date.unwrap_or(today))))
            .collect();
        out.extend(self.open_on(today).into_iter().map(|t| self.entry(t, EntryState::Open)));
        out.extend(self.done_on(today).into_iter().map(|t| self.entry(t, EntryState::Done)));
        out
    }

    /// Danh sách của một ngày trong trình lập lịch: hôm nay dùng `today_view`; ngày
    /// tương lai gồm việc mở rồi đến các lần xuất hiện suy ra của tác vụ
    /// lặp (D69); ngày quá khứ gồm việc mở (quá hạn) rồi đến
    /// lịch sử hoàn thành, mới nhất trước.
    pub fn day_view(&self, day: Date, today: Date) -> Vec<DayEntry<'_>> {
        if day == today {
            return self.today_view(today);
        }
        let state = if day < today { EntryState::Overdue(day) } else { EntryState::Open };
        let mut out: Vec<DayEntry> = self.open_on(day).into_iter().map(|t| self.entry(t, state)).collect();
        if day < today {
            out.extend(self.done_on(day).into_iter().map(|t| self.entry(t, EntryState::Done)));
        } else {
            out.extend(self.projected_on(day).into_iter().map(|t| self.entry(t, EntryState::Projected)));
        }
        out
    }

    /// "Next 7 days": `day_view` của từng ngày từ hôm nay, bỏ qua ngày trống.
    pub fn agenda(&self, today: Date, days: usize) -> Vec<(Date, Vec<DayEntry<'_>>)> {
        (0..days as i64)
            .map(|n| today.add_days(n))
            .map(|d| (d, self.day_view(d, today)))
            .filter(|(_, e)| !e.is_empty())
            .collect()
    }

    /// "No date": các tác vụ mở không có ngày, theo id.
    pub fn no_date_view(&self) -> Vec<DayEntry<'_>> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| !t.done && t.date.is_none()).collect();
        v.sort_by_key(|t| t.id);
        v.into_iter().map(|t| self.entry(t, EntryState::Open)).collect()
    }

    /// Bộ đếm của trang To-do: (xong hôm nay, xong hôm nay + việc mở hôm nay
    /// và quá hạn). Mỗi tác vụ chỉ tính một lần dù được đánh dấu hai lần (D69).
    pub fn counter(&self, today: Date) -> (usize, usize) {
        let done = self.tasks.iter().filter(|t| did_on(t, today)).count();
        let open = self.tasks.iter().filter(|t| !t.done && t.date.is_some_and(|d| d <= today)).count();
        (done, done + open)
    }

    /// Các dấu hiệu lịch hiển thị cho `n` ngày tính từ `first` (D59): chấm
    /// của tác vụ mở đầu tiên mỗi ngày, chấm mờ của lần xuất hiện đầu tiên
    /// của tác vụ lặp vào những ngày sau hôm nay và sau ngày của nó
    /// (D69, D76) và liệu ngày đó có việc đã làm không.
    pub fn marks(&self, first: Date, n: usize, today: Date) -> Vec<DayMark> {
        let start = first.days();
        let mut out = vec![
            DayMark {
                dot: None,
                ghost: None,
                did: false,
            };
            n
        ];
        let slot = |d: Date| usize::try_from(d.days() - start).ok().filter(|i| *i < n);
        // Tác vụ mở đầu tiên (và tác vụ dự kiến đầu tiên) của mỗi ngày, theo thứ tự trong ngày.
        let mut best: Vec<Option<(u16, u64)>> = vec![None; n];
        let mut best_ghost: Vec<Option<(u16, u64)>> = vec![None; n];
        for t in &self.tasks {
            for c in &t.completions {
                if let Some(i) = slot(*c) {
                    out[i].did = true;
                }
            }
            if let Some(i) = t.done_at.filter(|_| t.done).map(|d| Date::of(&d)).and_then(slot) {
                out[i].did = true;
            }
            if t.done {
                continue;
            }
            let key = in_day_order(t);
            let color = self.list(t.list).color;
            if let Some(i) = t.date.and_then(slot) {
                if best[i].is_none_or(|b| key < b) {
                    best[i] = Some(key);
                    out[i].dot = Some(color);
                }
            }
            let (Some(rule), Some(date)) = (t.rule(), t.date) else {
                continue;
            };
            for (i, mark) in out.iter_mut().enumerate() {
                let day = first.add_days(i as i64);
                if day > date.max(today) && rule.occurs_on(day) && best_ghost[i].is_none_or(|b| key < b) {
                    best_ghost[i] = Some(key);
                    mark.ghost = Some(color);
                }
            }
        }
        for m in &mut out {
            if m.dot.is_some() {
                m.ghost = None;
            }
        }
        out
    }
}

// Tên tiếng Tây Ban Nha (D111), viết thường như khi dùng giữa
// câu; chữ viết tắt lấy từ bảng để không cắt nhầm ký tự có dấu như "é" trong "mié".
// Tên tiếng Anh (D147) luôn viết hoa chữ cái đầu theo quy tắc tiếng Anh.
const WEEKDAYS: [&str; 7] = ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"];
const WEEKDAYS_SHORT: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const MONTHS_SHORT: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];
const WEEKDAYS_EN: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const WEEKDAYS_SHORT_EN: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const MONTHS_SHORT_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS_VI: [&str; 7] = ["Chủ Nhật", "Thứ Hai", "Thứ Ba", "Thứ Tư", "Thứ Năm", "Thứ Sáu", "Thứ Bảy"];
const WEEKDAYS_SHORT_VI: [&str; 7] = ["CN", "T2", "T3", "T4", "T5", "T6", "T7"];
const MONTHS_VI: [&str; 12] = [
    "Tháng 1",
    "Tháng 2",
    "Tháng 3",
    "Tháng 4",
    "Tháng 5",
    "Tháng 6",
    "Tháng 7",
    "Tháng 8",
    "Tháng 9",
    "Tháng 10",
    "Tháng 11",
    "Tháng 12",
];
const MONTHS_SHORT_VI: [&str; 12] = [
    "Th1", "Th2", "Th3", "Th4", "Th5", "Th6", "Th7", "Th8", "Th9", "Th10", "Th11", "Th12",
];

fn month_name(month: u8) -> &'static str {
    let i = (month.clamp(1, 12) - 1) as usize;
    match crate::i18n::lang() {
        crate::i18n::Lang::Es => MONTHS[i],
        crate::i18n::Lang::En => MONTHS_EN[i],
        crate::i18n::Lang::Vi => MONTHS_VI[i],
    }
}

/// Định dạng giờ như `"09:05"` (24 giờ, D59).
pub fn fmt_time(min: u16) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

/// Ngày của một tác vụ quá hạn: `"ayer"`, `"lun 26"` trong tuần gần nhất,
/// nếu không là `"12 oct"` (kèm năm nếu khác năm). Tiếng Anh: `"yesterday"`,
/// `"Mon 26"`, `"Oct 12"` và `"Oct 12, 2025"`.
pub fn fmt_due(date: Date, today: Date) -> String {
    let ago = today.days() - date.days();
    let (d, m) = (date.day, month_short(date.month));
    if ago == 1 {
        crate::t!("ayer", "yesterday", "hôm qua").into()
    } else if (-6..=6).contains(&ago) {
        format!("{} {d}", weekday_short(date))
    } else if date.year == today.year {
        crate::tf!("{d} {m}", "{m} {d}", "{d} {m}")
    } else {
        let y = date.year;
        crate::tf!("{d} {m} {y}", "{m} {d}, {y}", "{d} {m} {y}")
    }
}

/// Ngày của một tác vụ trong trình chỉnh sửa: `"Hoy"`, `"Mañana"`, `"Ayer"`, nếu không
/// là `"vie 30 oct"` (kèm năm nếu khác năm). Tiếng Anh: `"Today"`,
/// `"Tomorrow"`, `"Yesterday"` và `"Fri, Oct 30"` (`"Fri, Oct 30, 2025"`).
pub fn fmt_day(date: Date, today: Date) -> String {
    match date.days() - today.days() {
        0 => crate::t!("Hoy", "Today", "Hôm nay").into(),
        1 => crate::t!("Mañana", "Tomorrow", "Ngày mai").into(),
        -1 => crate::t!("Ayer", "Yesterday", "Hôm qua").into(),
        _ => {
            let (w, d, m) = (weekday_short(date), date.day, month_short(date.month));
            let s = crate::tf!("{w} {d} {m}", "{w}, {m} {d}", "{w}, {d} {m}");
            if date.year == today.year {
                s
            } else {
                let y = date.year;
                crate::tf!("{s} {y}", "{s}, {y}", "{s} {y}")
            }
        }
    }
}

/// Tiêu đề của ngày đang chọn: `"Miércoles 28"`.
pub fn fmt_heading(date: Date) -> String {
    format!("{} {}", capitalized(weekday_name(date)), date.day)
}

/// Tiêu đề của lịch: `"Octubre de 2026"` (`"October 2026"`).
pub fn fmt_month(year: i32, month: u8) -> String {
    let m = capitalized(month_name(month));
    crate::tf!("{m} de {year}", "{m} {year}", "{m}, {year}")
}

/// Tên viết tắt của một thứ: `"mié"` (`"Wed"`).
pub fn weekday_short(date: Date) -> &'static str {
    let i = date.weekday() as usize % 7;
    match crate::i18n::lang() {
        crate::i18n::Lang::Es => WEEKDAYS_SHORT[i],
        crate::i18n::Lang::En => WEEKDAYS_SHORT_EN[i],
        crate::i18n::Lang::Vi => WEEKDAYS_SHORT_VI[i],
    }
}

/// Tên viết tắt của một tháng (1 đến 12): `"oct"` (`"Oct"`).
pub fn month_short(month: u8) -> &'static str {
    let i = (month.clamp(1, 12) - 1) as usize;
    match crate::i18n::lang() {
        crate::i18n::Lang::Es => MONTHS_SHORT[i],
        crate::i18n::Lang::En => MONTHS_SHORT_EN[i],
        crate::i18n::Lang::Vi => MONTHS_SHORT_VI[i],
    }
}

/// Viết hoa chữ cái đầu tiên theo ký tự: `"Miércoles"`.
pub fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// `"miércoles"` (`"Wednesday"`).
pub fn weekday_name(date: Date) -> &'static str {
    let i = date.weekday() as usize % 7;
    match crate::i18n::lang() {
        crate::i18n::Lang::Es => WEEKDAYS[i],
        crate::i18n::Lang::En => WEEKDAYS_EN[i],
        crate::i18n::Lang::Vi => WEEKDAYS_VI[i],
    }
}

/// Bước nhảy của nút − và + cho giờ trong trình chỉnh sửa.
const TIME_STEP: u16 = 15;
/// Giờ muộn nhất có thể đặt bằng nút + (23:45).
const LAST_TIME: u16 = DAY_MINUTES - TIME_STEP;

/// Giờ sau khi bấm − hoặc + `steps` lần: về mốc 15 phút trước hoặc
/// sau, trong khoảng 00:00 đến 23:45. Nếu chưa có giờ thì dùng `start` (D65).
pub fn step_time(cur: Option<u16>, steps: i32, start: u16) -> u16 {
    let Some(mut m) = cur else {
        return start;
    };
    for _ in 0..steps.unsigned_abs() {
        m = if steps > 0 {
            (m / TIME_STEP + 1) * TIME_STEP
        } else if m % TIME_STEP == 0 {
            m.saturating_sub(TIME_STEP)
        } else {
            m - m % TIME_STEP
        };
    }
    m.min(LAST_TIME)
}

/// Giờ mặc định đặt cho một tác vụ: mốc 15 phút kế tiếp
/// nếu là hôm nay, ngược lại là 9:00 (D65).
pub fn default_time(now: &LocalDateTime, date: Option<Date>) -> u16 {
    if date == Some(Date::of(now)) {
        let m = now.minute_of_day() as u16;
        ((m / TIME_STEP + 1) * TIME_STEP).min(LAST_TIME)
    } else {
        9 * 60
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> LocalDateTime {
        LocalDateTime {
            year,
            month,
            day,
            hour,
            minute,
            second: 0,
        }
    }

    fn day(year: i32, month: u8, d: u8) -> Date {
        Date { year, month, day: d }
    }

    #[test]
    fn default_has_the_personal_list() {
        let t = Todo::default();
        assert_eq!(t.lists, vec![personal()]);
        assert_eq!(t.lists[0].name, "Personal");
        assert_eq!(t.lists[0].color, ListColor::Violet);
        assert_eq!(t.default_list(), 1);
        assert_eq!(t.next_id, 1);
    }

    #[test]
    fn add_cleans_and_limits() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        let id = t.add("  Buy   bread ", Some(day(2026, 10, 28)), now).unwrap();
        let task = t.task(id).unwrap();
        assert_eq!(task.title, "Buy bread");
        assert_eq!(task.list, 1);
        assert_eq!(task.created, now);
        assert_eq!(task.date, Some(day(2026, 10, 28)));
        assert_eq!(t.add("   ", None, now), None);
        let long = t.add(&"x".repeat(500), None, now).unwrap();
        assert_eq!(t.task(long).unwrap().title.chars().count(), MAX_TITLE);
        while t.open_count() < MAX_OPEN {
            t.add("more", None, now).unwrap();
        }
        assert_eq!(t.add("one too many", None, now), None);
        assert!(t.check(id, now));
        assert!(t.add("fits again", None, now).is_some());
    }

    #[test]
    fn ids_are_never_reused() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        let a = t.add("a", None, now).unwrap();
        assert!(t.delete(a));
        assert!(!t.delete(a));
        let b = t.add("b", None, now).unwrap();
        assert_eq!(b, a + 1);
    }

    #[test]
    fn check_stamps_and_uncheck_clears() {
        let now = at(2026, 10, 28, 9, 30);
        let mut t = Todo::default();
        let id = t.add("a", None, now).unwrap();
        assert!(t.check(id, now));
        assert!(t.task(id).unwrap().done);
        assert_eq!(t.task(id).unwrap().done_at, Some(now));
        assert_eq!(t.open_count(), 0);
        assert!(t.uncheck(id, Date::of(&now)));
        assert!(!t.task(id).unwrap().done);
        assert_eq!(t.task(id).unwrap().done_at, None);
        assert!(!t.check(99, now));
    }

    #[test]
    fn edits_change_one_field() {
        let now = at(2026, 10, 28, 9, 30);
        let mut t = Todo::default();
        let id = t.add("a", None, now).unwrap();
        assert!(t.set_title(id, "  New   title "));
        assert!(t.set_date(id, Some(day(2026, 11, 2))));
        assert!(t.set_time(id, Some(555)));
        assert!(t.set_note(id, &format!("bring\nUSB {}", "y".repeat(400))));
        let task = t.task(id).unwrap();
        assert_eq!(task.title, "New title");
        assert_eq!(task.date, Some(day(2026, 11, 2)));
        assert_eq!(task.time, Some(555));
        assert!(task.note.starts_with("bring USB y"));
        assert_eq!(task.note.chars().count(), MAX_NOTE);
        assert!(!t.set_time(99, None));
    }

    #[test]
    fn consecutive_set_date_preserves_task_fields() {
        let now = at(2026, 10, 28, 9, 30);
        let mut t = Todo::default();
        let id = t.add("Demo task", Some(day(2026, 10, 28)), now).unwrap();
        assert!(t.set_time(id, Some(600)));
        assert!(t.set_note(id, "keep note"));
        assert!(t.set_repeat(id, Repeat::Daily, day(2026, 10, 28)));
        assert!(t.set_date(id, Some(day(2026, 11, 2))));
        assert!(t.set_date(id, Some(day(2026, 11, 5))));
        let task = t.task(id).unwrap();
        assert_eq!(task.date, Some(day(2026, 11, 5)));
        assert_eq!(task.title, "Demo task");
        assert_eq!(task.time, Some(600));
        assert_eq!(task.note, "keep note");
        assert_eq!(task.repeat, Repeat::Daily);
    }

    #[test]
    fn blank_title_is_ignored() {
        let now = at(2026, 10, 28, 9, 30);
        let mut t = Todo::default();
        let id = t.add("keep me", None, now).unwrap();
        assert!(!t.set_title(id, "  "));
        assert_eq!(t.task(id).unwrap().title, "keep me");
    }

    #[test]
    fn sanitize_repairs_hand_edited_data() {
        let mut t = Todo {
            tasks: vec![Task {
                id: 5,
                title: "z".repeat(300),
                list: 9,
                time: Some(1500),
                ..Default::default()
            }],
            lists: Vec::new(),
            next_id: 0,
        };
        t.sanitize();
        assert_eq!(t.lists, vec![personal()]);
        assert_eq!(t.tasks[0].list, 1);
        assert_eq!(t.tasks[0].time, None);
        assert_eq!(t.tasks[0].title.chars().count(), MAX_TITLE);
        assert_eq!(t.next_id, 6);
    }

    #[test]
    fn unknown_list_falls_back_to_the_first() {
        let t = Todo::default();
        assert_eq!(t.list(42).name, "Personal");
    }

    #[test]
    fn lists_are_added_renamed_recolored() {
        let mut t = Todo::default();
        assert_eq!(t.add_list("  Work  ", ListColor::Coral), Some(2));
        assert_eq!(t.list(2).name, "Work");
        assert!(!t.rename_list(2, "  "));
        assert!(t.recolor_list(2, ListColor::Mint));
        assert_eq!(t.list(2).color, ListColor::Mint);
        assert!(t.rename_list(2, &"n".repeat(50)));
        assert_eq!(t.list(2).name.chars().count(), MAX_LIST_NAME);
        assert_eq!(t.add_list("", ListColor::Sun), None);
        while t.lists.len() < MAX_LISTS {
            t.add_list("more", ListColor::Sun).unwrap();
        }
        assert_eq!(t.add_list("one too many", ListColor::Sun), None);
    }

    #[test]
    fn deleting_a_list_moves_its_tasks_to_the_default() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        let work = t.add_list("Work", ListColor::Coral).unwrap();
        let id = t.add("a", None, now).unwrap();
        assert!(t.set_list(id, work));
        assert_eq!(t.task(id).unwrap().list, work);
        assert!(t.can_delete_list(work));
        assert!(t.delete_list(work));
        assert_eq!(t.task(id).unwrap().list, 1);
        assert_eq!(t.lists.len(), 1);
        assert!(!t.can_delete_list(1));
        assert!(!t.delete_list(1));
        assert!(!t.set_list(id, 9));
    }

    #[test]
    fn next_free_color_skips_used_ones() {
        let mut t = Todo::default();
        assert_eq!(t.next_free_color(), ListColor::Sky);
        for c in [ListColor::Sky, ListColor::Coral, ListColor::Mint, ListColor::Sun] {
            t.add_list("x", c).unwrap();
        }
        assert_eq!(t.next_free_color(), ListColor::Sky);
        t.add_list("y", ListColor::Sky).unwrap();
        assert_eq!(t.next_free_color(), ListColor::Coral);
    }

    #[test]
    fn lenient_fields_fall_back_to_defaults() {
        let t: Todo = serde_json::from_str(
            r#"{"tasks":[{"id":1,"title":"a","date":"2026-02-30","time":99999,"repeat":"Daily","done_at":"x","list":"two"}],
                "lists":[{"id":1,"name":"P","color":"red"}]}"#,
        )
        .unwrap();
        let task = &t.tasks[0];
        assert_eq!(task.title, "a");
        assert_eq!(task.date, None);
        assert_eq!(task.time, None);
        assert_eq!(task.repeat, Repeat::Never);
        assert_eq!(task.done_at, None);
        assert_eq!(task.list, 0);
        assert_eq!(t.lists[0].color, ListColor::Violet);
    }

    #[test]
    fn sanitize_renumbers_duplicate_and_zero_ids() {
        let mut t = Todo {
            tasks: vec![
                Task {
                    id: 1,
                    title: "a".into(),
                    ..Default::default()
                },
                Task {
                    id: 1,
                    title: "b".into(),
                    repeat_day: Some(40),
                    ..Default::default()
                },
                Task {
                    id: 0,
                    title: "c".into(),
                    repeat_day: Some(31),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        t.sanitize();
        let ids: Vec<u64> = t.tasks.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![1, 2, 3]);
        assert_eq!(t.next_id, 4);
        assert_eq!(t.tasks[1].repeat_day, None);
        assert_eq!(t.tasks[2].repeat_day, Some(31));
    }

    #[test]
    fn repeat_labels() {
        let labels: Vec<&str> = Repeat::ALL.iter().map(|r| r.label()).collect();
        assert_eq!(labels, vec!["Nunca", "Cada día", "Entre semana", "Cada semana", "Cada mes"]);
    }

    #[test]
    fn parse_quick_add_cases() {
        assert_eq!(parse_quick_add("Buy bread"), Some(("Buy bread".to_string(), false)));
        assert_eq!(parse_quick_add("-  Call mom "), Some(("Call mom".to_string(), true)));
        assert_eq!(parse_quick_add("-"), None);
        assert_eq!(parse_quick_add("- "), None);
        assert_eq!(parse_quick_add("   "), None);
    }

    #[test]
    fn list_color_is_lowercase_in_json() {
        assert_eq!(serde_json::to_string(&ListColor::Violet).unwrap(), "\"violet\"");
        assert_eq!(serde_json::to_string(&Repeat::Weekdays).unwrap(), "\"weekdays\"");
        assert_eq!(ListColor::Coral.color(), palette::TASK_CORAL);
    }

    // ------------------------------------------------------------ chế độ xem

    const A: u64 = 1;
    const B: u64 = 2;
    const C: u64 = 3;
    const D: u64 = 4;
    const E: u64 = 5;
    const F: u64 = 6;
    const G: u64 = 7;
    const H: u64 = 8;
    const I: u64 = 9;

    fn today() -> Date {
        day(2026, 10, 28)
    }

    fn task(id: u64, date: Option<Date>, time: Option<u16>, list: u32, done_at: Option<LocalDateTime>) -> Task {
        Task {
            id,
            title: format!("t{id}"),
            date,
            time,
            list,
            done: done_at.is_some(),
            done_at,
            ..Default::default()
        }
    }

    /// Hôm nay là thứ Tư 2026-10-28. Danh sách 1 màu tím, danh sách 2 màu san hô.
    fn sample() -> Todo {
        let t = Some(today());
        let past = Some(day(2026, 10, 26));
        Todo {
            tasks: vec![
                task(A, past, None, 1, None),
                task(B, t, Some(14 * 60), 1, None),
                task(C, t, Some(9 * 60), 2, None),
                task(D, t, None, 1, None),
                task(E, t, None, 1, Some(at(2026, 10, 28, 10, 0))),
                task(F, t, None, 1, Some(at(2026, 10, 28, 11, 0))),
                task(G, None, None, 1, None),
                task(H, Some(day(2026, 10, 29)), None, 1, None),
                task(I, past, None, 1, Some(at(2026, 10, 26, 15, 0))),
            ],
            lists: vec![
                personal(),
                TodoList {
                    id: 2,
                    name: "Work".into(),
                    color: ListColor::Coral,
                },
            ],
            next_id: 10,
        }
    }

    fn ids(v: &[DayEntry]) -> Vec<u64> {
        v.iter()
            .map(|e| match e.source {
                EntrySource::Task(id) => id,
            })
            .collect()
    }

    #[test]
    fn today_view_orders_overdue_timed_untimed_done() {
        let t = sample();
        let v = t.today_view(today());
        assert_eq!(ids(&v), vec![A, C, B, D, F, E]);
        assert_eq!(v[0].state, EntryState::Overdue(day(2026, 10, 26)));
        assert_eq!(v[1].state, EntryState::Open);
        assert_eq!(v[1].color, ListColor::Coral);
        assert_eq!(v[1].time, Some(540));
        assert_eq!(v[1].title, "t3");
        assert_eq!(v[4].state, EntryState::Done);
        assert_eq!(v[5].state, EntryState::Done);
    }

    #[test]
    fn counter_counts_done_today_over_today_and_overdue() {
        assert_eq!(sample().counter(today()), (2, 6));
    }

    #[test]
    fn past_day_shows_its_history_and_what_is_still_open() {
        let t = sample();
        let v = t.day_view(day(2026, 10, 26), today());
        assert_eq!(ids(&v), vec![A, I]);
        assert_eq!(v[0].state, EntryState::Overdue(day(2026, 10, 26)));
        assert_eq!(v[1].state, EntryState::Done);
        assert!(t.day_view(day(2026, 10, 27), today()).is_empty());
    }

    #[test]
    fn future_day_shows_only_its_open_tasks() {
        let t = sample();
        assert_eq!(ids(&t.day_view(day(2026, 10, 29), today())), vec![H]);
        assert_eq!(ids(&t.day_view(today(), today())), ids(&t.today_view(today())));
    }

    #[test]
    fn no_date_lists_open_undated() {
        let mut t = sample();
        assert_eq!(ids(&t.no_date_view()), vec![G]);
        t.check(G, at(2026, 10, 28, 12, 0));
        assert!(t.no_date_view().is_empty());
        assert_eq!(ids(&t.today_view(today()))[4], G);
    }

    #[test]
    fn todays_task_is_overdue_after_midnight() {
        let t = sample();
        let tomorrow = day(2026, 10, 29);
        let v = t.today_view(tomorrow);
        assert_eq!(ids(&v), vec![A, C, B, D, H]);
        for e in &v[1..4] {
            assert_eq!(e.state, EntryState::Overdue(today()));
        }
        assert_eq!(t.counter(tomorrow), (0, 5));
    }

    #[test]
    fn marks_use_the_first_open_task_and_dim_for_done() {
        let m = sample().marks(day(2026, 10, 26), 4, day(2026, 10, 28));
        assert_eq!(
            m,
            vec![
                DayMark {
                    dot: Some(ListColor::Violet),
                    ghost: None,
                    did: true
                },
                DayMark {
                    dot: None,
                    ghost: None,
                    did: false
                },
                DayMark {
                    dot: Some(ListColor::Coral),
                    ghost: None,
                    did: true
                },
                DayMark {
                    dot: Some(ListColor::Violet),
                    ghost: None,
                    did: false
                },
            ]
        );
    }

    #[test]
    fn fmt_due_cases() {
        assert_eq!(fmt_due(day(2026, 10, 27), today()), "ayer");
        assert_eq!(fmt_due(day(2026, 10, 26), today()), "lun 26");
        assert_eq!(fmt_due(day(2026, 10, 12), today()), "12 oct");
        assert_eq!(fmt_due(day(2025, 10, 12), today()), "12 oct 2025");
    }

    #[test]
    fn fmt_day_and_heading() {
        assert_eq!(fmt_day(today(), today()), "Hoy");
        assert_eq!(fmt_day(day(2026, 10, 29), today()), "Mañana");
        assert_eq!(fmt_day(day(2026, 10, 27), today()), "Ayer");
        assert_eq!(fmt_day(day(2026, 10, 30), today()), "vie 30 oct");
        assert_eq!(fmt_day(day(2027, 1, 4), today()), "lun 4 ene 2027");
        assert_eq!(fmt_heading(today()), "Miércoles 28");
        assert_eq!(fmt_month(2026, 10), "Octubre de 2026");
        assert_eq!(weekday_name(today()), "miércoles");
        assert_eq!(weekday_name(day(2026, 10, 31)), "sábado");
        assert_eq!(capitalized("miércoles"), "Miércoles");
    }

    #[test]
    fn abbreviations_never_split_a_letter() {
        for d in 0..7 {
            let date = day(2026, 10, 25 + d);
            let (full, short) = (weekday_name(date), weekday_short(date));
            assert!(full.starts_with(short), "{full} / {short}");
        }
        for m in 1..=12 {
            assert!(MONTHS[(m - 1) as usize].starts_with(month_short(m)), "{m}");
        }
        assert_eq!(weekday_short(day(2026, 10, 28)), "mié");
        assert_eq!(month_short(9), "sept");
    }

    #[test]
    fn fmt_time_pads() {
        assert_eq!(fmt_time(545), "09:05");
        assert_eq!(fmt_time(0), "00:00");
        assert_eq!(fmt_time(23 * 60 + 45), "23:45");
    }

    #[test]
    fn step_time_moves_in_quarters_and_clamps() {
        assert_eq!(step_time(None, 1, 540), 540);
        assert_eq!(step_time(None, -1, 540), 540);
        assert_eq!(step_time(Some(540), 1, 0), 555);
        assert_eq!(step_time(Some(545), 1, 0), 555);
        assert_eq!(step_time(Some(545), -1, 0), 540);
        assert_eq!(step_time(Some(540), -2, 0), 510);
        assert_eq!(step_time(Some(0), -1, 0), 0);
        assert_eq!(step_time(Some(1425), 1, 0), 1425);
    }

    #[test]
    fn default_time_is_the_next_quarter_today_else_nine() {
        let now = at(2026, 10, 28, 10, 7);
        assert_eq!(default_time(&now, Some(today())), 615);
        assert_eq!(default_time(&now, Some(day(2026, 10, 29))), 540);
        assert_eq!(default_time(&now, None), 540);
        assert_eq!(default_time(&at(2026, 10, 28, 23, 50), Some(today())), 1425);
    }
    // ------------------------------------------------------------ lặp lại

    fn repeating(t: &mut Todo, date: Option<Date>, repeat: Repeat) -> u64 {
        let id = t.add("r", date, at(2026, 10, 20, 8, 0)).unwrap();
        assert!(t.set_repeat(id, repeat, day(2026, 10, 28)));
        id
    }

    #[test]
    fn checking_a_daily_task_moves_it_and_counts_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        assert!(t.check(id, at(2026, 10, 28, 10, 0)));
        let task = t.task(id).unwrap();
        assert_eq!(task.completions, vec![day(2026, 10, 28)]);
        assert_eq!(task.date, Some(day(2026, 10, 29)));
        assert!(!task.done);
        assert_eq!(task.done_at, None);
    }

    #[test]
    fn an_overdue_repeat_jumps_from_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 25)), Repeat::Daily);
        t.check(id, at(2026, 10, 28, 10, 0));
        let task = t.task(id).unwrap();
        assert_eq!(task.date, Some(day(2026, 10, 29)));
        assert_eq!(task.completions, vec![day(2026, 10, 28)]);
    }

    #[test]
    fn checking_early_skips_to_the_following_occurrence() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 11, 6)));
    }

    #[test]
    fn checking_clears_the_snooze() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 40));
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(t.task(id).unwrap().snoozed_until, None);
    }

    #[test]
    fn unchecking_today_brings_it_back_to_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        let now = at(2026, 10, 28, 10, 0);
        t.check(id, now);
        assert!(t.uncheck(id, day(2026, 10, 28)));
        let task = t.task(id).unwrap();
        assert!(task.completions.is_empty());
        assert_eq!(task.date, Some(day(2026, 10, 28)));
        assert!(!t.uncheck(id, day(2026, 10, 27)));
    }

    #[test]
    fn unchecking_an_older_mark_only_fixes_the_history() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 26)), Repeat::Daily);
        t.check(id, at(2026, 10, 26, 10, 0));
        t.check(id, at(2026, 10, 27, 10, 0));
        assert!(t.uncheck(id, day(2026, 10, 26)));
        let task = t.task(id).unwrap();
        assert_eq!(task.completions, vec![day(2026, 10, 27)]);
        assert_eq!(task.date, Some(day(2026, 10, 28)));
    }

    #[test]
    fn unchecking_the_last_mark_of_a_past_day_makes_it_overdue_again() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 23)), Repeat::Weekly);
        t.check(id, at(2026, 10, 23, 18, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 30)));
        assert!(t.uncheck(id, day(2026, 10, 23)));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 23)));
    }

    #[test]
    fn undoing_an_early_weekly_check_restores_its_day() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 11, 6)));
        assert!(t.uncheck(id, day(2026, 10, 28)));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 30)));
        // Vẫn rơi vào thứ Sáu.
        assert_eq!(t.task(id).unwrap().rule().unwrap().next_after(day(2026, 10, 30)), day(2026, 11, 6));
    }

    #[test]
    fn undoing_a_double_check_steps_back_once_each() {
        let today = day(2026, 10, 28);
        let now = at(2026, 10, 28, 10, 0);
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(today), Repeat::Daily);
        t.check(id, now);
        t.check(id, now);
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 30)));
        assert!(t.uncheck(id, today));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 29)));
        // Hôm nay hiển thị một lần ở trạng thái hoàn thành, không hiện tác vụ lặp đang mở bên cạnh.
        assert_eq!(entry_ids(&t.today_view(today)), vec![(id, EntryState::Done)]);
        assert!(t.uncheck(id, today));
        assert_eq!(t.task(id).unwrap().date, Some(today));
    }

    #[test]
    fn a_done_task_given_a_repeat_can_be_reopened_and_projects_nothing() {
        let now = at(2026, 10, 28, 10, 0);
        let mut t = Todo::default();
        let id = t.add("a", Some(day(2026, 10, 28)), now).unwrap();
        t.check(id, now);
        assert!(t.set_repeat(id, Repeat::Daily, day(2026, 10, 28)));
        assert!(t.day_view(day(2026, 10, 30), day(2026, 10, 28)).is_empty());
        assert!(t.uncheck(id, day(2026, 10, 28)));
        assert!(!t.task(id).unwrap().done);
        assert_eq!(t.task(id).unwrap().done_at, None);
    }

    #[test]
    fn set_repeat_without_a_day_uses_today_and_weekdays_skip_weekends() {
        let mut t = Todo::default();
        let id = repeating(&mut t, None, Repeat::Daily);
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 28)));
        let sat = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Weekdays);
        assert_eq!(t.task(sat).unwrap().date, Some(day(2026, 11, 2)));
        let m = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        assert_eq!(t.task(m).unwrap().repeat_day, Some(31));
        assert!(t.set_repeat(m, Repeat::Never, day(2026, 10, 28)));
        assert_eq!(t.task(m).unwrap().repeat_day, None);
        assert!(!t.set_repeat(99, Repeat::Daily, day(2026, 10, 28)));
    }

    #[test]
    fn removing_the_day_of_a_repeat_stops_it() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        assert!(t.set_date(id, None));
        assert_eq!(t.task(id).unwrap().repeat, Repeat::Never);
        assert_eq!(t.task(id).unwrap().rule(), None);
    }

    #[test]
    fn moving_a_monthly_task_re_anchors_it() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        assert!(t.set_date(id, Some(day(2026, 11, 15))));
        assert_eq!(t.task(id).unwrap().repeat_day, Some(15));
        let r = t.task(id).unwrap().rule().unwrap();
        assert_eq!(r.next_after(day(2026, 11, 15)), day(2026, 12, 15));
    }

    #[test]
    fn editing_the_day_or_time_clears_the_snooze() {
        let now = at(2026, 10, 28, 9, 0);
        let mut t = Todo::default();
        let id = t.add("a", Some(day(2026, 10, 28)), now).unwrap();
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 40));
        t.set_time(id, Some(600));
        assert_eq!(t.task(id).unwrap().snoozed_until, None);
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 40));
        t.set_date(id, Some(day(2026, 10, 29)));
        assert_eq!(t.task(id).unwrap().snoozed_until, None);
    }

    // ------------------------------------------------------------ chế độ xem có lặp

    fn entry_ids(v: &[DayEntry]) -> Vec<(u64, EntryState)> {
        v.iter()
            .map(|e| match e.source {
                EntrySource::Task(id) => (id, e.state),
            })
            .collect()
    }

    #[test]
    fn a_repeat_done_today_shows_once_as_done_and_counts() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.check(id, at(2026, 10, 28, 10, 0));
        assert_eq!(entry_ids(&t.today_view(day(2026, 10, 28))), vec![(id, EntryState::Done)]);
        assert_eq!(t.counter(day(2026, 10, 28)), (1, 1));
        t.check(id, at(2026, 10, 28, 11, 0));
        assert_eq!(t.counter(day(2026, 10, 28)).0, 1);
        assert_eq!(entry_ids(&t.today_view(day(2026, 10, 28))), vec![(id, EntryState::Done)]);
    }

    #[test]
    fn future_days_show_projected_occurrences() {
        let mut t = Todo::default();
        let fri = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        let today = day(2026, 10, 28);
        assert_eq!(entry_ids(&t.day_view(day(2026, 11, 6), today)), vec![(fri, EntryState::Projected)]);
        assert_eq!(entry_ids(&t.day_view(day(2026, 10, 30), today)), vec![(fri, EntryState::Open)]);
        let rent = repeating(&mut t, Some(day(2026, 11, 1)), Repeat::Monthly);
        assert_eq!(entry_ids(&t.day_view(day(2026, 12, 1), today)), vec![(rent, EntryState::Projected)]);
        // Các tác vụ mở của ngày hôm đó đứng trước các tác vụ dự kiến.
        let real = t.add("dentist", Some(day(2026, 11, 6)), at(2026, 10, 28, 9, 0)).unwrap();
        assert_eq!(
            entry_ids(&t.day_view(day(2026, 11, 6), today)),
            vec![(real, EntryState::Open), (fri, EntryState::Projected)]
        );
    }

    #[test]
    fn projections_never_show_in_the_past_or_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 26)), Repeat::Daily);
        let today = day(2026, 10, 28);
        assert!(t.day_view(day(2026, 10, 27), today).is_empty());
        assert_eq!(entry_ids(&t.today_view(today)), vec![(id, EntryState::Overdue(day(2026, 10, 26)))]);
    }

    #[test]
    fn a_repeat_done_on_a_past_day_is_in_its_history() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.tasks[0].completions = vec![day(2026, 10, 26)];
        assert_eq!(
            entry_ids(&t.day_view(day(2026, 10, 26), day(2026, 10, 28))),
            vec![(id, EntryState::Done)]
        );
        assert!(t.marks(day(2026, 10, 26), 1, day(2026, 10, 28))[0].did);
    }

    #[test]
    fn marks_show_ghosts_after_the_real_date() {
        let mut t = Todo::default();
        let coral = t.add_list("Work", ListColor::Coral).unwrap();
        let fri = repeating(&mut t, Some(day(2026, 10, 30)), Repeat::Weekly);
        t.set_list(fri, coral);
        let m = t.marks(day(2026, 10, 26), 14, day(2026, 10, 28));
        assert_eq!(m[4].dot, Some(ListColor::Coral));
        assert_eq!(m[4].ghost, None);
        assert_eq!(m[11].dot, None);
        assert_eq!(m[11].ghost, Some(ListColor::Coral));
        assert_eq!((m[3].dot, m[3].ghost), (None, None));
    }

    #[test]
    fn an_overdue_repeat_has_no_ghosts_up_to_today() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 20)), Repeat::Daily);
        t.tasks[0].completions = vec![day(2026, 10, 27)];
        let m = t.marks(day(2026, 10, 26), 4, day(2026, 10, 28));
        let ghosts: Vec<bool> = m.iter().map(|m| m.ghost.is_some()).collect();
        assert_eq!(ghosts, vec![false, false, false, true]);
        // Chấm hoàn thành của ngày 27 vẫn hiển thị.
        assert!(m[1].did);
        assert!(t
            .day_view(day(2026, 10, 27), day(2026, 10, 28))
            .iter()
            .all(|e| e.state == EntryState::Done));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 20)));
    }

    #[test]
    fn agenda_skips_empty_days() {
        let now = at(2026, 10, 28, 9, 0);
        let today = day(2026, 10, 28);
        let mut t = Todo::default();
        t.add("today", Some(today), now).unwrap();
        t.add("sat", Some(day(2026, 10, 31)), now).unwrap();
        let a = t.agenda(today, 7);
        let days: Vec<(Date, usize)> = a.iter().map(|(d, e)| (*d, e.len())).collect();
        assert_eq!(days, vec![(today, 1), (day(2026, 10, 31), 1)]);
        repeating(&mut t, Some(today), Repeat::Daily);
        assert_eq!(t.agenda(today, 7).len(), 7);
    }

    // ------------------------------------------------------------ thông báo

    fn timed(t: &mut Todo, date: Date, time: u16) -> u64 {
        let id = t.add("call", Some(date), at(2026, 10, 27, 8, 0)).unwrap();
        t.set_time(id, Some(time));
        id
    }

    #[test]
    fn a_time_alerts_once_when_it_arrives() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        assert!(t.due_alerts(&at(2026, 10, 28, 9, 29)).is_empty());
        let due = t.due_alerts(&at(2026, 10, 28, 9, 30));
        assert_eq!(due, vec![(id, at(2026, 10, 28, 9, 30))]);
        assert!(t.mark_alerted(id, due[0].1));
        assert!(t.due_alerts(&at(2026, 10, 28, 9, 31)).is_empty());
        assert!(!t.mark_alerted(99, due[0].1));
    }

    #[test]
    fn an_alerted_moment_never_repeats() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        t.mark_alerted(id, at(2026, 10, 28, 9, 30));
        let back: Todo = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert!(back.due_alerts(&at(2026, 10, 28, 10, 0)).is_empty());
    }

    #[test]
    fn yesterdays_time_does_not_alert() {
        let mut t = Todo::default();
        timed(&mut t, day(2026, 10, 27), 9 * 60 + 30);
        assert!(t.due_alerts(&at(2026, 10, 28, 8, 0)).is_empty());
        assert!(t.due_alerts(&at(2026, 10, 28, 10, 0)).is_empty());
    }

    #[test]
    fn snooze_moves_the_alert_ten_minutes() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        t.mark_alerted(id, at(2026, 10, 28, 9, 30));
        let mut now = at(2026, 10, 28, 9, 31);
        now.second = 45;
        assert!(t.snooze(id, &now));
        assert_eq!(t.task(id).unwrap().snoozed_until, Some(at(2026, 10, 28, 9, 41)));
        assert!(t.due_alerts(&at(2026, 10, 28, 9, 40)).is_empty());
        assert_eq!(t.due_alerts(&at(2026, 10, 28, 9, 41)), vec![(id, at(2026, 10, 28, 9, 41))]);
    }

    #[test]
    fn snooze_across_midnight_alerts_the_next_day() {
        let mut t = Todo::default();
        let id = timed(&mut t, day(2026, 10, 28), 23 * 60 + 50);
        t.mark_alerted(id, at(2026, 10, 28, 23, 50));
        t.snooze(id, &at(2026, 10, 28, 23, 55));
        assert_eq!(t.due_alerts(&at(2026, 10, 29, 0, 5)), vec![(id, at(2026, 10, 29, 0, 5))]);
    }

    #[test]
    fn setting_a_past_time_does_not_alert() {
        let mut t = Todo::default();
        let id = t.add("a", Some(day(2026, 10, 28)), at(2026, 10, 28, 8, 0)).unwrap();
        let now = at(2026, 10, 28, 10, 0);
        t.set_time(id, Some(9 * 60));
        t.settle_alert(id, &now);
        assert!(t.due_alerts(&now).is_empty());
        t.set_time(id, Some(11 * 60));
        t.settle_alert(id, &now);
        assert!(t.due_alerts(&now).is_empty());
        assert_eq!(t.due_alerts(&at(2026, 10, 28, 11, 0)), vec![(id, at(2026, 10, 28, 11, 0))]);
    }

    #[test]
    fn done_tasks_and_no_time_never_alert() {
        let now = at(2026, 10, 28, 12, 0);
        let mut t = Todo::default();
        t.add("no time", Some(day(2026, 10, 28)), now).unwrap();
        let id = timed(&mut t, day(2026, 10, 28), 9 * 60);
        t.check(id, now);
        assert!(t.due_alerts(&now).is_empty());
    }

    #[test]
    fn alerts_come_in_the_order_they_were_due() {
        let mut t = Todo::default();
        let late = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let early = timed(&mut t, day(2026, 10, 28), 9 * 60);
        let ids: Vec<u64> = t.due_alerts(&at(2026, 10, 28, 10, 0)).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, vec![early, late]);
    }

    #[test]
    fn a_waiting_alert_lapses_when_its_task_changes() {
        let due = at(2026, 10, 28, 9, 30);
        let later = at(2026, 10, 28, 9, 40);
        let mut t = Todo::default();
        let daily = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        t.set_repeat(daily, Repeat::Daily, day(2026, 10, 28));
        let once = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let moved = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let gone = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        let kept = timed(&mut t, day(2026, 10, 28), 9 * 60 + 30);
        for (id, m) in t.due_alerts(&due) {
            t.mark_alerted(id, m);
        }
        assert!([daily, once, moved, gone, kept].iter().all(|id| t.alert_pending(*id)));
        // Được đánh dấu từ danh sách trong lúc chờ: tác vụ lặp không giữ trạng thái
        // "đã xong", nhưng thông báo của nó không còn hiệu lực.
        t.check(daily, later);
        t.check(once, later);
        t.set_time(moved, Some(11 * 60));
        t.delete(gone);
        assert!(!t.alert_pending(daily));
        assert!(!t.alert_pending(once));
        assert!(!t.alert_pending(moved));
        assert!(!t.alert_pending(gone));
        assert!(t.alert_pending(kept));
        // Sin avisar nunca, no hay aviso que esperar.
        let fresh = timed(&mut t, day(2026, 10, 28), 12 * 60);
        assert!(!t.alert_pending(fresh));
    }

    // ------------------------------------------------------------ dọn dẹp (D77)

    #[test]
    fn a_monthly_without_its_day_takes_it_from_its_date() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        t.tasks[0].repeat_day = None; // như data.json v3 hoặc sửa thủ công
        t.sanitize();
        assert_eq!(t.task(id).unwrap().repeat_day, Some(31));
        t.check(id, at(2026, 10, 31, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 11, 30)));
        t.check(id, at(2026, 11, 30, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 31)));
    }

    #[test]
    fn choosing_the_same_repeat_or_day_changes_nothing() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 31)), Repeat::Monthly);
        t.check(id, at(2026, 10, 31, 9, 0)); // chuyển sang ngày 30 tháng 11
        t.tasks[0].snoozed_until = Some(at(2026, 11, 30, 9, 10));
        assert!(t.set_repeat(id, Repeat::Monthly, day(2026, 11, 2)));
        assert!(t.set_date(id, Some(day(2026, 11, 30))));
        let task = t.task(id).unwrap();
        assert_eq!(task.repeat_day, Some(31));
        assert_eq!(task.snoozed_until, Some(at(2026, 11, 30, 9, 10)));
        t.check(id, at(2026, 11, 30, 9, 0));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 12, 31)));
    }

    #[test]
    fn reopening_clears_the_snooze() {
        let mut t = Todo::default();
        let once = timed(&mut t, day(2026, 10, 28), 15 * 60);
        t.tasks[0].snoozed_until = Some(at(2026, 10, 28, 9, 10));
        t.check(once, at(2026, 10, 28, 10, 0));
        assert!(t.uncheck(once, day(2026, 10, 28)));
        assert_eq!(t.task(once).unwrap().snoozed_until, None);
        let now = at(2026, 10, 28, 16, 0);
        t.settle_alert(once, &now);
        assert!(t.due_alerts(&now).is_empty());
        // Tác vụ lặp bị hoãn cũng tương tự.
        let daily = repeating(&mut t, Some(day(2026, 10, 28)), Repeat::Daily);
        t.check(daily, at(2026, 10, 28, 10, 0));
        t.tasks.iter_mut().find(|x| x.id == daily).unwrap().snoozed_until = Some(at(2026, 10, 29, 9, 10));
        assert!(t.uncheck(daily, day(2026, 10, 28)));
        assert_eq!(t.task(daily).unwrap().snoozed_until, None);
    }

    #[test]
    fn correcting_old_history_keeps_todays_snooze() {
        let mut t = Todo::default();
        let id = repeating(&mut t, Some(day(2026, 10, 26)), Repeat::Daily);
        t.check(id, at(2026, 10, 26, 10, 0));
        t.check(id, at(2026, 10, 27, 10, 0));
        let snoozed = Some(at(2026, 10, 28, 9, 10));
        t.tasks[0].snoozed_until = snoozed;
        // Bỏ đánh dấu ngày 26 chỉ sửa lịch sử: thông báo
        // hoãn của hôm nay vẫn còn hiệu lực.
        assert!(t.uncheck(id, day(2026, 10, 26)));
        assert_eq!(t.task(id).unwrap().date, Some(day(2026, 10, 28)));
        assert_eq!(t.task(id).unwrap().snoozed_until, snoozed);
    }

    #[test]
    fn a_bad_completion_or_date_time_only_loses_itself() {
        let json = r#"{"tasks":[
            {"id":1,"title":"a","date":"2026-10-28","repeat":"daily",
             "completions":["2026-10-26","2026-13-40",7,"2026-10-27"],
             "done_at":{"year":2026,"month":13,"day":1,"hour":0,"minute":0,"second":0},
             "snoozed_until":{"year":2026,"month":10,"day":28,"hour":25,"minute":0,"second":0},
             "alerted":{"year":2026,"month":2,"day":30,"hour":9,"minute":0,"second":0}},
            {"id":2,"title":"b","completions":"2026-10-26"}],
            "lists":[],"next_id":3}"#;
        let mut t: Todo = serde_json::from_str(json).unwrap();
        t.sanitize();
        let a = t.task(1).unwrap();
        assert_eq!(a.completions, vec![day(2026, 10, 26), day(2026, 10, 27)]);
        assert_eq!((a.done_at, a.snoozed_until, a.alerted), (None, None, None));
        assert_eq!(a.repeat, Repeat::Daily);
        let b = t.task(2).unwrap();
        assert!(b.completions.is_empty());
        assert_eq!(b.title, "b");
    }

    #[test]
    fn local_date_time_validity() {
        assert!(at(2028, 2, 29, 23, 59).is_valid());
        assert!(!at(2026, 2, 29, 9, 0).is_valid());
        assert!(!at(2026, 0, 1, 9, 0).is_valid());
        assert!(!at(2026, 10, 28, 24, 0).is_valid());
        assert!(!at(2026, 10, 28, 9, 60).is_valid());
        assert!(!LocalDateTime {
            second: 60,
            ..at(2026, 10, 28, 9, 0)
        }
        .is_valid());
    }

    #[test]
    fn dates_read_naturally_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::En);
        let t = today();
        assert_eq!(fmt_heading(t), "Wednesday 28");
        assert_eq!(fmt_month(2026, 10), "October 2026");
        assert_eq!(weekday_name(t), "Wednesday");
        assert_eq!(fmt_due(day(2026, 10, 27), t), "yesterday");
        assert_eq!(fmt_due(day(2026, 10, 26), t), "Mon 26");
        assert_eq!(fmt_due(day(2026, 9, 12), t), "Sep 12");
        assert_eq!(fmt_due(day(2025, 10, 12), t), "Oct 12, 2025");
        assert_eq!(fmt_day(t, t), "Today");
        assert_eq!(fmt_day(day(2026, 10, 29), t), "Tomorrow");
        assert_eq!(fmt_day(day(2026, 10, 27), t), "Yesterday");
        assert_eq!(fmt_day(day(2026, 10, 30), t), "Fri, Oct 30");
        assert_eq!(fmt_day(day(2027, 1, 1), t), "Fri, Jan 1, 2027");
        assert_eq!(Repeat::Weekdays.label(), "Weekdays");
    }

    #[test]
    fn dates_read_naturally_in_vietnamese() {
        let _vi = crate::i18n::scoped(crate::i18n::Lang::Vi);
        let t = today();
        assert_eq!(fmt_heading(t), "Thứ Tư 28");
        assert_eq!(fmt_month(2026, 10), "Tháng 10, 2026");
        assert_eq!(weekday_name(t), "Thứ Tư");
        assert_eq!(fmt_due(day(2026, 10, 27), t), "hôm qua");
        assert_eq!(fmt_due(day(2026, 10, 26), t), "T2 26");
        assert_eq!(fmt_due(day(2026, 9, 12), t), "12 Th9");
        assert_eq!(fmt_due(day(2025, 10, 12), t), "12 Th10 2025");
        assert_eq!(fmt_day(t, t), "Hôm nay");
        assert_eq!(fmt_day(day(2026, 10, 29), t), "Ngày mai");
        assert_eq!(fmt_day(day(2026, 10, 27), t), "Hôm qua");
        assert_eq!(fmt_day(day(2026, 10, 30), t), "T6, 30 Th10");
        assert_eq!(fmt_day(day(2027, 1, 1), t), "T6, 1 Th1 2027");
        assert_eq!(Repeat::Weekdays.label(), "Ngày làm việc");
    }
}
