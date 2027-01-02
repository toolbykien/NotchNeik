//! Những gì notch hiển thị khi đóng: đồng hồ, pin và bộ cân bằng âm thanh
//! khi đang phát nhạc (và ở các phần tiếp theo, linh vật, thông báo nhanh và
//! các HUD).

use crate::commands::{ClockCmd, Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::{AppState, HudKind, Mode, PeekKind, PowerState};
use crate::ui::{wid, PillStyle, Ui};
use crate::winfmt;
use notchneik_core::equalizer;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::todo::{fmt_time, Task};
use notchneik_core::water::{fmt_liters, today_ml};

// Các chuỗi của thông báo đến giờ.
const TIMES_UP: Text = Text::new("It's time", "Đến giờ");
const SNOOZE: Text = Text::new("Snooze", "Báo lại");
const DONE: Text = Text::new("Done", "Xong");

/// Nội dung mà mỗi chế độ hiển thị: hai chế độ có cùng khóa sẽ dùng chung
/// nội dung (không có hiệu ứng chuyển mờ chéo giữa chúng).
pub fn content_key(m: &Mode) -> u32 {
    match m {
        Mode::Rest => 1,
        Mode::Closed => 2,
        Mode::Open(p) => 10 + p.index() as u32,
        Mode::Lyrics => 20,
        Mode::Peek(_) => 30,
        Mode::Hud(_) => 40,
        Mode::Planner => 50,
        Mode::Weather => 51,
        Mode::Panel(notchneik_core::panels::PanelKind::Sound) => 60,
        Mode::Panel(notchneik_core::panels::PanelKind::Network) => 61,
    }
}

/// Đường kính vòng pin (dp) và độ dày của nó.
pub const RING_D: f32 = 15.0;
const RING_W: f32 = 2.5;
/// Dưới mức phần trăm này vòng pin chuyển sang màu đỏ.
const LOW_BATTERY: u8 = 20;

/// Vòng pin căn giữa tại `c`: màu xanh lá (đỏ nếu pin yếu), kèm tia sét bên
/// trong khi đang sạc. Không vẽ gì trên PC không có pin.
pub fn draw_battery_ring(ui: &mut Ui, p: &PowerState, c: Point) {
    let Some(pct) = p.percent.filter(|_| p.has_battery) else { return };
    let fill = if pct <= LOW_BATTERY && !p.charging {
        palette::RED
    } else {
        palette::GREEN
    };
    ui.c.ring(c, RING_D / 2.0, RING_W, pct as f32 / 100.0, fill.with_alpha(0.28), fill);
    if p.charging {
        ui.c.icon(Icon::Bolt, Rect::from_center(c, 8.0, 8.0), Color::white(0.95));
    }
}

/// Các thanh của bộ cân bằng âm thanh, chiều rộng, khoảng cách và chiều cao tối đa (dp).
const EQ_BARS: usize = 5;
const EQ_BAR_W: f32 = 2.2;
const EQ_GAP: f32 = 2.0;
const EQ_H: f32 = 14.0;

/// Bộ cân bằng âm thanh căn giữa tại `c`: năm thanh nhấp nhô khi nhạc đang
/// phát và hạ thấp khi tạm dừng. Khi đang phát sẽ yêu cầu khung hình nền.
pub fn draw_equalizer(ui: &mut Ui, c: Point, playing: bool, now: f64, color: Color) {
    let heights = equalizer::heights(now, playing, EQ_BARS);
    let total_w = EQ_BARS as f32 * EQ_BAR_W + (EQ_BARS - 1) as f32 * EQ_GAP;
    let x0 = c.x - total_w / 2.0;
    for (i, h) in heights.iter().enumerate() {
        let bar_h = (EQ_H * h).max(EQ_BAR_W);
        let x = x0 + i as f32 * (EQ_BAR_W + EQ_GAP);
        ui.c.fill_rrect(Rect::new(x, c.y - bar_h / 2.0, EQ_BAR_W, bar_h), EQ_BAR_W / 2.0, color);
    }
    if playing {
        ui.request_live();
    }
}

// Các chuỗi của lời nhắc uống nước.
const WATER_TITLE: Text = Text::new("Time to drink some water", "Đến giờ uống nước");
const DRINK: Text = Text::new("Drink", "Uống");
const OF: Text = Text::new("of", "/");
const TODAY: Text = Text::new("today", "hôm nay");

/// Lời nhắc uống nước (D52) trên phần thân 310×60 dp: giọt nước,
/// "Time to drink some water", lượng đã uống hôm nay so với mục tiêu và nút Drink.
pub fn draw_water_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let badge_c = Point::new(body.x + 30.0, body.y + 30.0);
    ui.c.fill_circle_glow(badge_c, 22.0, palette::WATER.with_alpha(0.26));
    ui.c.fill_circle(badge_c, 16.0, palette::WATER.with_alpha(0.16));
    ui.c.stroke_circle(badge_c, 16.0, palette::WATER.with_alpha(0.32), 1.0);
    ui.c.icon(Icon::Drop, Rect::from_center(badge_c, 18.0, 18.0), palette::WATER);
    ui.c.text(
        &WATER_TITLE,
        at(56.0, 14.0, 160.0, 18.0),
        &TextStyle::new(13.0).weight(Weight::Semibold),
    );
    let goal = st.settings.water.goal_ml;
    let today = format!(
        "{} {OF} {} {TODAY}",
        fmt_liters(today_ml(&st.store.water, &st.local)),
        fmt_liters(goal)
    );
    ui.c.text(&today, at(56.0, 32.0, 160.0, 14.0), &TextStyle::new(11.5).color(palette::TEXT_DIM));
    let drink = ui.pill(
        wid("peek.drink"),
        at(222.0, 19.0, 72.0, 22.0),
        &DRINK,
        None,
        PillStyle::Primary(palette::WATER),
    );
    if drink.clicked {
        st.cmds.push(Command::Drink);
    }
}

// Các chuỗi của thông báo hệ thống (bằng tiếng Tây Ban Nha, D111).
const CHARGING: Text = Text::new("Charging", "Đang sạc");
const ON_BATTERY: Text = Text::new("On battery", "Dùng pin");
const CONNECTED: Text = Text::new("Connected", "Đã kết nối");
const NO_INTERNET: Text = Text::new("No internet", "Mất kết nối mạng");
const CONNECTION_LOST: Text = Text::new("Connection lost", "Đã ngắt kết nối");
const BACK_ONLINE: Text = Text::new("Back online", "Đã có mạng trở lại");
const ETHERNET: Text = Text::new("Ethernet", "Ethernet");
const LOW_BATTERY_TEXT: Text = Text::new("Low battery", "Pin yếu");
const RECEIVED_FROM_PHONE: Text = Text::new("Received from phone", "Đã nhận từ điện thoại");

/// Biểu tượng của một loại thiết bị.
pub fn device_icon(kind: notchneik_core::devices::DeviceKind) -> Icon {
    use notchneik_core::devices::DeviceKind;
    match kind {
        DeviceKind::Mouse => Icon::Mouse,
        DeviceKind::Keyboard => Icon::Keyboard,
        DeviceKind::Headset => Icon::Headphones,
        DeviceKind::Gamepad => Icon::Gamepad,
        DeviceKind::Other => Icon::Battery,
    }
}

/// Tiêu đề và phụ đề của một thông báo hệ thống (đặc tả thông báo và HUD, mục 5.1).
pub fn system_peek_text(kind: &PeekKind) -> (String, String) {
    let pct = |p: &Option<u8>| p.map(notchneik_core::i18n::percent).unwrap_or_default();
    let (title, sub) = match kind {
        PeekKind::Charger { charging: true, percent } => (CHARGING.to_string(), pct(percent)),
        PeekKind::Charger { charging: false, percent } => (ON_BATTERY.to_string(), pct(percent)),
        PeekKind::Headphones { name, .. } | PeekKind::DeviceConnected { name, .. } => (name.clone(), CONNECTED.to_string()),
        PeekKind::Network { online: false, .. } => (NO_INTERNET.to_string(), CONNECTION_LOST.to_string()),
        PeekKind::Network { online: true, name } => (BACK_ONLINE.to_string(), name.clone().unwrap_or_else(|| ETHERNET.to_string())),
        PeekKind::LowBattery { name, percent, .. } => (
            name.clone(),
            format!("{LOW_BATTERY_TEXT} · {}", notchneik_core::i18n::percent(percent)),
        ),
        PeekKind::AppNotice { app, title, body } => {
            let head = if title.is_empty() { app.clone() } else { title.clone() };
            let sub = if body.is_empty() {
                app.clone()
            } else if title.is_empty() || app.is_empty() {
                body.clone()
            } else {
                format!("{app} · {body}")
            };
            (head, sub)
        }
        PeekKind::LanDropReceived { name } => (name.clone(), RECEIVED_FROM_PHONE.to_string()),
        PeekKind::Water | PeekKind::TimerOver | PeekKind::Task(_) => (String::new(), String::new()),
    };
    (title, sub)
}

/// Một thông báo hệ thống (đặc tả thông báo và HUD, mục 5.1) trên phần thân
/// 310×60: biểu tượng, tiêu đề, phụ đề và mức pin của tai nghe.
pub fn draw_system_peek(ui: &mut Ui, body: Rect, kind: &PeekKind) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let icon_c = Point::new(body.x + 32.0, body.y + 30.0);
    let mut title_w = 190.0;
    match kind {
        PeekKind::Charger { charging, percent } => {
            let pct = percent.unwrap_or(0) as f32 / 100.0;
            let fill = if *charging {
                palette::GREEN
            } else if percent.is_some_and(|p| p < LOW_BATTERY) {
                palette::RED
            } else {
                Color::white(0.96)
            };
            ui.c.ring(icon_c, 11.0, 2.8, pct, fill.with_alpha(0.28), fill);
            if *charging {
                ui.c.icon(Icon::Bolt, Rect::from_center(icon_c, 12.0, 12.0), Color::white(0.95));
            }
        }
        PeekKind::Headphones { battery, .. } => {
            ui.c.fill_circle_glow(icon_c, 21.0, palette::AURORA_SKY.with_alpha(0.22));
            ui.c.fill_circle(icon_c, 16.0, palette::AURORA_SKY.with_alpha(0.16));
            ui.c.stroke_circle(icon_c, 16.0, palette::AURORA_SKY.with_alpha(0.30), 1.0);
            ui.c.icon(Icon::Headphones, Rect::from_center(icon_c, 18.0, 18.0), palette::TEXT);
            if let Some(b) = battery {
                title_w = 150.0;
                let c = Point::new(body.x + 236.0, body.y + 30.0);
                ui.c.ring(c, 8.0, 2.5, *b as f32 / 100.0, palette::GREEN.with_alpha(0.28), palette::GREEN);
                let st = TextStyle::new(13.0).weight(Weight::Semibold).right().tabular();
                ui.c.text(&notchneik_core::i18n::percent(b), at(248.0, 21.0, 44.0, 18.0), &st);
            }
        }
        PeekKind::DeviceConnected { kind, battery, .. } => {
            ui.c.fill_circle_glow(icon_c, 21.0, palette::GREEN.with_alpha(0.22));
            ui.c.fill_circle(icon_c, 16.0, palette::GREEN.with_alpha(0.16));
            ui.c.stroke_circle(icon_c, 16.0, palette::GREEN.with_alpha(0.30), 1.0);
            ui.c.icon(device_icon(*kind), Rect::from_center(icon_c, 18.0, 18.0), palette::TEXT);
            if let Some(b) = battery {
                title_w = 150.0;
                let c = Point::new(body.x + 236.0, body.y + 30.0);
                ui.c.ring(c, 8.0, 2.5, *b as f32 / 100.0, palette::GREEN.with_alpha(0.28), palette::GREEN);
                let st = TextStyle::new(13.0).weight(Weight::Semibold).right().tabular();
                ui.c.text(&notchneik_core::i18n::percent(b), at(248.0, 21.0, 44.0, 18.0), &st);
            }
        }
        PeekKind::Network { online, .. } => {
            let (icon, color) = if *online {
                (Icon::Wifi, palette::GREEN)
            } else {
                (Icon::WifiOff, palette::ORANGE)
            };
            ui.c.fill_circle_glow(icon_c, 21.0, color.with_alpha(0.22));
            ui.c.fill_circle(icon_c, 16.0, color.with_alpha(0.16));
            ui.c.stroke_circle(icon_c, 16.0, color.with_alpha(0.30), 1.0);
            ui.c.icon(icon, Rect::from_center(icon_c, 18.0, 18.0), color);
        }
        PeekKind::LowBattery { kind, percent, .. } => {
            ui.c.ring(
                icon_c,
                11.0,
                2.8,
                *percent as f32 / 100.0,
                palette::RED.with_alpha(0.28),
                palette::RED,
            );
            ui.c.icon(device_icon(*kind), Rect::from_center(icon_c, 13.0, 13.0), Color::white(0.95));
        }
        PeekKind::AppNotice { .. } => {
            title_w = 236.0;
            ui.c.fill_circle_glow(icon_c, 21.0, palette::AURORA_VIOLET.with_alpha(0.24));
            ui.c.fill_circle(icon_c, 16.0, palette::AURORA_VIOLET.with_alpha(0.18));
            ui.c.stroke_circle(icon_c, 16.0, palette::AURORA_VIOLET.with_alpha(0.32), 1.0);
            ui.c.icon(Icon::Bell, Rect::from_center(icon_c, 17.0, 17.0), palette::AURORA_VIOLET);
        }
        PeekKind::LanDropReceived { .. } => {
            title_w = 236.0;
            ui.c.fill_circle_glow(icon_c, 21.0, palette::GREEN.with_alpha(0.28));
            ui.c.fill_circle(icon_c, 16.0, palette::GREEN.with_alpha(0.20));
            ui.c.stroke_circle(icon_c, 16.0, palette::GREEN.with_alpha(0.45), 1.0);
            ui.c.icon(Icon::Check, Rect::from_center(icon_c, 17.0, 17.0), palette::GREEN);
        }
        PeekKind::Water | PeekKind::TimerOver | PeekKind::Task(_) => return,
    }
    let (title, sub) = system_peek_text(kind);
    ui.c.text(
        &title,
        at(56.0, 14.0, title_w, 18.0),
        &TextStyle::new(13.0).weight(Weight::Semibold),
    );
    let sub_col = if matches!(kind, PeekKind::LanDropReceived { .. }) {
        palette::GREEN
    } else {
        palette::TEXT_DIM
    };
    ui.c.text(&sub, at(56.0, 32.0, title_w, 14.0), &TextStyle::new(11.5).color(sub_col));
}

// Các chuỗi của HUD.
const MUTE: Text = Text::new("Mute", "Tắt tiếng");
const CAPS_ON: Text = Text::new("Caps Lock on", "Đã bật Caps Lock");
const CAPS_OFF: Text = Text::new("Caps Lock off", "Đã tắt Caps Lock");

/// Chuỗi chính của một HUD: mức độ, "Mute", Caps Lock hoặc tên viết tắt
/// của ngôn ngữ.
pub fn hud_value(k: &HudKind) -> String {
    match k {
        HudKind::Volume { muted: true, .. } => MUTE.to_string(),
        HudKind::Volume { level, .. } | HudKind::Brightness(level) => level.to_string(),
        HudKind::CapsLock(true) => CAPS_ON.to_string(),
        HudKind::CapsLock(false) => CAPS_OFF.to_string(),
        HudKind::Language { short, .. } => short.clone(),
    }
}

/// Một HUD nhỏ gọn (đặc tả thông báo và HUD, mục 5.2) trên phần thân 220×36:
/// biểu tượng, thanh và con số; Caps Lock và ngôn ngữ được căn giữa.
pub fn draw_hud(ui: &mut Ui, body: Rect, k: &HudKind) {
    let cy = body.y + body.h / 2.0;
    let value = hud_value(k);
    match k {
        HudKind::Volume { level, .. } | HudKind::Brightness(level) => {
            let muted = matches!(k, HudKind::Volume { muted: true, .. });
            let (icon, fill_a, fill_b) = match k {
                HudKind::Brightness(_) => (Icon::Sun, palette::YELLOW, palette::ORANGE),
                _ if muted => (Icon::VolumeMute, Color::white(0.35), Color::white(0.28)),
                _ => (Icon::Volume, palette::AURORA_CYAN, Color::hex(0x818CF8)),
            };
            let ic = Point::new(body.x + 22.0, cy);
            if !muted {
                ui.c.fill_circle_glow(ic, 14.0, fill_a.with_alpha(0.26));
            }
            ui.c.icon(icon, Rect::from_center(ic, 16.0, 16.0), palette::TEXT);
            let st = TextStyle::new(13.0).weight(Weight::Semibold).right().tabular();
            let (track_w, value_w) = hud_value_layout(ui.c.measure(&value, &st, body.w).0);
            let track = Rect::new(body.x + 40.0, cy - 2.5, track_w - 6.0, 5.0);
            ui.c.fill_rrect(track, 2.5, palette::TRACK);
            let w = track.w * (*level).min(100) as f32 / 100.0;
            if w > 0.0 {
                ui.c.fill_rrect_gradient(Rect::new(track.x, track.y, w.max(5.0), track.h), 2.5, fill_a, fill_b, true);
            }
            let color = if muted { palette::RED } else { palette::TEXT };
            ui.c.text(
                &value,
                Rect::new(body.x + 40.0 + track_w, body.y, value_w, body.h),
                &st.color(color),
            );
        }
        HudKind::CapsLock(on) => {
            let st = TextStyle::new(13.0).weight(Weight::Semibold);
            let (tw, _) = ui.c.measure(&value, &st, body.w);
            let pill_w = 24.0;
            let x0 = body.x + (body.w - (pill_w + 8.0 + tw)) / 2.0;
            let pill = Rect::new(x0, cy - 9.0, pill_w, 18.0);
            let (bg, ink) = if *on {
                (palette::GREEN, palette::ON_ACCENT_DARK)
            } else {
                (palette::SURFACE, palette::TEXT_DIM)
            };
            ui.c.fill_rrect(pill, 9.0, bg);
            ui.c.icon(Icon::CapsLock, Rect::from_center(pill.center(), 13.0, 13.0), ink);
            ui.c.text(&value, Rect::new(pill.x + pill_w + 8.0, body.y, tw + 2.0, body.h), &st);
        }
        HudKind::Language { layout, .. } => {
            let st = TextStyle::new(13.0).weight(Weight::Semibold);
            let dim = TextStyle::new(11.5).color(palette::TEXT_DIM);
            let (sw, _) = ui.c.measure(&value, &st, body.w);
            let (lw, _) = ui.c.measure(layout, &dim, 110.0);
            let lw = lw.min(110.0);
            let x0 = body.x + (body.w - (16.0 + 8.0 + sw + 8.0 + lw)) / 2.0;
            ui.c.icon(Icon::Keyboard, Rect::new(x0, cy - 8.0, 16.0, 16.0), palette::TEXT);
            ui.c.text(&value, Rect::new(x0 + 24.0, body.y, sw + 2.0, body.h), &st);
            ui.c.text(layout, Rect::new(x0 + 32.0 + sw, body.y, lw + 2.0, body.h), &dim);
        }
    }
}

/// Thông báo hết giờ đếm ngược tự do (310×60 dp): chuông cam, "Hết giờ", nút +1 phút và OK.
pub fn draw_timer_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let badge_c = Point::new(body.x + 30.0, body.y + 30.0);
    let color = palette::ORANGE;
    ui.c.fill_circle_glow(badge_c, 22.0, color.with_alpha(0.28));
    ui.c.fill_circle(badge_c, 16.0, color.with_alpha(0.18));
    ui.c.stroke_circle(badge_c, 16.0, color.with_alpha(0.36), 1.0);
    ui.c.icon(Icon::Bell, Rect::from_center(badge_c, 17.0, 17.0), color);
    ui.c.text(
        notchneik_core::t!("Time's up", "Hết giờ hẹn"),
        at(56.0, 14.0, 114.0, 18.0),
        &TextStyle::new(13.0).weight(Weight::Semibold),
    );
    let sub = notchneik_core::tf!("{} min timer", "Hẹn giờ {} phút", st.clocks.timer.minutes());
    ui.c.text(&sub, at(56.0, 32.0, 114.0, 14.0), &TextStyle::new(11.5).color(palette::TEXT_DIM));
    let more = notchneik_core::tf!("+{} min", "+{} phút", 1);
    if ui
        .pill(wid("peek.timer_more"), at(174.0, 19.0, 68.0, 22.0), &more, None, PillStyle::Neutral)
        .clicked
    {
        st.cmds.push(Command::Clock(ClockCmd::Snooze(1)));
        st.cmds.push(Command::DismissPeek);
    }
    if ui
        .pill(
            wid("peek.timer_ok"),
            at(248.0, 19.0, 48.0, 22.0),
            notchneik_core::t!("OK", "Xong"),
            None,
            PillStyle::Primary(color),
        )
        .clicked
    {
        st.cmds.push(Command::Clock(ClockCmd::ResetTimer));
        st.cmds.push(Command::DismissPeek);
    }
}

/// "Time's up · 09:30": giờ của tác vụ, kể cả sau khi báo lại Snooze (D77).
pub fn times_up_label(task: &Task) -> String {
    match task.time {
        Some(m) => format!("{TIMES_UP} · {}", fmt_time(m)),
        None => TIMES_UP.to_string(),
    }
}

/// Thông báo "Time's up" của một tác vụ (đặc tả 6.4, D75), 310×60: đồng hồ
/// theo màu danh sách, tiêu đề, "Time's up · 09:30", cùng nút Snooze và Done.
pub fn draw_task_peek(ui: &mut Ui, st: &mut AppState, body: Rect, id: u64) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let todo = &st.store.todo;
    let Some(task) = todo.task(id) else {
        return;
    };
    let color = todo.list(task.list).color.color();
    let badge_c = Point::new(body.x + 30.0, body.y + 30.0);
    ui.c.fill_circle_glow(badge_c, 21.0, color.with_alpha(0.24));
    ui.c.fill_circle(badge_c, 16.0, color.with_alpha(0.16));
    ui.c.stroke_circle(badge_c, 16.0, color.with_alpha(0.32), 1.0);
    ui.c.icon(Icon::Clock, Rect::from_center(badge_c, 17.0, 17.0), color);
    let title = TextStyle::new(13.0).weight(Weight::Semibold);
    ui.c.text(&task.title, at(52.0, 12.0, 128.0, 18.0), &title);
    let sub = times_up_label(task);
    ui.c.text(&sub, at(52.0, 31.0, 128.0, 14.0), &TextStyle::new(11.5).color(palette::TEXT_DIM));
    let snooze = ui.pill(wid("peek.snooze"), at(184.0, 19.0, 66.0, 22.0), &SNOOZE, None, PillStyle::Neutral);
    if snooze.clicked {
        st.cmds.push(Command::Todo(TodoCmd::Snooze(id)));
    }
    let done = ui.pill(
        wid("peek.done"),
        at(254.0, 19.0, 46.0, 22.0),
        &DONE,
        None,
        PillStyle::Primary(color),
    );
    if done.clicked {
        st.cmds.push(Command::Todo(TodoCmd::Check(id)));
    }
}

/// Bán kính đĩa xoay (dp) và số vòng mỗi giây khi đang phát nhạc.
const DISC_R: f32 = 9.0;
const DISC_TURNS_PER_S: f64 = 1.0 / 8.0;

/// Vẽ một đĩa than màu đen xoay tròn căn giữa tại `c` với bán kính `r`.
pub fn draw_vinyl_disc(ui: &mut Ui, c: Point, r: f32, playing: bool, now: f64) {
    let turn = if playing {
        (now * DISC_TURNS_PER_S).rem_euclid(1.0) as f32
    } else {
        0.0
    };
    if playing {
        ui.request_live_fps(24.0);
    }
    ui.c.fill_circle(c, r, Color::hex(0x0E1118));
    ui.c.stroke_circle(c, r - 0.4, Color::white(0.24), 0.8);
    ui.c.stroke_circle(c, r * 0.76, Color::white(0.11), 0.6);
    ui.c.stroke_circle(c, r * 0.56, Color::white(0.11), 0.6);
    ui.c.arc(c, r * 0.68, turn, 0.14, Color::white(0.36), 1.2);
    ui.c.arc(c, r * 0.68, (turn + 0.5).rem_euclid(1.0), 0.14, Color::white(0.36), 1.2);
    ui.c.fill_circle(c, r * 0.34, palette::AURORA_INDIGO);
    ui.c.fill_circle(c, (r * 0.12).max(1.0), Color::hex(0x05070B));
}

/// Kiểm tra xem phiên phát có ảnh bìa bài hát thật không. Khi một trang web
/// trong trình duyệt không công bố siêu dữ liệu (không có nghệ sĩ hay album, hoặc
/// không có tiêu đề), Chromium thường gửi biểu tượng của chính trình duyệt làm ảnh thu nhỏ.
fn has_track_art(m: &crate::state::MediaSession) -> bool {
    if m.art.is_none() || m.untitled {
        return false;
    }
    if notchneik_core::nowplaying::is_browser(&m.app_id) && m.artist.trim().is_empty() && m.album.trim().is_empty() {
        return false;
    }
    true
}

/// Vẽ ảnh bìa hình tròn đang xoay hoặc đĩa than nếu không có ảnh bìa.
fn draw_closed_disc(ui: &mut Ui, m: &crate::state::MediaSession, c: Point, now: f64) {
    let playing = m.is_playing();
    let turn = if playing {
        (now * DISC_TURNS_PER_S).rem_euclid(1.0) as f32
    } else {
        0.0
    };
    let angle = turn * std::f32::consts::TAU;
    if playing {
        ui.request_live_fps(24.0);
    }
    match m.art.as_ref().filter(|_| has_track_art(m)) {
        Some(img) => {
            if playing {
                let glow = m.art_color.unwrap_or(palette::AURORA_CYAN).with_alpha(0.24);
                ui.c.fill_circle_glow(c, DISC_R + 3.0, glow);
            }
            ui.c.image_circle_rotated(img, c, DISC_R, angle);
            ui.c.stroke_circle(c, DISC_R - 0.5, Color::white(0.22), 1.0);
            ui.c.fill_circle(c, 1.6, Color::hex(0x090C12));
            ui.c.stroke_circle(c, 1.6, Color::white(0.35), 0.6);
        }
        None => draw_vinyl_disc(ui, c, DISC_R, playing, now),
    }
}

/// Khung ảnh bìa/thumbnail trên notch đóng và bán kính bo góc (dùng cho hiệu ứng bay chuyển tiếp).
pub fn closed_art_rect(st: &AppState, body: Rect) -> Option<(Rect, f32)> {
    let cy = body.center().y;
    if let Some(m) = closed_video(st) {
        if m.art.is_some() {
            return Some((
                Rect::new(body.x + 10.0, cy - CLOSED_THUMB.1 / 2.0, CLOSED_THUMB.0, CLOSED_THUMB.1),
                5.0,
            ));
        }
        return None;
    }
    let m = st.media.as_ref().filter(|m| !m.is_video())?;
    if has_track_art(m) {
        Some((Rect::from_center(Point::new(body.x + 20.0, cy), DISC_R * 2.0, DISC_R * 2.0), DISC_R))
    } else {
        None
    }
}

/// Notch khi đóng (mục 5.6): khi đang quay GIF sẽ hiện viên thuốc ghi hình
/// (chấm đỏ nhấp nháy, MM:SS, nút Tạm dừng/Tiếp tục và Dừng).
pub fn draw_closed(ui: &mut Ui, st: &mut AppState, body: Rect) {
    if body.h < 16.0 {
        return;
    }
    let cy = body.center().y;
    if st.recording.active {
        let paused = st.recording.paused;
        let pulse = if paused {
            0.85
        } else {
            0.45 + 0.55 * ((st.now * 3.8).sin() * 0.5 + 0.5) as f32
        };
        let dot_col = if paused { palette::YELLOW } else { palette::RED };
        let dot_c = Point::new(body.x + 18.0, cy);
        if !paused {
            ui.c.fill_circle_glow(dot_c, 7.5, dot_col.with_alpha(0.32 * pulse));
        }
        ui.c.fill_circle(dot_c, 4.2, dot_col.with_alpha(pulse));
        let timer = crate::pages::recorder::format_record_time(st.recording.elapsed_s);
        ui.c.text(
            &timer,
            Rect::new(body.x + 28.0, body.y, (body.w - 56.0).max(40.0), body.h),
            &TextStyle::new(13.0)
                .weight(Weight::Semibold)
                .tabular()
                .color(palette::TEXT)
                .center(),
        );
        ui.c.icon(
            Icon::Video,
            Rect::from_center(Point::new(body.right() - 18.0, cy), 12.0, 12.0),
            dot_col,
        );
        if !paused {
            ui.request_live_fps(12.0);
        }
        return;
    }
    if !st.hide_music_art {
        match closed_video(st) {
            Some(m) => {
                let r = Rect::new(body.x + 10.0, cy - CLOSED_THUMB.1 / 2.0, CLOSED_THUMB.0, CLOSED_THUMB.1);
                match &m.art {
                    Some(img) => ui.c.image(img, r, 5.0),
                    None => ui.c.fill_rrect(r, 5.0, palette::SURFACE),
                }
            }
            None => match st.media.as_ref() {
                Some(m) if !m.is_video() => draw_closed_disc(ui, m, Point::new(body.x + 20.0, cy), st.now),
                _ => draw_battery_ring(ui, &st.power, Point::new(body.x + 20.0, cy)),
            },
        }
    } else if st.media.is_none() {
        draw_battery_ring(ui, &st.power, Point::new(body.x + 20.0, cy));
    }
    // Giờ (hoặc ngày và giờ, D126) / tên bài hát / lời bài hát nằm giữa phần trái và bộ cân bằng âm thanh bên phải.
    let left = closed_side(st);
    let right = CLOSED_SIDE;
    let box_w = (body.w - left - right).max(0.0);
    let text_box = Rect::new(body.x + left, body.y, box_w, body.h);
    let style = closed_style_for(st.closed_title.showing_lyric);
    let (active_words, needs_word_fps) = prepare_closed_word_sync(ui, st, &style);
    let elapsed = st.now - st.closed_title.fade_at;
    let prev_snap = if active_words.is_some() {
        Some(ui.c.set_text_snap(false))
    } else {
        None
    };
    if let Some(prev) = st
        .closed_title
        .prev
        .as_deref()
        .filter(|_| (0.0..CLOSED_TITLE_FADE_S).contains(&elapsed))
    {
        let t = (elapsed / CLOSED_TITLE_FADE_S).clamp(0.0, 1.0) as f32;
        let pivot = text_box.center();
        ui.c.clip(text_box);
        // Chữ cũ trượt lên, thu nhẹ và mờ nhanh hơn một nhịp.
        let out_e = ease_out_cubic((t / 0.65).clamp(0.0, 1.0));
        let alpha_out = (1.0 - (t / 0.58).clamp(0.0, 1.0)).powi(2);
        if alpha_out > 0.005 {
            let xf_out = scale_translate(pivot, 1.0 - 0.06 * out_e, -CLOSED_TITLE_SLIDE_DP * out_e);
            ui.c.layered(text_box, alpha_out, xf_out, |c| c.text(prev, text_box, &style));
        }
        // Chữ mới trễ nhẹ 12%, trượt từ dưới lên và phóng nhẹ về 100%.
        let t_in = ((t - 0.12) / 0.88).clamp(0.0, 1.0);
        let in_e = ease_out_cubic(t_in);
        let alpha_in = smoothstep(t_in);
        if alpha_in > 0.005 {
            let xf_in = scale_translate(pivot, 0.94 + 0.06 * in_e, CLOSED_TITLE_SLIDE_DP * (1.0 - in_e));
            ui.c.layered(text_box, alpha_in, xf_in, |c| {
                if let Some((ref clips, line_w)) = active_words {
                    draw_closed_word_line(c, text_box, &style, &st.closed_title.shown, line_w, clips);
                } else {
                    c.text(&st.closed_title.shown, text_box, &style);
                }
            });
        }
        ui.c.unclip();
        ui.request_anim();
    } else if let Some((ref clips, line_w)) = active_words {
        draw_closed_word_line(ui.c, text_box, &style, &st.closed_title.shown, line_w, clips);
    } else {
        let text = closed_label(st);
        let clocks = closed_clock_badges(st);
        if clocks.is_empty() {
            ui.c.text(&text, text_box, &style);
        } else {
            draw_closed_with_clocks(ui, text_box, &text, &style, &clocks, cy);
        }
    }
    if let Some(snap) = prev_snap {
        ui.c.set_text_snap(snap);
    }
    if needs_word_fps {
        ui.request_live_fps(30.0);
    }
    if st.settings.closed_song_title && !st.closed_title.last_title.is_empty() && st.media.as_ref().is_none_or(|m| !m.is_playing()) {
        ui.request_live_fps(2.0);
    }
    if let Some(m) = st.media.as_ref().filter(|_| st.settings.equalizer) {
        let eq_col = if m.is_playing() {
            let base = m.art_color.unwrap_or(palette::AURORA_SKY);
            Color::lerp(base, Color::white(1.0), 0.20).with_alpha(0.95)
        } else {
            Color::white(0.75)
        };
        draw_equalizer(ui, Point::new(body.right() - 19.0, cy), m.is_playing(), st.now, eq_col);
    }
}

/// Phần chiếm ở mỗi bên của notch khi đóng cho pin và bộ cân bằng âm thanh.
pub const CLOSED_SIDE: f32 = 30.0;
/// Tương tự khi có ảnh thu nhỏ của video, và kích thước của ảnh đó.
pub const CLOSED_VIDEO_SIDE: f32 = 52.0;
const CLOSED_THUMB: (f32, f32) = (35.5, 20.0);
/// Chiều rộng mặc định và tối đa của notch khi đóng.
pub const CLOSED_W: f32 = 150.0;
pub const CLOSED_MAX_W: f32 = 420.0;
/// Chiều rộng tối đa khi hiển thị dòng lời bài hát trên notch đóng.
pub const CLOSED_LYRIC_MAX_W: f32 = 460.0;
/// Thời gian giữ tên bài cũ khi đổi bài để không nháy về ngày giờ.
const TRACK_SWITCH_GRACE_S: f64 = 1.6;
/// Thời lượng và biên độ trượt dọc khi crossfade tên bài trên notch đóng.
const CLOSED_TITLE_FADE_S: f64 = 0.42;
const CLOSED_TITLE_SLIDE_DP: f32 = 12.0;

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn scale_translate(pivot: Point, scale: f32, dy: f32) -> windows::Foundation::Numerics::Matrix3x2 {
    crate::gfx::scale_about(pivot, scale) * windows::Foundation::Numerics::Matrix3x2::translation(0.0, dy)
}

/// Video có ảnh thu nhỏ hiển thị trên notch khi đóng, nếu cài đặt cho phép
/// (D161). Giữa video này và video tiếp theo vẫn giữ nguyên chỗ trống, để notch
/// không bị co vào rồi giãn ra.
fn closed_video(st: &AppState) -> Option<&crate::state::MediaSession> {
    st.media
        .as_ref()
        .filter(|m| st.settings.video_thumb && m.is_video() && (m.art.is_some() || m.video_pending))
}

/// Khoảng chừa lại ở mỗi bên chữ trên notch khi đóng.
pub fn closed_side(st: &AppState) -> f32 {
    if closed_video(st).is_some() {
        CLOSED_VIDEO_SIDE
    } else {
        CLOSED_SIDE
    }
}

fn clock_label(st: &AppState) -> String {
    let time = winfmt::time_short(&st.local, st.settings.time_format);
    if st.settings.clock_date {
        let date = winfmt::date_long(&st.local, st.settings.date_format);
        if st.settings.lunar_closed {
            let l = notchneik_core::lunar::solar_to_lunar(notchneik_core::datetime::Date {
                year: st.local.year,
                month: st.local.month,
                day: st.local.day,
            });
            format!("{date} ({}) · {time}", notchneik_core::lunar::format_short(l))
        } else {
            format!("{date} · {time}")
        }
    } else {
        time
    }
}

/// Dòng lời bài hát đang hát theo thời gian thực khi bật `closed_lyrics`.
pub fn current_closed_lyric(st: &AppState) -> Option<String> {
    if !st.settings.closed_lyrics {
        return None;
    }
    let m = st.media.as_ref().filter(|m| m.is_playing())?;
    if st.lyrics.status != crate::state::LyricsStatus::Found || st.lyrics.track_key != m.track_key {
        return None;
    }
    let lyrics = st.lyrics.lyrics.as_ref().filter(|l| l.synced && !l.is_empty())?;
    let pos = crate::pages::lyrics::sync_time_with_offset(m.timeline.position_at(st.now), st.settings.lyrics_sync_offset);
    let idx = lyrics.line_index_at(pos)?;
    let line = lyrics.lines.get(idx)?.text.trim();
    (!line.is_empty()).then(|| line.to_string())
}

fn closed_words_key(track_key: &str, line_idx: usize, text: &str, words: &[notchneik_core::lrc::LyricWord]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    track_key.hash(&mut h);
    line_idx.hash(&mut h);
    text.hash(&mut h);
    words.len().hash(&mut h);
    for w in words {
        w.text.hash(&mut h);
    }
    h.finish()
}

/// Tính vùng clip từng từ cho câu hát hiện tại trên notch đóng (dùng bộ đệm để
/// không hit-test DirectWrite lặp lại mỗi khung hình).
fn prepare_closed_word_sync(ui: &mut Ui, st: &mut AppState, style: &TextStyle) -> (Option<(Vec<Rect>, f32)>, bool) {
    if !st.closed_title.showing_lyric {
        return (None, false);
    }
    let Some(idx) = st.closed_title.lyric_line_idx else {
        return (None, false);
    };
    let Some(m) = st.media.as_ref() else {
        return (None, false);
    };
    if st.lyrics.status != crate::state::LyricsStatus::Found || st.lyrics.track_key != m.track_key {
        return (None, false);
    }
    let Some(line) = st
        .lyrics
        .lyrics
        .as_ref()
        .and_then(|l| l.lines.get(idx))
        .filter(|l| !l.words.is_empty())
    else {
        return (None, false);
    };
    let ct = &mut st.closed_title;
    let key = closed_words_key(&st.lyrics.track_key, idx, &ct.shown, &line.words);
    if ct.lyric_words_key != key || ct.lyric_word_boxes.len() != line.words.len() {
        let ranges = crate::pages::lyrics::word_utf16_ranges(&ct.shown, &line.words);
        ct.lyric_word_boxes = ui.c.measure_word_ranges(&ct.shown, style, 10_000.0, &ranges);
        ct.lyric_word_line_w = ui.c.measure(&ct.shown, style, 10_000.0).0;
        ct.lyric_words_key = key;
    }
    if ct.lyric_word_boxes.is_empty() {
        return (None, false);
    }
    let t = ct.lyric_time_s;
    let clips = crate::pages::lyrics::word_clip_rects(&line.words, &ct.lyric_word_boxes, t);
    let last_end = line.words.last().map(|w| w.time_s + w.duration_s).unwrap_or(0.0);
    let needs_fps = m.is_playing() && t <= last_end + 0.05;
    (Some((clips, ct.lyric_word_line_w)), needs_fps)
}

/// Vẽ một dòng lời bài hát trên notch đóng với hiệu ứng tô sáng khớp từng từ.
fn draw_closed_word_line(c: &mut crate::gfx::Canvas<'_>, text_box: Rect, style: &TextStyle, text: &str, line_w: f32, clips: &[Rect]) {
    c.text(text, text_box, &style.color(palette::TEXT.with_alpha(0.48)));
    let text_x = text_box.x + ((text_box.w - line_w) / 2.0).max(0.0);
    for cr in clips {
        let x0 = (text_x + cr.x - 0.5).max(text_box.x);
        let x1 = (text_x + cr.right() + 0.5).min(text_box.right());
        if x1 > x0 {
            c.clip(Rect::new(x0, text_box.y, x1 - x0, text_box.h));
            c.text(text, text_box, &style.color(palette::TEXT));
            c.unclip();
        }
    }
}

/// Lấy dòng lời bài hát bằng `LyricClock` mượt (nhận biết tạm dừng & playback_rate).
fn tick_closed_lyric(st: &mut AppState) -> Option<(usize, f64, String)> {
    if !st.settings.closed_lyrics {
        return None;
    }
    let m = st.media.as_ref()?;
    if st.closed_title.lyric_track_key != m.track_key {
        st.closed_title.lyric_track_key = m.track_key.clone();
        st.closed_title.lyric_clock.reset();
        st.closed_title.lyric_words_key = 0;
        st.closed_title.lyric_word_boxes.clear();
        st.closed_title.lyric_word_line_w = 0.0;
    }
    let pos = m.timeline.position_at(st.now);
    let smooth_t = st.closed_title.lyric_clock.tick(st.now, pos, m.is_playing(), m.timeline.rate);
    if !m.is_playing() || st.lyrics.status != crate::state::LyricsStatus::Found || st.lyrics.track_key != m.track_key {
        return None;
    }
    let lyrics = st.lyrics.lyrics.as_ref().filter(|l| l.synced && !l.is_empty())?;
    let t = crate::pages::lyrics::sync_time_with_track_offset(smooth_t, st.settings.lyrics_sync_offset, st.lyrics.track_offset_s);
    let idx = lyrics.line_index_at(t)?;
    let line = lyrics.lines.get(idx)?.text.trim();
    (!line.is_empty()).then(|| (idx, t, line.to_string()))
}

/// Khoảng chờ (ms) tới đúng dòng lời bài hát kế tiếp để đặt timer đánh thức
/// hạt nhân, giữ CPU ~0% giữa hai câu hát trên Notch đóng.
pub fn next_closed_lyric_wait_ms(st: &AppState) -> Option<u32> {
    if !st.settings.closed_lyrics {
        return None;
    }
    let m = st.media.as_ref().filter(|m| m.is_playing())?;
    let rate = notchneik_core::timeline::usable_rate(m.timeline.rate);
    if rate <= 0.0 || st.lyrics.status != crate::state::LyricsStatus::Found || st.lyrics.track_key != m.track_key {
        return None;
    }
    let lyrics = st.lyrics.lyrics.as_ref().filter(|l| l.synced && !l.is_empty())?;
    let raw_t = m.timeline.position_at(st.now);
    let t = crate::pages::lyrics::sync_time_with_track_offset(raw_t, st.settings.lyrics_sync_offset, st.lyrics.track_offset_s);
    let next_s = lyrics.next_change_after(t)?;
    let wait_s = ((next_s - t) / rate).max(0.0);
    Some((wait_s * 1000.0).ceil().clamp(16.0, 60_000.0) as u32)
}

/// Cập nhật nhãn notch đóng với lời bài hát trực tiếp (nếu bật và có lời đồng
/// bộ), thời gian giữ tên bài khi chuyển bài, và chỉ chạy hiệu ứng crossfade
/// khi liên quan đến lời/tên bài hát (không chạy khi chỉ đổi giờ/phút).
pub fn update_closed_title(st: &mut AppState) {
    let clock_text = clock_label(st);
    let (target, is_dynamic, is_lyric) = if let Some((idx, t, line)) = tick_closed_lyric(st) {
        st.closed_title.lyric_line_idx = Some(idx);
        st.closed_title.lyric_time_s = t;
        if st.settings.closed_song_title {
            if let Some(title) = st
                .media
                .as_ref()
                .filter(|m| !m.title.trim().is_empty())
                .map(|m| m.title.trim().to_string())
            {
                st.closed_title.last_title = title;
                st.closed_title.last_playing_at = st.now;
            }
        }
        (line, true, true)
    } else if st.settings.closed_song_title {
        st.closed_title.lyric_line_idx = None;
        if let Some(title) = st
            .media
            .as_ref()
            .filter(|m| m.is_playing() && !m.title.trim().is_empty())
            .map(|m| m.title.trim().to_string())
        {
            st.closed_title.last_title = title.clone();
            st.closed_title.last_playing_at = st.now;
            (title, true, false)
        } else if !st.closed_title.last_title.is_empty()
            && st.now >= st.closed_title.last_playing_at
            && st.now - st.closed_title.last_playing_at < TRACK_SWITCH_GRACE_S
        {
            (st.closed_title.last_title.clone(), true, false)
        } else {
            st.closed_title.last_title.clear();
            (clock_text, false, false)
        }
    } else {
        st.closed_title.lyric_line_idx = None;
        st.closed_title.last_title.clear();
        (clock_text, false, false)
    };

    let was_dynamic = st.closed_title.showing_song;
    st.closed_title.showing_song = is_dynamic;
    st.closed_title.showing_lyric = is_lyric;

    if st.closed_title.shown.is_empty() {
        st.closed_title.shown = target;
        st.closed_title.prev = None;
    } else if st.closed_title.shown != target {
        if was_dynamic || is_dynamic {
            let prev = std::mem::replace(&mut st.closed_title.shown, target);
            st.closed_title.prev = Some(prev);
            st.closed_title.fade_at = st.now;
        } else {
            st.closed_title.shown = target;
            st.closed_title.prev = None;
        }
    } else if st.closed_title.prev.is_some() && st.now - st.closed_title.fade_at >= CLOSED_TITLE_FADE_S {
        st.closed_title.prev = None;
    }
}

/// Văn bản của notch khi đóng: lời bài hát đang hát (nếu bật `closed_lyrics`),
/// tên bài hát đang phát (nếu bật `closed_song_title`), hoặc ngày giờ (`clock_date`, D126).
pub fn closed_label(st: &AppState) -> String {
    if !st.closed_title.shown.is_empty() {
        return st.closed_title.shown.clone();
    }
    if let Some(line) = current_closed_lyric(st) {
        return line;
    }
    if st.settings.closed_song_title {
        if let Some(m) = st.media.as_ref().filter(|m| m.is_playing() && !m.title.trim().is_empty()) {
            return m.title.trim().to_string();
        }
    }
    clock_label(st)
}

const CLOSED_CLOCK_GAP: f32 = 8.0;
const CLOSED_CLOCK_ICON: f32 = 11.0;
const CLOSED_CLOCK_ICON_PAD: f32 = 3.0;
const CLOSED_CLOCK_LEAD: f32 = CLOSED_CLOCK_GAP + CLOSED_CLOCK_ICON + CLOSED_CLOCK_ICON_PAD;

/// Danh sách các huy hiệu bộ đếm đang chạy song song trên thanh Notch đóng.
pub fn closed_clock_badges(st: &AppState) -> Vec<(Icon, Color, String)> {
    if st.closed_title.showing_lyric {
        return Vec::new();
    }
    st.clocks
        .closed_items(&st.pomodoro, st.wall)
        .into_iter()
        .map(|(choice, txt)| {
            let icon = crate::pages::pomodoro::choice_icon(choice, st.pomodoro.phase);
            let col = crate::pages::pomodoro::choice_accent(choice, st.pomodoro.phase);
            (icon, col, txt)
        })
        .collect()
}

/// Độ rộng cộng thêm trên thanh Notch đóng để chứa các bộ đếm chạy song song.
pub fn closed_clocks_extra_w(c: &mut crate::gfx::Canvas<'_>, st: &AppState) -> f32 {
    let badges = closed_clock_badges(st);
    if badges.is_empty() {
        return 0.0;
    }
    let style = closed_style().align(crate::gfx::Align::Left);
    badges
        .iter()
        .map(|(_, _, txt)| CLOSED_CLOCK_LEAD + c.measure(txt, &style, 10_000.0).0)
        .sum()
}

fn draw_closed_with_clocks(ui: &mut Ui, text_box: Rect, text: &str, style: &TextStyle, clocks: &[(Icon, Color, String)], cy: f32) {
    let left_st = style.align(crate::gfx::Align::Left);
    let count_st = closed_style().align(crate::gfx::Align::Left);
    let base_w = ui.c.measure(text, &left_st, 10_000.0).0;
    let badge_ws: Vec<f32> = clocks.iter().map(|(_, _, t)| ui.c.measure(t, &count_st, 10_000.0).0).collect();
    let extras_w: f32 = badge_ws.iter().map(|w| CLOSED_CLOCK_LEAD + *w).sum();
    let total_w = base_w + extras_w;
    let mut x = (text_box.center().x - total_w / 2.0).max(text_box.x);
    ui.c.clip(text_box);
    let avail_base = (text_box.right() - extras_w - x).max(0.0);
    let drawn_base = base_w.min(avail_base);
    ui.c.text(text, Rect::new(x, text_box.y, drawn_base + 2.0, text_box.h), &left_st);
    x += drawn_base;
    for ((icon, col, txt), &cw) in clocks.iter().zip(&badge_ws) {
        let ic = Point::new(x + CLOSED_CLOCK_GAP + CLOSED_CLOCK_ICON / 2.0, cy);
        ui.c.icon(*icon, Rect::from_center(ic, CLOSED_CLOCK_ICON, CLOSED_CLOCK_ICON), *col);
        let tx = x + CLOSED_CLOCK_LEAD;
        ui.c.text(txt, Rect::new(tx, text_box.y, cw + 2.0, text_box.h), &count_st.color(*col));
        x = tx + cw;
    }
    ui.c.unclip();
}

pub fn closed_style() -> TextStyle {
    TextStyle::headline().color(palette::TEXT).center().tabular()
}

pub fn closed_style_for(lyric: bool) -> TextStyle {
    if lyric {
        TextStyle::new(13.0).weight(Weight::Medium).color(palette::TEXT).center()
    } else {
        closed_style()
    }
}

/// Chiều rộng của notch khi đóng cho văn bản rộng `text_w` dp với lề trái `side`,
/// lề phải [`CLOSED_SIDE`] và giới hạn tối đa `max_w`.
pub fn closed_width_max(text_w: f32, side: f32, max_w: f32) -> f32 {
    let w = text_w.ceil() + side + CLOSED_SIDE + 16.0;
    if w.is_finite() {
        w.clamp(CLOSED_W, max_w)
    } else {
        CLOSED_W
    }
}

/// Chiều rộng của notch khi đóng cho văn bản rộng `text_w` dp với lề trái `side`
/// và lề phải [`CLOSED_SIDE`]: tránh tạo khoảng trống thừa bên phải khi hiện
/// ảnh thu nhỏ video bên trái.
#[cfg(test)]
pub fn closed_width(text_w: f32, side: f32) -> f32 {
    closed_width_max(text_w, side, CLOSED_MAX_W)
}

/// Thanh và hộp giá trị của HUD âm lượng hoặc độ sáng, tùy theo độ rộng của
/// giá trị: hộp giãn theo nó ("Silencio") và thanh ngắn lại tương ứng, để
/// HUD luôn giữ tổng chiều rộng 220.
fn hud_value_layout(value_w: f32) -> (f32, f32) {
    let value = value_w.ceil().max(40.0);
    (166.0 - value, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_without_metadata_uses_vinyl_instead_of_app_icon() {
        let img = crate::gfx::ImageData::new(4, 4, vec![0; 4 * 4 * 4]);
        let make = |app_id: &str, artist: &str, album: &str, untitled: bool| crate::state::MediaSession {
            app_id: app_id.to_string(),
            app_name: app_id.to_string(),
            title: "NhacCuaTui".to_string(),
            artist: artist.to_string(),
            album: album.to_string(),
            art: Some(img.clone()),
            art_color: None,
            timeline: Default::default(),
            can_prev: true,
            can_next: true,
            can_play_pause: true,
            can_seek: true,
            reported_video: false,
            untitled,
            video_pending: false,
            track_key: "k".to_string(),
        };
        assert!(!has_track_art(&make("Chrome", "", "", false)));
        assert!(has_track_art(&make("Chrome", "Artist", "", false)));
        assert!(!has_track_art(&make("Chrome", "Artist", "", true)));
        assert!(has_track_art(&make("Spotify.exe", "", "", false)));
    }

    #[test]
    fn the_closed_notch_makes_room_for_the_thumbnail() {
        assert_eq!(closed_width(38.0, CLOSED_VIDEO_SIDE), CLOSED_W);
        assert_eq!(
            closed_width(180.0, CLOSED_VIDEO_SIDE),
            180.0 + CLOSED_VIDEO_SIDE + CLOSED_SIDE + 16.0
        );
        let mut st = AppState::new(Default::default(), Default::default());
        assert_eq!(closed_side(&st), CLOSED_SIDE);
        let play = |json: &str, st: &mut AppState| match crate::sim::parse(json) {
            Some(crate::events::AppEvent::Media(m)) => st.media = m,
            other => panic!("{other:?}"),
        };
        play(r#"{"media":{"title":"Un vídeo","duration":100,"art":"wide"}}"#, &mut st);
        assert_eq!(closed_side(&st), CLOSED_VIDEO_SIDE);
        st.settings.equalizer = false;
        assert_eq!(closed_side(&st), CLOSED_VIDEO_SIDE, "không phụ thuộc vào bộ cân bằng âm thanh");
        st.settings.video_thumb = false;
        assert_eq!(closed_side(&st), CLOSED_SIDE, "khi tắt thì hiện pin");
        st.settings.video_thumb = true;
        play(r#"{"media":{"title":"Un vídeo","video":true}}"#, &mut st);
        assert_eq!(closed_side(&st), CLOSED_SIDE, "không có ảnh thu nhỏ thì hiện pin");
        play(r#"{"media":{"title":"Canción","art":"square"}}"#, &mut st);
        assert_eq!(closed_side(&st), CLOSED_SIDE, "một bài hát, như bình thường");
    }

    #[test]
    fn the_closed_notch_widens_only_for_a_long_text() {
        assert_eq!(closed_width(38.0, CLOSED_SIDE), CLOSED_W, "giờ vẫn vừa trong kích thước mặc định");
        assert_eq!(closed_width(180.0, CLOSED_SIDE), 180.0 + 2.0 * CLOSED_SIDE + 16.0);
        assert_eq!(closed_width(900.0, CLOSED_SIDE), CLOSED_MAX_W, "tên bài quá dài được giới hạn");
        assert_eq!(closed_width(f32::NAN, CLOSED_SIDE), CLOSED_W);
    }

    #[test]
    fn closed_label_shows_song_title_only_when_enabled_and_playing() {
        let mut st = AppState::new(Default::default(), Default::default());
        st.local = notchneik_core::datetime::LocalDateTime {
            year: 2026,
            month: 12,
            day: 24,
            hour: 17,
            minute: 20,
            second: 0,
        };
        let clock = closed_label(&st);
        let mut media = match crate::sim::parse(r#"{"media":{"title":"Test Song","duration":100}}"#) {
            Some(crate::events::AppEvent::Media(Some(m))) => m,
            other => panic!("{other:?}"),
        };
        media.timeline.playing = true;
        st.media = Some(media);
        assert_eq!(closed_label(&st), clock, "mặc định tắt nên vẫn hiện giờ");

        st.settings.closed_song_title = true;
        st.now = 10.0;
        update_closed_title(&mut st);
        assert_eq!(closed_label(&st), "Test Song");

        // Tạm dừng ngắn giữa 2 bài: vẫn giữ tên bài cũ thay vì nháy về đồng hồ.
        st.media.as_mut().unwrap().timeline.playing = false;
        st.now = 10.5;
        update_closed_title(&mut st);
        assert_eq!(closed_label(&st), "Test Song", "giữ tên bài trong khoảng chờ đổi bài");

        // Bài mới tới: crossfade thẳng từ bài cũ sang bài mới.
        st.media.as_mut().unwrap().title = "Next Song".into();
        st.media.as_mut().unwrap().timeline.playing = true;
        st.now = 10.8;
        update_closed_title(&mut st);
        assert_eq!(st.closed_title.prev.as_deref(), Some("Test Song"));
        assert_eq!(st.closed_title.shown, "Next Song");

        // Tạm dừng quá thời gian chờ: quay về giờ.
        st.media.as_mut().unwrap().timeline.playing = false;
        st.now = 13.0;
        update_closed_title(&mut st);
        assert_eq!(closed_label(&st), clock, "tạm dừng lâu thì quay về giờ");
    }

    #[test]
    fn a_long_value_shortens_the_bar() {
        assert_eq!(hud_value_layout(20.0), (126.0, 40.0), "một con số vừa vặn như bình thường");
        let (track, value) = hud_value_layout(46.0);
        assert!(value >= 46.0 && (track + value - 166.0).abs() < 1e-3, "{track} {value}");
    }
    use notchneik_core::datetime::LocalDateTime;

    #[test]
    fn times_up_shows_the_task_time_even_after_a_snooze() {
        let snoozed = LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 9,
            minute: 41,
            second: 0,
        };
        let mut task = Task {
            time: Some(9 * 60 + 30),
            snoozed_until: Some(snoozed),
            alerted: Some(snoozed),
            ..Default::default()
        };
        assert_eq!(times_up_label(&task), "It's time · 09:30");
        task.time = None;
        assert_eq!(times_up_label(&task), "It's time");
    }

    #[test]
    fn volume_text() {
        use crate::state::HudKind;
        assert_eq!(hud_value(&HudKind::Volume { level: 45, muted: false }), "45");
        assert_eq!(hud_value(&HudKind::Volume { level: 45, muted: true }), "Mute");
        assert_eq!(hud_value(&HudKind::Brightness(70)), "70");
        assert_eq!(hud_value(&HudKind::CapsLock(true)), "Caps Lock on");
        assert_eq!(hud_value(&HudKind::CapsLock(false)), "Caps Lock off");
        let lang = HudKind::Language {
            short: "ENG".into(),
            layout: "English".into(),
        };
        assert_eq!(hud_value(&lang), "ENG");
    }

    #[test]
    fn system_texts_follow_the_spec() {
        let t = |k: PeekKind| system_peek_text(&k);
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            t(PeekKind::Charger {
                charging: true,
                percent: Some(64)
            }),
            pair("Charging", "64%")
        );
        assert_eq!(
            t(PeekKind::Charger {
                charging: false,
                percent: Some(64)
            }),
            pair("On battery", "64%")
        );
        assert_eq!(
            t(PeekKind::Charger {
                charging: true,
                percent: None
            }),
            pair("Charging", "")
        );
        let buds = PeekKind::Headphones {
            name: "Test Buds".into(),
            battery: Some(80),
        };
        assert_eq!(t(buds), pair("Test Buds", "Connected"));
        let low = PeekKind::LowBattery {
            name: "Mouse".into(),
            kind: notchneik_core::devices::DeviceKind::Mouse,
            percent: 12,
        };
        assert_eq!(t(low), pair("Mouse", "Low battery · 12%"));
        assert_eq!(
            t(PeekKind::Network { online: false, name: None }),
            pair("No internet", "Connection lost")
        );
        let wifi = PeekKind::Network {
            online: true,
            name: Some("TestNet".into()),
        };
        assert_eq!(t(wifi), pair("Back online", "TestNet"));
        assert_eq!(t(PeekKind::Network { online: true, name: None }), pair("Back online", "Ethernet"));
    }

    #[test]
    fn clock_minute_tick_does_not_animate_closed_title() {
        let mut st = AppState::new(Default::default(), Default::default());
        st.settings.closed_song_title = true;
        st.local.hour = 20;
        st.local.minute = 58;
        st.now = 10.0;
        update_closed_title(&mut st);
        assert!(st.closed_title.prev.is_none());
        let t58 = st.closed_title.shown.clone();

        // Đồng hồ nhảy phút: cập nhật trực tiếp, không chạy crossfade.
        st.local.minute = 59;
        st.now = 70.0;
        update_closed_title(&mut st);
        assert_ne!(st.closed_title.shown, t58);
        assert!(st.closed_title.prev.is_none());

        // Chuyển từ đồng hồ sang bài hát: chạy crossfade.
        let play = |title: &str, st: &mut AppState| {
            let json = format!(r#"{{"media":{{"title":"{title}","duration":180,"playing":true}}}}"#);
            match crate::sim::parse(&json) {
                Some(crate::events::AppEvent::Media(m)) => st.media = m,
                other => panic!("{other:?}"),
            }
        };
        let t59 = st.closed_title.shown.clone();
        play("Song A", &mut st);
        st.now = 71.0;
        update_closed_title(&mut st);
        assert_eq!(st.closed_title.shown, "Song A");
        assert_eq!(st.closed_title.prev.as_deref(), Some(t59.as_str()));

        // Đổi từ bài A sang bài B: chạy crossfade.
        play("Song B", &mut st);
        st.now = 72.0;
        update_closed_title(&mut st);
        assert_eq!(st.closed_title.shown, "Song B");
        assert_eq!(st.closed_title.prev.as_deref(), Some("Song A"));
    }

    #[test]
    fn closed_lyrics_updates_with_playback_and_widens_pill() {
        let mut st = AppState::new(Default::default(), Default::default());
        st.settings.closed_lyrics = true;
        let mut media = match crate::sim::parse(r#"{"media":{"title":"Song","duration":180}}"#) {
            Some(crate::events::AppEvent::Media(Some(m))) => m,
            other => panic!("{other:?}"),
        };
        media.timeline.playing = true;
        media.timeline.position_s = 10.0;
        media.timeline.sampled_at = 0.0;
        let key = media.track_key.clone();
        st.media = Some(media);
        st.lyrics = crate::state::LyricsState {
            track_key: key,
            status: crate::state::LyricsStatus::Found,
            lyrics: Some(notchneik_core::lrc::parse_lrc("[00:05.00]First line\n[00:12.00]Second line")),
            source: "LRCLIB".into(),
            ..Default::default()
        };

        st.now = 1.0; // pos 11.0 - lag 0.0 = 11.0 -> First line
        update_closed_title(&mut st);
        assert_eq!(st.closed_title.shown, "First line");
        assert!(st.closed_title.showing_lyric);

        st.now = 3.5; // pos 13.5 - lag 0.0 = 13.5 -> Second line
        update_closed_title(&mut st);
        assert_eq!(st.closed_title.shown, "Second line");
        assert_eq!(st.closed_title.prev.as_deref(), Some("First line"));
        assert!(st.closed_title.showing_lyric);

        assert_eq!(closed_width_max(500.0, CLOSED_SIDE, CLOSED_LYRIC_MAX_W), CLOSED_LYRIC_MAX_W);
        assert!(CLOSED_LYRIC_MAX_W > CLOSED_MAX_W);

        // Khi tạm dừng, quay về giờ (không còn chế độ lyric).
        st.media.as_mut().unwrap().timeline.playing = false;
        st.now = 4.0;
        update_closed_title(&mut st);
        assert!(!st.closed_title.showing_lyric);
    }

    #[test]
    fn closed_lyrics_tracks_word_synced_time_and_clears_on_pause() {
        let mut st = AppState::new(Default::default(), Default::default());
        st.settings.closed_lyrics = true;
        let mut media = match crate::sim::parse(r#"{"media":{"title":"Karaoke","duration":180}}"#) {
            Some(crate::events::AppEvent::Media(Some(m))) => m,
            other => panic!("{other:?}"),
        };
        media.timeline.playing = true;
        media.timeline.position_s = 1.0;
        media.timeline.sampled_at = 0.0;
        let key = media.track_key.clone();
        st.media = Some(media);
        st.lyrics = crate::state::LyricsState {
            track_key: key,
            status: crate::state::LyricsStatus::Found,
            lyrics: Some(notchneik_core::lrc::parse_lrc("[00:01.00]<00:01.00>Hello <00:02.00>world")),
            source: "LRCLIB".into(),
            ..Default::default()
        };

        st.now = 0.5; // t = 1.5 -> between Hello and world
        update_closed_title(&mut st);
        assert!(st.closed_title.showing_lyric);
        assert_eq!(st.closed_title.lyric_line_idx, Some(0));
        assert!((st.closed_title.lyric_time_s - 1.5).abs() < 0.05);
        let words = st.lyrics.lyrics.as_ref().unwrap().lines[0].words.clone();
        assert_eq!(words.len(), 2);
        let boxes = vec![vec![Rect::new(0.0, 0.0, 40.0, 16.0)], vec![Rect::new(40.0, 0.0, 40.0, 16.0)]];
        let c1 = crate::pages::lyrics::word_clip_rects(&words, &boxes, st.closed_title.lyric_time_s);
        assert_eq!(c1.len(), 1);
        assert!(c1[0].w > 15.0 && c1[0].w < 30.0);

        st.now = 1.5; // t = 2.5 -> into "world"
        update_closed_title(&mut st);
        assert!((st.closed_title.lyric_time_s - 2.5).abs() < 0.05);
        let c2 = crate::pages::lyrics::word_clip_rects(&words, &boxes, st.closed_title.lyric_time_s);
        assert_eq!(c2.len(), 1);
        assert!(c2[0].w > c1[0].w);

        st.media.as_mut().unwrap().timeline.playing = false;
        st.now = 2.0;
        update_closed_title(&mut st);
        assert!(!st.closed_title.showing_lyric);
        assert_eq!(st.closed_title.lyric_line_idx, None);
    }
}
