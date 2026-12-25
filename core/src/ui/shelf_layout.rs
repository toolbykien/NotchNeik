//! Bố cục trang Shelf (460×156, spec Shelf 6.1, D82): hàng trên cùng và
//! dải thẻ cuộn ngang. Kích thước tính bằng dp tương đối theo góc trên trái
//! của phần thân.

use crate::geom::{Point, Rect};
use std::ops::Range;

/// Bộ đếm (đã xong hoặc tên thẻ dưới con trỏ) và các nút.
pub const TOP_ROW: Rect = Rect::new(27.0, 38.0, 406.0, 22.0);
/// Vùng đặt các thẻ.
pub const STRIP: Rect = Rect::new(27.0, 68.0, 406.0, 74.0);
/// Chiều rộng mỗi thẻ (không khoảng cách riêng: ảnh thu nhỏ đã chừa lề).
pub const CARD_PITCH: f32 = 58.0;
/// Cạnh ảnh thu nhỏ hoặc biểu tượng.
pub const THUMB: f32 = 44.0;
/// Số thẻ vừa khung hình mà không cần cuộn.
pub const VISIBLE: usize = 7;
/// Cạnh nút ✕ xóa bỏ.
const CLOSE: f32 = 14.0;

/// Thẻ thứ `index` khi dải thẻ đã cuộn `scroll` dp.
pub fn card_rect(body: Rect, index: usize, scroll: f32) -> Rect {
    Rect::new(
        body.x + STRIP.x + index as f32 * CARD_PITCH - scroll,
        body.y + STRIP.y,
        CARD_PITCH,
        STRIP.h,
    )
}

/// Ảnh thu nhỏ: 40×40, căn giữa phía trên trong thẻ.
pub fn thumb_rect(card: Rect) -> Rect {
    Rect::new(card.center().x - THUMB / 2.0, card.y, THUMB, THUMB)
}

/// Nút ✕, căn giữa tại góc trên phải của ảnh thu nhỏ.
pub fn close_rect(card: Rect) -> Rect {
    let t = thumb_rect(card);
    Rect::from_center(Point::new(t.right(), t.y), CLOSE, CLOSE)
}

/// Độ cuộn tối đa của dải với `n` thẻ.
pub fn max_scroll(n: usize) -> f32 {
    (n as f32 * CARD_PITCH - STRIP.w).max(0.0)
}

/// Vị trí cuộn sau `wheel` nấc lăn chuột (âm — kéo về phía người dùng — là
/// tiến tới), nhảy từng thẻ một và không vượt biên.
pub fn scroll_by(scroll: f32, wheel: f32, n: usize) -> f32 {
    let target = ((scroll - wheel * CARD_PITCH) / CARD_PITCH).round() * CARD_PITCH;
    target.clamp(0.0, max_scroll(n))
}

/// Các thẻ đang hiển thị, kể cả chỉ lộ một phần.
pub fn visible_range(n: usize, scroll: f32) -> Range<usize> {
    let first = ((scroll / CARD_PITCH).floor().max(0.0) as usize).min(n);
    let last = (((scroll + STRIP.w) / CARD_PITCH).ceil().max(0.0) as usize).min(n);
    first..last
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: Rect = Rect::new(100.0, 0.0, 460.0, 156.0);

    #[test]
    fn seven_cards_fit_and_the_rest_scroll() {
        assert_eq!(max_scroll(7), 0.0);
        assert_eq!(max_scroll(9), 116.0);
        assert_eq!(scroll_by(0.0, -1.0, 9), 58.0);
        assert_eq!(scroll_by(100.0, -1.0, 9), 116.0);
        assert_eq!(scroll_by(0.0, 1.0, 9), 0.0);
        assert_eq!(scroll_by(58.0, 1.0, 9), 0.0);
        assert_eq!(scroll_by(0.0, -1.0, 7), 0.0);
    }

    #[test]
    fn visible_range_includes_cut_cards() {
        assert_eq!(visible_range(9, 0.0), 0..7);
        assert_eq!(visible_range(9, 29.0), 0..8);
        assert_eq!(visible_range(9, 116.0), 2..9);
        assert_eq!(visible_range(3, 0.0), 0..3);
        assert_eq!(visible_range(0, 0.0), 0..0);
    }

    #[test]
    fn cards_follow_the_scroll() {
        let c0 = card_rect(BODY, 0, 0.0);
        assert_eq!((c0.x, c0.y, c0.w, c0.h), (127.0, 68.0, 58.0, 74.0));
        assert_eq!(card_rect(BODY, 2, 58.0).x, 127.0 + 58.0);
        let t = thumb_rect(c0);
        assert_eq!((t.w, t.h, t.y), (THUMB, THUMB, c0.y));
        assert_eq!(t.center().x, c0.center().x);
    }

    #[test]
    fn close_sits_on_the_thumb_corner() {
        let card = card_rect(BODY, 0, 0.0);
        let t = thumb_rect(card);
        let c = close_rect(card).center();
        assert_eq!((c.x, c.y), (t.right(), t.y));
        assert_eq!(close_rect(card).w, 14.0);
    }
}
