//! Trang xem thời tiết chi tiết (`Mode::Weather`): notch mở rộng lên
//! 720×456 dp theo bố cục Bento 2 cột hiện đại với nền khí quyển theo thời tiết,
//! thẻ Hero, cung Mặt trời (Bình minh → Hoàng hôn), lưới 4 chỉ số trực quan,
//! biểu đồ đường dự báo 8 giờ tới và thanh nhiệt độ gradient 7 ngày.

use crate::commands::Command;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, Ui};
use notchneik_core::datetime::Date;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::svgpath::Seg;
use notchneik_core::todo::{weekday_name, weekday_short};
use notchneik_core::weather::{self, WeatherInfo};

const TITLE_FALLBACK: Text = Text::new("Weather", "Thời tiết");
const LOADING: Text = Text::new("Loading weather data…", "Đang tải dữ liệu thời tiết…");
const REFRESH: Text = Text::new("Refresh", "Làm mới");
const FEELS_LIKE: Text = Text::new("Feels like", "Cảm giác");
const HUMIDITY: Text = Text::new("Humidity", "Độ ẩm");
const WIND: Text = Text::new("Wind", "Gió");
const UV_INDEX: Text = Text::new("UV Index", "Chỉ số UV");
const PRESSURE: Text = Text::new("Pressure", "Áp suất");
const SUN_ARC_TITLE: Text = Text::new("Daylight", "Ánh sáng ban ngày");
const SUNRISE: Text = Text::new("Sunrise", "Bình minh");
const SUNSET: Text = Text::new("Sunset", "Hoàng hôn");
const HOURLY_TITLE: Text = Text::new("Hourly forecast", "Dự báo theo giờ");
const DAILY_TITLE: Text = Text::new("7-day forecast", "Dự báo 7 ngày tới");
const NOW_LABEL: Text = Text::new("Now", "Bây giờ");
const TODAY_LABEL: Text = Text::new("Today", "Hôm nay");
const NO_FORECAST: Text = Text::new("Click Refresh to load forecast", "Nhấn Làm mới để tải dự báo");
const HIGH_SHORT: Text = Text::new("H", "C");
const LOW_SHORT: Text = Text::new("L", "T");

const PAD: f32 = 16.0;
const CARD_R: f32 = 16.0;
const AMBER: Color = Color::hex(0xFBBF24);
const WARM_ORANGE: Color = Color::hex(0xFB923C);
const INDIGO_NIGHT: Color = Color::hex(0xA5B4FC);
const COOL_BLUE: Color = Color::hex(0x38BDF8);

/// Biểu tượng và màu đại diện theo mã thời tiết WMO và ngày/đêm.
pub fn weather_icon(code: u16, is_day: bool) -> (Icon, Color) {
    match code {
        0 => {
            if is_day {
                (Icon::Sun, AMBER)
            } else {
                (Icon::Moon, INDIGO_NIGHT)
            }
        }
        1..=3 => {
            if is_day {
                (Icon::Cloud, palette::AURORA_SKY)
            } else {
                (Icon::Moon, palette::AURORA_SKY)
            }
        }
        45 | 48 => (Icon::Cloud, palette::TEXT_DIM),
        51..=67 | 80..=82 => (Icon::CloudRain, palette::WATER),
        71..=77 | 85..=86 => (Icon::Cloud, Color::hex(0xE0F2FE)),
        95..=99 => (Icon::Bolt, palette::ORANGE),
        _ => (Icon::Cloud, palette::AURORA_SKY),
    }
}

/// Bộ màu khí quyển (gradient thẻ Hero + ánh sáng glow) theo điều kiện thời tiết.
fn atmosphere_colors(code: u16, is_day: bool) -> (Color, Color, Color) {
    match code {
        0 if is_day => (Color::hex(0x0E4D7B), Color::hex(0x1E2952), AMBER),
        0 => (Color::hex(0x131B3A), Color::hex(0x0A0E1F), INDIGO_NIGHT),
        1..=3 if is_day => (Color::hex(0x124769), Color::hex(0x17253D), COOL_BLUE),
        1..=3 => (Color::hex(0x162244), Color::hex(0x0B1122), INDIGO_NIGHT),
        45 | 48 => (Color::hex(0x273549), Color::hex(0x111827), Color::hex(0x94A3B8)),
        51..=67 | 80..=82 => (Color::hex(0x0D3B66), Color::hex(0x0F172A), palette::WATER),
        71..=77 | 85..=86 => (Color::hex(0x1D4E78), Color::hex(0x0F1B2E), Color::hex(0xE0F2FE)),
        95..=99 => (Color::hex(0x371B58), Color::hex(0x111026), palette::ORANGE),
        _ => (Color::hex(0x1A365D), Color::hex(0x0F172A), palette::AURORA_SKY),
    }
}

fn uv_color(uv: f32) -> Color {
    if uv < 3.0 {
        palette::GREEN
    } else if uv < 6.0 {
        AMBER
    } else if uv < 8.0 {
        palette::ORANGE
    } else {
        palette::RED
    }
}

fn wind_level(kmh: f32) -> &'static str {
    if kmh < 12.0 {
        notchneik_core::t!("Light breeze", "Gió nhẹ")
    } else if kmh < 28.0 {
        notchneik_core::t!("Moderate", "Gió vừa")
    } else {
        notchneik_core::t!("Strong wind", "Gió mạnh")
    }
}

fn pressure_level(hpa: f32) -> &'static str {
    if hpa < 1005.0 {
        notchneik_core::t!("Low", "Áp thấp")
    } else if hpa <= 1022.0 {
        notchneik_core::t!("Normal", "Ổn định")
    } else {
        notchneik_core::t!("High", "Áp cao")
    }
}

fn temp_gradient(lo: f32, hi: f32) -> (Color, Color) {
    let pick = |t: f32| {
        if t < 12.0 {
            Color::hex(0x60A5FA)
        } else if t < 20.0 {
            COOL_BLUE
        } else if t < 26.0 {
            AMBER
        } else if t < 32.0 {
            WARM_ORANGE
        } else {
            Color::hex(0xF87171)
        }
    };
    (pick(lo), pick(hi))
}

fn parse_iso_date(s: &str) -> Option<Date> {
    let mut parts = s.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u8>().ok()?;
    let day = parts.next()?.parse::<u8>().ok()?;
    Some(Date { year, month, day })
}

fn parse_hhmm_minutes(s: &str) -> Option<f32> {
    let (hh, mm) = s.split_once(':')?;
    let h = hh.parse::<u32>().ok()?;
    let m = mm.parse::<u32>().ok()?;
    Some((h * 60 + m) as f32)
}

fn draw_glass_card(ui: &mut Ui, r: Rect) {
    ui.c.fill_rrect(r, CARD_R, Color::rgba(1.0, 1.0, 1.0, 0.045));
    ui.c.stroke_rrect(r.inset(0.5, 0.5), CARD_R - 0.5, Color::white(0.09), 1.0);
}

pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    // Ánh sáng khí quyển dịu ở góc trên-trái theo thời tiết hiện tại.
    let (_, _, amb_col) = st.weather.as_ref().map(|w| atmosphere_colors(w.code, w.is_day)).unwrap_or((
        Color::hex(0x162235),
        Color::hex(0x0D1320),
        palette::AURORA_SKY,
    ));
    ui.c.push_rrect_mask(body, 32.0);
    ui.c.fill_circle_glow(
        Point::new(body.x + body.w * 0.24, body.y + 48.0),
        body.w * 0.48,
        amb_col.with_alpha(0.18),
    );
    ui.c.pop_shape_mask();

    // Thanh tiêu đề tối giản: tên thành phố + ngày hiện tại | nút Làm mới & Đóng dạng tròn.
    let top_y = body.y + 13.0;
    let close_r = Rect::new(body.right() - PAD - 28.0, top_y, 28.0, 28.0);
    let refresh_r = Rect::new(close_r.x - 36.0, top_y, 28.0, 28.0);

    let city_title = st
        .weather
        .as_ref()
        .map(|w| if w.city.is_empty() { TITLE_FALLBACK.get() } else { w.city.as_str() })
        .unwrap_or_else(|| TITLE_FALLBACK.get());
    let today = Date {
        year: st.local.year,
        month: st.local.month,
        day: st.local.day,
    };
    let date_sub = format!("{}, {:02}/{:02}", weekday_name(today), today.day, today.month);

    let title_st = TextStyle::new(16.5).weight(Weight::Bold).color(palette::TEXT);
    let title_w =
        ui.c.measure(city_title, &title_st, (refresh_r.x - body.x - PAD - 120.0).max(80.0))
            .0;
    ui.c.text(
        city_title,
        Rect::new(body.x + PAD + 2.0, top_y + 2.0, title_w + 4.0, 24.0),
        &title_st,
    );
    let sub_x = body.x + PAD + title_w + 12.0;
    let sub_w = (refresh_r.x - sub_x - 10.0).max(0.0);
    if sub_w > 40.0 {
        ui.c.text(
            &format!("·  {date_sub}"),
            Rect::new(sub_x, top_y + 5.0, sub_w, 20.0),
            &TextStyle::new(11.5).color(palette::TEXT_DIM),
        );
    }

    for (r, id, ico, action) in [
        (refresh_r, wid("wx.refresh"), Icon::Reset, Command::RefreshWeather),
        (close_r, wid("wx.close"), Icon::Collapse, Command::CloseWeather),
    ] {
        ui.c.fill_circle(r.center(), 13.5, Color::white(0.06));
        ui.c.stroke_circle(r.center(), 13.5, Color::white(0.10), 1.0);
        if ui.icon_button(id, r, ico, palette::TEXT_DIM, 13.0).clicked {
            st.cmds.push(action);
        }
    }

    let content = Rect::new(
        body.x + PAD,
        top_y + 38.0,
        body.w - PAD * 2.0,
        (body.bottom() - PAD - (top_y + 38.0)).max(160.0),
    );

    let Some(w) = st.weather.clone() else {
        draw_glass_card(ui, content);
        ui.c.text(
            &LOADING,
            Rect::new(content.x, content.center().y - 24.0, content.w, 20.0),
            &TextStyle::new(13.0).color(palette::TEXT_DIM).center(),
        );
        let btn_r = Rect::new(content.center().x - 56.0, content.center().y + 6.0, 112.0, 30.0);
        if ui
            .pill_button(wid("wx.retry"), btn_r, &REFRESH, Some(Icon::Reset), palette::BLUE, palette::TEXT)
            .clicked
        {
            st.cmds.push(Command::RefreshWeather);
        }
        return;
    };

    // Bố cục Bento 2 cột cân đối: trái (Hero + Cung Mặt trời + 4 chỉ số), phải (Theo giờ + 7 ngày).
    let gap = 10.0;
    let left_w = (content.w * 0.435).clamp(256.0, 304.0);
    let left_col = Rect::new(content.x, content.y, left_w, content.h);
    let right_col = Rect::new(left_col.right() + gap, content.y, (content.w - left_w - gap).max(240.0), content.h);

    let hero_h = 142.0;
    let sun_h = 78.0;
    let hero_r = Rect::new(left_col.x, left_col.y, left_col.w, hero_h);
    let sun_r = Rect::new(left_col.x, hero_r.bottom() + gap, left_col.w, sun_h);
    let metrics_y = sun_r.bottom() + gap;
    let metrics_r = Rect::new(left_col.x, metrics_y, left_col.w, (left_col.bottom() - metrics_y).max(116.0));

    let hourly_h = 152.0;
    let hourly_r = Rect::new(right_col.x, right_col.y, right_col.w, hourly_h);
    let daily_y = hourly_r.bottom() + gap;
    let daily_r = Rect::new(right_col.x, daily_y, right_col.w, (right_col.bottom() - daily_y).max(160.0));

    let now_min = (st.local.hour as f32) * 60.0 + (st.local.minute as f32);
    draw_hero(ui, &w, hero_r);
    draw_sun_arc(ui, &w, now_min, sun_r);
    draw_metrics_grid(ui, &w, metrics_r);
    draw_hourly_chart(ui, &w, hourly_r);
    draw_daily_list(ui, &w, daily_r);
}

/// Vẽ đám mây mềm nhiều lớp bằng các hình tròn chồng nhau.
fn draw_soft_cloud(ui: &mut Ui, cx: f32, cy: f32, scale: f32, col: Color) {
    let s = scale;
    ui.c.fill_circle(Point::new(cx - 18.0 * s, cy + 4.0 * s), 13.0 * s, col);
    ui.c.fill_circle(Point::new(cx - 4.0 * s, cy - 6.0 * s), 18.0 * s, col);
    ui.c.fill_circle(Point::new(cx + 15.0 * s, cy - 1.0 * s), 15.0 * s, col);
    ui.c.fill_circle(Point::new(cx + 26.0 * s, cy + 6.0 * s), 10.5 * s, col);
    ui.c.fill_rrect(Rect::new(cx - 28.0 * s, cy + 2.0 * s, 60.0 * s, 15.0 * s), 7.5 * s, col);
}

/// Vẽ khung cảnh nền minh họa sống động theo đúng trạng thái thời tiết hiện tại.
fn draw_hero_scene(ui: &mut Ui, r: Rect, code: u16, is_day: bool, bg_a: Color, bg_b: Color, glow_col: Color) {
    ui.c.push_rrect_mask(r, CARD_R);
    ui.c.fill_rrect_gradient(r, CARD_R, bg_a, bg_b, false);

    let orb = Point::new(r.right() - 56.0, r.y + 48.0);
    match code {
        0 if is_day => {
            // Trời quang ban ngày: mặt trời vàng rực nhiều vòng hào quang + mây mỏng tạo chiều sâu.
            ui.c.fill_circle_glow(orb, 118.0, AMBER.with_alpha(0.45));
            ui.c.fill_circle_glow(orb, 66.0, Color::hex(0xFDE047).with_alpha(0.55));
            ui.c.fill_circle(orb, 24.0, Color::hex(0xFACC15));
            ui.c.fill_circle(Point::new(orb.x - 3.0, orb.y - 3.0), 18.0, Color::hex(0xFEF08A));
            ui.c.fill_circle(Point::new(orb.x - 5.0, orb.y - 5.0), 10.0, Color::hex(0xFFFBEB).with_alpha(0.85));
            draw_soft_cloud(ui, r.right() - 34.0, r.bottom() - 22.0, 0.72, Color::white(0.10));
        }
        0 => {
            // Đêm quang: trăng lưỡi liềm phát sáng + các ngôi sao lấp lánh.
            ui.c.fill_circle_glow(orb, 105.0, INDIGO_NIGHT.with_alpha(0.36));
            ui.c.fill_circle(orb, 22.0, Color::hex(0xE0E7FF));
            ui.c.fill_circle(Point::new(orb.x + 9.0, orb.y - 6.0), 19.0, bg_a);
            for (dx, dy, rad, a) in [
                (-72.0, -24.0, 1.8, 0.85),
                (-46.0, -10.0, 1.2, 0.60),
                (-88.0, 14.0, 1.4, 0.70),
                (-38.0, 32.0, 1.6, 0.75),
                (28.0, -22.0, 1.3, 0.65),
                (34.0, 22.0, 1.7, 0.80),
                (-115.0, -18.0, 1.2, 0.50),
            ] {
                ui.c.fill_circle(Point::new(orb.x + dx, orb.y + dy), rad, Color::white(a));
            }
        }
        1..=3 => {
            // Ít mây / Có mây: mặt trời hoặc trăng ló sau cụm mây bồng bềnh nhiều lớp.
            if is_day {
                let sun = Point::new(orb.x + 12.0, orb.y - 12.0);
                ui.c.fill_circle_glow(sun, 96.0, AMBER.with_alpha(0.42));
                ui.c.fill_circle(sun, 20.0, Color::hex(0xFBBF24));
                ui.c.fill_circle(Point::new(sun.x - 3.0, sun.y - 3.0), 13.0, Color::hex(0xFEF08A));
            } else {
                let moon = Point::new(orb.x + 14.0, orb.y - 14.0);
                ui.c.fill_circle_glow(moon, 86.0, INDIGO_NIGHT.with_alpha(0.34));
                ui.c.fill_circle(moon, 17.0, Color::hex(0xE0E7FF));
                ui.c.fill_circle(Point::new(moon.x + 7.0, moon.y - 5.0), 15.0, bg_a);
            }
            draw_soft_cloud(ui, orb.x - 10.0, orb.y + 8.0, 1.05, Color::white(0.24));
            draw_soft_cloud(ui, orb.x + 6.0, orb.y + 18.0, 0.85, Color::white(0.34));
        }
        45 | 48 => {
            // Sương mù: các lớp mây mờ và dải sương ngang.
            ui.c.fill_circle_glow(orb, 95.0, Color::hex(0xCBD5E1).with_alpha(0.22));
            draw_soft_cloud(ui, orb.x, orb.y - 4.0, 1.0, Color::white(0.22));
            for (idx, dy) in [18.0, 28.0, 38.0].iter().enumerate() {
                let w = 88.0 - idx as f32 * 14.0;
                ui.c.fill_rrect(
                    Rect::new(orb.x - 42.0 + idx as f32 * 8.0, orb.y + *dy, w, 4.0),
                    2.0,
                    Color::white(0.24 - idx as f32 * 0.05),
                );
            }
        }
        51..=67 | 80..=82 => {
            // Có mưa: mây xanh đậm + các vệt mưa chéo phát sáng.
            ui.c.fill_circle_glow(orb, 105.0, palette::WATER.with_alpha(0.34));
            draw_soft_cloud(ui, orb.x - 2.0, orb.y - 6.0, 1.1, Color::hex(0x93C5FD).with_alpha(0.26));
            draw_soft_cloud(ui, orb.x + 8.0, orb.y + 4.0, 0.9, Color::hex(0xE0F2FE).with_alpha(0.30));
            for (dx, dy, len) in [
                (-28.0, 18.0, 18.0),
                (-12.0, 22.0, 22.0),
                (4.0, 18.0, 20.0),
                (20.0, 22.0, 18.0),
                (-20.0, 42.0, 16.0),
                (10.0, 44.0, 15.0),
            ] {
                let p0 = Point::new(orb.x + dx, orb.y + dy);
                let p1 = Point::new(p0.x - 5.5, p0.y + len);
                ui.c.line(p0, p1, COOL_BLUE.with_alpha(0.75), 2.0);
            }
        }
        71..=77 | 85..=86 => {
            // Có tuyết: mây trắng xanh + các bông tuyết rơi nhẹ.
            ui.c.fill_circle_glow(orb, 100.0, Color::hex(0xE0F2FE).with_alpha(0.28));
            draw_soft_cloud(ui, orb.x, orb.y - 4.0, 1.05, Color::white(0.30));
            for (dx, dy, rad) in [
                (-26.0, 22.0, 2.6),
                (-8.0, 30.0, 2.2),
                (10.0, 20.0, 2.8),
                (26.0, 32.0, 2.0),
                (-16.0, 46.0, 2.3),
                (16.0, 48.0, 2.5),
            ] {
                ui.c.fill_circle(Point::new(orb.x + dx, orb.y + dy), rad, Color::white(0.85));
            }
        }
        95..=99 => {
            // Giông bão: mây bão tối + tia sét vàng rực + mưa chéo.
            ui.c.fill_circle_glow(orb, 110.0, palette::ORANGE.with_alpha(0.35));
            draw_soft_cloud(ui, orb.x - 2.0, orb.y - 8.0, 1.15, Color::hex(0xC4B5FD).with_alpha(0.26));
            let bolt = [
                Seg::MoveTo(orb.x + 2.0, orb.y + 8.0),
                Seg::LineTo(orb.x - 10.0, orb.y + 28.0),
                Seg::LineTo(orb.x - 1.0, orb.y + 28.0),
                Seg::LineTo(orb.x - 8.0, orb.y + 48.0),
                Seg::LineTo(orb.x + 12.0, orb.y + 23.0),
                Seg::LineTo(orb.x + 2.0, orb.y + 23.0),
                Seg::Close,
            ];
            ui.c.fill_circle_glow(Point::new(orb.x, orb.y + 26.0), 34.0, AMBER.with_alpha(0.42));
            ui.c.path(&bolt, Some(Color::hex(0xFDE047)), None);
            for (dx, dy) in [(-28.0, 22.0), (22.0, 24.0)] {
                let p0 = Point::new(orb.x + dx, orb.y + dy);
                ui.c.line(p0, Point::new(p0.x - 5.0, p0.y + 18.0), COOL_BLUE.with_alpha(0.65), 1.8);
            }
        }
        _ => {
            ui.c.fill_circle_glow(orb, 100.0, glow_col.with_alpha(0.32));
            draw_soft_cloud(ui, orb.x, orb.y, 1.1, Color::white(0.28));
        }
    }

    // Lớp phủ nhẹ góc dưới trái để chữ nhiệt độ và thông số luôn sắc nét dễ đọc.
    ui.c.fill_circle_glow(Point::new(r.x + 48.0, r.bottom() - 24.0), 96.0, Color::black(0.24));
    ui.c.pop_shape_mask();
}

fn draw_hero(ui: &mut Ui, w: &WeatherInfo, r: Rect) {
    let (bg_a, bg_b, glow_col) = atmosphere_colors(w.code, w.is_day);
    draw_hero_scene(ui, r, w.code, w.is_day, bg_a, bg_b, glow_col);
    ui.c.stroke_rrect_gradient(r.inset(0.5, 0.5), CARD_R - 0.5, glow_col.with_alpha(0.42), Color::white(0.12), 1.0);

    let (_, ico_col) = weather_icon(w.code, w.is_day);

    // Nhiệt độ cực đại sắc nét bên trái.
    let temp_str = format!("{:.0}°", w.temp_c);
    ui.c.text(
        &temp_str,
        Rect::new(r.x + 18.0, r.y + 10.0, 140.0, 58.0),
        &TextStyle::new(48.0).weight(Weight::Bold).tabular().color(palette::TEXT),
    );

    // Mô tả tình trạng thời tiết.
    let cond = weather::condition_label(w.code);
    ui.c.text(
        cond,
        Rect::new(r.x + 20.0, r.y + 72.0, r.w - 40.0, 20.0),
        &TextStyle::new(14.0).weight(Weight::Semibold).color(ico_col),
    );

    // Hàng đáy: viên pill H/L và Cảm giác thực tế.
    let foot_y = r.bottom() - 32.0;
    if let (Some(hi), Some(lo)) = (w.high_c, w.low_c) {
        let hl = format!("{HIGH_SHORT}:{hi:.0}°  ·  {LOW_SHORT}:{lo:.0}°");
        let hl_st = TextStyle::new(11.0)
            .weight(Weight::Semibold)
            .color(palette::TEXT)
            .tabular()
            .center();
        let pill_w = (ui.c.measure(&hl, &hl_st, 140.0).0 + 18.0).clamp(84.0, 126.0);
        let pill = Rect::new(r.x + 18.0, foot_y, pill_w, 22.0);
        ui.c.fill_rrect(pill, 11.0, Color::black(0.28));
        ui.c.stroke_rrect(pill.inset(0.5, 0.5), 10.5, Color::white(0.14), 1.0);
        ui.c.text(&hl, pill, &hl_st);

        if let Some(feels) = w.feels_like_c {
            let f_txt = format!("{FEELS_LIKE} {feels:.0}°");
            ui.c.text(
                &f_txt,
                Rect::new(
                    pill.right() + 10.0,
                    foot_y + 2.0,
                    (r.right() - 16.0 - pill.right() - 10.0).max(40.0),
                    18.0,
                ),
                &TextStyle::new(11.5).color(palette::TEXT.with_alpha(0.82)).right().tabular(),
            );
        }
    } else if let Some(feels) = w.feels_like_c {
        let f_txt = format!("{FEELS_LIKE}: {feels:.0}°C");
        ui.c.text(
            &f_txt,
            Rect::new(r.x + 20.0, foot_y + 2.0, r.w - 40.0, 18.0),
            &TextStyle::new(11.5).color(palette::TEXT.with_alpha(0.82)).tabular(),
        );
    }
}

fn draw_sun_arc(ui: &mut Ui, w: &WeatherInfo, now_min: f32, r: Rect) {
    draw_glass_card(ui, r);
    ui.c.icon(Icon::Sun, Rect::new(r.x + 12.0, r.y + 9.0, 12.0, 12.0), AMBER);
    ui.c.text(
        &SUN_ARC_TITLE,
        Rect::new(r.x + 28.0, r.y + 7.0, r.w - 40.0, 16.0),
        &TextStyle::new(10.5).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );

    let sr_str = w.sunrise.as_deref().unwrap_or("06:00");
    let ss_str = w.sunset.as_deref().unwrap_or("18:00");
    let sr_min = parse_hhmm_minutes(sr_str).unwrap_or(360.0);
    let ss_min = parse_hhmm_minutes(ss_str).unwrap_or(1080.0).max(sr_min + 60.0);
    let progress = ((now_min - sr_min) / (ss_min - sr_min)).clamp(0.0, 1.0);
    let is_daylight = now_min >= sr_min && now_min <= ss_min;

    // Vẽ đường chân trời và cung mặt trời parabol ở giữa thẻ.
    let x0 = r.x + 22.0;
    let x1 = r.right() - 22.0;
    let y_base = r.y + 49.0;
    let arc_h = 22.0;
    ui.c.line(Point::new(x0 - 4.0, y_base), Point::new(x1 + 4.0, y_base), Color::white(0.10), 1.0);

    let steps = 20usize;
    let mut full_segs = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let px = x0 + (x1 - x0) * t;
        let py = y_base - (std::f32::consts::PI * t).sin() * arc_h;
        full_segs.push(if i == 0 { Seg::MoveTo(px, py) } else { Seg::LineTo(px, py) });
    }
    ui.c.path(&full_segs, None, Some((Color::white(0.16), 1.6)));

    if is_daylight && progress > 0.01 {
        let prog_steps = ((steps as f32 * progress).ceil() as usize).max(2);
        let mut lit_segs = Vec::with_capacity(prog_steps + 1);
        for i in 0..=prog_steps {
            let t = progress * (i as f32 / prog_steps as f32);
            let px = x0 + (x1 - x0) * t;
            let py = y_base - (std::f32::consts::PI * t).sin() * arc_h;
            lit_segs.push(if i == 0 { Seg::MoveTo(px, py) } else { Seg::LineTo(px, py) });
        }
        ui.c.path(&lit_segs, None, Some((AMBER, 2.2)));

        let sx = x0 + (x1 - x0) * progress;
        let sy = y_base - (std::f32::consts::PI * progress).sin() * arc_h;
        ui.c.fill_circle_glow(Point::new(sx, sy), 11.0, AMBER.with_alpha(0.45));
        ui.c.fill_circle(Point::new(sx, sy), 3.6, Color::hex(0xFFFBEB));
    }

    // Mốc giờ bình minh & hoàng hôn ở đáy thẻ.
    let foot_y = r.bottom() - 21.0;
    let half_w = (r.w - 28.0) / 2.0;
    ui.c.text(
        &format!("{SUNRISE}  {sr_str}"),
        Rect::new(r.x + 14.0, foot_y, half_w, 15.0),
        &TextStyle::new(10.5).color(palette::TEXT_DIM).tabular(),
    );
    ui.c.text(
        &format!("{SUNSET}  {ss_str}"),
        Rect::new(r.center().x, foot_y, half_w, 15.0),
        &TextStyle::new(10.5).color(palette::TEXT_DIM).right().tabular(),
    );
}

fn draw_metrics_grid(ui: &mut Ui, w: &WeatherInfo, r: Rect) {
    let gap = 10.0;
    let cw = (r.w - gap) / 2.0;
    let ch = (r.h - gap) / 2.0;

    // 1. Độ ẩm (kèm thanh tiến trình).
    let r_hum = Rect::new(r.x, r.y, cw, ch);
    draw_glass_card(ui, r_hum);
    ui.c.icon(Icon::Drop, Rect::new(r_hum.x + 11.0, r_hum.y + 8.0, 11.0, 11.0), palette::WATER);
    ui.c.text(
        &HUMIDITY,
        Rect::new(r_hum.x + 26.0, r_hum.y + 6.0, cw - 34.0, 14.0),
        &TextStyle::new(10.0).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );
    let hum_val = w.humidity_pct.map(|v| format!("{v}%")).unwrap_or_else(|| "—".into());
    ui.c.text(
        &hum_val,
        Rect::new(r_hum.x + 12.0, r_hum.y + 23.0, cw - 24.0, 20.0),
        &TextStyle::new(16.5).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    let bar = Rect::new(r_hum.x + 12.0, r_hum.bottom() - 12.0, cw - 24.0, 4.0);
    ui.c.fill_rrect(bar, 2.0, Color::white(0.10));
    if let Some(pct) = w.humidity_pct {
        let fw = (bar.w * (pct as f32 / 100.0).clamp(0.0, 1.0)).max(4.0);
        ui.c.fill_rrect_gradient(Rect::new(bar.x, bar.y, fw, bar.h), 2.0, COOL_BLUE, palette::WATER, true);
    }

    // 2. Gió (kèm mức gió).
    let r_wind = Rect::new(r.x + cw + gap, r.y, cw, ch);
    draw_glass_card(ui, r_wind);
    ui.c.icon(
        Icon::Wind,
        Rect::new(r_wind.x + 11.0, r_wind.y + 8.0, 11.0, 11.0),
        palette::AURORA_CYAN,
    );
    ui.c.text(
        &WIND,
        Rect::new(r_wind.x + 26.0, r_wind.y + 6.0, cw - 34.0, 14.0),
        &TextStyle::new(10.0).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );
    let wind_val = w.wind_kmh.map(|v| format!("{v:.0} km/h")).unwrap_or_else(|| "—".into());
    ui.c.text(
        &wind_val,
        Rect::new(r_wind.x + 12.0, r_wind.y + 23.0, cw - 24.0, 20.0),
        &TextStyle::new(15.5).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    if let Some(kmh) = w.wind_kmh {
        ui.c.text(
            wind_level(kmh),
            Rect::new(r_wind.x + 12.0, r_wind.bottom() - 18.0, cw - 24.0, 14.0),
            &TextStyle::new(10.0).color(palette::AURORA_CYAN),
        );
    }

    // 3. Chỉ số UV (kèm thanh mức UV & chấm đánh dấu).
    let r_uv = Rect::new(r.x, r.y + ch + gap, cw, ch);
    draw_glass_card(ui, r_uv);
    let uv_col = w.uv_index_max.map(uv_color).unwrap_or(palette::TEXT_DIM);
    ui.c.icon(Icon::Sun, Rect::new(r_uv.x + 11.0, r_uv.y + 8.0, 11.0, 11.0), uv_col);
    ui.c.text(
        &UV_INDEX,
        Rect::new(r_uv.x + 26.0, r_uv.y + 6.0, cw - 34.0, 14.0),
        &TextStyle::new(10.0).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );
    let uv_val = match w.uv_index_max {
        Some(uv) => format!("{uv:.1}"),
        None => "—".into(),
    };
    ui.c.text(
        &uv_val,
        Rect::new(r_uv.x + 12.0, r_uv.y + 23.0, 44.0, 20.0),
        &TextStyle::new(16.5).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    if let Some(uv) = w.uv_index_max {
        ui.c.text(
            weather::uv_level_label(uv),
            Rect::new(r_uv.x + 54.0, r_uv.y + 26.0, (cw - 64.0).max(20.0), 15.0),
            &TextStyle::new(10.0).weight(Weight::Semibold).color(uv_col).right(),
        );
        let ubar = Rect::new(r_uv.x + 12.0, r_uv.bottom() - 12.0, cw - 24.0, 4.0);
        ui.c.fill_rrect_gradient(ubar, 2.0, palette::GREEN, palette::RED, true);
        let frac = (uv / 11.0).clamp(0.0, 1.0);
        let dot_x = ubar.x + ubar.w * frac;
        ui.c.fill_circle(Point::new(dot_x, ubar.center().y), 3.6, Color::hex(0xFFFFFF));
        ui.c.stroke_circle(Point::new(dot_x, ubar.center().y), 3.6, uv_col, 1.2);
    }

    // 4. Áp suất (kèm nhận định mức áp suất).
    let r_pres = Rect::new(r.x + cw + gap, r.y + ch + gap, cw, ch);
    draw_glass_card(ui, r_pres);
    ui.c.icon(
        Icon::Activity,
        Rect::new(r_pres.x + 11.0, r_pres.y + 8.0, 11.0, 11.0),
        palette::AURORA_VIOLET,
    );
    ui.c.text(
        &PRESSURE,
        Rect::new(r_pres.x + 26.0, r_pres.y + 6.0, cw - 34.0, 14.0),
        &TextStyle::new(10.0).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );
    let pres_val = w.pressure_hpa.map(|v| format!("{v:.0} hPa")).unwrap_or_else(|| "—".into());
    ui.c.text(
        &pres_val,
        Rect::new(r_pres.x + 12.0, r_pres.y + 23.0, cw - 24.0, 20.0),
        &TextStyle::new(15.5).weight(Weight::Bold).tabular().color(palette::TEXT),
    );
    if let Some(hpa) = w.pressure_hpa {
        ui.c.text(
            pressure_level(hpa),
            Rect::new(r_pres.x + 12.0, r_pres.bottom() - 18.0, cw - 24.0, 14.0),
            &TextStyle::new(10.0).color(palette::AURORA_VIOLET),
        );
    }
}

fn draw_hourly_chart(ui: &mut Ui, w: &WeatherInfo, r: Rect) {
    draw_glass_card(ui, r);
    ui.c.icon(Icon::Clock, Rect::new(r.x + 13.0, r.y + 10.0, 12.0, 12.0), palette::AURORA_SKY);
    ui.c.text(
        &HOURLY_TITLE,
        Rect::new(r.x + 30.0, r.y + 8.0, r.w - 44.0, 16.0),
        &TextStyle::new(11.0).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );

    if w.hourly.is_empty() {
        ui.c.text(
            &NO_FORECAST,
            Rect::new(r.x + 12.0, r.center().y - 6.0, r.w - 24.0, 20.0),
            &TextStyle::new(11.5).color(palette::TEXT_DIM).center(),
        );
        return;
    }

    let count = w.hourly.len().min(8);
    let inner_x = r.x + 10.0;
    let col_w = (r.w - 20.0) / count as f32;

    let min_t = w.hourly.iter().take(count).map(|h| h.temp_c).fold(f32::INFINITY, f32::min);
    let max_t = w.hourly.iter().take(count).map(|h| h.temp_c).fold(f32::NEG_INFINITY, f32::max);
    let span = (max_t - min_t).max(2.0);

    let curve_top = r.y + 68.0;
    let curve_bot = r.y + 98.0;
    let mut pts: Vec<Point> = Vec::with_capacity(count);
    for (i, h) in w.hourly.iter().take(count).enumerate() {
        let cx = inner_x + (i as f32 + 0.5) * col_w;
        let frac = ((h.temp_c - min_t) / span).clamp(0.0, 1.0);
        let cy = curve_bot - frac * (curve_bot - curve_top);
        pts.push(Point::new(cx, cy));
    }

    // Đổ nền highlight dịu cho cột đầu tiên ("Bây giờ").
    let now_col = Rect::new(inner_x + 2.0, r.y + 28.0, col_w - 4.0, r.h - 36.0);
    ui.c.fill_rrect(now_col, 10.0, Color::white(0.07));
    ui.c.stroke_rrect(now_col.inset(0.5, 0.5), 9.5, Color::white(0.11), 1.0);

    // Đường cong nhiệt độ kèm vùng tô gradient mờ bên dưới.
    if pts.len() >= 2 {
        let mut fill_segs = Vec::with_capacity(pts.len() + 4);
        let mut line_segs = Vec::with_capacity(pts.len());
        fill_segs.push(Seg::MoveTo(pts[0].x, curve_bot + 10.0));
        fill_segs.push(Seg::LineTo(pts[0].x, pts[0].y));
        line_segs.push(Seg::MoveTo(pts[0].x, pts[0].y));
        for p in &pts[1..] {
            fill_segs.push(Seg::LineTo(p.x, p.y));
            line_segs.push(Seg::LineTo(p.x, p.y));
        }
        fill_segs.push(Seg::LineTo(pts[pts.len() - 1].x, curve_bot + 10.0));
        fill_segs.push(Seg::Close);
        ui.c.fill_path_fade(&fill_segs, palette::AURORA_SKY, curve_top, curve_bot + 10.0, 0.22, 0.0);
        ui.c.path(&line_segs, None, Some((palette::AURORA_SKY.with_alpha(0.85), 1.8)));
    }

    for (i, (h, pt)) in w.hourly.iter().take(count).zip(&pts).enumerate() {
        let cx = inner_x + i as f32 * col_w;
        let lbl = if i == 0 { NOW_LABEL.get() } else { h.hour_label.as_str() };
        ui.c.text(
            lbl,
            Rect::new(cx, r.y + 31.0, col_w, 13.0),
            &TextStyle::new(9.5)
                .weight(if i == 0 { Weight::Bold } else { Weight::Regular })
                .color(if i == 0 { palette::TEXT } else { palette::TEXT_DIM })
                .center()
                .tabular(),
        );

        // Chấm tròn tại điểm nhiệt độ (điểm "Bây giờ" phát sáng).
        if i == 0 {
            ui.c.fill_circle_glow(*pt, 8.0, palette::AURORA_SKY.with_alpha(0.45));
            ui.c.fill_circle(*pt, 3.0, Color::hex(0xFFFFFF));
        } else {
            ui.c.fill_circle(*pt, 2.2, palette::AURORA_SKY);
        }

        // Nhiệt độ đặt tách biệt rõ phía trên chấm tròn (không đè lên chấm hay nhãn giờ).
        let t_str = format!("{:.0}°", h.temp_c);
        ui.c.text(
            &t_str,
            Rect::new(cx, pt.y - 20.0, col_w, 13.0),
            &TextStyle::new(11.0)
                .weight(if i == 0 { Weight::Bold } else { Weight::Semibold })
                .color(palette::TEXT)
                .center()
                .tabular(),
        );

        // Icon thời tiết + % mưa ở đáy mỗi cột.
        let (ico, col) = weather_icon(h.code, h.is_day);
        ui.c.icon(ico, Rect::new(cx + (col_w - 14.0) / 2.0, r.bottom() - 34.0, 14.0, 14.0), col);
        if let Some(p) = h.precip_prob.filter(|&p| p >= 10) {
            ui.c.text(
                &format!("{p}%"),
                Rect::new(cx, r.bottom() - 18.0, col_w, 12.0),
                &TextStyle::new(9.0)
                    .weight(Weight::Semibold)
                    .color(palette::WATER)
                    .center()
                    .tabular(),
            );
        }
    }
}

fn draw_daily_list(ui: &mut Ui, w: &WeatherInfo, r: Rect) {
    draw_glass_card(ui, r);
    ui.c.icon(
        Icon::Calendar,
        Rect::new(r.x + 13.0, r.y + 10.0, 12.0, 12.0),
        palette::AURORA_VIOLET,
    );
    ui.c.text(
        &DAILY_TITLE,
        Rect::new(r.x + 30.0, r.y + 8.0, r.w - 44.0, 16.0),
        &TextStyle::new(11.0).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );

    if w.daily.is_empty() {
        ui.c.text(
            &NO_FORECAST,
            Rect::new(r.x + 12.0, r.center().y - 6.0, r.w - 24.0, 20.0),
            &TextStyle::new(11.5).color(palette::TEXT_DIM).center(),
        );
        return;
    }

    let count = w.daily.len().min(7);
    let global_min = w.daily.iter().take(count).map(|d| d.low_c).fold(f32::INFINITY, f32::min);
    let global_max = w.daily.iter().take(count).map(|d| d.high_c).fold(f32::NEG_INFINITY, f32::max);
    let span = (global_max - global_min).max(1.0);

    let list_top = r.y + 30.0;
    let avail_h = (r.bottom() - 10.0 - list_top).max(70.0);
    let row_h = (avail_h / count as f32).min(30.0);

    let day_w = 88.0;
    let ico_w = 48.0;
    let temp_w = 30.0;
    let bar_x = r.x + 14.0 + day_w + ico_w + temp_w + 8.0;
    let bar_w = (r.right() - 14.0 - temp_w - 8.0 - bar_x).max(60.0);

    for (i, d) in w.daily.iter().take(count).enumerate() {
        let ry = list_top + i as f32 * row_h;
        if i == 0 {
            let hi_r = Rect::new(r.x + 8.0, ry + 1.0, r.w - 16.0, row_h - 2.0);
            ui.c.fill_rrect(hi_r, 8.0, Color::white(0.055));
        } else {
            ui.c.line(
                Point::new(r.x + 14.0, ry),
                Point::new(r.right() - 14.0, ry),
                Color::white(0.05),
                1.0,
            );
        }

        let day_text = if i == 0 {
            TODAY_LABEL.get().to_string()
        } else if let Some(dt) = parse_iso_date(&d.date) {
            format!("{} · {:02}/{:02}", weekday_short(dt), dt.day, dt.month)
        } else {
            d.date.clone()
        };

        ui.c.text(
            &day_text,
            Rect::new(r.x + 14.0, ry + (row_h - 15.0) / 2.0, day_w, 15.0),
            &TextStyle::new(11.5)
                .weight(if i == 0 { Weight::Bold } else { Weight::Medium })
                .color(if i == 0 { palette::TEXT } else { palette::TEXT_DIM })
                .tabular(),
        );

        let (ico, col) = weather_icon(d.code, true);
        let ix = r.x + 14.0 + day_w;
        ui.c.icon(ico, Rect::new(ix, ry + (row_h - 14.0) / 2.0, 14.0, 14.0), col);
        if let Some(p) = d.precip_prob.filter(|&p| p >= 10) {
            ui.c.text(
                &format!("{p}%"),
                Rect::new(ix + 17.0, ry + (row_h - 13.0) / 2.0, ico_w - 17.0, 13.0),
                &TextStyle::new(9.5).weight(Weight::Semibold).color(palette::WATER).tabular(),
            );
        }

        let lo_x = ix + ico_w;
        ui.c.text(
            &format!("{:.0}°", d.low_c),
            Rect::new(lo_x, ry + (row_h - 14.0) / 2.0, temp_w, 14.0),
            &TextStyle::new(11.0).color(palette::TEXT_DIM).right().tabular(),
        );

        // Thanh khoảng nhiệt độ gradient từ lạnh → ấm.
        let bar_y = ry + (row_h - 5.5) / 2.0;
        let track = Rect::new(bar_x, bar_y, bar_w, 5.5);
        ui.c.fill_rrect(track, 2.75, Color::white(0.09));
        let f0 = ((d.low_c - global_min) / span).clamp(0.0, 1.0);
        let f1 = ((d.high_c - global_min) / span).clamp(f0, 1.0);
        let seg_x = track.x + track.w * f0;
        let seg_w = (track.w * (f1 - f0)).max(8.0).min(track.right() - seg_x);
        let (c_lo, c_hi) = temp_gradient(d.low_c, d.high_c);
        ui.c.fill_rrect_gradient(Rect::new(seg_x, track.y, seg_w, track.h), 2.75, c_lo, c_hi, true);

        // Chấm trắng đánh dấu vị trí nhiệt độ hiện tại trên hàng "Hôm nay".
        if i == 0 {
            let f_cur = ((w.temp_c - global_min) / span).clamp(f0, f1);
            let dot_x = (track.x + track.w * f_cur).clamp(seg_x + 2.5, seg_x + seg_w - 2.5);
            ui.c.fill_circle(Point::new(dot_x, track.center().y), 3.6, Color::hex(0xFFFFFF));
            ui.c.stroke_circle(Point::new(dot_x, track.center().y), 3.6, Color::black(0.45), 1.0);
        }

        ui.c.text(
            &format!("{:.0}°", d.high_c),
            Rect::new(track.right() + 8.0, ry + (row_h - 14.0) / 2.0, temp_w, 14.0),
            &TextStyle::new(11.0).weight(Weight::Semibold).color(palette::TEXT).right().tabular(),
        );
    }
}
