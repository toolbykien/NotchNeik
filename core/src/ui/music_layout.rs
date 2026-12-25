//! Bố cục của trang Âm nhạc (mục 5.6 của thiết kế): vị trí ảnh bìa,
//! văn bản, thanh tiến trình và các nút, tính bằng dp tương đối theo phần
//! thân notch; cùng định dạng thời gian.

use crate::geom::{Point, Rect};
use crate::timeline::Timeline;

/// Kích thước cạnh ảnh bìa.
pub const ART: f32 = 62.0;
/// Chiều cao các nút (dạng viên thuốc 22 như của Pomodoro) và cạnh các nút
/// tròn (lời bài hát, loa).
pub const BTN: f32 = 22.0;
/// Chiều rộng viên thuốc phát/tạm dừng và các nút trước/tiếp.
pub const PLAY_W: f32 = 44.0;
pub const SKIP_W: f32 = 28.0;
/// Khoảng cách giữa các nút liền kề (giống các viên thuốc Pomodoro).
pub const BTN_GAP: f32 = 8.0;
/// Tâm dọc của hàng điều khiển: kết thúc tại y = 137, cân đối bên trong
/// thân 156 dp và vẫn thoáng phía trên vùng mở dock (y = 146).
const BTN_Y: f32 = 126.0;
/// Tâm dọc của thanh tiến trình và nhãn thời gian.
const BAR_Y: f32 = 98.0;
/// Chiều rộng thanh trượt âm lượng xuất hiện cạnh biểu tượng loa.
pub const VOLUME_W: f32 = 72.0;
/// Chiều rộng ảnh thu nhỏ video (chiều cao là [`ART`]) và vị trí bắt đầu
/// phần chữ của video.
pub const VIDEO_ART_W: f32 = 110.0;
pub const VIDEO_TEXT_X: f32 = 144.0;
/// Số giây tua nhanh −10 và +10.
pub const SKIP_S: f64 = 10.0;
/// Lề phải của thời gian còn lại.
const RIGHT_MARGIN: f32 = 25.0;
/// Ở chế độ Lời bài hát, đường phân cách dọc và vị trí bắt đầu cột lời.
pub const LYRICS_SPLIT_X: f32 = 276.0;
pub const LYRICS_COLUMN: Rect = Rect::new(288.0, 16.0, 250.0, 124.0);

/// Các hình chữ nhật của trang, tương đối theo phần thân (gốc ở góc trên trái).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub art: Rect,
    pub title: Rect,
    pub artist: Rect,
    pub elapsed: Rect,
    pub bar: Rect,
    pub remaining: Rect,
    pub prev: Rect,
    pub play: Rect,
    pub next: Rect,
    pub lyrics_btn: Rect,
    pub volume_btn: Rect,
    pub volume_slider: Rect,
    /// Nút tìm kiếm / nhận diện bài hát ở góc trên bên phải.
    pub recognize_btn: Rect,
    /// Thanh hiển thị kết quả nhận diện bài hát dọc cạnh dưới notch.
    pub recognize_bar: Rect,
    /// Chỉ dùng với video (rỗng với nhạc): −10 giây, +10 giây và mở cửa sổ phát.
    pub back: Rect,
    pub forward: Rect,
    pub open_btn: Rect,
}

/// Bố cục cho phần thân `body` (460×156, hoặc 560×156 ở chế độ Lời bài hát,
/// nơi cột bên trái thu hẹp lại).
pub fn layout(body: Rect, lyrics_mode: bool) -> Layout {
    let (x0, y0) = (body.x, body.y);
    // Cạnh phải của cột văn bản và hàng thanh tiến trình.
    let right = if lyrics_mode {
        LYRICS_SPLIT_X - 12.0
    } else {
        body.w - RIGHT_MARGIN
    };
    let bar_x = if lyrics_mode { 76.0 } else { 77.0 };
    let bar_right = if lyrics_mode { 208.0 } else { 377.0 };
    let play_x = if lyrics_mode { 142.0 } else { 230.0 };
    let text_x = 100.0;
    let btn_y = y0 + BTN_Y;
    let play = Rect::from_center(Point::new(x0 + play_x, btn_y), PLAY_W, BTN);
    let prev = Rect::new(play.x - BTN_GAP - SKIP_W, play.y, SKIP_W, BTN);
    let next = Rect::new(play.right() + BTN_GAP, play.y, SKIP_W, BTN);
    let (volume_btn, volume_slider, recognize_btn, open_btn, lyrics_btn) = if lyrics_mode {
        let lyrics = square_at(x0 + 52.0, btn_y, BTN);
        let open = square_at(x0 + 232.0, btn_y, BTN);
        let rec = square_at(x0 + LYRICS_SPLIT_X - 18.0, y0 + 18.0, 20.0);
        (Rect::new(0.0, 0.0, 0.0, 0.0), Rect::new(0.0, 0.0, 0.0, 0.0), rec, open, lyrics)
    } else {
        let open = square_at(x0 + 53.0, btn_y, BTN);
        let lyrics = Rect::new(open.right() + BTN_GAP, open.y, BTN, BTN);
        let vb = square_at(x0 + 424.0, btn_y, BTN);
        let rec = square_at(x0 + body.w - 25.0, y0 + 18.0, 20.0);
        let vs = Rect::new(vb.x - BTN_GAP - VOLUME_W, btn_y - 7.0, VOLUME_W, 14.0);
        (vb, vs, rec, open, lyrics)
    };
    let recognize_bar = if lyrics_mode {
        Rect::new(x0 + 22.0, y0 + 148.0, LYRICS_SPLIT_X - 34.0, 22.0)
    } else {
        Rect::new(x0 + 22.0, y0 + 148.0, (body.w - 44.0).max(120.0), 22.0)
    };
    let times_y = y0 + BAR_Y - 10.0;
    Layout {
        art: Rect::new(x0 + 22.0, y0 + 20.0, ART, ART),
        title: Rect::new(x0 + text_x, y0 + 42.0, right - text_x, 20.0),
        artist: Rect::new(x0 + text_x, y0 + 60.0, right - text_x, 20.0),
        elapsed: Rect::new(x0 + 25.0, times_y, bar_x - 25.0 - 4.0, 20.0),
        bar: Rect::new(x0 + bar_x, y0 + BAR_Y - 7.0, bar_right - bar_x, 14.0),
        remaining: Rect::new(x0 + bar_right + 6.0, times_y, right - bar_right - 6.0, 20.0),
        prev,
        play,
        next,
        lyrics_btn,
        volume_btn,
        volume_slider,
        recognize_btn,
        recognize_bar,
        back: Rect::new(0.0, 0.0, 0.0, 0.0),
        forward: Rect::new(0.0, 0.0, 0.0, 0.0),
        open_btn,
    }
}

/// Bố cục khi phát video (D157), cho phần thân 420×140: ảnh thu nhỏ nằm ngang,
/// chữ ở bên phải và −10 / +10 cạnh nút tạm dừng. Phần còn lại giữ nguyên như
/// khi phát nhạc. Thanh trượt âm lượng chiếm chỗ nút "tiếp theo" (nút này ẩn đi
/// khi thanh trượt đang mở).
pub fn video_layout(body: Rect) -> Layout {
    let l = layout(body, false);
    let text = |r: Rect| Rect::new(body.x + VIDEO_TEXT_X, r.y, r.right() - body.x - VIDEO_TEXT_X, r.h);
    let back = Rect::new(l.play.x - BTN_GAP - SKIP_W, l.play.y, SKIP_W, BTN);
    let forward = Rect::new(l.play.right() + BTN_GAP, l.play.y, SKIP_W, BTN);
    Layout {
        art: Rect::new(l.art.x, l.art.y, VIDEO_ART_W, ART),
        title: text(l.title),
        artist: text(l.artist),
        prev: Rect::new(back.x - BTN_GAP - SKIP_W, back.y, SKIP_W, BTN),
        next: Rect::new(forward.right() + BTN_GAP, forward.y, SKIP_W, BTN),
        back,
        forward,
        ..l
    }
}

/// Vị trí cần tua tới khi nhấn −10 hoặc +10, không vượt ra ngoài video;
/// `None` nếu không có thời lượng (phát trực tiếp).
pub fn skip_target(t: &Timeline, now: f64, delta_s: f64) -> Option<f64> {
    t.has_duration().then(|| (t.position_at(now) + delta_s).clamp(0.0, t.duration_s))
}

/// Cạnh lớn nhất (tính bằng pixel) để giải mã ảnh `w`×`h` khi ảnh bìa vuông
/// có cạnh `side_px`: ảnh bìa video được vẽ rộng hơn.
pub fn art_limit(w: u32, h: u32, side_px: u32) -> u32 {
    if crate::nowplaying::is_wide_art(w, h) {
        (side_px as f32 * VIDEO_ART_W / ART).round() as u32
    } else {
        side_px
    }
}

/// Thời gian đã phát và còn lại ("1:23", "-2:10"); "--:--" và chuỗi rỗng khi không có thời lượng.
pub fn fmt_times(t: &Timeline, now: f64) -> (String, String) {
    if !t.has_duration() {
        return ("--:--".to_string(), String::new());
    }
    let pos = t.position_at(now).clamp(0.0, t.duration_s);
    (mmss(pos), format!("-{}", mmss(t.duration_s - pos)))
}

/// Số giây định dạng thành "m:ss" hoặc "h:mm:ss".
pub fn mmss(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Mức âm lượng cần yêu cầu khi đang kéo hoặc thả thanh trượt (`target`),
/// hoặc `None` nếu không đổi so với `current`: giữ chuột không di chuyển
/// không được gửi lệnh mỗi frame.
pub fn volume_command(target: Option<f32>, current: f32) -> Option<f32> {
    target.filter(|t| (t - current).abs() > 0.001)
}

/// Trạng thái tắt tiếng cần yêu cầu khi nhấn loa: ngược với hiện tại, hoặc
/// `None` nếu chưa nhận được báo cáo âm lượng đầu tiên (chưa biết đảo gì).
pub fn mute_command(known: bool, muted: bool) -> Option<bool> {
    known.then_some(!muted)
}

/// Hình vuông tâm `(cx, cy)` cạnh `d`.
pub fn square_at(cx: f32, cy: f32, d: f32) -> Rect {
    Rect::from_center(Point::new(cx, cy), d, d)
}

/// Số frame mỗi giây cần cho thanh tiến trình của bài hát dài `duration_s`
/// trên thanh dài `bar_dp` (O7): hai frame cho mỗi dp phần tô tiến thêm, trong
/// khoảng từ 4 (giây hiển thị lệch tối đa ≤ 0,25 s) đến 30. Bài hát bình thường
/// chỉ cần 4; trước đây là 30 frame, gần như giống hệt nhau.
pub fn progress_fps(bar_dp: f32, duration_s: f64) -> f64 {
    if duration_s <= 0.0 {
        return 30.0;
    }
    (2.0 * bar_dp as f64 / duration_s).clamp(4.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_progress_bar_asks_only_the_frames_it_needs() {
        assert_eq!(progress_fps(200.0, 180.0), 4.0, "bài hát 3 phút");
        assert_eq!(progress_fps(200.0, 10.0), 30.0, "clip ngắn chạy nhanh");
        assert!((progress_fps(200.0, 40.0) - 10.0).abs() < 1e-9);
        assert_eq!(progress_fps(200.0, 0.0), 30.0);
    }

    #[test]
    fn layout_matches_the_spec() {
        let l = layout(Rect::new(0.0, 0.0, 460.0, 156.0), false);
        assert_eq!(l.art, Rect::new(22.0, 20.0, 62.0, 62.0));
        assert_eq!((l.bar.x, l.bar.right(), l.bar.center().y), (77.0, 377.0, 98.0));
        assert_eq!((l.play.center().x, l.play.center().y), (230.0, 126.0));
        assert_eq!((l.play.w, l.play.h), (PLAY_W, BTN));
        assert_eq!((l.prev.w, l.next.w), (SKIP_W, SKIP_W));
        assert_eq!(l.prev.right() + BTN_GAP, l.play.x);
        assert_eq!(l.play.right() + BTN_GAP, l.next.x);
        assert_eq!(l.remaining.right(), 460.0 - 25.0);
        assert_eq!((l.open_btn.center().x, l.open_btn.center().y), (53.0, 126.0));
        assert_eq!((l.lyrics_btn.center().x, l.lyrics_btn.center().y), (83.0, 126.0));
        assert_eq!(l.volume_btn.center().y, 126.0);
        assert!(l.recognize_btn.bottom() <= l.title.y, "nút tìm kiếm nằm ở góc trên phải");
        assert!(l.recognize_btn.right() <= 460.0 - 15.0);
        assert!(l.recognize_bar.y >= l.play.bottom());
        assert_eq!(l.title.x, 100.0);
        assert_eq!(l.title.center().y, 52.0);
        assert_eq!(l.artist.center().y, 70.0);
        assert_eq!(l.elapsed.x, 25.0);
        assert!(l.volume_slider.right() <= l.volume_btn.x);
        assert!(
            l.volume_slider.x >= l.next.right() + BTN_GAP,
            "{:?} đè lên {:?}",
            l.volume_slider,
            l.next
        );
        assert_eq!(l.volume_slider.w, VOLUME_W);
    }

    #[test]
    fn video_layout_matches_the_spec() {
        let body = Rect::new(0.0, 0.0, 460.0, 156.0);
        let (v, m) = (video_layout(body), layout(body, false));
        assert_eq!(v.art, Rect::new(22.0, 20.0, 110.0, 62.0));
        assert_eq!((v.title.x, v.artist.x), (144.0, 144.0));
        assert_eq!((v.title.right(), v.artist.right()), (435.0, 435.0));
        assert_eq!((v.bar, v.elapsed, v.remaining), (m.bar, m.elapsed, m.remaining));
        assert_eq!((v.play, v.volume_btn, v.volume_slider), (m.play, m.volume_btn, m.volume_slider));
        assert_eq!((v.open_btn.center().x, v.lyrics_btn.center().x), (53.0, 83.0));
        let row = [v.open_btn, v.lyrics_btn, v.prev, v.back, v.play, v.forward, v.next, v.volume_btn];
        for p in row.windows(2) {
            assert!(p[1].x - p[0].right() >= BTN_GAP, "{:?} sát {:?}", p[0], p[1]);
        }
        assert!(row.iter().all(|r| r.bottom() <= 140.0));
        assert!(v.recognize_btn.bottom() <= v.title.y, "nút tìm kiếm nằm ở góc trên phải");
        assert_eq!(video_layout(Rect::new(100.0, 50.0, 460.0, 156.0)).back.x, 272.0);
    }

    #[test]
    fn music_has_no_video_buttons() {
        for (w, lyrics) in [(460.0, false), (560.0, true)] {
            let l = layout(Rect::new(0.0, 0.0, w, 156.0), lyrics);
            assert!([l.back, l.forward].iter().all(|r| r.w == 0.0));
            assert_eq!(l.open_btn.w, BTN);
        }
    }

    #[test]
    fn skipping_stays_inside_the_video() {
        let t = Timeline::new(4.0, 100.0, 0.0, false);
        assert_eq!(skip_target(&t, 0.0, -SKIP_S), Some(0.0));
        assert_eq!(skip_target(&t, 0.0, SKIP_S), Some(14.0));
        assert_eq!(skip_target(&Timeline::new(95.0, 100.0, 0.0, false), 0.0, SKIP_S), Some(100.0));
        // Khi đang chạy thì tính từ vị trí hiện tại, không phải báo cáo gần nhất.
        assert_eq!(skip_target(&Timeline::new(20.0, 100.0, 0.0, true), 5.0, SKIP_S), Some(35.0));
        assert_eq!(
            skip_target(&Timeline::new(20.0, 0.0, 0.0, true), 5.0, SKIP_S),
            None,
            "phát trực tiếp"
        );
    }

    #[test]
    fn only_wide_art_is_decoded_bigger() {
        assert_eq!(art_limit(300, 300, 62), 62, "nhạc vẫn giữ như cũ");
        assert_eq!(art_limit(1280, 720, 62), 110);
        assert_eq!(art_limit(1280, 720, 155), 275);
    }

    #[test]
    fn controls_sit_above_the_page_dots() {
        for (w, lyrics) in [(460.0, false), (560.0, true)] {
            let l = layout(Rect::new(0.0, 0.0, w, 156.0), lyrics);
            for r in [l.prev, l.play, l.next, l.lyrics_btn, l.recognize_btn] {
                assert!(r.bottom() <= 140.0, "{r:?} (lời bài hát: {lyrics})");
                assert!(r.bottom() <= l.recognize_bar.y, "{r:?} đè lên {:?}", l.recognize_bar);
            }
            assert!(l.bar.bottom() <= l.play.y, "{:?} chạm {:?}", l.bar, l.play);
            assert!(l.elapsed.y >= l.artist.center().y + 8.0, "{:?}", l.elapsed);
        }
    }

    #[test]
    fn the_speaker_click_toggles_mute_once_the_volume_is_known() {
        assert_eq!(mute_command(true, false), Some(true));
        assert_eq!(mute_command(true, true), Some(false));
        // Trước báo cáo đầu tiên từ Windows chưa biết phải đảo trạng thái nào.
        assert_eq!(mute_command(false, false), None);
    }

    #[test]
    fn layout_follows_the_body_origin() {
        let l = layout(Rect::new(100.0, 50.0, 460.0, 156.0), false);
        assert_eq!(l.art, Rect::new(122.0, 70.0, 62.0, 62.0));
        assert_eq!(l.play.center().y, 50.0 + 126.0);
        assert_eq!(l.volume_slider.center().y, 50.0 + 126.0);
    }

    #[test]
    fn lyrics_layout_squeezes_the_left_column() {
        let l = layout(Rect::new(0.0, 0.0, 560.0, 156.0), true);
        assert_eq!((l.bar.x, l.bar.right()), (76.0, 208.0));
        assert_eq!(l.play.center().x, 142.0);
        assert_eq!(l.prev.right() + BTN_GAP, l.play.x);
        assert_eq!(l.play.right() + BTN_GAP, l.next.x);
        assert!(l.prev.x >= l.lyrics_btn.right() + BTN_GAP, "{:?} đè lên {:?}", l.prev, l.lyrics_btn);
        assert!(l.open_btn.x >= l.next.right() + BTN_GAP, "{:?} đè lên {:?}", l.open_btn, l.next);
        assert!(l.open_btn.right() < LYRICS_SPLIT_X);
        assert!(l.recognize_btn.bottom() <= l.title.y, "nút tìm kiếm nằm ở góc trên phải cột trái");
        assert!(l.recognize_btn.right() <= LYRICS_SPLIT_X);
        assert!(l.next.right() < LYRICS_SPLIT_X);
        assert!(l.remaining.right() < LYRICS_SPLIT_X);
        assert!(l.title.right() <= LYRICS_SPLIT_X);
        assert_eq!(l.art, Rect::new(22.0, 20.0, 62.0, 62.0));
    }

    #[test]
    fn volume_is_only_sent_when_it_changes() {
        assert_eq!(volume_command(None, 0.5), None);
        // Giữ chuột không di chuyển: cùng giá trị thì không gửi lại.
        assert_eq!(volume_command(Some(0.5), 0.5), None);
        assert_eq!(volume_command(Some(0.5004), 0.5), None);
        assert_eq!(volume_command(Some(0.7), 0.5), Some(0.7));
        assert_eq!(volume_command(Some(0.0), 0.02), Some(0.0));
    }

    #[test]
    fn times_without_duration_are_dashes() {
        let t = Timeline::new(83.0, 213.0, 0.0, false);
        assert_eq!(fmt_times(&t, 0.0), ("1:23".to_string(), "-2:10".to_string()));
        assert_eq!(
            fmt_times(&Timeline::new(10.0, 0.0, 0.0, true), 0.0),
            ("--:--".to_string(), String::new())
        );
        // Ngoại suy: 5 giây sau, khi đang phát.
        let p = Timeline::new(83.0, 213.0, 0.0, true);
        assert_eq!(fmt_times(&p, 5.0), ("1:28".to_string(), "-2:05".to_string()));
        // Từ một giờ trở lên có hiển thị giờ.
        assert_eq!(fmt_times(&Timeline::new(3725.0, 7200.0, 0.0, false), 0.0).0, "1:02:05");
    }
}
