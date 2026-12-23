//! Khi nào một nguồn hệ thống phát thông báo (spec thông báo và HUD, 6.4;
//! D89): giá trị đầu tiên không bao giờ báo, bộ sạc chỉ báo khi đổi trạng
//! thái, mạng xác nhận mất kết nối sau 3 giây và im lặng sau khi máy tỉnh
//! giấc, phím nhấn giữ chỉ tính một lần bấm, và tên ngắn của ngôn ngữ.

/// Mất Internet kéo dài chừng này sẽ thành thông báo.
pub const NET_CONFIRM_S: f64 = 3.0;
/// Sau khi máy tỉnh giấc, mạng và tai nghe im lặng trong khoảng thời gian này.
pub const RESUME_QUIET_S: f64 = 10.0;
/// Sau khi đổi sạc hoặc tỉnh giấc, độ sáng im lặng trong khoảng thời gian này.
pub const BRIGHTNESS_QUIET_S: f64 = 5.0;

/// Kiểm tra xem có đang nằm trong `secs` giây kể từ `since` hay không.
pub fn quiet(now: f64, since: Option<f64>, secs: f64) -> bool {
    since.is_some_and(|t| now - t < secs)
}

/// Bộ sạc: chỉ báo khi `charging` thay đổi trên máy tính có pin.
#[derive(Clone, Debug, Default)]
pub struct ChargerWatch {
    last: Option<bool>,
}

impl ChargerWatch {
    /// `Some(charging)` nếu khác giá trị trước đó; giá trị đầu tiên, máy
    /// không pin hoặc giá trị giống nhau sẽ trả về `None`.
    pub fn update(&mut self, has_battery: bool, charging: bool) -> Option<bool> {
        if !has_battery {
            self.last = None;
            return None;
        }
        let prev = self.last.replace(charging);
        prev.filter(|p| *p != charging).map(|_| charging)
    }
}

/// Tin trạng thái mạng.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetNews {
    Lost,
    Back,
}

/// Kết nối Internet, với thời gian chờ `NET_CONFIRM_S`.
#[derive(Clone, Debug, Default)]
pub struct NetWatch {
    online: Option<bool>,
    lost_since: Option<f64>,
    reported_lost: bool,
}

impl NetWatch {
    /// Giá trị mới. Mất mạng bắt đầu đếm giờ (trừ khi đang im lặng, khi đó sẽ
    /// bỏ qua); có mạng lại sau một lần mất đã báo sẽ trả về `Back` ngay lập tức.
    pub fn update(&mut self, online: bool, now: f64, quiet: bool) -> Option<NetNews> {
        let prev = self.online.replace(online);
        if online {
            self.lost_since = None;
            return std::mem::take(&mut self.reported_lost).then_some(NetNews::Back);
        }
        if prev == Some(true) && !quiet {
            self.lost_since = Some(now);
        }
        None
    }

    /// Máy vừa tỉnh giấc từ chế độ ngủ: lần mất mạng đang đếm từ trước khi
    /// ngủ bị hủy (Wi-Fi ngắt khi ngủ; D95).
    pub fn forget(&mut self) {
        self.lost_since = None;
    }

    /// Thời điểm gọi [`NetWatch::tick`], nếu đang đếm thời gian mất mạng.
    pub fn due(&self) -> Option<f64> {
        self.lost_since.map(|t| t + NET_CONFIRM_S)
    }

    /// `Lost` nếu mất mạng đã kéo dài đủ `NET_CONFIRM_S`.
    pub fn tick(&mut self, now: f64) -> Option<NetNews> {
        let due = self.due()?;
        if now < due {
            return None;
        }
        self.lost_since = None;
        self.reported_lost = true;
        Some(NetNews::Lost)
    }
}

/// Một phím: lặp phím tự động không tính là lần nhấn mới.
#[derive(Clone, Debug, Default)]
pub struct KeyEdge {
    down: bool,
}

impl KeyEdge {
    /// `true` chỉ ở lần nhấn xuống đầu tiên.
    pub fn press(&mut self, down: bool) -> bool {
        let first = down && !self.down;
        self.down = down;
        first
    }
}

/// Bố cục bàn phím của cửa sổ đang hoạt động: mỗi cửa sổ có bố cục riêng,
/// nên chỉ báo khi thay đổi trong cùng một cửa sổ (Win+Space, Alt+Shift);
/// chuyển sang cửa sổ khác có bàn phím khác thì không báo (D98).
#[derive(Clone, Debug, Default)]
pub struct LayoutWatch {
    last: Option<(isize, u64)>,
}

impl LayoutWatch {
    /// `true` nếu `hkl` đổi sang giá trị khác trong cùng cửa sổ `hwnd`.
    pub fn update(&mut self, hwnd: isize, hkl: u64) -> bool {
        let prev = self.last.replace((hwnd, hkl));
        prev.is_some_and(|(w, k)| w == hwnd && k != hkl)
    }
}

/// Tên ngắn của ngôn ngữ: mã ISO 639-2 viết hoa ("SPA", "ENG").
pub fn short_lang(iso3: &str) -> String {
    iso3.chars()
        .filter(char::is_ascii_alphabetic)
        .take(3)
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Nơi tra tên bố cục bàn phím trong registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Klid {
    /// Khóa con nguyên bản của `Keyboard Layouts` ("0000040A").
    Direct(String),
    /// Khóa con có `Layout Id` bằng số này.
    LayoutId(u16),
}

/// KLID của một HKL: word cao là bố cục; nếu bắt đầu bằng F thì là một `Layout Id`.
pub fn klid_from_hkl(hkl: u64) -> Klid {
    let device = ((hkl >> 16) & 0xFFFF) as u16;
    if device & 0xF000 == 0xF000 {
        Klid::LayoutId(device & 0x0FFF)
    } else {
        Klid::Direct(format!("0000{device:04X}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charger_news_only_on_a_change() {
        let mut w = ChargerWatch::default();
        assert_eq!(w.update(true, false), None);
        assert_eq!(w.update(true, true), Some(true));
        assert_eq!(w.update(true, true), None);
        assert_eq!(w.update(true, false), Some(false));
        assert_eq!(w.update(false, true), None);
    }

    #[test]
    fn net_loss_is_news_after_three_seconds() {
        let mut w = NetWatch::default();
        assert_eq!(w.update(true, 0.0, false), None);
        assert_eq!(w.update(false, 10.0, false), None);
        assert_eq!(w.due(), Some(13.0));
        assert_eq!(w.tick(12.9), None);
        assert_eq!(w.tick(13.0), Some(NetNews::Lost));
        assert_eq!(w.due(), None);
        assert_eq!(w.tick(14.0), None);
        assert_eq!(w.update(true, 20.0, false), Some(NetNews::Back));
    }

    #[test]
    fn resume_forgets_a_pending_loss() {
        // Wi-Fi ngắt khi ngủ và máy vào chế độ ngủ trước khi đủ 3 giây: khi
        // thức dậy sẽ không báo lần mất mạng đó.
        let mut w = NetWatch::default();
        w.update(true, 0.0, false);
        w.update(false, 10.0, false);
        assert!(w.due().is_some());
        w.forget();
        assert_eq!(w.due(), None);
        assert_eq!(w.tick(14.0), None);
        assert_eq!(w.update(true, 20.0, false), None, "chưa từng báo mất thì không có Back");
    }

    #[test]
    fn a_short_drop_is_not_news() {
        let mut w = NetWatch::default();
        w.update(true, 0.0, false);
        w.update(false, 10.0, false);
        assert_eq!(w.update(true, 11.0, false), None);
        assert_eq!(w.due(), None);
        assert_eq!(w.tick(14.0), None);
    }

    #[test]
    fn back_online_needs_a_reported_loss() {
        let mut w = NetWatch::default();
        assert_eq!(w.update(false, 0.0, false), None);
        assert_eq!(w.due(), None, "giá trị đầu tiên không tính là mất mạng");
        assert_eq!(w.update(true, 5.0, false), None);
    }

    #[test]
    fn a_loss_during_the_quiet_is_forgotten() {
        let mut w = NetWatch::default();
        w.update(true, 0.0, false);
        assert_eq!(w.update(false, 5.0, true), None);
        assert_eq!(w.due(), None);
        assert_eq!(w.update(true, 30.0, false), None);
    }

    #[test]
    fn quiet_counts_from_since() {
        assert!(quiet(9.9, Some(0.0), 10.0));
        assert!(!quiet(10.0, Some(0.0), 10.0));
        assert!(!quiet(5.0, None, 10.0));
    }

    #[test]
    fn key_edge_ignores_auto_repeat() {
        let mut k = KeyEdge::default();
        assert!(k.press(true));
        assert!(!k.press(true));
        assert!(!k.press(false));
        assert!(k.press(true));
    }

    #[test]
    fn layout_news_only_within_the_same_window() {
        let mut w = LayoutWatch::default();
        assert!(!w.update(1, 0x040A_040A), "giá trị đầu tiên không báo");
        assert!(!w.update(1, 0x040A_040A));
        assert!(w.update(1, 0x0409_0409), "Win+Space trong cùng cửa sổ");
        assert!(!w.update(2, 0x040A_040A), "cửa sổ khác với bàn phím riêng");
        assert!(w.update(2, 0x0409_0409));
    }

    #[test]
    fn short_lang_is_the_upper_iso3() {
        assert_eq!(short_lang("spa"), "SPA");
        assert_eq!(short_lang("eng"), "ENG");
        assert_eq!(short_lang("chr_x"), "CHR");
    }

    #[test]
    fn klid_from_hkl_covers_the_three_shapes() {
        assert_eq!(klid_from_hkl(0x040A_040A), Klid::Direct("0000040A".into()));
        assert_eq!(klid_from_hkl(0x0809_0409), Klid::Direct("00000809".into()));
        assert_eq!(klid_from_hkl(0xF002_0409), Klid::LayoutId(2));
    }
}
