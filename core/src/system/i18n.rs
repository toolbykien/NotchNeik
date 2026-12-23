//! Ngôn ngữ giao diện: tiếng Tây Ban Nha, tiếng Anh hoặc tiếng Việt (D147,
//! spec `superpowers/specs/2026-12-21-ingles-y-espanol-design.md`).
//!
//! Mỗi văn bản đều mang đủ ba phiên bản ngay tại nơi dùng, với [`t!`] hoặc
//! [`tf!`]: trình biên dịch không cho phép viết một bản mà thiếu các bản
//! khác. Ngôn ngữ đang dùng là chung cho toàn tiến trình; các bài test chỉ
//! đổi trong luồng riêng bằng [`scoped`], vì chúng chạy song song.

use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// Các ngôn ngữ giao diện. Trong `settings.json` có tên là `language`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    En,
    Es,
    Vi,
}

impl Lang {
    /// Tên của ngôn ngữ bằng chính ngôn ngữ đó, dùng cho danh sách ở Cài đặt.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Español",
            Lang::Vi => "Tiếng Việt",
        }
    }

    /// Ngôn ngữ từ một thẻ BCP 47 hoặc mã của Rusty Files (`"es-ES"`,
    /// `"vi-VN"`, `"en-US"`, `"de-DE"`): tiếng Tây Ban Nha cho mọi biến thể
    /// tiếng Tây Ban Nha; tiếng Việt nếu là tiếng Việt; còn lại là tiếng Anh.
    pub fn from_tag(tag: &str) -> Lang {
        let primary = tag.trim().split(['-', '_']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("es") {
            Lang::Es
        } else if primary.eq_ignore_ascii_case("vi") {
            Lang::Vi
        } else {
            Lang::En
        }
    }

    /// Định dạng văn bản của DirectWrite.
    pub fn locale(self) -> &'static str {
        match self {
            Lang::En => "en-us",
            Lang::Es => "es-es",
            Lang::Vi => "vi-vn",
        }
    }
}

const ES: u8 = 0;
const EN: u8 = 1;
const VI: u8 = 2;

/// ngữ ban đầu của các chuỗi trước D147 và là ngôn ngữ mà các test cũ mong đợi.
static ACTIVE: AtomicU8 = AtomicU8::new(ES);

thread_local! {
    /// Ghi đè cho riêng một luồng, chỉ dùng trong các bài test ([`scoped`]).
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// Ngôn ngữ đang kích hoạt.
pub fn lang() -> Lang {
    OVERRIDE.with(Cell::get).unwrap_or_else(|| match ACTIVE.load(Ordering::Relaxed) {
        EN => Lang::En,
        VI => Lang::Vi,
        _ => Lang::Es,
    })
}

/// Ngôn ngữ đang kích hoạt có phải tiếng Anh không (dùng cho macro và tiện ích).
pub fn is_en() -> bool {
    lang() == Lang::En
}

/// Đổi ngôn ngữ cho toàn bộ tiến trình.
pub fn set_lang(l: Lang) {
    let v = match l {
        Lang::Es => ES,
        Lang::En => EN,
        Lang::Vi => VI,
    };
    ACTIVE.store(v, Ordering::Relaxed);
}

/// Văn bản theo ngôn ngữ đang kích hoạt.
pub fn tr(es: &'static str, en: &'static str, vi: &'static str) -> &'static str {
    match lang() {
        Lang::Es => es,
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

/// Ngôn ngữ được chọn (spec, 3): ưu tiên ngôn ngữ đã chọn; nếu không có,
/// lấy của Rusty Files nếu được cố định; nếu không, lấy của Windows.
pub fn resolve(chosen: Option<Lang>, rusty_files: Option<Lang>, windows: Lang) -> Lang {
    chosen.or(rusty_files).unwrap_or(windows)
}

/// Ngôn ngữ cố định trong `settings.toml` của Rusty Files, nếu có: dòng
/// `language = "es-ES"` ở đầu tệp (trước mọi `[bảng]`). `"system"`, dòng bị
/// thiếu hoặc tệp không hợp lệ sẽ trả về `None`.
pub fn rusty_files_lang(settings_toml: &str) -> Option<Lang> {
    crate::addon::fixed(crate::addon::rusty_files_value(settings_toml, "language")).map(Lang::from_tag)
}

/// Các tùy chọn của danh sách "Ngôn ngữ" trong Cài đặt, theo thứ tự: Hệ thống,
/// English, Español, Tiếng Việt. Trả về vị trí ứng với cấu hình đã lưu
/// (`language_chosen`, `language`).
pub fn choice_index(chosen: bool, lang: Lang) -> usize {
    match (chosen, lang) {
        (false, _) => 0,
        (true, Lang::En) => 1,
        (true, Lang::Es) => 2,
        (true, Lang::Vi) => 3,
    }
}

/// Giá trị được lưu khi chọn mục `i` trong danh sách "Ngôn ngữ":
/// (`language_chosen`, `language`). "Hệ thống" giữ nguyên ngôn ngữ hiện tại.
pub fn from_choice(i: usize, current: Lang) -> (bool, Lang) {
    match i {
        1 => (true, Lang::En),
        2 => (true, Lang::Es),
        3 => (true, Lang::Vi),
        _ => (false, current),
    }
}

/// Số thập phân định dạng theo ngôn ngữ đang dùng: dấu phẩy trong tiếng Tây
/// Ban Nha và tiếng Việt (`1,5`), dấu chấm trong tiếng Anh (`1.5`).
pub fn decimal(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    if is_en() {
        s
    } else {
        s.replace('.', ",")
    }
}

/// Một văn bản mang đủ ba phiên bản có thể lưu trong hằng số:
/// `const EMPTY: Text = Text::new("Nada", "Nothing", "Không có gì");`. Có thể
/// định dạng bằng `{}` và mượn như `&str` (`&EMPTY`) theo ngôn ngữ đang dùng.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub es: &'static str,
    pub en: &'static str,
    pub vi: &'static str,
}

impl Text {
    pub const fn new(es: &'static str, en: &'static str, vi: &'static str) -> Text {
        Text { es, en, vi }
    }

    /// Lấy chuỗi theo ngôn ngữ đang dùng.
    pub fn get(self) -> &'static str {
        tr(self.es, self.en, self.vi)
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

/// Phần trăm định dạng theo ngôn ngữ đang dùng: `"50 %"` trong tiếng Tây Ban
/// Nha (có khoảng trắng, D111) và `"50%"` trong tiếng Anh và tiếng Việt.
pub fn percent(n: impl std::fmt::Display) -> String {
    match lang() {
        Lang::Es => format!("{n} %"),
        Lang::En | Lang::Vi => format!("{n}%"),
    }
}

/// `t!("Español", "English", "Tiếng Việt")`: chuỗi (`&'static str`) theo ngôn
/// ngữ đang dùng.
#[macro_export]
macro_rules! t {
    ($es:literal, $en:literal, $vi:literal $(,)?) => {
        $crate::i18n::tr($es, $en, $vi)
    };
}

/// `tf!("{n} elementos", "{n} items", "{n} mục")`: `format!` với văn bản theo
/// ngôn ngữ đang dùng. Nhận cùng các tham số như `format!` sau ba chuỗi văn bản.
#[macro_export]
macro_rules! tf {
    ($es:literal, $en:literal, $vi:literal $(, $arg:expr)* $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::Es => format!($es $(, $arg)*),
            $crate::i18n::Lang::En => format!($en $(, $arg)*),
            $crate::i18n::Lang::Vi => format!($vi $(, $arg)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_spanish_variant_is_spanish_vietnamese_is_vietnamese_and_the_rest_english() {
        for tag in ["es", "es-ES", "es-419", "ES_mx", " es-AR "] {
            assert_eq!(Lang::from_tag(tag), Lang::Es, "{tag}");
        }
        for tag in ["vi", "vi-VN", "VI_vn", " vi "] {
            assert_eq!(Lang::from_tag(tag), Lang::Vi, "{tag}");
        }
        for tag in ["en-US", "en", "de-DE", "tr", "pt-BR", "", "eses", "vie"] {
            assert_eq!(Lang::from_tag(tag), Lang::En, "{tag}");
        }
    }

    #[test]
    fn the_chosen_one_wins_then_rusty_files_then_windows() {
        assert_eq!(resolve(Some(Lang::En), Some(Lang::Es), Lang::Es), Lang::En);
        assert_eq!(resolve(Some(Lang::Vi), Some(Lang::Es), Lang::En), Lang::Vi);
        assert_eq!(resolve(None, Some(Lang::Es), Lang::En), Lang::Es);
        assert_eq!(resolve(None, Some(Lang::Vi), Lang::En), Lang::Vi);
        assert_eq!(resolve(None, None, Lang::Es), Lang::Es);
        assert_eq!(resolve(None, None, Lang::En), Lang::En);
        assert_eq!(resolve(None, None, Lang::Vi), Lang::Vi);
    }

    #[test]
    fn rusty_files_settings_give_a_language_only_when_it_is_fixed() {
        assert_eq!(rusty_files_lang("theme = \"dark\"\nlanguage = \"es-ES\"\n"), Some(Lang::Es));
        assert_eq!(rusty_files_lang("language = \"vi-VN\"\n"), Some(Lang::Vi));
        assert_eq!(rusty_files_lang("language=\"de-DE\""), Some(Lang::En));
        assert_eq!(rusty_files_lang("language = \"tr\"\r\n"), Some(Lang::En));
        assert_eq!(rusty_files_lang("language = \"system\""), None);
        assert_eq!(rusty_files_lang("language = \"\""), None);
        assert_eq!(rusty_files_lang("languages = 3\n"), None);
        assert_eq!(rusty_files_lang(""), None);
        // Giá trị nằm trong một bảng không phải là ngôn ngữ của ứng dụng.
        assert_eq!(rusty_files_lang("[viewer]\nlanguage = \"es\"\n"), None);
    }

    #[test]
    fn scoped_changes_only_this_thread_and_comes_back() {
        assert_eq!(lang(), Lang::Es, "mặc định là tiếng Tây Ban Nha");
        {
            let _en = scoped(Lang::En);
            assert_eq!(t!("Hola", "Hello", "Xin chào"), "Hello");
            let n = 3;
            assert_eq!(tf!("{n} elementos", "{n} items", "{n} mục"), "3 items");
            assert_eq!(tf!("{} de {}", "{} of {}", "{} / {}", 1, 2), "1 of 2");
            std::thread::spawn(|| assert_eq!(lang(), Lang::Es, "luồng khác không nhìn thấy"))
                .join()
                .unwrap();
        }
        {
            let _vi = scoped(Lang::Vi);
            assert_eq!(t!("Hola", "Hello", "Xin chào"), "Xin chào");
            let n = 3;
            assert_eq!(tf!("{n} elementos", "{n} items", "{n} mục"), "3 mục");
        }
        assert_eq!(t!("Hola", "Hello", "Xin chào"), "Hola");
    }

    #[test]
    fn a_text_constant_follows_the_language() {
        const HI: Text = Text::new("Hola", "Hello", "Xin chào");
        fn takes(s: &str) -> String {
            s.to_string()
        }
        assert_eq!(takes(&HI), "Hola");
        assert_eq!(format!("{HI}!"), "Hola!");
        {
            let _en = scoped(Lang::En);
            assert_eq!(takes(&HI), "Hello");
            assert_eq!(HI.get(), "Hello");
        }
        {
            let _vi = scoped(Lang::Vi);
            assert_eq!(takes(&HI), "Xin chào");
            assert_eq!(HI.get(), "Xin chào");
        }
    }

    #[test]
    fn decimals_use_a_comma_in_spanish_and_vietnamese_and_a_point_in_english() {
        assert_eq!(decimal(1.5, 1), "1,5");
        assert_eq!(percent(50), "50 %");
        {
            let _en = scoped(Lang::En);
            assert_eq!(decimal(1.5, 1), "1.5");
            assert_eq!(decimal(2.0, 0), "2");
            assert_eq!(percent(50), "50%");
        }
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
        assert_eq!(choice_index(true, Lang::Es), 2);
        assert_eq!(choice_index(true, Lang::Vi), 3);
        for (i, l) in [(1, Lang::En), (2, Lang::Es), (3, Lang::Vi)] {
            let (chosen, lang) = from_choice(i, Lang::Es);
            assert_eq!((chosen, lang), (true, l));
            assert_eq!(choice_index(chosen, lang), i);
        }
        assert_eq!(from_choice(0, Lang::Es), (false, Lang::Es));
    }

    #[test]
    fn each_language_names_itself() {
        assert_eq!(Lang::En.native_name(), "English");
        assert_eq!(Lang::Es.native_name(), "Español");
        assert_eq!(Lang::Vi.native_name(), "Tiếng Việt");
        assert_eq!(Lang::Es.locale(), "es-es");
        assert_eq!(Lang::Vi.locale(), "vi-vn");
    }
}
