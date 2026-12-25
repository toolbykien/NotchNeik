//! Kiểm thử đơn vị cho hệ thống đồ họa.

use super::*;

#[test]
fn a_shape_is_made_once_while_it_stays_the_same() {
    let mut c = ShapeCache::default();
    let mut made = 0u32;
    let a = [Seg::MoveTo(0.0, 0.0), Seg::LineTo(1.0, 1.0)];
    let b = [Seg::MoveTo(0.0, 0.0), Seg::LineTo(2.0, 1.0)];
    let mut get = |c: &mut ShapeCache<u32>, segs: &[Seg], fill: bool| {
        c.get_or(segs, fill, || {
            made += 1;
            Ok(made)
        })
        .unwrap()
    };
    assert_eq!(get(&mut c, &a, true), 1);
    assert_eq!(get(&mut c, &a, true), 1);
    assert_eq!(get(&mut c, &a, false), 2, "otro relleno, otra forma");
    assert_eq!(get(&mut c, &b, true), 3);
    for i in 0..ShapeCache::<u32>::MAX {
        get(&mut c, &[Seg::MoveTo(i as f32, 9.0)], true);
    }
    assert_eq!(get(&mut c, &a, true), 4 + ShapeCache::<u32>::MAX as u32, "la más vieja salió");
}

fn pt(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

#[test]
fn dib_capacity_rounds_to_64() {
    assert_eq!(dib_capacity(600, 170), (640, 192));
    assert_eq!(dib_capacity(1000, 520), (1024, 576));
    assert_eq!(dib_capacity(512, 128), (512, 128));
}

#[test]
fn mask_bounds_cover_each_shape() {
    let body = Rect::new(100.0, 0.0, 84.0, 30.0);
    let notch = HitMask {
        rect: None,
        notch: Some((body, 14.0, 9.0)),
    };
    assert_eq!(
        notch.bounds(),
        Some(Rect::new(91.0, 0.0, 102.0, 30.0)),
        "the body and both shoulders"
    );
    let open = Rect::new(80.0, 0.0, 660.0, 245.0);
    assert_eq!(
        HitMask {
            rect: Some(open),
            notch: None
        }
        .bounds(),
        Some(open)
    );
    assert_eq!(HitMask { rect: None, notch: None }.bounds(), None);
}

#[test]
fn hit_mask_contains_only_the_shape() {
    let m = HitMask {
        rect: Some(Rect::new(0.0, 0.0, 4.0, 2.0)),
        notch: None,
    };
    assert!(m.contains(pt(1.5, 0.5)));
    assert!(!m.contains(pt(4.5, 1.5)));
    assert!(!HitMask { rect: None, notch: None }.contains(pt(1.0, 1.0)));
}

#[test]
fn notch_contains_body_and_shoulders() {
    let body = Rect::new(100.0, 0.0, 84.0, 30.0);
    let m = HitMask {
        rect: None,
        notch: Some((body, 14.0, 9.0)),
    };
    assert!(
        m.contains(pt(142.0, 0.0)) && m.contains(pt(142.0, 29.5)),
        "the body from the top edge down"
    );
    assert!(m.contains(pt(100.5, 0.5)), "the body's flat top corner");
    assert!(!m.contains(pt(100.5, 29.5)), "the bottom corners are round");
    assert!(
        m.contains(pt(99.0, 0.5)) && m.contains(pt(185.0, 0.5)),
        "a shoulder next to the body at the edge"
    );
    assert!(!m.contains(pt(99.0, 8.5)), "the shoulder thins out down the side");
    assert!(!m.contains(pt(91.5, 0.2)), "and out along the edge");
    assert!(!m.contains(pt(90.0, 0.0)) && !m.contains(pt(194.5, 0.0)), "past the shoulders");
    assert!(!m.contains(pt(142.0, 30.0)), "below");
    // Phần thân thấp hơn vai (dải tối giản): hai vai thu nhỏ theo chiều cao.
    let strip = Rect::new(100.0, 0.0, 150.0, 5.0);
    let h = HitMask {
        rect: None,
        notch: Some((strip, 2.5, 9.0)),
    };
    assert!(h.contains(pt(99.0, 0.5)) && !h.contains(pt(99.0, 5.5)));
}

#[test]
fn floating_pill_contains_only_rounded_body_below_gap() {
    let body = Rect::new(100.0, 8.0, 150.0, 30.0);
    let m = HitMask {
        rect: None,
        notch: Some((body, 15.0, 0.0)),
    };
    assert_eq!(m.bounds(), Some(body));
    assert!(!m.contains(pt(175.0, 0.5)), "top gap");
    assert!(!m.contains(pt(175.0, 7.5)), "just above pill");
    assert!(m.contains(pt(175.0, 23.0)), "center");
    assert!(!m.contains(pt(101.0, 9.0)), "top-left corner cut");
    assert!(!m.contains(pt(249.0, 9.0)), "top-right corner cut");
    assert!(!m.contains(pt(101.0, 37.0)), "bottom-left corner cut");
    assert!(!m.contains(pt(249.0, 37.0)), "bottom-right corner cut");
    assert!(m.contains(pt(175.0, 8.5)), "top midpoint");
    assert!(m.contains(pt(175.0, 37.5)), "bottom midpoint");
    assert!(m.contains(pt(100.5, 23.0)), "left midpoint");
    assert!(m.contains(pt(249.5, 23.0)), "right midpoint");
}

#[test]
fn px_rect_grows_outwards_and_clamps() {
    let r = px_rect(Rect::new(10.2, 0.0, 5.5, 3.0), 2.0, 1, 100, 10);
    assert_eq!((r.left, r.top, r.right, r.bottom), (19, 0, 33, 7));
    let big = px_rect(Rect::new(-5.0, -5.0, 500.0, 500.0), 1.0, 0, 100, 10);
    assert_eq!((big.left, big.top, big.right, big.bottom), (0, 0, 100, 10));
}

#[test]
fn measure_word_ranges_starts_at_top_for_vcentered_style() {
    let mut gfx = Gfx::new(96.0, HWND::default()).expect("gfx init");
    let mut canvas = Canvas {
        g: &mut gfx,
        alpha: 1.0,
        snap_text: true,
    };
    let style = TextStyle::new(16.0).weight(Weight::Bold).wrap().line_spacing(1.2);
    assert!(style.vcenter, "default TextStyle should be vertically centered");
    let text = "alpha beta gamma delta epsilon";
    let first_len = "alpha ".encode_utf16().count() as u32;
    let last_start = text.rfind("epsilon").unwrap();
    let last_u16 = text[..last_start].encode_utf16().count() as u32;
    let last_len = "epsilon".encode_utf16().count() as u32;
    let boxes = canvas.measure_word_ranges(text, &style, 110.0, &[(0, first_len), (last_u16, last_len)]);
    assert_eq!(boxes.len(), 2);
    assert!(!boxes[0].is_empty(), "first word box missing");
    assert!(boxes[0][0].w > 0.0 && boxes[0][0].h > 0.0);
    assert!(
        boxes[0][0].y >= 0.0 && boxes[0][0].y < 5.0,
        "expected first word near top (0..5), got y={}",
        boxes[0][0].y
    );
    assert!(!boxes[1].is_empty(), "last word box missing");
    assert!(
        boxes[1][0].y >= 15.0 && boxes[1][0].y < 60.0,
        "expected wrapped last word on lower line (15..60), got y={}",
        boxes[1][0].y
    );
}
