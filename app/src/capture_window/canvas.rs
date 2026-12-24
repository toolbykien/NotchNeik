//! Lớp vẽ ảnh nền, vùng tối, lớp làm mờ đục 1:1, chú thích vector và kính lúp pixel bằng Direct2D.

use crate::gfx::{Image, TextStyle, Weight};
use crate::services::screenshot::CapturedScreen;
use crate::ui::Ui;
use notchneik_core::capture::raster::{
    contrast_ink_rgb, font_size, highlighter_width, speech_bubble_contour, step_radius, stroke_width, Annotation, AnnotationKind, BlurMode,
    BubbleStyle, CropRect,
};
use notchneik_core::capture::state::EditorState;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::svgpath::Seg;
use std::collections::HashMap;

/// Khóa cache cho ảnh xem trước vùng xóa mờ (tọa độ nguyên trên ảnh gốc + chế độ + cường độ).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct BlurCacheKey {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub mode: u8,
    pub strength: u8,
}

impl BlurCacheKey {
    pub fn from_rect(r: CropRect, img_w: u32, img_h: u32, mode: BlurMode, strength: u8) -> Option<Self> {
        let (x, y, w, h) = r.to_u32_bounds(img_w, img_h);
        if w == 0 || h == 0 {
            return None;
        }
        Some(Self {
            x,
            y,
            w,
            h,
            mode: match mode {
                BlurMode::Mosaic => 0,
                BlurMode::BoxBlur => 1,
            },
            strength,
        })
    }
}

fn rgb_color(rgb: u32, a: f32) -> Color {
    let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
    let b = (rgb & 0xff) as f32 / 255.0;
    Color::rgba(r, g, b, a)
}

fn poly_segs(pts: &[(f32, f32)], close: bool) -> Vec<Seg> {
    let mut segs = Vec::with_capacity(pts.len() + usize::from(close));
    if let Some(&(x0, y0)) = pts.first() {
        segs.push(Seg::MoveTo(x0, y0));
        for &(x, y) in &pts[1..] {
            segs.push(Seg::LineTo(x, y));
        }
        if close {
            segs.push(Seg::Close);
        }
    }
    segs
}

pub(super) fn draw(
    ui: &mut Ui,
    screen: &CapturedScreen,
    state: &EditorState,
    blur_cache: &HashMap<BlurCacheKey, Image>,
    vp_w: f32,
    vp_h: f32,
) {
    let (ox, oy, rw, rh) = state.image_rect(vp_w, vp_h);
    let rx = rw / state.img_w.max(1.0);
    let ry = rh / state.img_h.max(1.0);

    // 1. Ảnh nền chụp 1:1.
    ui.c.image(&screen.bgra_image, Rect::new(ox, oy, rw, rh), 0.0);

    // 2. Lớp xóa mờ (Mosaic / BoxBlur) vẽ TRƯỚC chú thích vector và 100% đục để khớp hệt ảnh xuất.
    for ann in &state.annotations {
        draw_blur_layer(ui, screen, ann, blur_cache, ox, oy, rx, ry, false);
    }
    if let Some(draft) = &state.draft {
        draw_blur_layer(ui, screen, draft, blur_cache, ox, oy, rx, ry, true);
    }

    // 3. Chú thích vector phía trên lớp làm mờ.
    for ann in &state.annotations {
        draw_vector_annotation(ui, ann, ox, oy, rx, ry, state.editing_text_id == Some(ann.id));
    }
    if let Some(draft) = &state.draft {
        draw_vector_annotation(ui, draft, ox, oy, rx, ry, false);
    }

    // 4. Dải tối quanh vùng chọn (hoặc phủ nhẹ toàn màn hình khi chưa chọn).
    let dim = Color::rgba(0.02, 0.03, 0.05, 0.48);
    let sel_log = state.visible_selection_log(vp_w, vp_h);
    if let Some(sel) = sel_log {
        let s = sel.normalized();
        ui.c.fill_rect(Rect::new(0.0, 0.0, vp_w, s.y.max(0.0)), dim);
        ui.c.fill_rect(Rect::new(0.0, s.y + s.h, vp_w, (vp_h - s.y - s.h).max(0.0)), dim);
        ui.c.fill_rect(Rect::new(0.0, s.y, s.x.max(0.0), s.h.max(0.0)), dim);
        ui.c.fill_rect(Rect::new(s.x + s.w, s.y, (vp_w - s.x - s.w).max(0.0), s.h.max(0.0)), dim);
    } else {
        ui.c.fill_rect(Rect::new(0.0, 0.0, vp_w, vp_h), dim);
    }

    // 5. Viền vùng chọn sắc nét, tay cầm 8 hướng và nhãn kích thước `W × H px`.
    if let Some(sel) = sel_log {
        let s = sel.normalized();
        let rect = Rect::new(s.x, s.y, s.w, s.h);
        // Viền tối bên ngoài + viền cyan sắc nét bên trong giúp nổi trên cả nền trắng lẫn nền đen.
        ui.c.stroke_rrect(rect.inset(-1.0, -1.0), 0.0, Color::black(0.45), 1.0);
        ui.c.stroke_rrect(rect, 0.0, palette::AURORA_CYAN, 1.5);
        if state.selection.is_some() && state.draft_selection.is_none() {
            if let Some(handles) = state.handle_points() {
                for (_, hx, hy) in handles {
                    let (lx, ly) = state.img_to_log(hx, hy, vp_w, vp_h);
                    let c = Point::new(lx, ly);
                    ui.c.fill_circle(c, 5.5, Color::black(0.32));
                    ui.c.fill_circle(c, 4.5, Color::white(1.0));
                    ui.c.stroke_circle(c, 4.5, palette::AURORA_CYAN, 1.5);
                }
            }
        }
        let src_rect = state.draft_selection.or(state.selection).map(|r| r.normalized()).unwrap_or(sel);
        let dim_label = format!("{} × {} px", src_rect.w.round() as i32, src_rect.h.round() as i32);
        let st = TextStyle::new(11.0).weight(Weight::Semibold).center().tabular();
        let lw = (ui.c.measure(&dim_label, &st, 160.0).0 + 16.0).max(72.0);
        let ly = if s.y >= 30.0 { s.y - 28.0 } else { s.y + 8.0 };
        let badge = Rect::new(s.x.clamp(6.0, (vp_w - lw - 6.0).max(6.0)), ly, lw, 22.0);
        ui.c.fill_rrect(badge, 6.0, Color::rgba(0.05, 0.06, 0.09, 0.90));
        ui.c.stroke_rrect(badge, 6.0, Color::white(0.18), 1.0);
        ui.c.text(&dim_label, badge, &st);
    }

    // 6. Viền đánh dấu chú thích đang chọn (chỉ hiện khung cho chú thích được chọn).
    if let Some(sel_id) = state.selected_ann_id {
        if let Some(ann) = state.annotation(sel_id) {
            if let Some((bx, by, bw, bh)) = notchneik_core::capture::state::annotation_bounds(ann) {
                let r = Rect::new(ox + bx * rx - 3.0, oy + by * ry - 3.0, bw * rx + 6.0, bh * ry + 6.0);
                ui.c.stroke_rrect(r, 4.0, Color::white(0.85), 1.2);
                ui.c.stroke_rrect(r.inset(-1.0, -1.0), 5.0, palette::AURORA_CYAN.with_alpha(0.55), 1.0);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_blur_layer(
    ui: &mut Ui,
    screen: &CapturedScreen,
    ann: &Annotation,
    blur_cache: &HashMap<BlurCacheKey, Image>,
    ox: f32,
    oy: f32,
    rx: f32,
    ry: f32,
    is_draft: bool,
) {
    let AnnotationKind::Blur {
        x1,
        y1,
        x2,
        y2,
        mode,
        strength,
    } = &ann.kind
    else {
        return;
    };
    let crop = CropRect {
        x: *x1,
        y: *y1,
        w: x2 - x1,
        h: y2 - y1,
    }
    .clamped(screen.width as f32, screen.height as f32);
    if crop.w < 1.0 || crop.h < 1.0 {
        return;
    }
    let dst = Rect::new(ox + crop.x * rx, oy + crop.y * ry, crop.w * rx, crop.h * ry);
    if let Some(key) = BlurCacheKey::from_rect(crop, screen.width, screen.height, *mode, *strength) {
        if let Some(img) = blur_cache.get(&key) {
            ui.c.clip(dst);
            ui.c.image(img, dst, 0.0);
            ui.c.unclip();
        }
    }
    if is_draft {
        ui.c.stroke_rrect(dst, 0.0, palette::AURORA_CYAN.with_alpha(0.9), 1.5);
    }
}

fn draw_vector_annotation(ui: &mut Ui, ann: &Annotation, ox: f32, oy: f32, rx: f32, ry: f32, editing: bool) {
    let col = rgb_color(ann.color_rgb, 1.0);
    let sw = (stroke_width(ann.size_level) * rx).max(1.5);
    match &ann.kind {
        AnnotationKind::Blur { .. } => {}
        AnnotationKind::Rect { x1, y1, x2, y2 } => {
            let (lx, lw) = (ox + x1.min(*x2) * rx, (x2 - x1).abs() * rx);
            let (ly, lh) = (oy + y1.min(*y2) * ry, (y2 - y1).abs() * ry);
            ui.c.stroke_rrect(Rect::new(lx, ly, lw, lh), 2.0, col, sw);
        }
        AnnotationKind::Ellipse { x1, y1, x2, y2 } => {
            let cx = ox + (*x1 + *x2) * 0.5 * rx;
            let cy = oy + (*y1 + *y2) * 0.5 * ry;
            let erx = (x2 - x1).abs() * 0.5 * rx;
            let ery = (y2 - y1).abs() * 0.5 * ry;
            let segs = 40usize;
            let pts: Vec<(f32, f32)> = (0..segs)
                .map(|i| {
                    let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                    (cx + a.cos() * erx, cy + a.sin() * ery)
                })
                .collect();
            ui.c.path(&poly_segs(&pts, true), None, Some((col, sw)));
        }
        AnnotationKind::Line { x1, y1, x2, y2 } => {
            ui.c.line(
                Point::new(ox + x1 * rx, oy + y1 * ry),
                Point::new(ox + x2 * rx, oy + y2 * ry),
                col,
                sw,
            );
        }
        AnnotationKind::Arrow { x1, y1, x2, y2 } => {
            let (ax, ay) = (ox + x1 * rx, oy + y1 * ry);
            let (bx, by) = (ox + x2 * rx, oy + y2 * ry);
            ui.c.line(Point::new(ax, ay), Point::new(bx, by), col, sw);
            let ang = (by - ay).atan2(bx - ax);
            let head = (10.0 + sw * 2.2).max(12.0);
            let p1 = (bx - head * (ang - 0.45).cos(), by - head * (ang - 0.45).sin());
            let p2 = (bx - head * (ang + 0.45).cos(), by - head * (ang + 0.45).sin());
            ui.c.path(&poly_segs(&[(bx, by), p1, p2], true), Some(col), None);
        }
        AnnotationKind::Pen { points } => {
            let pts: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (ox + x * rx, oy + y * ry)).collect();
            if pts.len() >= 2 {
                ui.c.path(&poly_segs(&pts, false), None, Some((col, sw)));
            }
        }
        AnnotationKind::Highlighter { points } => {
            let hw = (highlighter_width(ann.size_level) * rx).max(8.0);
            let pts: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (ox + x * rx, oy + y * ry)).collect();
            if pts.len() >= 2 {
                ui.c.path(&poly_segs(&pts, false), None, Some((rgb_color(ann.color_rgb, 0.36), hw)));
            }
        }
        AnnotationKind::Text { x, y, text } => {
            let shown = if editing { format!("{text}|") } else { text.clone() };
            let fs = (font_size(ann.size_level) * rx).max(11.0);
            let st = TextStyle::new(fs).weight(Weight::Semibold).color(col).wrap().top();
            let (mw, mh) = ui.c.measure(&shown, &st, 600.0);
            let r = Rect::new(ox + x * rx, oy + y * ry, mw.max(80.0) + 10.0, mh.max(fs * 1.4) + 6.0);
            if editing {
                ui.c.stroke_rrect(r.inset(-2.0, -2.0), 4.0, palette::AURORA_CYAN.with_alpha(0.75), 1.0);
            }
            ui.c.text(&shown, r, &st);
        }
        AnnotationKind::SpeechBubble {
            x,
            y,
            w,
            h,
            tail_x,
            tail_y,
            text,
            style,
        } => {
            let contour = speech_bubble_contour(*x, *y, *w, *h, (*tail_x, *tail_y), 12.0);
            let pts: Vec<(f32, f32)> = contour.iter().map(|&(px, py)| (ox + px * rx, oy + py * ry)).collect();
            let (bg, border, ink) = match style {
                BubbleStyle::Light => (rgb_color(0xffffff, 0.96), col, rgb_color(0x111827, 1.0)),
                BubbleStyle::Accent => (col, col, rgb_color(contrast_ink_rgb(ann.color_rgb), 1.0)),
                BubbleStyle::Dark => (rgb_color(0x18181b, 0.95), col, Color::white(1.0)),
            };
            if pts.len() >= 3 {
                ui.c.path(&poly_segs(&pts, true), Some(bg), Some((border, 2.0)));
            }
            let shown = if editing { format!("{text}|") } else { text.clone() };
            let fs = (font_size(ann.size_level) * rx).max(11.0);
            let pad = 10.0 * rx;
            let tr = Rect::new(
                ox + x * rx + pad,
                oy + y * ry + pad,
                (w * rx - pad * 2.0).max(24.0),
                (h * ry - pad * 2.0).max(20.0),
            );
            ui.c.text(&shown, tr, &TextStyle::new(fs).weight(Weight::Semibold).color(ink).wrap().top());
        }
        AnnotationKind::StepNumber { cx, cy, number, .. } => {
            let r = (step_radius(ann.size_level) * rx).max(10.0);
            let c = Point::new(ox + cx * rx, oy + cy * ry);
            ui.c.fill_circle(c, r, col);
            ui.c.stroke_circle(c, r, Color::white(0.85), 1.5);
            let fs = (font_size(ann.size_level) * rx * if *number >= 10 { 0.78 } else { 1.0 }).clamp(9.0, r * 1.15);
            let ink = rgb_color(contrast_ink_rgb(ann.color_rgb), 1.0);
            ui.c.text(
                &number.to_string(),
                Rect::from_center(c, r * 2.0, r * 2.0),
                &TextStyle::new(fs).weight(Weight::Bold).color(ink).center(),
            );
        }
    }
}

/// Kính lúp pixel 15×15 phóng đại quanh điểm neo `anchor_img`, bám theo con trỏ, tránh mép và tránh đè UI.
pub(super) fn draw_loupe(
    ui: &mut Ui,
    screen: &CapturedScreen,
    state: &EditorState,
    anchor_img: (f32, f32),
    vp_w: f32,
    vp_h: f32,
    avoid_rects: &[Rect],
) {
    if screen.width == 0 || screen.height == 0 {
        return;
    }
    let sw_max = screen.width as i32 - 1;
    let sh_max = screen.height as i32 - 1;
    let px_i = (anchor_img.0.round() as i32).clamp(0, sw_max);
    let py_i = (anchor_img.1.round() as i32).clamp(0, sh_max);
    let cp = screen.rgba.get_pixel(px_i as u32, py_i as u32);
    let rgb = ((cp[0] as u32) << 16) | ((cp[1] as u32) << 8) | (cp[2] as u32);

    let cell: f32 = match state.loupe_zoom {
        2 => 6.0,
        3 => 7.0,
        4 => 8.0,
        6 => 9.0,
        8 => 10.0,
        12 => 11.0,
        _ => 12.0,
    };
    let cols: i32 = 15;
    let half = cols / 2;
    let grid_w = cell * cols as f32;
    let info_h = 26.0;
    let box_w = grid_w + 14.0;
    let box_h = grid_w + info_h + 16.0;

    let (cur_lx, cur_ly) = state.img_to_log(px_i as f32, py_i as f32, vp_w, vp_h);
    let candidates = [
        (cur_lx + 22.0, cur_ly + 22.0),
        (cur_lx - box_w - 22.0, cur_ly + 22.0),
        (cur_lx + 22.0, cur_ly - box_h - 22.0),
        (cur_lx - box_w - 22.0, cur_ly - box_h - 22.0),
    ];
    let overlaps_ui = |r: Rect| {
        avoid_rects
            .iter()
            .any(|u| r.x < u.right() && r.right() > u.x && r.y < u.bottom() && r.bottom() > u.y)
    };
    let mut chosen = (
        candidates[0].0.clamp(6.0, (vp_w - box_w - 6.0).max(6.0)),
        candidates[0].1.clamp(6.0, (vp_h - box_h - 6.0).max(6.0)),
    );
    for (cx, cy) in candidates {
        if cx < 6.0 || cy < 6.0 || cx + box_w > vp_w - 6.0 || cy + box_h > vp_h - 6.0 {
            continue;
        }
        let r = Rect::new(cx, cy, box_w, box_h);
        if !overlaps_ui(r) {
            chosen = (cx, cy);
            break;
        }
    }
    let (bx, by) = chosen;
    let box_r = Rect::new(bx, by, box_w, box_h);

    // Đổ bóng + khung kính obsidian hiện đại.
    ui.c.fill_rrect(box_r.offset(0.0, 5.0), 10.0, Color::black(0.42));
    ui.c.fill_rrect(box_r, 10.0, Color::rgba(0.05, 0.06, 0.10, 0.94));
    ui.c.stroke_rrect(box_r, 10.0, Color::white(0.24), 1.0);

    let gx = bx + 7.0;
    let gy = by + 7.0;
    let grid_r = Rect::new(gx, gy, grid_w, grid_w);
    ui.c.clip(grid_r);
    for dy in -half..=half {
        let sy = (py_i + dy).clamp(0, sh_max) as u32;
        for dx in -half..=half {
            let sx = (px_i + dx).clamp(0, sw_max) as u32;
            let p = screen.rgba.get_pixel(sx, sy);
            let c = Color::rgba(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0, 1.0);
            ui.c.fill_rect(
                Rect::new(gx + (dx + half) as f32 * cell, gy + (dy + half) as f32 * cell, cell, cell),
                c,
            );
        }
    }
    // Lưới pixel siêu mảnh khi zoom lớn giúp căn chính xác từng pixel.
    if cell >= 8.0 {
        let gl = Color::white(0.08);
        for i in 1..cols {
            let off = i as f32 * cell;
            ui.c.line(Point::new(gx + off, gy), Point::new(gx + off, gy + grid_w), gl, 0.5);
            ui.c.line(Point::new(gx, gy + off), Point::new(gx + grid_w, gy + off), gl, 0.5);
        }
    }
    // Dấu chữ thập định tâm mảnh hướng vào ô giữa.
    let mid_x = gx + (half as f32 + 0.5) * cell;
    let mid_y = gy + (half as f32 + 0.5) * cell;
    let guide = palette::AURORA_CYAN.with_alpha(0.55);
    ui.c.line(Point::new(mid_x, gy), Point::new(mid_x, mid_y - cell * 0.5), guide, 1.0);
    ui.c.line(Point::new(mid_x, mid_y + cell * 0.5), Point::new(mid_x, gy + grid_w), guide, 1.0);
    ui.c.line(Point::new(gx, mid_y), Point::new(mid_x - cell * 0.5, mid_y), guide, 1.0);
    ui.c.line(Point::new(mid_x + cell * 0.5, mid_y), Point::new(gx + grid_w, mid_y), guide, 1.0);
    // Ô tâm viền đôi đen-trắng nổi bật trên mọi màu nền.
    let center_r = Rect::new(gx + half as f32 * cell, gy + half as f32 * cell, cell, cell);
    ui.c.stroke_rrect(center_r.inset(-1.0, -1.0), 0.0, Color::black(0.85), 1.5);
    ui.c.stroke_rrect(center_r, 0.0, Color::white(1.0), 1.2);
    ui.c.unclip();
    ui.c.stroke_rrect(grid_r, 2.0, Color::white(0.16), 1.0);

    // Chấm màu mẫu + tọa độ + mã HEX + mức phóng đại.
    let info_y = gy + grid_w + 5.0;
    let swatch = Rect::new(bx + 10.0, info_y + 4.0, 12.0, 12.0);
    ui.c.fill_rrect(swatch, 3.0, rgb_color(rgb, 1.0));
    ui.c.stroke_rrect(swatch, 3.0, Color::white(0.45), 1.0);

    let info = format!("({}, {}) · #{rgb:06X} · {}×", px_i, py_i, state.loupe_zoom);
    ui.c.text(
        &info,
        Rect::new(bx + 27.0, info_y, box_w - 34.0, info_h - 4.0),
        &TextStyle::new(10.0).weight(Weight::Semibold).tabular(),
    );
}
