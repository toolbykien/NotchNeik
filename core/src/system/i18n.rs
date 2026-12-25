//! Ngôn ngữ giao diện: tiếng Anh hoặc tiếng Việt.
//!
//! Mỗi văn bản đều mang đủ hai phiên bản ngay tại nơi dùng, với [`t!`] hoặc
//! [`tf!`]: trình biên dịch không cho phép viết một bản mà thiếu bản còn lại.
//! Ngôn ngữ đang dùng là chung cho toàn tiến trình; các bài kiểm thử chỉ đổi
//! trong luồng riêng bằng [`scoped`], vì chúng chạy song song.

use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// Các ngôn ngữ giao diện. Trong `settings.json` có tên là `language`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    En,
    Vi,
}

impl Lang {
    /// Tên của ngôn ngữ bằng chính ngôn ngữ đó, dùng cho danh sách ở Cài đặt.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Vi => "Tiếng Việt",
        }
    }

    /// Ngôn ngữ từ một thẻ BCP 47 hoặc mã của Rusty Files (`"vi-VN"`,
    /// `"en-US"`, `"de-DE"`): tiếng Việt cho mọi biến thể tiếng Việt;
    /// còn lại là tiếng Anh.
    pub fn from_tag(tag: &str) -> Lang {
        let primary = tag.trim().split(['-', '_']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("vi") {
            Lang::Vi
        } else {
            Lang::En
        }
    }

    /// Định dạng văn bản của DirectWrite.
    pub fn locale(self) -> &'static str {
        match self {
            Lang::En => "en-us",
            Lang::Vi => "vi-vn",
        }
    }
}

const EN: u8 = 0;
const VI: u8 = 1;

/// Ngôn ngữ mặc định của tiến trình khi chưa gọi `set_lang`.
static ACTIVE: AtomicU8 = AtomicU8::new(EN);

thread_local! {
    /// Ghi đè cho riêng một luồng, chỉ dùng trong các bài kiểm thử ([`scoped`]).
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// Ngôn ngữ đang kích hoạt.
pub fn lang() -> Lang {
    OVERRIDE.with(Cell::get).unwrap_or_else(|| match ACTIVE.load(Ordering::Relaxed) {
        VI => Lang::Vi,
        _ => Lang::En,
    })
}

/// Ngôn ngữ đang kích hoạt có phải tiếng Anh không (dùng cho macro và tiện ích).
pub fn is_en() -> bool {
    lang() == Lang::En
}

/// Đổi ngôn ngữ cho toàn bộ tiến trình.
pub fn set_lang(l: Lang) {
    let v = match l {
        Lang::En => EN,
        Lang::Vi => VI,
    };
    ACTIVE.store(v, Ordering::Relaxed);
}

/// Văn bản theo ngôn ngữ đang kích hoạt.
pub fn tr(en: &'static str, vi: &'static str) -> &'static str {
    match lang() {
        Lang::En => en,
        Lang::Vi => vi,
    }
}

/// Chỉ đổi ngôn ngữ trong luồng này khi giá trị trả về còn tồn tại.
pub fn scoped(l: Lang) -> Scoped {
    let before = OVERRIDE.with(|o| o.replace(Some(l)));
    Scoped { before }
}

/// Khôi phục ngôn ngữ trước đó của luồng khi bị drop.
pub struct Scoped {
    before: Option<Lang>,
}

impl Drop for Scoped {
    fn drop(&mut self) {
        OVERRIDE.with(|o| o.set(self.before));
    }
}

/// Ngôn ngữ được chọn: ưu tiên ngôn ngữ đã chọn; nếu không có, lấy của Rusty
/// Files nếu được cố định; nếu không, lấy của Windows.
pub fn resolve(chosen: Option<Lang>, rusty_files: Option<Lang>, windows: Lang) -> Lang {
    chosen.or(rusty_files).unwrap_or(windows)
}

/// Ngôn ngữ cố định trong `settings.toml` của Rusty Files, nếu có: dòng
/// `language = "vi-VN"` ở đầu tệp (trước mọi `[bảng]`). `"system"`, dòng bị
/// thiếu hoặc tệp không hợp lệ sẽ trả về `None`.
pub fn rusty_files_lang(settings_toml: &str) -> Option<Lang> {
    crate::addon::fixed(crate::addon::rusty_files_value(settings_toml, "language")).map(Lang::from_tag)
}

/// Các tùy chọn của danh sách "Ngôn ngữ" trong Cài đặt, theo thứ tự: Hệ thống,
/// English, Tiếng Việt. Trả về vị trí ứng với cấu hình đã lưu
/// (`language_chosen`, `language`).
pub fn choice_index(chosen: bool, lang: Lang) -> usize {
    match (chosen, lang) {
        (false, _) => 0,
        (true, Lang::En) => 1,
        (true, Lang::Vi) => 2,
    }
}

/// Giá trị được lưu khi chọn mục `i` trong danh sách "Ngôn ngữ":
/// (`language_chosen`, `language`). "Hệ thống" giữ nguyên ngôn ngữ hiện tại.
pub fn from_choice(i: usize, current: Lang) -> (bool, Lang) {
    match i {
        1 => (true, Lang::En),
        2 => (true, Lang::Vi),
        _ => (false, current),
    }
}

/// Số thập phân định dạng theo ngôn ngữ đang dùng: dấu chấm trong tiếng Anh
/// (`1.5`), dấu phẩy trong tiếng Việt (`1,5`).
pub fn decimal(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    if is_en() {
        s
    } else {
        s.replace('.', ",")
    }
}

/// Một văn bản mang đủ hai phiên bản có thể lưu trong hằng số:
/// `const EMPTY: Text = Text::new("Nothing", "Không có gì");`. Có thể định dạng
/// bằng `{}` và mượn như `&str` (`&EMPTY`) theo ngôn ngữ đang dùng.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub en: &'static str,
    pub vi: &'static str,
}

impl Text {
    pub const fn new(en: &'static str, vi: &'static str) -> Text {
        Text { en, vi }
    }

    /// Lấy chuỗi theo ngôn ngữ đang dùng.
    pub fn get(self) -> &'static str {
        tr(self.en, self.vi)
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.get()
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.get())
    }
}

/// Phần trăm định dạng theo ngôn ngữ đang dùng (`"50%"`).
pub fn percent(n: impl std::fmt::Display) -> String {
    format!("{n}%")
}

/// `t!("English", "Tiếng Việt")`: chuỗi (`&'static str`) theo ngôn ngữ đang dùng.
#[macro_export]
macro_rules! t {
    ($en:literal, $vi:literal $(,)?) => {
        $crate::i18n::tr($en, $vi)
    };
}

/// `tf!("{n} items", "{n} mục")`: `format!` với văn bản theo ngôn ngữ đang dùng.
/// Nhận cùng các tham số như `format!` sau hai chuỗi văn bản.
#[macro_export]
macro_rules! tf {
    ($en:literal, $vi:literal $(, $arg:expr)* $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::En => format!($en $(, $arg)*),
            $crate::i18n::Lang::Vi => format!($vi $(, $arg)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_is_vietnamese_and_the_rest_english() {
        for tag in ["vi", "vi-VN", "VI_vn", " vi "] {
            assert_eq!(Lang::from_tag(tag), Lang::Vi, "{tag}");
        }
        for tag in ["en-US", "en", "de-DE", "tr", "pt-BR", "", "vie"] {
            assert_eq!(Lang::from_tag(tag), Lang::En, "{tag}");
        }
    }

    #[test]
    fn the_chosen_one_wins_then_rusty_files_then_windows() {
        assert_eq!(resolve(Some(Lang::En), Some(Lang::Vi), Lang::Vi), Lang::En);
        assert_eq!(resolve(Some(Lang::Vi), Some(Lang::En), Lang::En), Lang::Vi);
        assert_eq!(resolve(None, Some(Lang::Vi), Lang::En), Lang::Vi);
        assert_eq!(resolve(None, Some(Lang::En), Lang::Vi), Lang::En);
        assert_eq!(resolve(None, None, Lang::En), Lang::En);
        assert_eq!(resolve(None, None, Lang::Vi), Lang::Vi);
    }

    #[test]
    fn rusty_files_settings_give_a_language_only_when_it_is_fixed() {
        assert_eq!(rusty_files_lang("theme = \"dark\"\nlanguage = \"vi-VN\"\n"), Some(Lang::Vi));
        assert_eq!(rusty_files_lang("language=\"de-DE\""), Some(Lang::En));
        assert_eq!(rusty_files_lang("language = \"tr\"\r\n"), Some(Lang::En));
        assert_eq!(rusty_files_lang("language = \"system\""), None);
        assert_eq!(rusty_files_lang("language = \"\""), None);
        assert_eq!(rusty_files_lang("languages = 3\n"), None);
        assert_eq!(rusty_files_lang(""), None);
        // Giá trị nằm trong một bảng không phải là ngôn ngữ của ứng dụng.
        assert_eq!(rusty_files_lang("[viewer]\nlanguage = \"vi\"\n"), None);
    }

    #[test]
    fn scoped_changes_only_this_thread_and_comes_back() {
        assert_eq!(lang(), Lang::En, "mặc định là tiếng Anh");
        {
            let _vi = scoped(Lang::Vi);
            assert_eq!(t!("Hello", "Xin chào"), "Xin chào");
            let n = 3;
            assert_eq!(tf!("{n} items", "{n} mục"), "3 mục");
            assert_eq!(tf!("{} of {}", "{} / {}", 1, 2), "1 / 2");
            std::thread::spawn(|| assert_eq!(lang(), Lang::En, "luồng khác không nhìn thấy"))
                .join()
                .unwrap();
        }
        assert_eq!(t!("Hello", "Xin chào"), "Hello");
    }

    #[test]
    fn a_text_constant_follows_the_language() {
        const HI: Text = Text::new("Hello", "Xin chào");
        fn takes(s: &str) -> String {
            s.to_string()
        }
        assert_eq!(takes(&HI), "Hello");
        assert_eq!(format!("{HI}!"), "Hello!");
        {
            let _vi = scoped(Lang::Vi);
            assert_eq!(takes(&HI), "Xin chào");
            assert_eq!(HI.get(), "Xin chào");
        }
    }

    #[test]
    fn decimals_use_a_point_in_english_and_a_comma_in_vietnamese() {
        assert_eq!(decimal(1.5, 1), "1.5");
        assert_eq!(decimal(2.0, 0), "2");
        assert_eq!(percent(50), "50%");
        {
            let _vi = scoped(Lang::Vi);
            assert_eq!(decimal(1.5, 1), "1,5");
            assert_eq!(percent(50), "50%");
        }
    }

    #[test]
    fn the_language_list_round_trips() {
        assert_eq!(choice_index(false, Lang::En), 0);
        assert_eq!(choice_index(true, Lang::En), 1);
        assert_eq!(choice_index(true, Lang::Vi), 2);
        for (i, l) in [(1, Lang::En), (2, Lang::Vi)] {
            let (chosen, lang) = from_choice(i, Lang::En);
            assert_eq!((chosen, lang), (true, l));
            assert_eq!(choice_index(chosen, lang), i);
        }
        assert_eq!(from_choice(0, Lang::Vi), (false, Lang::Vi));
    }

    #[test]
    fn each_language_names_itself() {
        assert_eq!(Lang::En.native_name(), "English");
        assert_eq!(Lang::Vi.native_name(), "Tiếng Việt");
        assert_eq!(Lang::En.locale(), "en-us");
        assert_eq!(Lang::Vi.locale(), "vi-vn");
    }
}
