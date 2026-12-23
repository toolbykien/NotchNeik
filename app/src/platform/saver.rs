//! Các thao tác lưu `data.json` và `settings.json`, chạy ngoài luồng UI (O15).
//!
//! UI tuần tự hóa và giao (đường dẫn, bytes); một luồng ngắn (`notchneik-save`)
//! ghi bằng `save_bytes_atomic` (tệp tạm, `fsync`, sao lưu và đổi tên) rồi kết
//! thúc ngay khi hàng đợi trống: lúc nhàn rỗi không có luồng nào. Với mỗi tệp
//! chỉ lưu trạng thái mới nhất được yêu cầu. Khi thoát, `flush` chờ ghi xong
//! toàn bộ trước khi dừng bất cứ thứ gì.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Hàng đợi đang chờ: theo từng tệp, nội dung cuối cùng được yêu cầu, theo thứ tự đến.
#[derive(Default)]
struct Queue {
    jobs: Vec<(PathBuf, Vec<u8>)>,
    /// Có một luồng đang ghi (hoặc chuẩn bị kiểm tra hàng đợi).
    busy: bool,
    /// Các tệp mà lần lưu gần nhất bị lỗi: UI không được coi là đã ghi xong.
    failed: HashSet<PathBuf>,
}

impl Queue {
    /// Đặt `bytes` cho `path`, thay thế phần chưa kịp ghi.
    fn put(&mut self, path: PathBuf, bytes: Vec<u8>) {
        match self.jobs.iter_mut().find(|(p, _)| *p == path) {
            Some(job) => job.1 = bytes,
            None => self.jobs.push((path, bytes)),
        }
    }

    fn take(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        (!self.jobs.is_empty()).then(|| self.jobs.remove(0))
    }
}

#[derive(Default)]
pub struct Saver {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl Saver {
    /// Lưu `bytes` vào `path` ở nền.
    pub fn save(&self, path: PathBuf, bytes: Vec<u8>) {
        let (lock, _) = &*self.shared;
        let Ok(mut q) = lock.lock() else { return };
        q.failed.remove(&path);
        q.put(path, bytes);
        if q.busy {
            return;
        }
        q.busy = true;
        drop(q);
        let shared = Arc::clone(&self.shared);
        let spawned = std::thread::Builder::new()
            .name("notchneik-save".into())
            .spawn(move || run(&shared));
        if let Err(e) = spawned {
            // Không tạo được luồng thì ghi trực tiếp tại đây: mất dữ liệu lưu còn tệ hơn.
            pwarn!("save thread failed to start ({e}); saving on the UI thread");
            run(&self.shared);
        }
    }

    /// Lần lưu gần nhất của `path` có thất bại không (để thử lại).
    pub fn failed(&self, path: &PathBuf) -> bool {
        self.shared.0.lock().is_ok_and(|q| q.failed.contains(path))
    }

    /// Chờ mọi yêu cầu được ghi xuống đĩa, tối đa `limit`.
    pub fn flush(&self, limit: Duration) {
        let (lock, cv) = &*self.shared;
        let end = Instant::now() + limit;
        let Ok(mut q) = lock.lock() else { return };
        while q.busy {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                pwarn!("save: still writing after {} ms; leaving", limit.as_millis());
                return;
            }
            match cv.wait_timeout(q, left) {
                Ok((g, _)) => q = g,
                Err(_) => return,
            }
        }
    }
}

/// Luồng nền: ghi cho tới khi cạn hàng đợi rồi thoát.
fn run(shared: &(Mutex<Queue>, Condvar)) {
    let (lock, cv) = shared;
    loop {
        let job = match lock.lock() {
            Ok(mut q) => match q.take() {
                Some(j) => j,
                None => {
                    q.busy = false;
                    cv.notify_all();
                    return;
                }
            },
            Err(_) => return,
        };
        let (path, bytes) = job;
        if let Err(e) = notchneik_core::store::save_bytes_atomic(&path, &bytes) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            pwarn!("saving {name} failed: {e}");
            if let Ok(mut q) = lock.lock() {
                q.failed.insert(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_the_last_state_of_each_file_is_kept() {
        let mut q = Queue::default();
        q.put("a".into(), b"1".to_vec());
        q.put("b".into(), b"x".to_vec());
        q.put("a".into(), b"2".to_vec());
        assert_eq!(q.take(), Some(("a".into(), b"2".to_vec())));
        assert_eq!(q.take(), Some(("b".into(), b"x".to_vec())));
        assert_eq!(q.take(), None);
    }

    #[test]
    fn saves_land_on_disk_and_the_thread_goes_away() {
        let dir = std::env::temp_dir().join(format!("notchneik-saver-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("data.json");
        let saver = Saver::default();
        for i in 0..20 {
            saver.save(path.clone(), format!("{{\"n\":{i}}}").into_bytes());
        }
        saver.flush(Duration::from_secs(5));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"n\":19}");
        assert!(!saver.shared.0.lock().unwrap().busy, "không còn việc thì không giữ luồng");
        assert!(!saver.failed(&path));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_save_is_reported() {
        // Tạo thư mục tại vị trí tệp để không thể ghi được.
        let dir = std::env::temp_dir().join(format!("notchneik-saver-fail-{}", std::process::id()));
        let path = dir.join("data.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(path.join("x")).unwrap();
        let saver = Saver::default();
        saver.save(path.clone(), b"{}".to_vec());
        saver.flush(Duration::from_secs(5));
        assert!(saver.failed(&path));
        let _ = fs::remove_dir_all(&dir);
    }
}
