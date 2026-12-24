//! Hình học của notch và chuyển động bằng lò xo.
// Những phần chưa dùng sẽ được dùng trong các kế hoạch tiếp theo (Âm nhạc, Shelf, cài đặt).
#![allow(dead_code)]

use notchneik_core::geom::Rect;
use notchneik_core::spring::Spring;

/// Tai lõm nơi notch hòa vào cạnh trên của màn hình: lớn dần theo
/// bán kính góc bo (đóng r14 → 10, trang r32 → 22, thông báo nhanh r19 → 13, mục 5.5 của thiết kế).
pub fn shoulder_for(radius: f32) -> f32 {
    (radius * 0.7).round().clamp(2.0, MAX_SHOULDER)
}
/// Tai lõm lớn nhất được vẽ (của một trang).
pub const MAX_SHOULDER: f32 = 22.0;
/// Khoảng trống xung quanh notch trên khung vẽ. Khi mở, được tô với alpha
/// 1/255 để vẫn bắt chuột (lề rộng rãi cho bảng lớn); khi đóng, trong suốt
/// hoàn toàn và thao tác nhấp chuột xuyên qua.
/// MAX_SHOULDER + HIT_MARGIN giữ chẵn (34) để cạnh thân rơi đúng vào
/// số nguyên pixel ở tỷ lệ 150%.
pub const HIT_MARGIN: f32 = 12.0;
/// Khoảng trống dành dưới notch cho thanh tab nổi tách rời và nhãn chú giải
/// khi di chuột (7 khe hở + 28 dock + 5 khe hở + 20 tooltip + 4 lề).
pub const DETACHED_DOCK_ROOM: f32 = 64.0;
/// Khoảng hở từ mép trên màn hình xuống đỉnh viên thuốc ở chế độ nổi (dp).
pub const FLOATING_TOP_GAP: f32 = 8.0;
/// Khoảng hở khi ở chế độ tối giản (vạch mảnh nổi) trong kiểu viên thuốc nổi (dp).
pub const FLOATING_MINIMAL_TOP_GAP: f32 = 4.0;

/// Tinh chỉnh các lò xo (độ cứng, độ giảm chấn). Khi mở rộng, mở ngang trước
/// rồi mới hạ xuống: chiều cao đi sau chiều rộng một chút. Khi thu nhỏ thì
/// giảm chấn gần tới hạn, để viên thuốc nhỏ không bị bẹp quá kích thước của nó.
/// Các góc bo không bao giờ dao động.
const GROW_W: (f32, f32) = (420.0, 30.0); // zeta 0.73
const GROW_H: (f32, f32) = (300.0, 26.0); // zeta 0.75
const SHRINK_W: (f32, f32) = (330.0, 33.0); // zeta 0.91
const SHRINK_H: (f32, f32) = (420.0, 38.0); // zeta 0.93
const RADIUS: (f32, f32) = (420.0, 41.0); // tới hạn
/// Độ mờ đục nội dung: giảm chấn tới hạn, tau khoảng 38 ms.
const CONTENT: (f32, f32) = (700.0, 52.9);
/// Hiệu ứng "nuốt" của Shelf: cú đẩy vào trong cho các lò xo rộng và cao,
/// tính theo dp/s; chúng tự bật nảy lại (D83).
const GULP_KICK: (f32, f32) = (-240.0, -180.0);
/// Độ trễ trước khi nội dung mới bắt đầu hiện ra (giây).
const FADE_DELAY_GROW: f64 = 0.03;
const FADE_DELAY_SHRINK: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    pub w: f32,
    pub h: f32,
    /// Bán kính của các góc dưới.
    pub r: f32,
}

impl Geom {
    pub const fn new(w: f32, h: f32, r: f32) -> Self {
        Self { w, h, r }
    }
}

pub struct Island {
    w: Spring,
    h: Spring,
    r: Spring,
    top: Spring,
    content: Spring,
    /// Khi đặt giá trị, nội dung hiện ra khi `now` vượt qua thời điểm này.
    fade_in_at: Option<f64>,
    target: Geom,
    floating: bool,
}

impl Island {
    pub fn new(g: Geom) -> Self {
        Self {
            w: Spring::new(g.w, GROW_W.0, GROW_W.1),
            h: Spring::new(g.h, GROW_H.0, GROW_H.1),
            r: Spring::new(g.r, RADIUS.0, RADIUS.1),
            top: Spring::new(0.0, RADIUS.0, RADIUS.1),
            content: Spring::new(1.0, CONTENT.0, CONTENT.1),
            fade_in_at: None,
            target: g,
            floating: false,
        }
    }

    pub fn set_floating(&mut self, floating: bool, top_gap: f32) {
        self.floating = floating;
        self.top.set_target(top_gap.max(0.0));
    }

    pub fn snap_floating(&mut self, floating: bool, top_gap: f32) {
        self.floating = floating;
        self.top.snap(top_gap.max(0.0));
    }

    pub fn is_floating(&self) -> bool {
        self.floating
    }

    pub fn top_gap(&self) -> f32 {
        self.top.value.max(0.0)
    }

    pub fn top_room(&self) -> f32 {
        if self.floating || self.top.value > 0.1 {
            FLOATING_TOP_GAP
        } else {
            0.0
        }
    }

    pub fn shoulder(&self) -> f32 {
        if self.floating || self.top.value > 0.5 {
            0.0
        } else {
            shoulder_for(self.current().r)
        }
    }

    pub fn target(&self) -> Geom {
        self.target
    }

    /// Chuyển động tới `g`. Với `new_content`, nội dung sẽ chuyển mờ chéo:
    /// nội dung mới bắt đầu từ trong suốt và hiện ra ngay sau khi đường viền
    /// bắt đầu di chuyển (trong lúc đó ứng dụng làm mờ nội dung cũ).
    /// Các lò xo giữ nguyên giá trị và vận tốc; chỉ thay đổi độ tinh chỉnh
    /// theo hướng của sự thay đổi.
    pub fn set_target(&mut self, g: Geom, now: f64, new_content: bool) {
        self.target = g;
        let growing = self.tune();
        self.aim();
        if new_content {
            self.content.snap(0.0);
            self.fade_in_at = Some(now + if growing { FADE_DELAY_GROW } else { FADE_DELAY_SHRINK });
        }
    }

    /// Tinh chỉnh các lò xo để đi tới mục tiêu từ vị trí hiện tại của đường viền
    /// (giữ nguyên giá trị và vận tốc). Trả về true nếu đang mở rộng.
    fn tune(&mut self) -> bool {
        let g = self.target;
        let growing = g.w * g.h > self.w.value * self.h.value;
        let (tw, th) = if growing { (GROW_W, GROW_H) } else { (SHRINK_W, SHRINK_H) };
        self.w.retune(tw.0, tw.1);
        self.h.retune(th.0, th.1);
        self.r.retune(RADIUS.0, RADIUS.1);
        growing
    }

    /// Hướng từng lò xo về mục tiêu.
    fn aim(&mut self) {
        let g = self.target;
        self.w.set_target(g.w);
        self.h.set_target(g.h);
        self.r.set_target(g.r);
    }

    /// Nội dung mới hiện ra từ `alpha` ngay lập tức (cùng một nội dung quay
    /// lại giữa chừng chuyển mờ), thay vì từ trong suốt sau độ trễ thường lệ.
    pub fn resume_content(&mut self, alpha: f32) {
        self.content.snap(alpha.clamp(0.0, 1.0));
        self.content.set_target(1.0);
        self.fade_in_at = None;
    }

    /// Nhảy thẳng tới `g` không cần hoạt ảnh.
    pub fn snap(&mut self, g: Geom) {
        self.target = g;
        self.w.snap(g.w);
        self.h.snap(g.h);
        self.r.snap(g.r);
        self.content.snap(1.0);
        self.fade_in_at = None;
    }

    pub fn step(&mut self, dt: f32, now: f64) {
        self.w.step(dt);
        self.h.step(dt);
        self.r.step(dt);
        self.top.step(dt);
        if let Some(t) = self.fade_in_at {
            if now >= t {
                self.content.set_target(1.0);
                self.fade_in_at = None;
            }
        }
        self.content.step(dt);
    }

    /// Đường viền thụt vào một chút rồi bật lại, khi thả vật gì vào Shelf (D83).
    pub fn gulp(&mut self) {
        self.w.kick(GULP_KICK.0);
        self.h.kick(GULP_KICK.1);
    }

    pub fn settled(&self) -> bool {
        self.fade_in_at.is_none()
            && self.w.is_settled()
            && self.h.is_settled()
            && self.r.is_settled()
            && self.top.is_settled()
            && self.content.is_settled_eps(0.002)
    }

    pub fn current(&self) -> Geom {
        Geom {
            w: self.w.value.max(20.0),
            h: self.h.value.max(4.0),
            r: self.r.value.max(0.0),
        }
    }

    pub fn content_alpha(&self) -> f32 {
        self.content.value.clamp(0.0, 1.0)
    }

    /// Phần thân của notch, treo từ cạnh trên (hoặc tách xuống `top_gap` ở chế độ nổi),
    /// căn giữa tại `cx` (dp).
    pub fn body_rect_at(&self, cx: f32) -> Rect {
        let g = self.current();
        Rect::new(cx - g.w / 2.0, self.top.value.max(0.0), g.w, g.h)
    }

    /// Notch kèm theo tai lõm và vùng lề nhận nhấp chuột, căn giữa tại `cx` (dp).
    pub fn canvas_rect_at(&self, cx: f32) -> Rect {
        let g = self.current();
        let side = self.side_room();
        let y = self.top.value.max(0.0);
        Rect::new(cx - g.w / 2.0 - side, 0.0, g.w + 2.0 * side, y + g.h + self.bottom_room())
    }

    /// Khoảng trống cửa sổ chừa ở mỗi bên phần thân: tai lõm và lề.
    pub fn side_room(&self) -> f32 {
        MAX_SHOULDER + HIT_MARGIN
    }

    /// Khoảng trống cửa sổ chừa bên dưới phần thân (cho thanh dock tab nổi).
    pub fn bottom_room(&self) -> f32 {
        DETACHED_DOCK_ROOM
    }

    /// Vùng nhận chuột của notch ở trạng thái nghỉ: phần thân của nó.
    pub fn hover_rect_at(&self, cx: f32) -> Rect {
        self.body_rect_at(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOSED: Geom = Geom::new(150.0, 30.0, 14.0);
    const PAGE: Geom = Geom::new(420.0, 140.0, 32.0);

    /// Chạy ở tần số `hz` cho đến khi ổn định (hoặc `max_s`); gọi `each` sau mỗi khung hình.
    fn run(i: &mut Island, hz: f32, max_s: f32, mut each: impl FnMut(&Island)) -> f32 {
        let dt = 1.0 / hz;
        let mut t = 0.0;
        while !i.settled() && t < max_s {
            i.step(dt, t as f64);
            t += dt;
            each(i);
        }
        t
    }

    #[test]
    fn gulp_dips_and_returns() {
        let mut i = Island::new(PAGE);
        i.gulp();
        for k in 0..3 {
            i.step(1.0 / 60.0, k as f64 / 60.0);
        }
        let g = i.current();
        assert!(g.w < PAGE.w && g.h < PAGE.h, "{g:?}");
        let t = run(&mut i, 60.0, 1.5, |_| {});
        assert!(i.settled(), "chưa ổn định sau {t} giây");
        assert_eq!(i.current(), PAGE);
    }

    #[test]
    fn island_morphs_closed_to_page_and_settles() {
        let mut i = Island::new(CLOSED);
        i.set_target(PAGE, 0.0, true);
        for n in 1..=180 {
            i.step(1.0 / 60.0, n as f64 / 60.0);
        }
        assert!(i.settled());
        let g = i.current();
        assert!((g.w - 420.0).abs() < 0.5 && (g.h - 140.0).abs() < 0.5);
        assert_eq!(i.content_alpha(), 1.0);
    }

    #[test]
    fn grow_overshoots_a_little_and_shrink_does_not_squash() {
        for hz in [60.0, 144.0] {
            let mut i = Island::new(CLOSED);
            i.set_target(PAGE, 0.0, false);
            let (mut w_peak, mut h_peak): (f32, f32) = (0.0, 0.0);
            let t = run(&mut i, hz, 2.0, |i| {
                w_peak = w_peak.max(i.current().w);
                h_peak = h_peak.max(i.current().h);
            });
            assert!(t < 1.0, "grow at {hz} Hz settled after {t:.2} s");
            assert!(w_peak > PAGE.w && w_peak < PAGE.w * 1.05, "width peaked at {w_peak}");
            assert!(h_peak > PAGE.h && h_peak < PAGE.h * 1.05, "height peaked at {h_peak}");
            i.set_target(CLOSED, 0.0, false);
            let mut least = f32::MAX;
            let t = run(&mut i, hz, 2.0, |i| least = least.min(i.current().w));
            assert!(t < 1.0, "shrink at {hz} Hz settled after {t:.2} s");
            assert!(least >= CLOSED.w - 2.0, "squashed to {least}");
            assert_eq!(i.current(), CLOSED);
        }
    }

    #[test]
    fn rects_follow_the_body() {
        let mut i = Island::new(CLOSED);
        i.snap(PAGE);
        assert_eq!(i.body_rect_at(300.0), Rect::new(90.0, 0.0, 420.0, 140.0));
        let c = i.canvas_rect_at(300.0);
        assert_eq!((c.x, c.w, c.h), (56.0, 488.0, PAGE.h + DETACHED_DOCK_ROOM));
        assert_eq!(i.hover_rect_at(300.0), i.body_rect_at(300.0));
        assert!(i.settled());
    }

    #[test]
    fn shoulder_follows_the_radius() {
        assert_eq!(shoulder_for(14.0), 10.0);
        assert_eq!(shoulder_for(32.0), 22.0);
        assert_eq!(shoulder_for(19.0), 13.0);
        assert_eq!(shoulder_for(3.0), 2.0);
    }

    #[test]
    fn floating_pill_detaches_and_drops_shoulders() {
        let mut i = Island::new(CLOSED);
        assert_eq!(i.top_room(), 0.0);
        assert_eq!(i.shoulder(), shoulder_for(CLOSED.r));

        i.snap_floating(true, FLOATING_TOP_GAP);
        assert!(i.is_floating());
        assert_eq!(i.top_gap(), FLOATING_TOP_GAP);
        assert_eq!(i.top_room(), FLOATING_TOP_GAP);
        assert_eq!(i.shoulder(), 0.0);
        assert_eq!(i.body_rect_at(300.0).y, FLOATING_TOP_GAP);
        assert_eq!(i.canvas_rect_at(300.0).h, FLOATING_TOP_GAP + CLOSED.h + DETACHED_DOCK_ROOM);

        i.set_floating(false, 0.0);
        assert!(!i.settled());
        let t = run(&mut i, 60.0, 1.5, |island| {
            if island.top_gap() > 0.5 {
                assert_eq!(island.shoulder(), 0.0, "no concave ears while still detached");
            }
        });
        assert!(i.settled(), "not settled after {t}s");
        assert_eq!(i.body_rect_at(300.0).y, 0.0);
        assert_eq!(i.top_room(), 0.0);
        assert_eq!(i.shoulder(), shoulder_for(CLOSED.r));
    }
}
