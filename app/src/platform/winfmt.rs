//! Giờ và ngày theo định dạng của người dùng Windows (12/24 giờ, ngôn ngữ,
//! thứ tự ngày và tháng), qua `GetTimeFormatEx` và `GetDateFormatEx`.

use notchneik_core::datetime::LocalDateTime;
use notchneik_core::i18n::{self, Lang};
use notchneik_core::settings::{DateFormat, TimeFormat};
use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, GetUserDefaultLocaleName, DATE_AUTOLAYOUT, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS,
    LOCALE_SMONTHDAY, TIME_FORMAT_FLAGS, TIME_NOSECONDS,
};

/// `LOCALE_NAME_USER_DEFAULT` là con trỏ null: locale của người dùng.
const USER_LOCALE: PCWSTR = PCWSTR::null();

thread_local! {
    /// Ngôn ngữ trong locale của người dùng Windows (chỉ đọc một lần).
    static USER_LANG: std::cell::OnceCell<Lang> = const { std::cell::OnceCell::new() };
}

/// Locale dùng để định dạng giờ và ngày (D147): dùng của người dùng nếu
/// khớp với ngôn ngữ giao diện (giữ nguyên tùy chọn như thứ tự ngày tháng
/// của vùng); nếu không thì dùng một locale của ngôn ngữ đó, để giao diện
/// tiếng Anh không hiển thị "martes, 3 de noviembre".
fn locale() -> PCWSTR {
    let ui = i18n::lang();
    let user = USER_LANG.with(|c| {
        *c.get_or_init(|| {
            let mut buf = [0u16; 85];
            let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
            utf16_to_string(&buf, n).map_or(Lang::En, |s| Lang::from_tag(&s))
        })
    });
    match ui {
        _ if ui == user => USER_LOCALE,
        Lang::En => windows::core::w!("en-US"),
        Lang::Es => windows::core::w!("es-ES"),
        Lang::Vi => windows::core::w!("vi-VN"),
    }
}

fn systemtime(t: &LocalDateTime) -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: t.year as u16,
        wMonth: t.month as u16,
        wDayOfWeek: t.weekday() as u16,
        wDay: t.day as u16,
        wHour: t.hour as u16,
        wMinute: t.minute as u16,
        wSecond: t.second as u16,
        wMilliseconds: 0,
    }
}

fn utf16_to_string(buf: &[u16], len: i32) -> Option<String> {
    // `len` bao gồm ký tự kết thúc null.
    let n = len.max(0) as usize;
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n - 1]))
}

/// Phút của `t`: giờ và ngày đã định dạng chỉ thay đổi theo nó.
type MinuteKey = (i32, u8, u8, u8, u8, Lang);

fn minute_key(t: &LocalDateTime) -> MinuteKey {
    (t.year, t.month, t.day, t.hour, t.minute, i18n::lang())
}

thread_local! {
    /// Giá trị định dạng gần nhất, theo từng phút (O14): phần đầu và đồng hồ
    /// khi notch đóng yêu cầu nó ở mỗi khung hình (8 lần/giây khi chạy bộ cân
    /// bằng âm thanh, suốt cả ngày) và trước đây mỗi lần đều gọi NLS. Đổi định
    /// dạng trong Windows sẽ có hiệu lực ở phút tiếp theo.
    static TIME: std::cell::RefCell<Option<(MinuteKey, String)>> = const { std::cell::RefCell::new(None) };
    static DATE: std::cell::RefCell<Option<(MinuteKey, String)>> = const { std::cell::RefCell::new(None) };
    static DATE_LONG: std::cell::RefCell<Option<(MinuteKey, String)>> = const { std::cell::RefCell::new(None) };
    /// Định dạng đã dùng để tạo nội dung đang nằm trong `DATE_LONG`.
    static DATE_LONG_FMT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// Định dạng đã dùng để tạo nội dung đang nằm trong `TIME`.
    static TIME_FMT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

fn cached(
    slot: &'static std::thread::LocalKey<std::cell::RefCell<Option<(MinuteKey, String)>>>,
    t: &LocalDateTime,
    make: impl FnOnce(&LocalDateTime) -> String,
) -> String {
    let key = minute_key(t);
    slot.with(|c| {
        let mut c = c.borrow_mut();
        match c.as_ref() {
            Some((k, s)) if *k == key => s.clone(),
            _ => {
                let s = make(t);
                *c = Some((key, s.clone()));
                s
            }
        }
    })
}

/// Giờ không có giây: theo cài đặt Windows ("18:55" hoặc "6:55 PM") hoặc
/// theo 24 hay 12 giờ, với chữ AM/PM theo ngôn ngữ Windows (D128).
pub fn time_short(t: &LocalDateTime, f: TimeFormat) -> String {
    // Bộ nhớ đệm theo từng phút; đổi định dạng thì đổi chuỗi.
    let key_fmt = f as u8;
    TIME_FMT.with(|last| {
        if last.get() != key_fmt {
            last.set(key_fmt);
            TIME.with(|c| *c.borrow_mut() = None);
        }
    });
    cached(&TIME, t, |t| format_time(t, f))
}

/// "27/10/2026" hoặc "10/27/2026", tùy theo Windows.
pub fn date_short(t: &LocalDateTime) -> String {
    cached(&DATE, t, format_date)
}

/// Ngày hiển thị khi notch đóng (D126, D128), dùng chữ theo ngôn ngữ
/// Windows: "martes, 3 de noviembre", "mar 3 nov.", "3 de noviembre" hoặc
/// ngày ngắn của Windows.
pub fn date_long(t: &LocalDateTime, f: DateFormat) -> String {
    let key_fmt = f as u8;
    DATE_LONG_FMT.with(|last| {
        if last.get() != key_fmt {
            last.set(key_fmt);
            DATE_LONG.with(|c| *c.borrow_mut() = None);
        }
    });
    cached(&DATE_LONG, t, |t| format_date_long(t, f))
}

fn format_date_long(t: &LocalDateTime, f: DateFormat) -> String {
    let st = systemtime(t);
    let get = |picture: PCWSTR| {
        let mut buf = [0u16; 96];
        let n = unsafe {
            GetDateFormatEx(
                locale(),
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&st),
                picture,
                Some(&mut buf),
                PCWSTR::null(),
            )
        };
        utf16_to_string(&buf, n)
    };
    // Mẫu tháng và ngày của ngôn ngữ ("d' de 'MMMM", "MMMM d").
    let month_day = || {
        let mut pattern = [0u16; 80];
        let n = unsafe { GetLocaleInfoEx(locale(), LOCALE_SMONTHDAY, Some(&mut pattern)) };
        (n > 1).then(|| get(PCWSTR(pattern.as_ptr()))).flatten()
    };
    let made = match f {
        DateFormat::Full => match (get(windows::core::w!("dddd")), month_day()) {
            (Some(w), Some(m)) => Some(format!("{w}, {m}")),
            (_, m) => m,
        },
        DateFormat::Short => get(windows::core::w!("ddd d MMM")),
        DateFormat::DayMonth => month_day(),
        DateFormat::Numeric => None,
    };
    made.unwrap_or_else(|| format_date(t))
}

fn format_time(t: &LocalDateTime, f: TimeFormat) -> String {
    let st = systemtime(t);
    let get = |flags: TIME_FORMAT_FLAGS, picture: PCWSTR| {
        let mut buf = [0u16; 64];
        let n = unsafe { GetTimeFormatEx(locale(), flags, Some(&st), picture, Some(&mut buf)) };
        utf16_to_string(&buf, n)
    };
    let plain = |p: PCWSTR| get(TIME_FORMAT_FLAGS(0), p);
    let fallback = || format!("{:02}:{:02}", t.hour, t.minute);
    match f {
        TimeFormat::System => get(TIME_NOSECONDS, PCWSTR::null()).unwrap_or_else(fallback),
        TimeFormat::H24 => plain(windows::core::w!("HH':'mm")).unwrap_or_else(fallback),
        TimeFormat::H12 => {
            let hm = plain(windows::core::w!("h':'mm")).unwrap_or_else(fallback);
            // Có vùng không có chữ cho AM và PM: khi đó dùng bản dịch của chúng ta.
            let tt = plain(windows::core::w!("tt")).filter(|s| !s.trim().is_empty());
            let tt = tt.unwrap_or_else(|| {
                if t.hour < 12 {
                    notchneik_core::t!("a. m.", "AM", "SA")
                } else {
                    notchneik_core::t!("p. m.", "PM", "CH")
                }
                .to_string()
            });
            format!("{hm} {tt}")
        }
    }
}

fn format_date(t: &LocalDateTime) -> String {
    let st = systemtime(t);
    let mut buf = [0u16; 96];
    let n = unsafe {
        GetDateFormatEx(
            locale(),
            ENUM_DATE_FORMATS_FLAGS(DATE_AUTOLAYOUT.0 | DATE_SHORTDATE.0),
            Some(&st),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    utf16_to_string(&buf, n).unwrap_or_else(|| t.day_key())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_date_has_weekday_day_and_month_but_no_year() {
        let t = LocalDateTime {
            year: 2026,
            month: 11,
            day: 3,
            hour: 9,
            minute: 5,
            second: 0,
        };
        let s = date_long(&t, DateFormat::Full);
        assert!(s.contains('3') && s.contains(", "), "{s}");
        assert!(!s.contains("2026"), "không có năm: {s}");
        let short = date_long(&t, DateFormat::Short);
        assert!(short.contains('3') && short.len() < s.len(), "{short}");
        let day_month = date_long(&t, DateFormat::DayMonth);
        assert!(s.ends_with(&day_month), "{s} / {day_month}");
        assert!(date_long(&t, DateFormat::Numeric).contains("2026"));
        assert_eq!(
            date_long(&t, DateFormat::Full),
            s,
            "đổi định dạng không để lại giá trị cũ trong bộ nhớ đệm"
        );
    }

    #[test]
    fn time_short_has_no_seconds() {
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 27,
            hour: 18,
            minute: 55,
            second: 9,
        };
        let s = time_short(&t, TimeFormat::System);
        assert!(!s.contains(":09"), "{s}");
        assert!(s.contains("55"), "{s}");
        assert_eq!(time_short(&t, TimeFormat::H24), "18:55");
        let twelve = time_short(&t, TimeFormat::H12);
        assert!(twelve.starts_with("6:55 "), "{twelve}");
        assert_eq!(
            time_short(&t, TimeFormat::H24),
            "18:55",
            "đổi định dạng không để lại giá trị cũ trong bộ nhớ đệm"
        );
    }

    #[test]
    fn date_short_names_the_day_and_year() {
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 27,
            hour: 18,
            minute: 55,
            second: 9,
        };
        let s = date_short(&t);
        assert!(s.contains("27"), "{s}");
        assert!(s.contains("26"), "{s}");
    }

    #[test]
    fn vietnamese_formats_date_and_time() {
        let _vi = notchneik_core::i18n::scoped(Lang::Vi);
        let t = LocalDateTime {
            year: 2026,
            month: 11,
            day: 3,
            hour: 18,
            minute: 55,
            second: 0,
        };
        assert_eq!(time_short(&t, TimeFormat::H24), "18:55");
        let twelve = time_short(&t, TimeFormat::H12);
        assert!(twelve.starts_with("6:55 "), "{twelve}");
        let long = date_long(&t, DateFormat::Full);
        assert!(long.contains('3') && !long.contains("2026"), "{long}");
    }
}
