//! Bố cục cửa sổ cài đặt (spec cài đặt, 5.2; D107): danh sách các mục,
//! các thẻ cùng các hàng bên trong, cuộn bảng điều khiển, thứ tự điều hướng
//! focus bàn phím và vẽ sơ đồ các màn hình.

use crate::geom::Rect;

/// Cột bên trái, chiều cao hàng (có dòng phụ), bán kính bo thẻ và lề
/// bảng (dp), giống Cài đặt của Rusty Files (D145): mỗi cài đặt một thẻ,
/// cao 52 dp hoặc 66 dp nếu có giải thích.
pub const SIDEBAR_W: f32 = 240.0;
pub const ROW_H: f32 = 52.0;
pub const ROW_H2: f32 = 66.0;
pub const CARD_R: f32 = 12.0;
pub const PAD: f32 = 28.0;
/// Hàng đầu tiên của danh sách mục, chiều cao và khoảng cách giữa mỗi mục.
pub const SIDEBAR_TOP: f32 = 68.0;
pub const SIDEBAR_ITEM_H: f32 = 35.0;
pub const SIDEBAR_GAP: f32 = 3.0;
/// Khoảng cách giữa các thẻ trong cùng nhóm và giữa các nhóm, chiều cao một
/// dòng ghi chú bên dưới nhóm.
pub const ROW_GAP: f32 = 6.0;
pub const CARD_GAP: f32 = 22.0;
pub const NOTE_LINE_H: f32 = 16.0;

/// Các hàng trong danh sách mục.
pub fn sidebar_items(n: usize) -> Vec<Rect> {
    (0..n)
        .map(|i| {
            Rect::new(
                12.0,
                SIDEBAR_TOP + i as f32 * (SIDEBAR_ITEM_H + SIDEBAR_GAP),
                SIDEBAR_W - 24.0,
                SIDEBAR_ITEM_H,
            )
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Plain,
    TwoLine,
}

/// Một nhóm thẻ (mỗi hàng một thẻ) và số dòng ghi chú bên dưới.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardSpec {
    pub rows: Vec<RowKind>,
    pub footer_lines: u32,
}

/// Xếp các thẻ nối tiếp nhau theo chiều dọc trong bảng rộng `width` (bảng
/// bắt đầu tại x = 0), từ vị trí `top`: trả về khung của từng hàng, khung của
/// từng thẻ và tổng chiều cao nội dung.
pub fn lay_out(cards: &[CardSpec], width: f32, top: f32) -> (Vec<Vec<Rect>>, Vec<Rect>, f32) {
    let w = (width - 2.0 * PAD).max(0.0);
    let mut y = top;
    let mut rows = Vec::with_capacity(cards.len());
    let mut boxes = Vec::with_capacity(cards.len());
    for (i, card) in cards.iter().enumerate() {
        if i > 0 {
            y += CARD_GAP;
        }
        let start = y;
        let mut r = Vec::with_capacity(card.rows.len());
        for (j, kind) in card.rows.iter().enumerate() {
            if j > 0 {
                y += ROW_GAP;
            }
            let h = match kind {
                RowKind::Plain => ROW_H,
                RowKind::TwoLine => ROW_H2,
            };
            r.push(Rect::new(PAD, y, w, h));
            y += h;
        }
        boxes.push(Rect::new(PAD, start, w, y - start));
        rows.push(r);
        y += card.footer_lines as f32 * NOTE_LINE_H;
    }
    (rows, boxes, y + PAD)
}

/// Vị trí cuộn của bảng, không vượt quá giới hạn trên hoặc dưới.
pub fn clamp_scroll(scroll: f32, content_h: f32, view_h: f32) -> f32 {
    scroll.clamp(0.0, (content_h - view_h).max(0.0))
}

/// Điều khiển tiếp theo nhận focus bàn phím (Tab, hoặc Shift+Tab nếu `back`).
/// `None` là danh sách mục: vòng lặp đi qua nó để các phím mũi tên có thể
/// đổi mục lại.
pub fn next_focus(current: Option<usize>, count: usize, back: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match (current, back) {
        (None, false) => Some(0),
        (None, true) => Some(count - 1),
        (Some(i), false) => (i + 1 < count).then_some(i + 1),
        (Some(i), true) => i.checked_sub(1),
    }
}

/// Giá trị tiếp theo của bộ đếm (D107): tăng hoặc giảm đến bội số của `step`
/// gần nhất theo hướng đó (1 → 5 → 10, không phải 1 → 6 → 11), nằm trong
/// khoảng `min` và `max`.
pub fn step_value(value: u32, up: bool, range: (u32, u32, u32)) -> u32 {
    let (min, max, step) = range;
    let step = step.max(1);
    let next = if up {
        (value / step + 1) * step
    } else {
        value.saturating_sub(1) / step * step
    };
    next.clamp(min, max.max(min))
}

/// Khoảng giá trị của "From" và "Until" cho nhắc uống nước (D108): mỗi bên
/// dừng trước bên kia nên không bao giờ giao nhau hay bằng nhau.
pub fn water_hour_ranges(from: u8, to: u8) -> ((u32, u32), (u32, u32)) {
    let (from, to) = (from as u32, to as u32);
    ((0, to.saturating_sub(1)), ((from + 1).min(24), 24))
}

/// Các màn hình (hình chữ nhật theo pixel màn hình: trái, trên, phải, dưới)
/// được vẽ lọt trong `area`, giữ nguyên tỉ lệ hình dáng và vị trí tương đối.
pub fn fit_monitors(rects: &[(i32, i32, i32, i32)], area: Rect) -> Vec<Rect> {
    if rects.is_empty() {
        return Vec::new();
    }
    let left = rects.iter().map(|r| r.0).min().unwrap_or(0) as f32;
    let top = rects.iter().map(|r| r.1).min().unwrap_or(0) as f32;
    let right = rects.iter().map(|r| r.2).max().unwrap_or(0) as f32;
    let bottom = rects.iter().map(|r| r.3).max().unwrap_or(0) as f32;
    let (bw, bh) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let k = (area.w / bw).min(area.h / bh);
    // Căn giữa bên trong vùng.
    let ox = area.x + (area.w - bw * k) / 2.0;
    let oy = area.y + (area.h - bh * k) / 2.0;
    rects
        .iter()
        .map(|r| {
            Rect::new(
                ox + (r.0 as f32 - left) * k,
                oy + (r.1 as f32 - top) * k,
                (r.2 - r.0) as f32 * k,
                (r.3 - r.1) as f32 * k,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_items_are_evenly_spaced() {
        let r = sidebar_items(11);
        assert_eq!(r.len(), 11);
        assert_eq!(r[0].y, SIDEBAR_TOP);
        for w in r.windows(2) {
            assert!((w[1].y - (w[0].y + SIDEBAR_ITEM_H + SIDEBAR_GAP)).abs() < 1e-4);
        }
        assert!(r.iter().all(|x| x.right() <= SIDEBAR_W));
    }

    #[test]
    fn rows_never_overlap() {
        let cards = vec![
            CardSpec {
                rows: vec![RowKind::TwoLine, RowKind::Plain, RowKind::Plain, RowKind::Plain, RowKind::TwoLine],
                footer_lines: 1,
            },
            CardSpec {
                rows: vec![RowKind::Plain, RowKind::Plain],
                footer_lines: 0,
            },
            CardSpec {
                rows: vec![RowKind::Plain; 3],
                footer_lines: 2,
            },
        ];
        let width = 880.0 - SIDEBAR_W;
        let (rows, boxes, h) = lay_out(&cards, width, 70.0);
        assert_eq!(rows.len(), 3);
        assert_eq!(boxes.len(), 3);
        let all: Vec<Rect> = rows.iter().flatten().copied().collect();
        for w in all.windows(2) {
            assert!(w[1].y >= w[0].bottom() - 1e-4, "{w:?}");
        }
        assert!(all.iter().all(|r| r.x >= PAD && r.right() <= width - PAD + 1e-4));
        assert_eq!(rows[0][0].h, ROW_H2);
        assert_eq!(rows[0][1].h, ROW_H);
        for (b, r) in boxes.iter().zip(&rows) {
            assert!((b.y - r[0].y).abs() < 1e-4 && (b.bottom() - r.last().unwrap().bottom()).abs() < 1e-4);
        }
        assert!(h >= boxes[2].bottom() + 2.0 * NOTE_LINE_H);
    }

    #[test]
    fn each_row_is_its_own_card_with_a_gap() {
        let cards = vec![
            CardSpec {
                rows: vec![RowKind::Plain, RowKind::TwoLine],
                footer_lines: 0,
            },
            CardSpec {
                rows: vec![RowKind::Plain],
                footer_lines: 0,
            },
        ];
        let (rows, _, _) = lay_out(&cards, 640.0, 80.0);
        assert!((rows[0][1].y - (rows[0][0].bottom() + ROW_GAP)).abs() < 1e-4, "bên trong nhóm");
        assert!((rows[1][0].y - (rows[0][1].bottom() + CARD_GAP)).abs() < 1e-4, "giữa các nhóm");
    }

    #[test]
    fn scroll_stays_in_range() {
        assert_eq!(clamp_scroll(-5.0, 900.0, 520.0), 0.0);
        assert_eq!(clamp_scroll(1000.0, 900.0, 520.0), 380.0);
        assert_eq!(clamp_scroll(50.0, 300.0, 520.0), 0.0, "nếu vừa thì không cuộn");
    }

    #[test]
    fn focus_cycles_both_ways() {
        assert_eq!(next_focus(None, 4, false), Some(0));
        assert_eq!(next_focus(Some(3), 4, false), None, "sau mục cuối là danh sách mục");
        assert_eq!(next_focus(Some(0), 4, true), None);
        assert_eq!(next_focus(None, 4, true), Some(3));
        assert_eq!(next_focus(Some(1), 4, false), Some(2));
        assert_eq!(next_focus(Some(1), 0, false), None);
    }

    #[test]
    fn steps_land_on_the_grid() {
        assert_eq!(step_value(25, true, (1, 120, 5)), 30);
        assert_eq!(step_value(1, true, (1, 120, 5)), 5);
        assert_eq!(step_value(5, false, (1, 120, 5)), 1);
        assert_eq!(step_value(23, false, (1, 120, 5)), 20);
        assert_eq!(step_value(23, true, (1, 120, 5)), 25);
        assert_eq!(step_value(120, true, (1, 120, 5)), 120);
        assert_eq!(step_value(1, false, (1, 120, 5)), 1);
        assert_eq!(step_value(9, true, (0, 23, 1)), 10);
    }

    #[test]
    fn water_hours_never_cross() {
        let ((fmin, fmax), (tmin, tmax)) = water_hour_ranges(21, 22);
        assert_eq!((fmin, fmax), (0, 21), "From không chạm tới Until");
        assert_eq!((tmin, tmax), (22, 24), "Until đạt tới 24");
    }

    #[test]
    fn fit_monitors_keeps_shape_and_order() {
        let mons = [(0, 0, 1920, 1080), (1920, 0, 3840, 1080)];
        let area = Rect::new(10.0, 10.0, 400.0, 150.0);
        let r = fit_monitors(&mons, area);
        assert_eq!(r.len(), 2);
        assert!(r[0].x < r[1].x, "màn hình bên trái nằm ở bên trái");
        assert!((r[0].w / r[0].h - 16.0 / 9.0).abs() < 0.01, "không bị méo hình");
        assert!(r.iter().all(|m| m.x >= area.x - 1e-3
            && m.right() <= area.right() + 1e-3
            && m.y >= area.y - 1e-3
            && m.bottom() <= area.bottom() + 1e-3));
        assert!(fit_monitors(&[], area).is_empty());
    }
}
