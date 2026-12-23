//! Hàng đợi thông báo khi notch đóng (spec của trình lập lịch, 6.4; D75):
//! mỗi lần chỉ hiện một thông báo, ưu tiên các tác vụ theo thứ tự đến hạn,
//! sau đó mới đến lời nhắc uống nước (`water::ReminderQueue`, D53).

use crate::water::ReminderQueue;
use std::collections::VecDeque;

/// Thông báo tiếp theo mà notch cần hiển thị và có phát âm thanh hay không.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Task { id: u64, sound: bool },
    Water { sound: bool },
}

/// Các thông báo tác vụ đang chờ (notch đang mở hoặc có thông báo khác đang hiện).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskAlerts {
    queue: VecDeque<(u64, bool)>,
}

impl TaskAlerts {
    /// Thông báo của `id` đã đến hạn nhưng chưa thể hiện: đưa vào cuối hàng đợi
    /// (chỉ một lần).
    pub fn push(&mut self, id: u64, sound: bool) {
        if !self.queue.iter().any(|(q, _)| *q == id) {
            self.queue.push_back((id, sound));
        }
    }

    /// Thông báo của `id` đang hiển thị thì bị che do Pomodoro tự mở: đưa lại
    /// lên đầu hàng đợi và không phát âm thanh nữa.
    pub fn requeue_front(&mut self, id: u64) {
        self.remove(id);
        self.queue.push_front((id, false));
    }

    pub fn remove(&mut self, id: u64) {
        self.queue.retain(|(q, _)| *q != id);
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Thông báo tiếp theo, khi notch đã rảnh (đóng và không có thông báo nào
/// đang hiển thị): trước hết là các tác vụ còn mở, sau đó là nhắc uống nước
/// nếu vẫn cần (`water_wanted`, D53).
pub fn next_alert(
    tasks: &mut TaskAlerts,
    water: &mut ReminderQueue,
    still_open: impl Fn(u64) -> bool,
    water_wanted: bool,
) -> Option<Alert> {
    while let Some((id, sound)) = tasks.queue.pop_front() {
        if still_open(id) {
            return Some(Alert::Task { id, sound });
        }
    }
    water.on_collapse(water_wanted).map(|sound| Alert::Water { sound })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_come_before_water() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        assert_eq!(water.due(true), None);
        tasks.push(1, true);
        tasks.push(2, true);
        let mut next = || next_alert(&mut tasks, &mut water, |_| true, true);
        assert_eq!(next(), Some(Alert::Task { id: 1, sound: true }));
        assert_eq!(next(), Some(Alert::Task { id: 2, sound: true }));
        assert_eq!(next(), Some(Alert::Water { sound: true }));
        assert_eq!(next(), None);
    }

    #[test]
    fn water_that_is_no_longer_wanted_does_not_show() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        water.due(true);
        assert_eq!(next_alert(&mut tasks, &mut water, |_| true, false), None);
    }

    #[test]
    fn pop_skips_tasks_that_are_no_longer_open() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        tasks.push(1, true);
        tasks.push(2, true);
        assert_eq!(
            next_alert(&mut tasks, &mut water, |id| id != 1, true),
            Some(Alert::Task { id: 2, sound: true })
        );
        assert!(tasks.is_empty());
    }

    #[test]
    fn a_task_hidden_by_auto_open_returns_without_sound() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        tasks.push(4, true);
        tasks.push(3, true);
        tasks.requeue_front(3);
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, true),
            Some(Alert::Task { id: 3, sound: false })
        );
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, true),
            Some(Alert::Task { id: 4, sound: true })
        );
    }

    #[test]
    fn push_does_not_duplicate_and_remove_drops() {
        let mut tasks = TaskAlerts::default();
        tasks.push(1, true);
        tasks.push(1, true);
        tasks.push(2, true);
        tasks.remove(2);
        let mut water = ReminderQueue::default();
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, true),
            Some(Alert::Task { id: 1, sound: true })
        );
        assert!(tasks.is_empty());
    }
}
