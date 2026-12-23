//! Bố cục cột lời bài hát của chế độ Lời bài hát: những dòng nào hiển thị,
//! ở độ cao nào, với tỉ lệ và alpha bao nhiêu, giữ dòng hiện tại ở chính giữa
//! và cuộn liên tục sang dòng tiếp theo. Một dòng dài được ngắt thành nhiều
//! hàng thay vì cắt bằng dấu ba chấm: mỗi dòng mang theo chiều cao đã đo và
//! các dòng lân cận tự giãn ra vừa đúng phần nó chiếm.

/// Một dòng lời bài hát cần vẽ.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Chỉ mục của câu hát trong lời bài hát.
    pub index: usize,
    /// Tâm theo chiều dọc, tính từ cạnh trên của vùng hiển thị.
    pub y: f32,
    /// Chiều cao của câu hát (một hoặc nhiều hàng chữ).
    pub h: f32,
    /// 1 cho dòng hiện tại, nhỏ hơn cho các dòng khác.
    pub scale: f32,
    /// 1 cho dòng hiện tại, mờ đi cho các dòng khác.
    pub alpha: f32,
}

/// Tỉ lệ thu phóng và alpha của các dòng không phải dòng hiện tại.
pub const OTHER_SCALE: f32 = 0.93;
pub const OTHER_ALPHA: f32 = 0.30;

/// Các hàng hiển thị của một bài hát có chiều cao từng câu `heights` (mỗi phần
/// tử ứng với một câu), cách nhau `gap`, với `current` là câu hiện tại (None:
/// chưa đến câu nào, tất cả đều mờ) và `progress` (0..1) tiến độ trong câu
/// hiện tại hướng tới câu kế tiếp. Câu hiện tại nằm ở giữa vùng cao `viewport_h`;
/// tiến độ sẽ cuộn danh sách lên một cách mượt mà (smoothstep) cho đến khi đưa
/// câu kế tiếp vào giữa. Chỉ trả về những câu chạm vào vùng hiển thị, cộng thêm
/// lề một dòng ở mỗi đầu.
pub fn rows(heights: &[f32], current: Option<usize>, progress: f32, viewport_h: f32, gap: f32) -> Vec<Row> {
    let n = heights.len();
    if n == 0 {
        return Vec::new();
    }
    let centers = centers(heights, gap);
    let p = smoothstep(progress.clamp(0.0, 1.0));
    // Điểm nào trên danh sách nằm ở chính giữa: câu hiện tại, dịch đi `p` hướng
    // tới câu tiếp theo.
    let anchor = match current {
        Some(c) if c < n => {
            let next = centers.get(c + 1).copied().unwrap_or(centers[c]);
            centers[c] + (next - centers[c]) * p
        }
        _ => centers[0],
    };
    let mid = viewport_h / 2.0;
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    (0..n)
        .filter_map(|i| {
            let h = heights[i].max(0.0);
            let y = mid + centers[i] - anchor;
            let margin = h.max(1.0);
            if y + h / 2.0 < -margin || y - h / 2.0 > viewport_h + margin {
                return None;
            }
            let (scale, alpha) = match current {
                Some(c) if i == c => (mix(1.0, OTHER_SCALE, p), mix(1.0, OTHER_ALPHA, p)),
                Some(c) if i == c + 1 => (mix(OTHER_SCALE, 1.0, p), mix(OTHER_ALPHA, 1.0, p)),
                _ => (OTHER_SCALE, OTHER_ALPHA),
            };
            Some(Row {
                index: i,
                y,
                h,
                scale,
                alpha,
            })
        })
        .collect()
}

/// Tâm của từng câu tính từ cạnh trên của câu đầu tiên.
fn centers(heights: &[f32], gap: f32) -> Vec<f32> {
    offsets(heights, gap)
        .into_iter()
        .zip(heights)
        .map(|(top, h)| top + h.max(0.0) / 2.0)
        .collect()
}

/// Cạnh trên của từng câu khi xếp chồng (lời dạng văn bản thuần): câu đầu tại
/// 0 và mỗi câu sau đặt cách câu trước một khoảng `gap`.
pub fn offsets(heights: &[f32], gap: f32) -> Vec<f32> {
    let mut y = 0.0;
    heights
        .iter()
        .map(|h| {
            let top = y;
            y += h.max(0.0) + gap;
            top
        })
        .collect()
}

/// Tổng chiều cao của toàn bộ lời bài hát khi xếp chồng (không tính khoảng
/// trống sau câu cuối).
pub fn content_height(heights: &[f32], gap: f32) -> f32 {
    let sum: f32 = heights.iter().map(|h| h.max(0.0)).sum();
    sum + gap * heights.len().saturating_sub(1) as f32
}

/// Lời bài hát có hiển thị dạng đồng bộ hay không: chỉ khi lời có đồng bộ và
/// bài hát biết trước thời lượng. Khi không rõ thời lượng (radio, phát trực
/// tiếp), vị trí phát không khớp với lời nên hiển thị dưới dạng văn bản thuần.
pub fn synced_view(synced: bool, has_duration: bool) -> bool {
    synced && has_duration
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(r: &[Row], i: usize) -> &Row {
        r.iter().find(|x| x.index == i).unwrap()
    }

    /// Chiều cao của `n` câu mà mỗi câu chỉ có một hàng.
    fn even(n: usize) -> Vec<f32> {
        vec![24.0; n]
    }

    #[test]
    fn current_line_is_centred_and_full_size() {
        let r = rows(&even(10), Some(4), 0.0, 108.0, 0.0);
        let cur = row(&r, 4);
        assert!((cur.y - 54.0).abs() < 1e-3 && cur.scale == 1.0 && cur.alpha == 1.0);
        assert_eq!(cur.h, 24.0);
        let next = row(&r, 5);
        assert!((next.y - 78.0).abs() < 1e-3 && next.scale < 1.0 && next.alpha < 1.0);
        let prev = row(&r, 3);
        assert!((prev.y - 30.0).abs() < 1e-3);
    }

    #[test]
    fn progress_slides_the_list_up_smoothly() {
        let a = rows(&even(10), Some(4), 0.0, 108.0, 0.0);
        let b = rows(&even(10), Some(4), 0.5, 108.0, 0.0);
        let c = rows(&even(10), Some(4), 1.0, 108.0, 0.0);
        let (ya, yb, yc) = (row(&a, 5).y, row(&b, 5).y, row(&c, 5).y);
        assert!(yb < ya && yb > 54.0);
        // Khi hoàn tất bước chuyển, câu tiếp theo nằm vào chính giữa.
        assert!((yc - 54.0).abs() < 1e-3);
        // Và câu hiện tại thu nhỏ, mờ đi cùng lúc câu tiếp theo lớn lên, rõ dần.
        assert!(row(&b, 4).scale < 1.0 && row(&b, 5).scale > OTHER_SCALE);
        assert!(row(&b, 4).alpha < 1.0 && row(&b, 5).alpha > OTHER_ALPHA);
    }

    #[test]
    fn wrapped_lines_take_their_height_and_never_overlap() {
        // Câu 2 chiếm ba hàng: các câu lân cận tự giãn ra theo đúng chiều cao của nó.
        let h = [20.0, 20.0, 60.0, 20.0, 20.0];
        let r = rows(&h, Some(2), 0.0, 108.0, 6.0);
        let cur = row(&r, 2);
        assert!((cur.y - 54.0).abs() < 1e-3 && cur.h == 60.0);
        assert!((row(&r, 1).y - (54.0 - 30.0 - 6.0 - 10.0)).abs() < 1e-3);
        assert!((row(&r, 3).y - (54.0 + 30.0 + 6.0 + 10.0)).abs() < 1e-3);
        for w in r.windows(2) {
            assert!(w[0].y + w[0].h / 2.0 + 6.0 <= w[1].y - w[1].h / 2.0 + 1e-3);
        }
        // Ở giữa tiến độ chuyển sang câu kế tiếp, tâm nằm giữa hai câu.
        let half = rows(&h, Some(2), 0.5, 108.0, 6.0);
        assert!(row(&half, 3).y > 54.0 && row(&half, 3).y < 100.0);
        let done = rows(&h, Some(2), 1.0, 108.0, 6.0);
        assert!((row(&done, 3).y - 54.0).abs() < 1e-3);
    }

    #[test]
    fn plain_offsets_stack_the_lines() {
        assert_eq!(offsets(&[18.0, 36.0, 18.0], 4.0), vec![0.0, 22.0, 62.0]);
        assert_eq!(content_height(&[18.0, 36.0, 18.0], 4.0), 80.0);
        assert!(offsets(&[], 4.0).is_empty());
        assert_eq!(content_height(&[], 4.0), 0.0);
    }

    #[test]
    fn synced_lyrics_need_a_known_duration() {
        assert!(synced_view(true, true));
        assert!(!synced_view(true, false));
        assert!(!synced_view(false, true));
        assert!(!synced_view(false, false));
    }

    #[test]
    fn only_visible_rows_are_returned() {
        let r = rows(&even(100), Some(50), 0.0, 108.0, 0.0);
        assert!(r.len() <= 8, "{}", r.len());
        assert!(r.iter().all(|x| x.y > -24.0 && x.y < 132.0));
        // Khi không có câu hiện tại (trước câu đầu tiên), câu đầu nằm giữa và tất cả đều mờ.
        let none = rows(&even(5), None, 0.0, 108.0, 0.0);
        assert!(none.iter().all(|x| x.alpha < 1.0));
        assert!((row(&none, 0).y - 54.0).abs() < 1e-3);
        assert!(rows(&[], None, 0.0, 108.0, 0.0).is_empty());
    }
}
