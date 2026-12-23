//! Giá trị được tính toán và lưu kèm khóa quyết định nó (O25): lịch của trình
//! lập lịch và bộ đếm To-do duyệt toàn bộ tác vụ, và trong một khung hình hoạt
//! ảnh thì không có tác vụ nào thay đổi.

/// Giá trị gần nhất cùng khóa của nó. Cùng khóa sẽ không tính lại.
#[derive(Clone, Debug, PartialEq)]
pub struct Memo<K, V> {
    last: Option<(K, V)>,
}

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<K: PartialEq, V> Memo<K, V> {
    /// Giá trị cho `key`: dùng giá trị đã lưu nếu khóa giống nhau, nếu không gọi `make()`.
    pub fn get(&mut self, key: K, make: impl FnOnce() -> V) -> &V {
        if !self.last.as_ref().is_some_and(|(k, _)| *k == key) {
            self.last = Some((key, make()));
        }
        &self.last.as_ref().expect("vừa mới gán xong").1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_key_recomputes() {
        let mut m = Memo::default();
        let mut calls = 0;
        assert_eq!(
            *m.get(1, || {
                calls += 1;
                "a"
            }),
            "a"
        );
        assert_eq!(
            *m.get(1, || {
                calls += 1;
                "b"
            }),
            "a"
        );
        assert_eq!(
            *m.get(2, || {
                calls += 1;
                "c"
            }),
            "c"
        );
        assert_eq!(calls, 2);
    }
}
