//! Ngôn ngữ mà giao diện sử dụng (D147): ngôn ngữ đã chọn trong Cài đặt hoặc,
//! với "Hệ thống", dùng ngôn ngữ của Rusty Files nếu có chỉ định và nếu không
//! thì dùng ngôn ngữ của Windows. Được quyết định lúc khởi động và mỗi khi
//! lựa chọn thay đổi; không có gì theo dõi liên tục trong lúc chạy.

use notchneik_core::i18n::{self, Lang};
use std::sync::atomic::{AtomicU8, Ordering};
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

/// Ngôn ngữ mà "Hệ thống" sẽ chọn, để hiển thị trong danh sách ("Hệ thống
/// (Tiếng Tây Ban Nha)"). 0: tiếng Tây Ban Nha, 1: tiếng Anh, 2: tiếng Việt.
static SYSTEM: AtomicU8 = AtomicU8::new(0);

/// Ngôn ngữ giao diện của Windows.
fn windows_lang() -> Lang {
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut buf), 0) };
    if n <= 1 {
        return Lang::En;
    }
    Lang::from_tag(&String::from_utf16_lossy(&buf[..n as usize - 1]))
}

/// Ngôn ngữ cố định của Rusty Files, nếu đã cài và có đặt: lấy từ
/// `settings.toml` của nó hoặc từ `--lang` lúc mở NotchNeik (D149).
fn rusty_files_lang() -> Option<Lang> {
    crate::addon::rusty_files_setting("language").map(|code| Lang::from_tag(&code))
}

/// Ngôn ngữ mà "Hệ thống" sẽ chọn vào lúc này.
pub fn system() -> Lang {
    match SYSTEM.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Vi,
        _ => Lang::Es,
    }
}

/// Quyết định ngôn ngữ theo các thiết lập này và áp dụng cho toàn bộ app.
pub fn apply(chosen: bool, lang: Lang) -> Lang {
    let rf = rusty_files_lang();
    let win = windows_lang();
    let sys = i18n::resolve(None, rf, win);
    let sys_code = match sys {
        Lang::Es => 0,
        Lang::En => 1,
        Lang::Vi => 2,
    };
    SYSTEM.store(sys_code, Ordering::Relaxed);
    let l = i18n::resolve(chosen.then_some(lang), rf, win);
    i18n::set_lang(l);
    pinfo!(
        "language: {l:?} ({})",
        if chosen {
            "chosen in settings"
        } else if rf.is_some() {
            "from Rusty Files"
        } else {
            "from Windows"
        }
    );
    l
}
