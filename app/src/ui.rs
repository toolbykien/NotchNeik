//! Các widget immediate-mode xây dựng trên [`Canvas`].
//!
//! Các trang gọi `ui.button(id, rect)` v.v. khi vẽ; mỗi vùng tương tác được
//! ghi lại thành một [`Hit`]. Thao tác nhấn/nhả chuột từ cửa sổ được đối chiếu
//! với danh sách hit của khung hình trước, nên một lần nhấp sẽ xuất hiện dưới
//! dạng `clicked == true` ở khung hình tiếp theo (app luôn vẽ lại sau input).
// Những phần chưa dùng sẽ được dùng trong các kế hoạch tiếp theo (Âm nhạc, Shelf, cài đặt).
#![allow(dead_code)]

use crate::gfx::{Align, Canvas, TextStyle, Weight};
use crate::icons::Icon;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::memo::Memo;
use notchneik_core::textedit::{cluster_starts, index_at_x, scroll_to_show, Motion, TextEdit};

pub type WidgetId = u64;

/// Mã định danh widget ổn định tạo từ chuỗi (FNV-1a).
pub fn wid(s: &str) -> WidgetId {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Mã định danh widget cho phần tử thứ `n` trong danh sách.
pub fn wid_n(s: &str, n: u64) -> WidgetId {
    wid(s) ^ n.wrapping_mul(0x9E3779B97F4A7C15)
}

/// Mã định danh widget cho phần `s` của phần tử thứ `n` nằm dưới `parent`:
/// tương đương `wid_n` của "{parent}{s}" nhưng không phải tạo chuỗi mỗi khung hình (O43).
pub fn wid_in(parent: WidgetId, s: &str, n: u64) -> WidgetId {
    let mut h = parent;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ n.wrapping_mul(0x9E3779B97F4A7C15)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
}

/// Một phím gửi tới ô nhập liệu đang được chọn (hoặc tới `key_focus`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyInput {
    Char(char),
    /// Ctrl+V: văn bản từ clipboard (ứng dụng tự đọc).
    Paste(String),
    Backspace,
    Delete,
    Enter,
    Escape,
    Up,
    Down,
    /// Phím mũi tên, Home và End; `bool` là "có giữ Shift" (mở rộng vùng chọn).
    Move(Motion, bool),
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+C.
    Copy,
    /// Ctrl+X.
    Cut,
}

/// Ô đang nhận bàn phím: văn bản kèm con trỏ và vùng chọn, cùng khoảng
/// cuộn của văn bản để con trỏ luôn hiển thị.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldEdit {
    pub id: WidgetId,
    pub edit: TextEdit,
    pub scroll: f32,
    /// Các điểm dừng con trỏ và cụm ký tự DirectWrite của văn bản: chỉ đo
    /// khi văn bản thay đổi, không đo hai lần mỗi khung hình (O39).
    pub measures: Memo<String, Measures>,
}

/// Bộ màu của một ô nhập liệu.
pub struct FieldLook {
    pub bg: Color,
    pub hover: Color,
    pub focus: Color,
    pub border: Color,
    pub text: Color,
    pub faint: Color,
    pub selection: Color,
    pub caret: Color,
}

impl FieldLook {
    /// Giao diện cho notch: chữ sáng trên nền đen với màu nhấn aurora.
    pub const NOTCH: FieldLook = FieldLook {
        bg: Color::white(0.07),
        hover: Color::white(0.11),
        focus: Color::white(0.14),
        border: palette::AURORA_SKY.with_alpha(0.65),
        text: palette::TEXT,
        faint: palette::TEXT_FAINT,
        selection: palette::AURORA_SKY.with_alpha(0.28),
        caret: palette::AURORA_CYAN,
    };
}

/// Vẽ bề mặt viên nang / thẻ hiệu ứng kính lỏng tối màu (dark liquid glass):
/// nền chuyển sắc sâu, phản quang mặt cong trên, ánh xạ caustic xanh trời đáy,
/// viền lăng kính chuyển sắc và vạch specular cạnh trên.
pub fn draw_dark_liquid_glass(c: &mut Canvas<'_>, r: Rect, rad: f32, alpha: f32) {
    let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    // Đổ bóng mềm tạo chiều sâu nổi khối.
    c.fill_rrect(r.offset(0.0, 2.0), rad, Color::black(0.36 * alpha));
    // Thân kính tối chuyển sắc dọc.
    c.fill_rrect_gradient(
        r,
        rad,
        Color::hex(0x162034).with_alpha(0.94 * alpha),
        Color::hex(0x080C16).with_alpha(0.97 * alpha),
        false,
    );
    // Các lớp phản quang bên trong bị cắt theo mặt nạ bo góc khử răng cưa.
    c.push_rrect_mask(r, rad);
    let inner_x = (r.w - 2.0).max(0.0);
    // Phản quang mặt cong (meniscus sheen) ở nửa trên.
    let top_h = (r.h * 0.48).max(4.0);
    c.fill_rrect_gradient(
        Rect::new(r.x + 1.0, r.y + 0.5, inner_x, top_h),
        (rad - 0.5).max(0.0),
        Color::white(0.20 * alpha),
        Color::white(0.0),
        false,
    );
    // Caustic ánh xanh trời hắt nhẹ ở mép dưới.
    let bot_h = (r.h * 0.36).max(4.0);
    c.fill_rrect_gradient(
        Rect::new(r.x + 1.0, r.bottom() - bot_h - 0.5, inner_x, bot_h),
        (rad - 0.5).max(0.0),
        Color::hex(0x38BDF8).with_alpha(0.0),
        Color::hex(0x38BDF8).with_alpha(0.16 * alpha),
        false,
    );
    // Quầng sáng nội tại bên trái (khu vực biểu tượng).
    c.fill_circle_glow(
        Point::new(r.x + r.h.min(r.w) * 0.6, r.center().y),
        r.h.max(18.0) * 0.85,
        Color::hex(0x38BDF8).with_alpha(0.16 * alpha),
    );
    c.pop_shape_mask();
    // Viền kính lăng kính mảnh chuyển từ trắng sang tím chàm.
    c.stroke_rrect_gradient(
        r.inset(0.5, 0.5),
        (rad - 0.5).max(0.0),
        Color::white(0.42 * alpha),
        Color::hex(0x818CF8).with_alpha(0.40 * alpha),
        1.0,
    );
    // Vạch specular sắc nét dọc cạnh trên.
    let inset_x = rad.min(r.w * 0.42);
    if r.right() - inset_x > r.x + inset_x + 4.0 {
        c.line(
            Point::new(r.x + inset_x, r.y + 1.0),
            Point::new(r.right() - inset_x, r.y + 1.0),
            Color::white(0.38 * alpha),
            1.0,
        );
    }
}

/// Các vị trí đặt được con trỏ (tọa độ x của mỗi điểm dừng) và độ dài từng cụm ký tự.
pub type Measures = (Vec<f32>, Vec<u16>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    Text,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub id: WidgetId,
    pub rect: Rect,
    pub cursor: CursorKind,
}

/// Trạng thái đầu vào do ứng dụng sở hữu và chia sẻ với các widget.
#[derive(Debug, Default)]
pub struct Input {
    /// Vị trí con trỏ theo DIP của canvas (`None` khi ở ngoài island).
    pub mouse: Option<Point>,
    /// Nút chuột trái đang được giữ.
    pub down: bool,
    /// Widget nằm dưới con trỏ tại thời điểm nhấn chuột.
    pub pressed_id: Option<WidgetId>,
    /// Nút chuột trái vừa được nhấn kể từ khung hình trước (hiệu lực một khung hình).
    pub just_pressed: bool,
    pub press_pos: Option<Point>,
    /// Thao tác nhấp được xác định khi nhả chuột (hiệu lực đúng một khung hình).
    pub clicked: Option<(WidgetId, MouseButton)>,
    /// Widget đang được giữ khi nhả nút chuột trái và vị trí nhả, kể cả khi
    /// đã trượt ra ngoài widget (kéo thanh trượt; hiệu lực đúng một khung hình).
    pub released: Option<(WidgetId, Point)>,
    /// Số nấc cuộn chuột trong khung hình này (+ = cuộn ra xa người dùng).
    pub wheel: f32,
    /// Các phím được gõ khi một ô văn bản đang có focus.
    pub keys: Vec<KeyInput>,
    /// Widget đang giữ focus bàn phím.
    pub focused: Option<WidgetId>,
    /// Ô nhập liệu đang được chọn, kèm con trỏ và vùng chọn của nó.
    pub edit: Option<FieldEdit>,
    /// Phím Shift đang được giữ trong lần nhấn chuột gần nhất.
    pub shift: bool,
    /// Phím Ctrl đang được giữ trong lần nhấn chuột gần nhất.
    pub ctrl: bool,
    /// Văn bản mà một ô đã sao chép hoặc cắt; ứng dụng sẽ đưa vào clipboard
    /// sau khi kết thúc khung hình.
    pub copy_out: Option<String>,
    /// Vị trí con trỏ của ô đang được chọn (tính theo dp của cửa sổ), để đặt
    /// cửa sổ nhập liệu IME; ứng dụng thu thập giá trị này sau khung hình.
    pub caret_rect: Option<Rect>,
}

impl Input {
    /// Gọi sau mỗi khung hình: tiêu thụ các sự kiện đầu vào dùng một lần.
    pub fn end_frame(&mut self) {
        self.clicked = None;
        self.released = None;
        self.just_pressed = false;
        self.wheel = 0.0;
        self.keys.clear();
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Resp {
    pub hovered: bool,
    /// Đang giữ chuột trên widget này.
    pub pressed: bool,
    pub clicked: bool,
    pub rclicked: bool,
    /// Khi đang giữ: quãng đường di chuyển kể từ lúc nhấn (DIP).
    pub drag: Option<(f32, f32)>,
}

/// Trạng thái thao tác trên [`Ui::progress_bar`] có thể tua trong khung hình này (tỉ lệ 0..=1).
#[derive(Clone, Copy, Debug, Default)]
pub struct Scrub {
    /// Đang giữ: vị trí con trỏ dọc theo thanh.
    pub held: Option<f32>,
    /// Vừa nhả: vị trí cần tua tới.
    pub released: Option<f32>,
    /// Thao tác nhấn vào thanh bắt đầu trong khung hình này.
    pub began: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TextInputResp {
    pub focused: bool,
    pub submitted: bool,
    pub cancelled: bool,
    pub changed: bool,
}

/// Hệ thống nút bấm: hai chiều cao và ba kiểu giao diện.
pub const PILL_SMALL: f32 = 28.0;
pub const PILL_REGULAR: f32 = 34.0;
/// Khoảng cách giữa hai nút pill liền kề.
pub const PILL_GAP: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PillStyle {
    /// Tiện ích phụ (Xóa, Hoàn tác, …): nền trung tính, nhãn mờ sáng lên khi rê chuột.
    Utility,
    /// Một thao tác của trang: nền trung tính, nhãn trắng sáng.
    Neutral,
    /// Thao tác chính duy nhất của trang: nền màu nhấn độ mờ 0.20, nhãn màu nhấn.
    Primary(Color),
    /// Nút tiện ích có nhãn mang màu nhấn (ví dụ: "Hoàn tác").
    UtilityAccent(Color),
    /// Một hành động hiện không thể thực hiện: nền trung tính tĩnh và nhãn
    /// mờ đi (bài trước hoặc bài tiếp theo khi không có bài nào khác).
    Disabled,
    /// Nút hành động chính tương phản cao theo phong cách Music Hub (`.play-primary` / `.cta-pill`):
    /// nền trắng sáng với biểu tượng/chữ tối trên nền tối (và đảo ngược tự động trên nền sáng).
    Cta,
    /// Nút hành động nổi bật chuyển sắc hai màu theo phong cách Music Hub (`.queue-cta-btn`).
    Gradient(Color, Color),
}

pub struct Ui<'a, 'g> {
    pub c: &'a mut Canvas<'g>,
    pub input: &'a mut Input,
    pub hits: &'a mut Vec<Hit>,
    /// Thời gian đơn điệu tính bằng giây.
    pub now: f64,
    repaint: bool,
    animating: bool,
    live: bool,
    live_fps: Option<f64>,
    wants_focus: Option<bool>,
}

impl<'a, 'g> Ui<'a, 'g> {
    pub fn new(c: &'a mut Canvas<'g>, input: &'a mut Input, hits: &'a mut Vec<Hit>, now: f64) -> Self {
        Self {
            c,
            input,
            hits,
            now,
            repaint: false,
            animating: false,
            live: false,
            live_fps: None,
            wants_focus: None,
        }
    }

    /// Yêu cầu vẽ thêm một khung hình nữa (ví dụ: sau khi đổi trạng thái).
    pub fn request_repaint(&mut self) {
        self.repaint = true;
    }

    /// Yêu cầu vẽ khung hình liên tục khi có chuyển động (ví dụ: cuộn lời bài hát).
    pub fn request_anim(&mut self) {
        self.animating = true;
    }

    /// Yêu cầu khung hình nền chậm (~30 fps) khi có thứ trôi đều, ví dụ thanh
    /// tiến trình khi đang phát nhạc. Tạm dừng khi tắt màn hình.
    pub fn request_live(&mut self) {
        self.live = true;
    }

    /// Khung hình nền ở tốc độ tối đa `fps` (O7, O8): thành phần chuyển động chậm
    /// chỉ yêu cầu vừa đủ mức nó cần. Lấy mức cao nhất được yêu cầu trong
    /// khung hình; nếu không có ai yêu cầu thì dùng nhịp mặc định (`ambient_fps`).
    pub fn request_live_fps(&mut self, fps: f64) {
        self.live = true;
        self.live_fps = Some(self.live_fps.map_or(fps, |f| f.max(fps)));
    }

    pub fn live_requested(&self) -> bool {
        self.live
    }

    /// Tốc độ khung hình do `request_live_fps` yêu cầu, nếu có thành phần gọi nó.
    pub fn live_fps(&self) -> Option<f64> {
        self.live_fps
    }

    pub fn repaint_requested(&self) -> bool {
        self.repaint
    }

    pub fn anim_requested(&self) -> bool {
        self.animating
    }

    /// `Some(true)` = ô văn bản muốn nhận focus bàn phím, `Some(false)` = trả lại focus.
    pub fn focus_request(&self) -> Option<bool> {
        self.wants_focus
    }

    pub fn hovered(&self, r: Rect) -> bool {
        self.input.mouse.is_some_and(|m| r.contains(m))
    }

    /// Đăng ký một vùng tương tác và lấy trạng thái của nó.
    pub fn interact(&mut self, id: WidgetId, r: Rect, cursor: CursorKind) -> Resp {
        self.hits.push(Hit { id, rect: r, cursor });
        let hovered = self.hovered(r);
        let pressed = self.input.down && self.input.pressed_id == Some(id);
        let clicked = self.input.clicked == Some((id, MouseButton::Left));
        let rclicked = self.input.clicked == Some((id, MouseButton::Right));
        if clicked || rclicked {
            self.repaint = true;
        }
        let drag = if pressed {
            match (self.input.press_pos, self.input.mouse) {
                (Some(a), Some(b)) => Some((b.x - a.x, b.y - a.y)),
                _ => None,
            }
        } else {
            None
        };
        Resp {
            hovered,
            pressed,
            clicked,
            rclicked,
            drag,
        }
    }

    /// Công tắc bật/tắt: rãnh bo tròn màu `accent` khi bật, chấm tròn trắng
    /// nằm ở phía tương ứng. Trả về `true` khi được nhấp (bên gọi tự đổi giá trị).
    pub fn switch(&mut self, id: WidgetId, r: Rect, on: bool, accent: Color) -> bool {
        let resp = self.button(id, r);
        let track = if on {
            accent
        } else if resp.hovered {
            palette::SURFACE_HOVER
        } else {
            palette::TRACK
        };
        if on {
            self.c.fill_rrect(r.inset(-2.0, -2.0), (r.h + 4.0) / 2.0, accent.with_alpha(0.22));
        }
        self.c.fill_rrect(r, r.h / 2.0, track);
        self.c.stroke_rrect(
            r.inset(0.5, 0.5),
            r.h / 2.0 - 0.5,
            if on { accent.with_alpha(0.45) } else { Color::white(0.14) },
            1.0,
        );
        let d = r.h - 4.0;
        let x = if on { r.right() - 2.0 - d } else { r.x + 2.0 };
        self.c
            .fill_circle(Point::new(x + d / 2.0, r.y + 2.8 + d / 2.0), d / 2.0, Color::black(0.24));
        self.c.fill_rrect(Rect::new(x, r.y + 2.0, d, d), d / 2.0, palette::ON_ACCENT);
        resp.clicked
    }

    /// Vùng bấm vô hình.
    pub fn button(&mut self, id: WidgetId, r: Rect) -> Resp {
        self.interact(id, r, CursorKind::Hand)
    }

    /// Nút biểu tượng tròn có nền khi rê chuột/nhấn giữ.
    pub fn icon_button(&mut self, id: WidgetId, r: Rect, icon: Icon, color: Color, icon_size: f32) -> Resp {
        let resp = self.button(id, r);
        let bg = if resp.pressed {
            palette::SURFACE_PRESSED
        } else if resp.hovered {
            palette::SURFACE_HOVER
        } else {
            Color::white(0.0)
        };
        if bg.a > 0.0 {
            self.c.fill_rrect(r, r.h.min(r.w) / 2.0, bg);
        }
        let ir = Rect::from_center(r.center(), icon_size, icon_size);
        let col = if resp.pressed { color.mul_alpha(0.8) } else { color };
        self.c.icon(icon, ir, col);
        resp
    }

    /// Nút hình viên thuốc có màu nền, tùy chọn biểu tượng phía trước.
    pub fn pill_button(&mut self, id: WidgetId, r: Rect, label: &str, icon: Option<Icon>, fill: Color, text: Color) -> Resp {
        let resp = self.button(id, r);
        let f = if resp.pressed {
            Color::lerp(fill, Color::white(1.0), 0.18)
        } else if resp.hovered {
            Color::lerp(fill, Color::white(1.0), 0.1)
        } else {
            fill
        };
        self.c.fill_rrect(r, r.h / 2.0, f);
        let st = TextStyle::new(12.5).weight(Weight::Semibold).color(text).center();
        match icon {
            Some(i) => {
                let (tw, _) = self.c.measure(label, &st, r.w);
                let total = 14.0 + if label.is_empty() { 0.0 } else { 5.0 + tw };
                let x = r.x + (r.w - total) / 2.0;
                self.c.icon(i, Rect::new(x, r.center().y - 7.0, 14.0, 14.0), text);
                if !label.is_empty() {
                    self.c.text(label, Rect::new(x + 19.0, r.y, tw + 2.0, r.h), &st.align(Align::Left));
                }
            }
            None => self.c.text(label, r, &st),
        }
        resp
    }

    /// Chiều rộng [`Ui::pill`] cần cho `label` (và biểu tượng tùy chọn).
    pub fn pill_width(&mut self, label: &str, icon: bool, small: bool) -> f32 {
        let (size, isz, pad) = if small {
            (crate::gfx::ts::FOOTNOTE, 13.0, 12.0)
        } else {
            (crate::gfx::ts::BODY, 14.0, 16.0)
        };
        let tw = if label.is_empty() {
            0.0
        } else {
            self.c.measure(label, &TextStyle::new(size).weight(Weight::Semibold), 400.0).0
        };
        let iw = if icon {
            isz + if label.is_empty() { 0.0 } else { 6.0 }
        } else {
            0.0
        };
        (2.0 * pad + iw + tw).ceil()
    }

    /// Nút viên thuốc thuộc hệ thống nút bấm. Chiều cao quyết định cỡ:
    /// `PILL_SMALL` (28) = chữ 12 pt / biểu tượng 13, `PILL_REGULAR` (34) = 13 / 14.
    pub fn pill(&mut self, id: WidgetId, r: Rect, label: &str, icon: Option<Icon>, style: PillStyle) -> Resp {
        let resp = self.button(id, r);
        let small = r.h <= 30.0;
        let (fill, text, rim, grad) = match style {
            PillStyle::Utility => {
                let f = if resp.pressed {
                    Color::white(0.19)
                } else if resp.hovered {
                    Color::white(0.13)
                } else {
                    Color::white(0.075)
                };
                (
                    f,
                    if resp.hovered || resp.pressed {
                        palette::TEXT
                    } else {
                        palette::TEXT_DIM
                    },
                    Color::white(if resp.hovered { 0.22 } else { 0.13 }),
                    None,
                )
            }
            PillStyle::Neutral => {
                let f = if resp.pressed {
                    Color::white(0.19)
                } else if resp.hovered {
                    Color::white(0.13)
                } else {
                    Color::white(0.075)
                };
                (f, palette::TEXT, Color::white(if resp.hovered { 0.22 } else { 0.13 }), None)
            }
            PillStyle::Primary(c) => {
                let a = if resp.pressed {
                    0.38
                } else if resp.hovered {
                    0.30
                } else {
                    0.22
                };
                (c.with_alpha(a), c, c.with_alpha(if resp.hovered { 0.62 } else { 0.45 }), None)
            }
            PillStyle::UtilityAccent(c) => {
                let f = if resp.pressed {
                    Color::white(0.19)
                } else if resp.hovered {
                    Color::white(0.13)
                } else {
                    Color::white(0.075)
                };
                (f, c, c.with_alpha(if resp.hovered { 0.46 } else { 0.26 }), None)
            }
            PillStyle::Disabled => (Color::white(0.055), palette::DISABLED, Color::white(0.07), None),
            PillStyle::Cta => {
                let light = self.c.look().light;
                let ink = if light { palette::ON_ACCENT } else { palette::ON_ACCENT_DARK };
                let a = if resp.pressed {
                    0.82
                } else if resp.hovered {
                    1.0
                } else {
                    0.95
                };
                (Color::white(a), ink, Color::white(if resp.hovered { 0.42 } else { 0.20 }), None)
            }
            PillStyle::Gradient(a, b) => {
                let boost = if resp.pressed {
                    -0.06
                } else if resp.hovered {
                    0.10
                } else {
                    0.0
                };
                let adj = |c: Color| {
                    if boost > 0.0 {
                        Color::lerp(c, Color::white(1.0), boost).with_alpha(c.a)
                    } else if boost < 0.0 {
                        Color::lerp(c, Color::black(1.0), -boost).with_alpha(c.a)
                    } else {
                        c
                    }
                };
                (
                    a,
                    palette::ON_ACCENT,
                    Color::white(if resp.hovered { 0.36 } else { 0.24 }),
                    Some((adj(a), adj(b))),
                )
            }
        };
        if let Some((ga, gb)) = grad {
            self.c.fill_rrect_gradient(r, r.h / 2.0, ga, gb, true);
        } else {
            self.c.fill_rrect(r, r.h / 2.0, fill);
        }
        self.c.stroke_rrect(r.inset(0.5, 0.5), (r.h / 2.0 - 0.5).max(0.0), rim, 1.0);
        let (size, isz) = if small {
            (crate::gfx::ts::FOOTNOTE, 13.0)
        } else {
            (crate::gfx::ts::BODY, 14.0)
        };
        let st = TextStyle::new(size).weight(Weight::Semibold).color(text);
        let tw = if label.is_empty() { 0.0 } else { self.c.measure(label, &st, r.w).0 };
        let iw = if icon.is_some() {
            isz + if label.is_empty() { 0.0 } else { 6.0 }
        } else {
            0.0
        };
        let x = r.x + (r.w - iw - tw) / 2.0;
        if let Some(i) = icon {
            self.c.icon(i, Rect::new(x, r.center().y - isz / 2.0, isz, isz), text);
        }
        if !label.is_empty() {
            self.c.text(label, Rect::new(x + iw, r.y, tw + 2.0, r.h), &st);
        }
        resp
    }

    /// Widget nhận bàn phím nhưng không phải ô nhập chữ (chế độ đọc ở trang Script):
    /// `clicked` cấp focus, Esc nhả focus. Trả về các phím đã nhấn khi đang focus.
    pub fn key_focus(&mut self, id: WidgetId, clicked: bool) -> Vec<KeyInput> {
        if clicked && self.input.focused != Some(id) {
            self.input.focused = Some(id);
            self.wants_focus = Some(true);
        }
        if self.input.focused != Some(id) {
            return Vec::new();
        }
        let keys = std::mem::take(&mut self.input.keys);
        if keys.contains(&KeyInput::Escape) {
            self.input.focused = None;
            self.wants_focus = Some(false);
        }
        if !keys.is_empty() {
            self.repaint = true;
        }
        keys
    }

    /// Số nấc cuộn chuột trong vùng `r` (tiêu thụ để chỉ một widget cuộn).
    pub fn wheel_in(&mut self, r: Rect) -> f32 {
        if self.hovered(r) && self.input.wheel != 0.0 {
            let w = self.input.wheel;
            self.input.wheel = 0.0;
            w
        } else {
            0.0
        }
    }

    /// Ô nhập văn bản một dòng (D54). Một lần nhấn sẽ chọn ô và đặt con trỏ
    /// tại vị trí chuột (giữ Shift để mở rộng vùng chọn); kéo chuột để bôi đen.
    /// Khi đang chọn sẽ xử lý các phím trong `input.keys`: Enter báo (`submitted`)
    /// và giữ nguyên chọn, Escape bỏ chọn (`cancelled`). Sao chép và cắt đưa
    /// văn bản vào `input.copy_out`.
    pub fn text_field(&mut self, id: WidgetId, r: Rect, buf: &mut String, placeholder: &str, max_chars: usize) -> TextInputResp {
        self.text_field_with(id, r, buf, placeholder, max_chars, &FieldLook::NOTCH)
    }

    /// [`Ui::text_field`] với bộ màu khác (cửa sổ Cài đặt, D126).
    pub fn text_field_with(
        &mut self,
        id: WidgetId,
        r: Rect,
        buf: &mut String,
        placeholder: &str,
        max_chars: usize,
        look: &FieldLook,
    ) -> TextInputResp {
        let resp = self.interact(id, r, CursorKind::Text);
        let mut out = TextInputResp::default();
        let st = TextStyle::new(crate::gfx::ts::BODY).color(look.text);
        let inner = r.inset(10.0, 0.0);
        let had_focus = self.input.focused == Some(id) && self.input.edit.as_ref().is_some_and(|e| e.id == id);
        let press = field_press(resp.pressed, resp.clicked, self.input.just_pressed);
        if press && !had_focus {
            self.input.focused = Some(id);
            self.input.edit = Some(FieldEdit {
                id,
                edit: TextEdit::new(buf, max_chars),
                scroll: 0.0,
                measures: Memo::default(),
            });
            self.wants_focus = Some(true);
        }
        let mut cancelled = false;
        if let Some(fe) = self.input.edit.as_mut().filter(|e| e.id == id && self.input.focused == Some(id)) {
            if fe.edit.text() != *buf {
                fe.edit.set_text(buf);
            }
            // Các vị trí đặt được con trỏ: không tách giữa emoji ghép và đặt đúng
            // từng chữ cái trong văn bản phải sang trái (D71, D76).
            let text = fe.edit.text();
            let c = &mut *self.c;
            let (stops, clusters) = fe
                .measures
                .get(text.clone(), || (c.char_stops(&text, &st), c.text_clusters(&text, &st)))
                .clone();
            fe.edit.set_stops(cluster_starts(&text, &clusters));
            // Chuột: nhấn đặt con trỏ tại chỗ nhấn, kéo chọn tới vị trí hiện tại.
            let at = if press {
                self.input.press_pos
            } else if resp.pressed {
                self.input.mouse
            } else {
                None
            };
            if let Some(m) = at {
                let idx = index_at_x(&stops, m.x - inner.x + fe.scroll);
                if press {
                    fe.edit.place(idx, self.input.shift && had_focus);
                } else {
                    fe.edit.drag_to(idx);
                }
            }
            let keys = std::mem::take(&mut self.input.keys);
            let mut changed = false;
            for k in &keys {
                match k {
                    KeyInput::Char(c) => changed |= fe.edit.insert(c.encode_utf8(&mut [0; 4])),
                    KeyInput::Paste(s) => changed |= fe.edit.insert(s),
                    KeyInput::Backspace => changed |= fe.edit.backspace(),
                    KeyInput::Delete => changed |= fe.edit.delete(),
                    KeyInput::Move(m, extend) => fe.edit.move_caret(*m, *extend),
                    KeyInput::SelectAll => fe.edit.select_all(),
                    KeyInput::Copy => {
                        let s = fe.edit.selected_text();
                        if !s.is_empty() {
                            self.input.copy_out = Some(s);
                        }
                    }
                    KeyInput::Cut => {
                        if let Some(s) = fe.edit.cut() {
                            self.input.copy_out = Some(s);
                            changed = true;
                        }
                    }
                    KeyInput::Enter => out.submitted = true,
                    KeyInput::Escape => cancelled = true,
                    KeyInput::Up | KeyInput::Down => {}
                }
            }
            if changed {
                *buf = fe.edit.text();
                out.changed = true;
            }
            if !keys.is_empty() {
                self.repaint = true;
            }
        }
        if cancelled {
            out.cancelled = true;
            self.input.focused = None;
            self.input.edit = None;
            self.wants_focus = Some(false);
        }
        let focused = self.input.focused == Some(id) && self.input.edit.as_ref().is_some_and(|e| e.id == id);
        out.focused = focused;

        // Vẽ giao diện kiểu viên thuốc (`.search-input` của Music Hub).
        let bg = if focused {
            look.focus
        } else if resp.hovered {
            look.hover
        } else {
            look.bg
        };
        let rad = if r.h <= 32.0 { r.h / 2.0 } else { 10.0 };
        self.c.fill_rrect(r, rad, bg);
        if focused && look.border.a > 0.0 {
            self.c
                .stroke_rrect(r.inset(-1.5, -1.5), rad + 1.5, look.border.with_alpha(0.22), 2.0);
            self.c.stroke_rrect(r.inset(0.5, 0.5), (rad - 0.5).max(0.0), look.border, 1.0);
        } else if look.bg.a > 0.0 {
            let idle_rim = if resp.hovered {
                look.text.with_alpha(0.20)
            } else {
                look.text.with_alpha(0.13)
            };
            self.c.stroke_rrect(r.inset(0.5, 0.5), (rad - 0.5).max(0.0), idle_rim, 1.0);
        }
        let Some(fe) = self.input.edit.as_mut().filter(|_| focused) else {
            if buf.is_empty() {
                self.c.text(placeholder, inner, &st.color(look.faint));
            } else {
                self.c.text(buf, inner, &st);
            }
            return out;
        };
        let text = fe.edit.text();
        let c = &mut *self.c;
        let stops = fe
            .measures
            .get(text.clone(), || (c.char_stops(&text, &st), c.text_clusters(&text, &st)))
            .0
            .clone();
        let content_w = stops.last().copied().unwrap_or(0.0);
        let caret_x = stops[fe.edit.caret().min(stops.len() - 1)];
        fe.scroll = scroll_to_show(caret_x, fe.scroll, inner.w, content_w);
        let scroll = fe.scroll;
        let selection = fe.edit.selection();
        self.c.clip(inner);
        if let Some((a, b)) = selection {
            let (x0, x1) = (inner.x + stops[a] - scroll, inner.x + stops[b] - scroll);
            self.c.fill_rect(Rect::new(x0, r.center().y - 9.0, x1 - x0, 18.0), look.selection);
        }
        if text.is_empty() {
            self.c.text(placeholder, inner, &st.color(look.faint));
        } else {
            self.c.text(&text, Rect::new(inner.x - scroll, r.y, content_w + 4.0, r.h), &st);
        }
        let x = inner.x + caret_x - scroll + 0.5;
        let cy = r.center().y;
        self.c.line(Point::new(x, cy - 8.0), Point::new(x, cy + 8.0), look.caret, 1.5);
        self.c.unclip();
        self.input.caret_rect = Some(Rect::new(x, cy - 8.0, 1.5, 16.0));
        out
    }

    /// Thanh tiến trình ngang. Khi `seekable` có thể nhấp hoặc kéo: lúc đang giữ
    /// sẽ hiển thị (và trả về) tỉ lệ dưới con trỏ, còn khi nhả sẽ trả về vị trí
    /// cần tua tới kể cả khi con trỏ trượt ra khỏi thanh.
    pub fn progress_bar(&mut self, id: WidgetId, r: Rect, progress: f32, fill: Color, seekable: bool) -> Scrub {
        let hit = Rect::new(r.x, r.y - 6.0, r.w, r.h + 12.0);
        let resp = if seekable { self.button(id, hit) } else { Resp::default() };
        let frac = |x: f32| if r.w > 0.0 { ((x - r.x) / r.w).clamp(0.0, 1.0) } else { 0.0 };
        let held = if resp.pressed { self.input.mouse.map(|m| frac(m.x)) } else { None };
        let began = resp.pressed && self.input.just_pressed;
        let released = self
            .input
            .released
            .filter(|(rid, _)| seekable && *rid == id)
            .map(|(_, p)| frac(p.x));
        let hot = (resp.hovered || held.is_some()) && seekable;
        let thick = if hot { r.h + 2.0 } else { r.h };
        let bar = Rect::new(r.x, r.center().y - thick / 2.0, r.w, thick);
        self.c.fill_rrect(bar, thick / 2.0, palette::TRACK);
        let p = held.or(released).unwrap_or(progress).clamp(0.0, 1.0);
        if p > 0.0 {
            let fw = (bar.w * p).max(thick);
            let fill_r = Rect::new(bar.x, bar.y, fw, bar.h);
            let is_gray = fill.r == fill.g && fill.g == fill.b;
            if is_gray {
                self.c.fill_rrect(fill_r, thick / 2.0, fill);
            } else {
                let end_col = Color::lerp(fill, Color::hex(0x818CF8), 0.35).with_alpha(fill.a);
                self.c.fill_rrect_gradient(fill_r, thick / 2.0, fill, end_col, true);
            }
        }
        if hot {
            let knob_x = bar.x + (bar.w * p).clamp(0.0, bar.w);
            let knob_c = Point::new(knob_x, bar.center().y);
            self.c.fill_circle_glow(knob_c, 8.0, fill.with_alpha(0.32));
            self.c.fill_circle(knob_c, 4.5, Color::white(0.96));
        }
        if released.is_some() {
            self.repaint = true;
        }
        Scrub { held, released, began }
    }

    /// Nhả focus bàn phím (ví dụ: sau khi gửi).
    pub fn blur(&mut self) {
        if self.input.focused.is_some() {
            self.input.focused = None;
            self.input.edit = None;
            self.wants_focus = Some(false);
        }
    }
}

/// Kiểm tra ô nhập liệu có được nhấn trong khung hình này không: khi nút chuột
/// vẫn đang giữ, hoặc khi chạm quá nhanh (touchpad, bút) khiến nút đã nhả
/// trước khi tới khung hình này và chỉ còn lại sự kiện nhấp.
fn field_press(pressed: bool, clicked: bool, just_pressed: bool) -> bool {
    just_pressed && (pressed || clicked)
}

/// Ánh xạ phím cho ô nhập liệu đang được chọn (trong notch và trong Cài đặt).
pub fn map_key(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<KeyInput> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let k = match vk {
        VK_BACK => KeyInput::Backspace,
        VK_DELETE => KeyInput::Delete,
        VK_RETURN => KeyInput::Enter,
        VK_ESCAPE => KeyInput::Escape,
        VK_UP => KeyInput::Up,
        VK_DOWN => KeyInput::Down,
        VK_LEFT => KeyInput::Move(Motion::Left, shift),
        VK_RIGHT => KeyInput::Move(Motion::Right, shift),
        VK_HOME => KeyInput::Move(Motion::Home, shift),
        VK_END => KeyInput::Move(Motion::End, shift),
        VIRTUAL_KEY(0x41) if ctrl => KeyInput::SelectAll,
        VIRTUAL_KEY(0x43) if ctrl => KeyInput::Copy,
        VIRTUAL_KEY(0x58) if ctrl => KeyInput::Cut,
        _ => return None,
    };
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_id_is_the_id_of_the_joined_name() {
        assert_eq!(wid_in(wid("todo"), ".title", 7), wid_n("todo.title", 7));
        assert_ne!(wid_in(wid("todo"), ".title", 7), wid_in(wid("todo"), ".check", 7));
    }

    #[test]
    fn a_quick_tap_still_presses_a_field() {
        // Nút vẫn đang giữ ở khung hình nhấn chuột.
        assert!(field_press(true, false, true));
        // Chạm nhẹ touchpad: nút đã nhả trước khung hình; chỉ còn sự kiện nhấp.
        assert!(field_press(false, true, true));
        // Kéo chuột (nút đang giữ, nhấn từ khung hình trước) không phải là nhấn mới.
        assert!(!field_press(true, false, false));
        // Lần nhấp chuột không bắt đầu từ đây.
        assert!(!field_press(false, false, true));
    }
}
