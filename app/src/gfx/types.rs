//! Các kiểu đồ họa dùng chung: hình ảnh, kiểu văn bản và hàm chuyển đổi Direct2D.

use super::*;

// ---------------------------------------------------------------- images

/// Ảnh đã giải mã: BGRA premultiplied, hàng từ trên xuống, bước dòng `width * 4`.
pub struct ImageData {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for ImageData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageData#{}({}x{})", self.id, self.width, self.height)
    }
}

pub type Image = Arc<ImageData>;

static NEXT_IMAGE_ID: AtomicU64 = AtomicU64::new(1);

impl ImageData {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Image {
        debug_assert_eq!(pixels.len(), (width * height * 4) as usize);
        Arc::new(ImageData {
            id: NEXT_IMAGE_ID.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            pixels,
        })
    }

    /// Một màu bão hòa và đủ sáng trích từ ảnh (để làm màu nhấn),
    /// dự phòng về màu trung bình đối với ảnh xám.
    pub fn accent_color(&self) -> Color {
        let (mut best, mut best_score) = (None, 0.0f32);
        let (mut sr, mut sg, mut sb, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let px = (self.width * self.height) as usize;
        let step = (px / 2048).max(1);
        let mut i = 0;
        while i < px {
            let o = i * 4;
            let a = self.pixels[o + 3] as f32 / 255.0;
            if a > 0.5 {
                let b = self.pixels[o] as f32 / 255.0 / a;
                let g = self.pixels[o + 1] as f32 / 255.0 / a;
                let r = self.pixels[o + 2] as f32 / 255.0 / a;
                sr += r;
                sg += g;
                sb += b;
                n += 1.0;
                let max = r.max(g).max(b);
                let min = r.min(g).min(b);
                let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
                // Ưu tiên pixel vừa rực rỡ vừa sáng (cách tính cũ chọn cả vùng biển tối).
                let score = sat * max * max;
                if score > best_score {
                    best_score = score;
                    best = Some(Color::rgba(r.min(1.0), g.min(1.0), b.min(1.0), 1.0));
                }
            }
            i += step;
        }
        match best {
            Some(c) if best_score > 0.2 => c.for_island_accent(),
            _ if n > 0.0 => Color::rgba(sr / n, sg / n, sb / n, 1.0).for_island_accent(),
            _ => Color::hex(0x0A84FF),
        }
    }
}

// ---------------------------------------------------------------- text

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

impl Weight {
    pub(super) fn dwrite(self) -> DWRITE_FONT_WEIGHT {
        match self {
            Weight::Regular => DWRITE_FONT_WEIGHT_NORMAL,
            Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Thang kích thước chữ. Dùng các hằng này thay vì số cố định; không nhỏ hơn `CAPTION`.
pub mod ts {
    pub const CAPTION: f32 = 11.0;
    pub const FOOTNOTE: f32 = 12.0;
    pub const BODY: f32 = 13.0;
    pub const HEADLINE: f32 = 15.0;
    pub const VALUE: f32 = 18.0;
    pub const DISPLAY: f32 = 30.0;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: Weight,
    pub color: Color,
    pub align: Align,
    /// Chữ số đồng độ rộng (bộ hẹn giờ, đồng hồ) để số không bị giật.
    pub tabular: bool,
    /// Xuống dòng thành nhiều dòng thay vì một dòng có dấu ba chấm.
    pub wrap: bool,
    /// Căn giữa theo chiều dọc trong khung (mặc định) hoặc căn trên.
    pub vcenter: bool,
    /// Chiều cao dòng đồng đều tính theo bội số kích thước chữ (0 = mặc định của font).
    pub line: f32,
}

impl TextStyle {
    pub fn new(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Regular,
            color: notchneik_core::geom::palette::TEXT,
            align: Align::Left,
            tabular: false,
            wrap: false,
            vcenter: true,
            line: 0.0,
        }
    }
    pub fn caption() -> Self {
        Self::new(ts::CAPTION)
    }
    pub fn footnote() -> Self {
        Self::new(ts::FOOTNOTE)
    }
    pub fn body() -> Self {
        Self::new(ts::BODY)
    }
    pub fn headline() -> Self {
        Self::new(ts::HEADLINE).weight(Weight::Semibold)
    }
    pub fn value() -> Self {
        Self::new(ts::VALUE).weight(Weight::Semibold)
    }
    pub fn display() -> Self {
        Self::new(ts::DISPLAY).weight(Weight::Semibold)
    }
    /// Giãn dòng đồng đều (ví dụ 1.2) để các dòng xuống hàng đọc liền mạch.
    pub fn line_spacing(mut self, mult: f32) -> Self {
        self.line = mult;
        self
    }
    pub fn weight(mut self, w: Weight) -> Self {
        self.weight = w;
        self
    }
    pub fn color(mut self, c: Color) -> Self {
        self.color = c;
        self
    }
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }
    pub fn center(self) -> Self {
        self.align(Align::Center)
    }
    pub fn right(self) -> Self {
        self.align(Align::Right)
    }
    pub fn tabular(mut self) -> Self {
        self.tabular = true;
        self
    }
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }
    pub fn top(mut self) -> Self {
        self.vcenter = false;
        self
    }
}

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub(super) fn d2d_color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a.clamp(0.0, 1.0),
    }
}

pub(super) fn rectf(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

pub(super) fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}
