//! Các trang của notch khi mở. Mỗi trang vẽ bằng `Ui` chế độ tức thời và
//! yêu cầu tác vụ qua `Command`; không bao giờ gọi trực tiếp dịch vụ.

pub mod clipboard;
pub mod dashboard;
pub mod devices;
pub mod header;
pub mod lyrics;
pub mod music;
pub mod panels;
pub mod planner;
pub mod pomodoro;
pub mod recorder;
pub mod shelf;
pub mod todo;
pub mod water;
pub mod weather;

use crate::state::AppState;
use crate::ui::Ui;
use notchneik_core::geom::{Color, Point, Rect};
use notchneik_core::music_layout;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PageKind {
    Music,
    Pomodoro,
    Water,
    Shelf,
    Todo,
    /// Pin của các thiết bị không dây (spec thiết bị, 6.2).
    Devices,
    /// Lịch sử bộ nhớ tạm (D142).
    Clipboard,
    /// Tổng quan lưới 2 cột Carousel (Widgets).
    Dashboard,
    /// Tab tạm thời điều khiển trình quay màn hình khi đang quay (không nằm trong `ALL`).
    Recorder,
}

impl PageKind {
    pub const ALL: [PageKind; 8] = [
        PageKind::Music,
        PageKind::Pomodoro,
        PageKind::Water,
        PageKind::Shelf,
        PageKind::Todo,
        PageKind::Devices,
        PageKind::Clipboard,
        PageKind::Dashboard,
    ];

    /// Tổng số biến thể `PageKind` kể cả tab tạm thời `Recorder`.
    pub const COUNT: usize = Self::ALL.len() + 1;

    pub fn index(self) -> usize {
        if self == PageKind::Recorder {
            Self::ALL.len()
        } else {
            Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
        }
    }

    #[cfg(test)]
    pub fn next(self) -> PageKind {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    #[cfg(test)]
    pub fn prev(self) -> PageKind {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// Trang đang bật tiếp theo theo thứ tự của người dùng, có quay vòng
    /// (D105, D128).
    pub fn next_on(self, p: &notchneik_core::settings::PageToggles) -> PageKind {
        let pages = enabled_pages(p);
        match pages.iter().position(|k| *k == self) {
            Some(i) => pages[(i + 1) % pages.len()],
            None => next_enabled_page(self, p),
        }
    }

    /// Trang đang bật trước đó theo thứ tự của người dùng, có quay vòng
    /// (D105, D128).
    pub fn prev_on(self, p: &notchneik_core::settings::PageToggles) -> PageKind {
        let pages = enabled_pages(p);
        let i = pages.iter().position(|k| *k == self);
        match i {
            Some(i) => pages[(i + pages.len() - 1) % pages.len()],
            None => next_enabled_page(self, p),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            PageKind::Music => notchneik_core::t!("Music & video", "Nhạc & video"),
            PageKind::Pomodoro => notchneik_core::t!("Pomodoro", "Pomodoro"),
            PageKind::Water => notchneik_core::t!("Water", "Nước"),
            PageKind::Shelf => notchneik_core::t!("Shelf", "Kệ tệp"),
            PageKind::Todo => notchneik_core::t!("Tasks", "Công việc"),
            PageKind::Devices => notchneik_core::t!("Devices", "Thiết bị"),
            PageKind::Clipboard => notchneik_core::t!("Clipboard", "Bộ nhớ tạm"),
            PageKind::Dashboard => notchneik_core::t!("Dashboard", "Tổng quan"),
            PageKind::Recorder => notchneik_core::t!("Screen recording", "Quay màn hình"),
        }
    }

    /// Nhãn ngắn cho viên tab đang chọn trên thanh tab của notch.
    pub fn short_title(self) -> &'static str {
        match self {
            PageKind::Music => notchneik_core::t!("Music", "Nhạc"),
            PageKind::Pomodoro => "Pomodoro",
            PageKind::Water => notchneik_core::t!("Water", "Nước"),
            PageKind::Shelf => notchneik_core::t!("Shelf", "Kệ tệp"),
            PageKind::Todo => notchneik_core::t!("Tasks", "Việc"),
            PageKind::Devices => notchneik_core::t!("Devices", "Thiết bị"),
            PageKind::Clipboard => notchneik_core::t!("Clips", "Nhớ tạm"),
            PageKind::Dashboard => notchneik_core::t!("Widgets", "Tiện ích"),
            PageKind::Recorder => notchneik_core::t!("REC", "Đang quay"),
        }
    }

    /// Khóa ổn định để lưu trang gần nhất.
    pub fn key(self) -> &'static str {
        match self {
            PageKind::Music => "music",
            PageKind::Pomodoro => "pomodoro",
            PageKind::Water => "water",
            PageKind::Shelf => "shelf",
            PageKind::Todo => "todo",
            PageKind::Devices => "devices",
            PageKind::Clipboard => "clipboard",
            PageKind::Dashboard => "dashboard",
            PageKind::Recorder => "recorder",
        }
    }

    pub fn from_key(k: &str) -> Option<PageKind> {
        Self::ALL.iter().copied().find(|p| p.key() == k)
    }
}

/// Chiều cao phần đầu trang dùng chung (thanh trạng thái) theo dp.
pub const HEADER_H: f32 = 36.0;
/// Chiều cao hàng chấm chỉ báo trang theo dp.
pub const DOTS_H: f32 = 14.0;
/// Tổng chiều cao của một trang đang mở theo dp.
pub const PAGE_H: f32 = 156.0;
/// Chiều rộng của một trang đang mở theo dp.
pub const PAGE_W: f32 = 460.0;
/// Chiều rộng của chế độ Lời bài hát theo dp.
pub const LYRICS_W: f32 = 560.0;
/// Chiều cao mở rộng thêm của trang Nhạc khi hiển thị thanh kết quả nhận diện bài hát.
pub const RECOGNIZE_EXTRA_H: f32 = 30.0;
/// Kích thước bộ lập lịch theo dp (spec bộ lập lịch, 6.2); được cắt vừa vùng
/// làm việc nếu không đủ chỗ.
pub const PLANNER_W: f32 = 760.0;
pub const PLANNER_H: f32 = 460.0;
/// Kích thước trang xem thời tiết chi tiết theo dp (mở từ thẻ Thời tiết ở Tiện ích).
pub const WEATHER_W: f32 = 720.0;
pub const WEATHER_H: f32 = 456.0;

/// Chiều cao nội dung bên dưới phần đầu trang.
#[allow(dead_code)] // dùng cho các kế hoạch sau
pub fn height(_kind: PageKind, _st: &AppState) -> f32 {
    PAGE_H - HEADER_H - DOTS_H
}

/// Vẽ trang và xử lý đầu vào. Mỗi trang vẽ trên toàn bộ phần thân theo bố
/// cục hằng số riêng.
pub fn draw(kind: PageKind, ui: &mut Ui, st: &mut AppState, body: Rect) {
    match kind {
        PageKind::Music => music::draw(ui, st, body, false),
        PageKind::Pomodoro => pomodoro::draw(ui, st, body),
        PageKind::Water => water::draw(ui, st, body),
        PageKind::Todo => todo::draw(ui, st, body),
        PageKind::Shelf => shelf::draw(ui, st, body),
        PageKind::Devices => devices::draw(ui, st, body),
        PageKind::Clipboard => clipboard::draw(ui, st, body),
        PageKind::Dashboard => dashboard::draw(ui, st, body),
        PageKind::Recorder => recorder::draw(ui, st, body),
    }
}

/// Notch đang mở: trang nằm giữa phần đầu và các chấm; phần đầu được vẽ sau
/// để các nút của nó nằm bên trên.
pub fn draw_open(ui: &mut Ui, st: &mut AppState, body: Rect, page: PageKind) {
    draw(page, ui, st, body);
    header::draw_status(ui, st, body);
}

/// Chế độ Lời bài hát (520 dp): trang Nhạc thu hẹp bên trái, vạch chia và
/// cột lời bài hát bên phải; phần đầu trang nằm bên trên.
pub fn draw_lyrics_mode(ui: &mut Ui, st: &mut AppState, body: Rect) {
    music::draw(ui, st, body, true);
    let x = body.x + music_layout::LYRICS_SPLIT_X;
    ui.c.line(
        Point::new(x, body.y + 20.0),
        Point::new(x, body.bottom() - 20.0),
        Color::white(0.12),
        1.0,
    );
    let c = music_layout::LYRICS_COLUMN;
    lyrics::draw(ui, st, Rect::new(body.x + c.x, body.y + c.y, c.w, c.h));
    header::draw_status(ui, st, body);
}

/// Tất cả các trang theo thứ tự người dùng đã chọn (D128).
pub fn ordered_pages(p: &notchneik_core::settings::PageToggles) -> Vec<PageKind> {
    p.order.0.iter().filter_map(|i| PageKind::ALL.get(*i as usize).copied()).collect()
}

/// Các trang đang bật, theo thứ tự của người dùng (D104, D128).
pub fn enabled_pages(p: &notchneik_core::settings::PageToggles) -> Vec<PageKind> {
    ordered_pages(p).into_iter().filter(|k| page_on(*k, p)).collect()
}

fn page_on(k: PageKind, p: &notchneik_core::settings::PageToggles) -> bool {
    match k {
        PageKind::Music => p.music,
        PageKind::Pomodoro => p.pomodoro,
        PageKind::Water => p.water,
        PageKind::Shelf => p.shelf,
        PageKind::Todo => p.todo,
        PageKind::Devices => p.devices,
        PageKind::Clipboard => p.clipboard,
        PageKind::Dashboard => p.dashboard,
        PageKind::Recorder => false,
    }
}

/// Trang mở mặc định theo cài đặt: trả về `Some(kind)` nếu chọn trang cố
/// định đang bật, hoặc `None` nếu đang ở chế độ ghi nhớ trang cũ.
pub fn default_open_page(s: &notchneik_core::settings::Settings) -> Option<PageKind> {
    let key = s.default_page.page_key()?;
    let kind = PageKind::from_key(key)?;
    page_on(kind, &s.pages).then_some(kind)
}

/// `current` nếu đang bật; nếu không thì lấy trang đang bật tiếp theo theo
/// vòng tròn (khi tắt trang mà notch đang đứng; D104).
pub fn next_enabled_page(current: PageKind, p: &notchneik_core::settings::PageToggles) -> PageKind {
    let order = ordered_pages(p);
    let n = order.len();
    let start = order.iter().position(|k| *k == current).unwrap_or(0);
    (0..n)
        .map(|i| order[(start + i) % n])
        .find(|k| page_on(*k, p))
        .unwrap_or(PageKind::Music)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_titles_in_vietnamese() {
        let _vi = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::Vi);
        let t: Vec<&str> = PageKind::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(
            t,
            vec![
                "Nhạc & video",
                "Pomodoro",
                "Nước",
                "Kệ tệp",
                "Công việc",
                "Thiết bị",
                "Bộ nhớ tạm",
                "Tổng quan"
            ]
        );
    }

    #[test]
    fn page_titles_in_english() {
        let _en = notchneik_core::i18n::scoped(notchneik_core::i18n::Lang::En);
        let t: Vec<&str> = PageKind::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(
            t,
            [
                "Music & video",
                "Pomodoro",
                "Water",
                "Shelf",
                "Tasks",
                "Devices",
                "Clipboard",
                "Dashboard"
            ]
        );
    }

    #[test]
    fn next_enabled_page_skips_the_off_ones() {
        use notchneik_core::settings::PageToggles;
        let no_water = PageToggles {
            water: false,
            ..Default::default()
        };
        assert_eq!(next_enabled_page(PageKind::Water, &no_water), PageKind::Shelf);
        assert_eq!(next_enabled_page(PageKind::Music, &no_water), PageKind::Music);
        let only_music = PageToggles {
            music: true,
            pomodoro: false,
            water: false,
            shelf: false,
            todo: false,
            devices: false,
            clipboard: false,
            dashboard: false,
            order: Default::default(),
        };
        assert_eq!(next_enabled_page(PageKind::Todo, &only_music), PageKind::Music);
        assert_eq!(
            enabled_pages(&no_water),
            vec![
                PageKind::Music,
                PageKind::Pomodoro,
                PageKind::Shelf,
                PageKind::Todo,
                PageKind::Clipboard,
                PageKind::Dashboard
            ]
        );
        assert_eq!(PageKind::Pomodoro.next_on(&no_water), PageKind::Shelf);
        assert_eq!(PageKind::Shelf.prev_on(&no_water), PageKind::Pomodoro);
        assert_eq!(PageKind::Music.prev_on(&no_water), PageKind::Dashboard);
    }

    #[test]
    fn the_core_page_keys_follow_the_pages() {
        let keys: Vec<&str> = PageKind::ALL.iter().map(|p| p.key()).collect();
        assert_eq!(keys, notchneik_core::settings::PAGE_KEYS);
    }

    #[test]
    fn the_users_order_drives_the_dots_and_the_arrows() {
        use notchneik_core::settings::{PageOrder, PageToggles};
        let p = PageToggles {
            water: false,
            order: PageOrder::from_keys(&["todo", "shelf", "water", "music"]),
            ..Default::default()
        };
        assert_eq!(
            enabled_pages(&p),
            vec![
                PageKind::Todo,
                PageKind::Shelf,
                PageKind::Music,
                PageKind::Pomodoro,
                PageKind::Clipboard,
                PageKind::Dashboard
            ]
        );
        assert_eq!(PageKind::Todo.next_on(&p), PageKind::Shelf);
        assert_eq!(PageKind::Shelf.next_on(&p), PageKind::Music, "bỏ qua trang nước đã tắt");
        assert_eq!(PageKind::Todo.prev_on(&p), PageKind::Dashboard, "quay vòng lại");
        assert_eq!(
            next_enabled_page(PageKind::Water, &p),
            PageKind::Music,
            "trang tiếp theo sau trang nước theo thứ tự"
        );
    }

    #[test]
    fn default_open_page_respects_remember_fixed_and_disabled() {
        use notchneik_core::settings::{DefaultPage, Settings};
        let mut s = Settings::default();
        assert_eq!(default_open_page(&s), None);

        s.default_page = DefaultPage::Shelf;
        assert_eq!(default_open_page(&s), Some(PageKind::Shelf));

        s.pages.shelf = false;
        assert_eq!(default_open_page(&s), None);
    }

    #[test]
    fn page_order_wraps() {
        assert_eq!(PageKind::Todo.next(), PageKind::Devices);
        assert_eq!(PageKind::Devices.next(), PageKind::Clipboard);
        assert_eq!(PageKind::Clipboard.next(), PageKind::Dashboard);
        assert_eq!(PageKind::Dashboard.next(), PageKind::Music);
        assert_eq!(PageKind::Music.prev(), PageKind::Dashboard);
        assert_eq!(PageKind::ALL.len(), 8);
        assert_eq!(PageKind::Music.next(), PageKind::Pomodoro);
    }

    #[test]
    fn keys_round_trip() {
        for p in PageKind::ALL {
            assert_eq!(PageKind::from_key(p.key()), Some(p));
        }
        assert_eq!(PageKind::from_key("nope"), None);
    }
}
