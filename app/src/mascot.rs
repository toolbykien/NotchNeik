//! Dibuja las mascotas del notch en reposo (Bolitas, Neko, Pixel, Kitsune y
//! Mochi) sobre el cuerpo del notch cerrado (150×30 dp) o en las vistas
//! previas de Configuración.

use crate::ui::Ui;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::mascot::{MascotKind, Pose};

/// Distancia de cada ojo al centro, radio del ojo y de la pupila (dp).
const EYE_DX: f32 = 12.0;
const EYE_R: f32 = 5.3;
const PUPIL_R: f32 = 2.4;
/// Desplazamiento de la pupila: el de reposo y el de mirar a un lado.
const PUPIL_DX: f32 = 0.7;
const LOOK_DX: f32 = 1.5;
/// Desplazamiento vertical y de inclinación curiosa de la cara.
const FACE_TILT_X: f32 = 1.8;
const EYE_TILT_Y: f32 = 1.35;
const LOOK_DY: f32 = 1.7;
/// Mofletes: distancia al centro, bajada y tamaño.
const CHEEK_DX: f32 = 23.0;
const CHEEK_DY: f32 = 6.0;
const CHEEK_W: f32 = 5.4;
const CHEEK_H: f32 = 3.0;
/// Grosor de los ojos en arco y del ojo cerrado en un parpadeo.
const ARC_W: f32 = 1.8;

pub fn draw_mascot(ui: &mut Ui, body: Rect, kind: MascotKind, pose: Pose) {
    match kind {
        MascotKind::Bolitas => draw_bolitas(ui, body, pose),
        MascotKind::Neko => draw_neko(ui, body, pose),
        MascotKind::Pixel => draw_pixel(ui, body, pose),
        MascotKind::Kitsune => draw_kitsune(ui, body, pose),
        MascotKind::Mochi => draw_mochi(ui, body, pose),
    }
}

fn draw_sleep_z(ui: &mut Ui, body: Rect, c: Point, color: Color) {
    let st = crate::gfx::TextStyle::new(8.0).color(color);
    ui.c.text("z", Rect::new(c.x + 28.0, body.y + 1.0, 8.0, 10.0), &st);
}

fn face_center(body: Rect, y_bias: f32, pose: Pose) -> Point {
    let c = body.center();
    Point::new(c.x + pose.tilt * FACE_TILT_X, c.y + y_bias + pose.look_y * 0.9 - pose.bounce * 2.2)
}

fn curious_scale(pose: Pose) -> f32 {
    1.0 + 0.12 * pose.curious
}

fn draw_bolitas(ui: &mut Ui, body: Rect, pose: Pose) {
    let base = body.center();
    let fc = face_center(body, -1.0, pose);
    let white = Color::white(0.96);
    let cs = curious_scale(pose);
    for side in [-1.0f32, 1.0] {
        let ex = fc.x + side * EYE_DX;
        let ey = fc.y + side * pose.tilt * EYE_TILT_Y;
        let winking = (side < 0.0 && pose.wink < -0.5) || (side > 0.0 && pose.wink > 0.5);
        if pose.smile > 0.5 || winking {
            // ◠: la parte de arriba de un círculo cuyo centro queda debajo.
            ui.c.arc(Point::new(ex, ey + 4.5), 6.0, 0.84, 0.32, white, ARC_W);
        } else if pose.asleep > 0.5 {
            // ‿: la parte de abajo de un círculo cuyo centro queda encima.
            ui.c.arc(
                Point::new(ex, ey - 4.5),
                6.0,
                0.34,
                0.32,
                white.with_alpha(0.96 * pose.asleep),
                ARC_W,
            );
        } else if pose.open < 0.15 {
            ui.c.line(Point::new(ex - EYE_R, ey), Point::new(ex + EYE_R, ey), white, ARC_W);
        } else {
            let h = (2.0 * EYE_R * cs * pose.open).clamp(1.6, 12.2);
            ui.c.fill_rrect(Rect::new(ex - EYE_R, ey - h / 2.0, 2.0 * EYE_R, h), EYE_R.min(h / 2.0), white);
            if pose.open > 0.6 {
                let px = ex + PUPIL_DX + pose.look * LOOK_DX;
                let py = ey + 0.5 + pose.look_y * LOOK_DY;
                ui.c.fill_circle(Point::new(px, py), PUPIL_R, Color::black(1.0));
            }
        }
        let cheek = Rect::from_center(Point::new(fc.x + side * CHEEK_DX, ey + CHEEK_DY), CHEEK_W, CHEEK_H);
        ui.c.fill_rrect(cheek, CHEEK_H / 2.0, palette::FOCUS.with_alpha(pose.cheeks));
    }
    if pose.asleep > 0.99 {
        draw_sleep_z(ui, body, base, Color::white(0.6));
    }
}

fn draw_neko(ui: &mut Ui, body: Rect, pose: Pose) {
    let base = body.center();
    let fc = face_center(body, 0.2, pose);
    let white = Color::white(0.96);
    let pink = Color::hex(0xF472B6);
    let ear_outer = Color::white(0.82);
    let whisker = Color::white(0.45);
    let cs = curious_scale(pose);
    let ear_perk = pose.curious * 0.9;
    for side in [-1.0f32, 1.0] {
        let ex = fc.x + side * EYE_DX;
        let ey = fc.y + side * pose.tilt * EYE_TILT_Y;
        // Orejitas puntiagudas de gato atentas con la curiosidad.
        let ear_x = ex + side * 4.5 + pose.tilt * 0.9;
        let tip = Point::new(ear_x + side * 0.8 + pose.tilt * 0.6, ey - 11.2 - ear_perk);
        ui.c.line(Point::new(ear_x - side * 3.8, ey - 6.8), tip, ear_outer, 1.3);
        ui.c.line(tip, Point::new(ear_x + side * 3.8, ey - 6.4), ear_outer, 1.3);
        ui.c.fill_circle(
            Point::new(ear_x + side * 0.2 + pose.tilt * 0.3, ey - 8.4 - ear_perk * 0.5),
            1.3,
            pink.with_alpha(0.65),
        );

        let winking = (side < 0.0 && pose.wink < -0.5) || (side > 0.0 && pose.wink > 0.5);
        if pose.smile > 0.5 || winking {
            ui.c.arc(Point::new(ex, ey + 4.3), 5.6, 0.84, 0.32, white, ARC_W);
        } else if pose.asleep > 0.5 {
            ui.c.arc(
                Point::new(ex, ey - 4.3),
                5.6,
                0.34,
                0.32,
                white.with_alpha(0.96 * pose.asleep),
                ARC_W,
            );
        } else if pose.open < 0.15 {
            ui.c.line(Point::new(ex - 4.8, ey), Point::new(ex + 4.8, ey), white, ARC_W);
        } else {
            let w = 9.8;
            let h = (8.8 * cs * pose.open).clamp(1.6, 10.6);
            ui.c.fill_rrect(Rect::from_center(Point::new(ex, ey), w, h), (h / 2.0).min(4.6), white);
            if pose.open > 0.6 {
                let px = ex + pose.look * 1.6;
                let py = ey + 0.2 + pose.look_y * LOOK_DY;
                let pupil = Rect::from_center(Point::new(px, py), 2.2, 5.2);
                ui.c.fill_rrect(pupil, 1.1, Color::hex(0x0B0F1A));
            }
        }

        // Bigotes sutiles.
        ui.c.line(
            Point::new(fc.x + side * 21.5, ey + 2.2),
            Point::new(fc.x + side * 28.5, ey + 1.0),
            whisker,
            1.0,
        );
        ui.c.line(
            Point::new(fc.x + side * 21.5, ey + 4.4),
            Point::new(fc.x + side * 28.0, ey + 5.2),
            whisker,
            1.0,
        );

        let cheek = Rect::from_center(Point::new(fc.x + side * 19.5, ey + 6.0), 5.0, 2.6);
        ui.c.fill_rrect(cheek, 1.3, pink.with_alpha(pose.cheeks * 0.85));
    }
    ui.c.fill_circle(Point::new(fc.x, fc.y + 3.2), 1.4, pink);
    if pose.asleep > 0.99 {
        draw_sleep_z(ui, body, base, Color::white(0.6));
    }
}

fn draw_pixel(ui: &mut Ui, body: Rect, pose: Pose) {
    let base = body.center();
    let fc = face_center(body, -0.5, pose);
    let cyan = palette::AURORA_CYAN;
    let violet = palette::AURORA_VIOLET;
    let cs = curious_scale(pose);
    for side in [-1.0f32, 1.0] {
        let ex = fc.x + side * 12.0;
        let ey = fc.y + side * pose.tilt * EYE_TILT_Y;
        let winking = (side < 0.0 && pose.wink < -0.5) || (side > 0.0 && pose.wink > 0.5);
        if pose.smile > 0.5 || winking {
            let tip = Point::new(ex, ey - 3.6);
            ui.c.line(Point::new(ex - 4.8, ey + 2.2), tip, cyan, 2.2);
            ui.c.line(tip, Point::new(ex + 4.8, ey + 2.2), cyan, 2.2);
        } else if pose.asleep > 0.5 {
            ui.c.fill_rrect(
                Rect::from_center(Point::new(ex, ey + 1.0), 9.0, 2.0),
                1.0,
                cyan.with_alpha(0.55 * pose.asleep),
            );
        } else if pose.open < 0.15 {
            ui.c.fill_rrect(Rect::from_center(Point::new(ex, ey), 9.2, 1.6), 0.8, cyan);
        } else {
            let lx = ex + pose.look * 1.8;
            let ly = ey + pose.look_y * LOOK_DY;
            let h = (9.0 * cs * pose.open).clamp(1.8, 10.8);
            ui.c.fill_circle_glow(Point::new(lx, ly), 8.0, cyan.with_alpha(0.22));
            ui.c.fill_rrect(Rect::from_center(Point::new(lx, ly), 9.0, h), 2.2, cyan);
            if pose.open > 0.5 {
                ui.c.fill_rrect(
                    Rect::from_center(Point::new(lx - 1.2, ly - h * 0.22), 3.6, 1.5),
                    0.75,
                    Color::white(0.7),
                );
            }
        }
        let cheek = Rect::from_center(Point::new(fc.x + side * 22.5, ey + 5.8), 4.0, 2.2);
        ui.c.fill_rrect(cheek, 1.1, violet.with_alpha(pose.cheeks));
    }
    if pose.asleep > 0.99 {
        draw_sleep_z(ui, body, base, cyan.with_alpha(0.65));
    }
}

fn draw_kitsune(ui: &mut Ui, body: Rect, pose: Pose) {
    let base = body.center();
    let fc = face_center(body, 0.4, pose);
    let cream = Color::hex(0xFDE68A);
    let gold = Color::hex(0xFBBF24);
    let amber = palette::ORANGE;
    let cs = curious_scale(pose);
    let ear_perk = pose.curious * 0.9;
    for side in [-1.0f32, 1.0] {
        let ex = fc.x + side * 12.2;
        let ey = fc.y + side * pose.tilt * EYE_TILT_Y;
        // Orejas de zorro ligeramente inclinadas hacia fuera.
        let ear_base = fc.x + side * 17.5 + pose.tilt * 0.8;
        let tip = Point::new(ear_base + side * 5.2 + pose.tilt * 0.6, ey - 11.4 - ear_perk);
        ui.c.line(Point::new(ear_base - side * 3.6, ey - 6.2), tip, cream.with_alpha(0.85), 1.4);
        ui.c.line(tip, Point::new(ear_base + side * 4.4, ey - 4.8), cream.with_alpha(0.85), 1.4);
        ui.c.line(
            Point::new(ear_base - side * 1.1, ey - 6.8),
            Point::new(ear_base + side * 3.2 + pose.tilt * 0.3, ey - 9.4 - ear_perk * 0.6),
            amber.with_alpha(0.7),
            1.2,
        );

        let winking = (side < 0.0 && pose.wink < -0.5) || (side > 0.0 && pose.wink > 0.5);
        if pose.smile > 0.5 || winking {
            ui.c.arc(Point::new(ex, ey + 4.3), 5.6, 0.84, 0.32, cream, ARC_W);
        } else if pose.asleep > 0.5 {
            ui.c.arc(
                Point::new(ex, ey - 4.3),
                5.6,
                0.34,
                0.32,
                cream.with_alpha(0.95 * pose.asleep),
                ARC_W,
            );
        } else if pose.open < 0.15 {
            ui.c.line(Point::new(ex - 5.2, ey), Point::new(ex + 5.2, ey), cream, ARC_W);
        } else {
            let h = (9.6 * cs * pose.open).clamp(1.6, 11.2);
            ui.c.fill_rrect(Rect::from_center(Point::new(ex, ey), 10.6, h), (h / 2.0).min(4.8), gold);
            if pose.open > 0.6 {
                let px = ex + pose.look * 1.5;
                let py = ey + 0.4 + pose.look_y * LOOK_DY;
                ui.c.fill_circle(Point::new(px, py), 2.3, Color::hex(0x0B0F1A));
                ui.c.fill_circle(Point::new(px - 0.9, py - 1.5), 0.9, Color::white(0.92));
            }
        }
        let cheek = Rect::from_center(Point::new(fc.x + side * 22.5, ey + 5.6), 5.4, 2.8);
        ui.c.fill_rrect(cheek, 1.4, amber.with_alpha(pose.cheeks * 0.8));
    }
    ui.c.fill_circle(Point::new(fc.x, fc.y + 3.5), 1.3, Color::hex(0xFDBA74));
    if pose.asleep > 0.99 {
        draw_sleep_z(ui, body, base, cream.with_alpha(0.65));
    }
}

fn draw_mochi(ui: &mut Ui, body: Rect, pose: Pose) {
    let base = body.center();
    let fc = face_center(body, -0.8, pose);
    let white = Color::white(0.96);
    let blush = Color::hex(0xFDA4AF);
    const MOCHI_DX: f32 = 12.5;
    const MOCHI_R: f32 = 5.8;
    let cs = curious_scale(pose);
    for side in [-1.0f32, 1.0] {
        let ex = fc.x + side * MOCHI_DX;
        let ey = fc.y + side * pose.tilt * EYE_TILT_Y;
        let winking = (side < 0.0 && pose.wink < -0.5) || (side > 0.0 && pose.wink > 0.5);
        if pose.smile > 0.5 || winking {
            ui.c.arc(Point::new(ex, ey + 4.6), 6.0, 0.84, 0.32, white, ARC_W);
        } else if pose.asleep > 0.5 {
            ui.c.arc(
                Point::new(ex, ey - 4.6),
                6.0,
                0.34,
                0.32,
                white.with_alpha(0.96 * pose.asleep),
                ARC_W,
            );
        } else if pose.open < 0.15 {
            ui.c.line(Point::new(ex - MOCHI_R, ey), Point::new(ex + MOCHI_R, ey), white, ARC_W);
        } else {
            let h = (2.0 * MOCHI_R * cs * pose.open).clamp(1.8, 13.0);
            ui.c.fill_rrect(Rect::from_center(Point::new(ex, ey), 2.0 * MOCHI_R, h), MOCHI_R.min(h / 2.0), white);
            if pose.open > 0.6 {
                let px = ex + pose.look * 1.3;
                let py = ey + 0.2 + pose.look_y * LOOK_DY;
                ui.c.fill_circle(Point::new(px, py), 3.6, Color::hex(0x0B0F1A));
                // Dos brillos estilo kawaii.
                ui.c.fill_circle(Point::new(px - 1.3, py - 1.4), 1.5, white);
                ui.c.fill_circle(Point::new(px + 1.3, py + 1.3), 0.8, white.with_alpha(0.9));
            }
        }
        let cheek = Rect::from_center(Point::new(fc.x + side * 23.0, ey + 6.2), 6.0, 3.2);
        ui.c.fill_rrect(cheek, 1.6, blush.with_alpha(pose.cheeks));
    }
    // Pequeña sonrisa dulce en el centro.
    ui.c.arc(Point::new(fc.x, fc.y + 2.5), 2.6, 0.30, 0.40, Color::white(0.85), 1.2);
    if pose.asleep > 0.99 {
        draw_sleep_z(ui, body, base, Color::white(0.6));
    }
}
