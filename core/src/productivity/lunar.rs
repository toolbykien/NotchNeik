//! Lịch Âm Việt Nam (thuật toán Hồ Ngọc Đức, múi giờ UTC+7) thuần Rust,
//! không phụ thuộc thư viện ngoài.

use crate::datetime::Date;

const PI: f64 = std::f64::consts::PI;
const VN_TZ: f64 = 7.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LunarDate {
    pub day: u8,
    pub month: u8,
    pub year: i32,
    pub leap: bool,
}

fn jd_from_date(dd: i32, mm: i32, yy: i32) -> i32 {
    let a = (14 - mm) / 12;
    let y = yy + 4800 - a;
    let m = mm + 12 * a - 3;
    let mut jd = dd + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045;
    if jd < 2299161 {
        jd = dd + (153 * m + 2) / 5 + 365 * y + y / 4 - 32083;
    }
    jd
}

fn get_new_moon_day(k: i32, tz: f64) -> i32 {
    let t = k as f64 / 1236.85;
    let t2 = t * t;
    let t3 = t2 * t;
    let dr = PI / 180.0;
    let mut jd1 = 2415020.75933 + 29.53058868 * k as f64 + 0.0001178 * t2 - 0.000000155 * t3;
    jd1 += 0.00033 * ((166.56 + 132.87 * t - 0.009173 * t2) * dr).sin();
    let m = 359.2242 + 29.10535608 * k as f64 - 0.0000333 * t2 - 0.00000347 * t3;
    let mpr = 306.0253 + 385.81691806 * k as f64 + 0.0107306 * t2 + 0.00001236 * t3;
    let f = 21.2964 + 390.67050646 * k as f64 - 0.0016528 * t2 - 0.00000239 * t3;
    let mut c1 = (0.1734 - 0.000393 * t) * (m * dr).sin() + 0.0021 * (2.0 * dr * m).sin();
    c1 = c1 - 0.4068 * (mpr * dr).sin() + 0.0161 * (dr * 2.0 * mpr).sin();
    c1 -= 0.0004 * (dr * 3.0 * mpr).sin();
    c1 = c1 + 0.0104 * (dr * 2.0 * f).sin() - 0.0051 * (dr * (m + mpr)).sin();
    c1 = c1 - 0.0074 * (dr * (m - mpr)).sin() + 0.0004 * (dr * (2.0 * f + m)).sin();
    c1 = c1 - 0.0004 * (dr * (2.0 * f - m)).sin() - 0.0006 * (dr * (2.0 * f + mpr)).sin();
    c1 = c1 + 0.0010 * (dr * (2.0 * f - mpr)).sin() + 0.0005 * (dr * (2.0 * mpr + m)).sin();
    let deltat = if t < -11.0 {
        0.001 + 0.000839 * t + 0.0002261 * t2 - 0.00000845 * t3 - 0.000000081 * t * t3
    } else {
        -0.000278 + 0.000265 * t + 0.000262 * t2
    };
    let jd_new = jd1 + c1 - deltat;
    (jd_new + 0.5 + tz / 24.0).floor() as i32
}

fn get_sun_longitude(jdn: i32, tz: f64) -> i32 {
    let t = (jdn as f64 - 2451545.5 - tz / 24.0) / 36525.0;
    let t2 = t * t;
    let dr = PI / 180.0;
    let m = 357.52910 + 35999.05030 * t - 0.0001559 * t2 - 0.00000048 * t * t2;
    let l0 = 280.46645 + 36000.76983 * t + 0.0003032 * t2;
    let mut dl = (1.914600 - 0.004817 * t - 0.000014 * t2) * (dr * m).sin();
    dl = dl + (0.019993 - 0.000101 * t) * (dr * 2.0 * m).sin() + 0.000290 * (dr * 3.0 * m).sin();
    let mut l = (l0 + dl) * dr;
    l -= PI * 2.0 * (l / (PI * 2.0)).floor();
    (l / PI * 6.0).floor() as i32
}

fn get_lunar_month11(yy: i32, tz: f64) -> i32 {
    let off = jd_from_date(31, 12, yy) - 2415021;
    let k = (off as f64 / 29.530588853).floor() as i32;
    let mut nm = get_new_moon_day(k, tz);
    let sun_long = get_sun_longitude(nm, tz);
    if sun_long >= 9 {
        nm = get_new_moon_day(k - 1, tz);
    }
    nm
}

fn get_leap_month_offset(a11: i32, tz: f64) -> i32 {
    let k = ((a11 as f64 - 2415021.076998695) / 29.530588853 + 0.5).floor() as i32;
    let mut i = 1;
    let mut arc = get_sun_longitude(get_new_moon_day(k + i, tz), tz);
    loop {
        let last = arc;
        i += 1;
        arc = get_sun_longitude(get_new_moon_day(k + i, tz), tz);
        if arc == last || i >= 14 {
            break;
        }
    }
    i - 1
}

/// Chuyển đổi ngày Dương lịch sang Âm lịch Việt Nam (UTC+7).
pub fn solar_to_lunar(d: Date) -> LunarDate {
    let day_number = jd_from_date(d.day as i32, d.month as i32, d.year);
    let k = ((day_number as f64 - 2415021.076998695) / 29.530588853).floor() as i32;
    let mut month_start = get_new_moon_day(k + 1, VN_TZ);
    if month_start > day_number {
        month_start = get_new_moon_day(k, VN_TZ);
    }
    let mut a11 = get_lunar_month11(d.year, VN_TZ);
    let mut b11 = a11;
    let mut lunar_year;
    if a11 >= month_start {
        lunar_year = d.year;
        a11 = get_lunar_month11(d.year - 1, VN_TZ);
    } else {
        lunar_year = d.year + 1;
        b11 = get_lunar_month11(d.year + 1, VN_TZ);
    }
    let lunar_day = (day_number - month_start + 1) as u8;
    let diff = ((month_start - a11) as f64 / 29.0).floor() as i32;
    let mut lunar_leap = false;
    let mut lunar_month = diff + 11;
    if b11 - a11 > 365 {
        let leap_month_diff = get_leap_month_offset(a11, VN_TZ);
        if diff >= leap_month_diff {
            lunar_month = diff + 10;
            if diff == leap_month_diff {
                lunar_leap = true;
            }
        }
    }
    if lunar_month > 12 {
        lunar_month -= 12;
    }
    if lunar_month >= 11 && diff < 4 {
        lunar_year -= 1;
    }
    LunarDate {
        day: lunar_day,
        month: lunar_month as u8,
        year: lunar_year,
        leap: lunar_leap,
    }
}

/// Nhãn hiển thị gọn trong ô lịch tháng: Mùng 1 hiện `"1/M"`, ngày khác chỉ hiện số ngày.
pub fn format_cell(l: LunarDate) -> String {
    if l.day == 1 {
        format!("1/{}{}", l.month, if l.leap { "N" } else { "" })
    } else {
        l.day.to_string()
    }
}

/// Nhãn ngắn `"D/M"` (kèm `"N"` nếu là tháng nhuận).
pub fn format_short(l: LunarDate) -> String {
    format!("{}/{}{}", l.day, l.month, if l.leap { "N" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn matches_known_vietnamese_lunar_dates() {
        assert_eq!(
            solar_to_lunar(d(2024, 2, 10)),
            LunarDate {
                day: 1,
                month: 1,
                year: 2024,
                leap: false
            }
        );
        assert_eq!(
            solar_to_lunar(d(2025, 1, 29)),
            LunarDate {
                day: 1,
                month: 1,
                year: 2025,
                leap: false
            }
        );
        assert_eq!(
            solar_to_lunar(d(2026, 2, 17)),
            LunarDate {
                day: 1,
                month: 1,
                year: 2026,
                leap: false
            }
        );
        assert_eq!(
            solar_to_lunar(d(2025, 10, 6)),
            LunarDate {
                day: 15,
                month: 8,
                year: 2025,
                leap: false
            }
        );
        assert_eq!(
            solar_to_lunar(d(2025, 7, 25)),
            LunarDate {
                day: 1,
                month: 6,
                year: 2025,
                leap: true
            }
        );
    }

    #[test]
    fn formats_cells_and_short_labels() {
        let l1 = LunarDate {
            day: 1,
            month: 6,
            year: 2025,
            leap: true,
        };
        assert_eq!(format_cell(l1), "1/6N");
        assert_eq!(format_short(l1), "1/6N");
        let l2 = LunarDate {
            day: 15,
            month: 8,
            year: 2025,
            leap: false,
        };
        assert_eq!(format_cell(l2), "15");
        assert_eq!(format_short(l2), "15/8");
    }
}
