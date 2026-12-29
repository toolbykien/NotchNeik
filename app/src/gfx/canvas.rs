//! API vẽ immediate-mode (`Canvas`) dùng cho các trang, activity và cài đặt.

use super::*;

// ---------------------------------------------------------------- Canvas

/// Dải định dạng rich text (Markdown) áp dụng lên `IDWriteTextLayout`.
#[derive(Clone, Copy, Debug)]
pub struct RichSpan {
    pub start_utf16: u32,
    pub len_utf16: u32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub underline: bool,
    pub color: Option<Color>,
}

/// API vẽ dùng cho các trang và activity. Tọa độ tính bằng DIP.
pub struct Canvas<'a> {
    pub(super) g: &'a mut Gfx,
    /// Hệ số độ mờ tổng thể áp dụng cho mọi thứ được vẽ.
    pub(super) alpha: f32,
    /// Bám chữ vào pixel nguyên theo chiều dọc (sắc nét khi đứng yên). Tắt khi
    /// chữ chuyển động để chữ trượt mượt thay vì nhảy từng pixel một.
    pub(super) snap_text: bool,
}

impl<'a> Canvas<'a> {
    /// Khung hình này vẽ trên GPU (bitmap riêng của cửa sổ khi đó là mặt nạ hit-test).
    pub fn on_gpu(&self) -> bool {
        self.g.gpu.is_some()
    }

    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    pub fn set_alpha(&mut self, a: f32) {
        self.alpha = a.clamp(0.0, 1.0);
    }

    /// Chạy `f` với độ mờ được nhân thêm `a`.
    pub fn with_alpha<R>(&mut self, a: f32, f: impl FnOnce(&mut Canvas<'a>) -> R) -> R {
        let prev = self.alpha;
        self.alpha = (prev * a).clamp(0.0, 1.0);
        let r = f(self);
        self.alpha = prev;
        r
    }

    /// Bám chữ vào pixel nguyên theo chiều dọc (`true`, mặc định: sắc nét) hoặc
    /// không (`false`: dùng khi chữ di chuyển, tránh bị Direct2D dịch từng pixel).
    /// Trả về thiết lập trước đó.
    pub fn set_text_snap(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.snap_text, on)
    }

    fn set_brush(&self, c: Color) {
        let c = self.g.paint(c);
        unsafe { self.g.brush.SetColor(&d2d_color(c.mul_alpha(self.alpha))) };
    }

    fn set_text_brush(&self, c: Color) {
        let c = self.g.paint_text(c);
        unsafe { self.g.brush.SetColor(&d2d_color(c.mul_alpha(self.alpha))) };
    }

    /// Diện mạo (look) của giao diện (cách canvas tô các màu được truyền vào).
    pub fn look(&self) -> &'static Look {
        self.g.look
    }

    /// Chạy `f` với màu giữ nguyên như đã truyền, không áp dụng theme (khuôn mặt riêng của Oyen).
    pub fn unthemed<R>(&mut self, f: impl FnOnce(&mut Canvas<'a>) -> R) -> R {
        let prev = self.g.look;
        self.g.look = &look::CLASSIC;
        let r = f(self);
        self.g.look = prev;
        r
    }

    pub fn scale(&self) -> f32 {
        self.g.scale()
    }

    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        self.set_brush(c);
        unsafe { self.g.rt.FillRectangle(&rectf(r), &self.g.brush) };
    }

    pub fn fill_rrect(&mut self, r: Rect, radius: f32, c: Color) {
        self.set_brush(c);
        let rr = D2D1_ROUNDED_RECT {
            rect: rectf(r),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.FillRoundedRectangle(&rr, &self.g.brush) };
    }

    /// Tô hình chữ nhật bo góc bằng gradient tuyến tính hai điểm dừng (`a` → `b`).
    pub fn fill_rrect_gradient(&mut self, r: Rect, radius: f32, a: Color, b: Color, horizontal: bool) {
        let a = self.g.paint(a);
        let b = self.g.paint(b);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: d2d_color(a),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: d2d_color(b),
            },
        ];
        unsafe {
            let Ok(coll) = self
                .g
                .rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: pt(r.x, r.y),
                endPoint: if horizontal { pt(r.right(), r.y) } else { pt(r.x, r.bottom()) },
            };
            let Ok(brush) = self.g.rt.CreateLinearGradientBrush(&props, None, &coll) else {
                return;
            };
            brush.SetOpacity(self.alpha);
            let rr = D2D1_ROUNDED_RECT {
                rect: rectf(r),
                radiusX: radius,
                radiusY: radius,
            };
            self.g.rt.FillRoundedRectangle(&rr, &brush);
        }
    }

    pub fn stroke_rrect(&mut self, r: Rect, radius: f32, c: Color, width: f32) {
        self.set_brush(c);
        let rr = D2D1_ROUNDED_RECT {
            rect: rectf(r.inset(width / 2.0, width / 2.0)),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.DrawRoundedRectangle(&rr, &self.g.brush, width, &self.g.round_stroke) };
    }

    /// Vẽ viền hình chữ nhật bo góc bằng gradient tuyến tính chéo nhẹ.
    pub fn stroke_rrect_gradient(&mut self, r: Rect, radius: f32, a: Color, b: Color, width: f32) {
        let a = self.g.paint(a);
        let b = self.g.paint(b);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: d2d_color(a),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: d2d_color(b),
            },
        ];
        unsafe {
            let Ok(coll) = self
                .g
                .rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: pt(r.x, r.y),
                endPoint: pt(r.right(), r.bottom()),
            };
            let Ok(brush) = self.g.rt.CreateLinearGradientBrush(&props, None, &coll) else {
                return;
            };
            brush.SetOpacity(self.alpha);
            let rr = D2D1_ROUNDED_RECT {
                rect: rectf(r.inset(width / 2.0, width / 2.0)),
                radiusX: radius,
                radiusY: radius,
            };
            self.g.rt.DrawRoundedRectangle(&rr, &brush, width, &self.g.round_stroke);
        }
    }

    pub fn fill_circle(&mut self, c: Point, radius: f32, color: Color) {
        self.set_brush(color);
        let e = D2D1_ELLIPSE {
            point: pt(c.x, c.y),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.FillEllipse(&e, &self.g.brush) };
    }

    /// Vầng sáng tỏa tròn nhẹ tại tâm `c`, mờ dần về trong suốt tại bán kính `radius`.
    pub fn fill_circle_glow(&mut self, c: Point, radius: f32, color: Color) {
        if radius <= 0.5 || color.a <= 0.001 {
            return;
        }
        let color = self.g.paint(color);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: d2d_color(color),
            },
            D2D1_GRADIENT_STOP {
                position: 0.55,
                color: d2d_color(color.mul_alpha(0.32)),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: d2d_color(color.with_alpha(0.0)),
            },
        ];
        unsafe {
            let Ok(coll) = self
                .g
                .rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: pt(c.x, c.y),
                gradientOriginOffset: pt(0.0, 0.0),
                radiusX: radius,
                radiusY: radius,
            };
            let Ok(brush) = self.g.rt.CreateRadialGradientBrush(&props, None, &coll) else {
                return;
            };
            brush.SetOpacity(self.alpha);
            let e = D2D1_ELLIPSE {
                point: pt(c.x, c.y),
                radiusX: radius,
                radiusY: radius,
            };
            self.g.rt.FillEllipse(&e, &brush);
        }
    }

    pub fn stroke_circle(&mut self, c: Point, radius: f32, color: Color, width: f32) {
        self.set_brush(color);
        let e = D2D1_ELLIPSE {
            point: pt(c.x, c.y),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.g.rt.DrawEllipse(&e, &self.g.brush, width, &self.g.round_stroke) };
    }

    pub fn line(&mut self, a: Point, b: Point, c: Color, width: f32) {
        self.set_brush(c);
        unsafe {
            self.g
                .rt
                .DrawLine(pt(a.x, a.y), pt(b.x, b.y), &self.g.brush, width, &self.g.round_stroke)
        };
    }

    /// Cung tròn theo chiều kim đồng hồ từ vị trí 12 giờ: bắt đầu ở `start`
    /// (0..1 của một vòng) và quét góc `sweep` (0..1). Đầu nét bo tròn.
    pub fn arc(&mut self, c: Point, radius: f32, start: f32, sweep: f32, color: Color, width: f32) {
        let sweep = sweep.clamp(0.0, 1.0);
        if sweep <= 0.0005 {
            return;
        }
        if sweep >= 0.9995 {
            self.stroke_circle(c, radius, color, width);
            return;
        }
        let ang = |f: f32| (f * std::f32::consts::TAU) - std::f32::consts::FRAC_PI_2;
        let (a0, a1) = (ang(start), ang(start + sweep));
        let p0 = (c.x + radius * a0.cos(), c.y + radius * a0.sin());
        let p1 = (c.x + radius * a1.cos(), c.y + radius * a1.sin());
        let segs = [
            Seg::MoveTo(p0.0, p0.1),
            Seg::ArcTo(radius, radius, 0.0, sweep > 0.5, true, p1.0, p1.1),
        ];
        if let Ok(geo) = self.g.shape(&segs, false) {
            self.set_brush(color);
            unsafe { self.g.rt.DrawGeometry(&geo, &self.g.brush, width, &self.g.round_stroke) };
        }
    }

    /// Vòng tiến trình: vẽ vòng nền đầy đủ rồi vẽ cung tiến trình đè lên.
    pub fn ring(&mut self, c: Point, radius: f32, width: f32, progress: f32, track: Color, fill: Color) {
        self.stroke_circle(c, radius, track, width);
        self.arc(c, radius, 0.0, progress, fill, width);
    }

    /// Tô và/hoặc vẽ viền cho các đoạn đường dẫn tùy ý.
    pub fn path(&mut self, segs: &[Seg], fill: Option<Color>, stroke: Option<(Color, f32)>) {
        if let Ok(geo) = self.g.shape(segs, fill.is_some()) {
            unsafe {
                if let Some(f) = fill {
                    self.set_brush(f);
                    self.g.rt.FillGeometry(&geo, &self.g.brush, None);
                }
                if let Some((c, w)) = stroke {
                    self.set_brush(c);
                    self.g.rt.DrawGeometry(&geo, &self.g.brush, w, &self.g.round_stroke);
                }
            }
        }
    }

    /// Tô đường dẫn bằng màu `c` chuyển độ mờ từ `alpha0` tại cao độ `y0` sang
    /// `alpha1` tại `y1` (gradient dọc, như dưới biểu đồ của Stats).
    pub fn fill_path_fade(&mut self, segs: &[Seg], c: Color, y0: f32, y1: f32, alpha0: f32, alpha1: f32) {
        let Ok(geo) = self.g.shape(segs, true) else { return };
        let c = self.g.paint(c);
        let stop = |position: f32, a: f32| D2D1_GRADIENT_STOP {
            position,
            color: d2d_color(c.with_alpha(c.a * a)),
        };
        let stops = [stop(0.0, alpha0), stop(1.0, alpha1)];
        unsafe {
            let Ok(coll) = self
                .g
                .rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: pt(0.0, y0),
                endPoint: pt(0.0, y1),
            };
            let Ok(brush) = self.g.rt.CreateLinearGradientBrush(&props, None, &coll) else {
                return;
            };
            brush.SetOpacity(self.alpha);
            self.g.rt.FillGeometry(&geo, &brush, None);
        }
    }

    /// Hình dáng island: cạnh trên phẳng sát mép màn hình, hai "vai" lõm xòe
    /// ra mép trên và hai góc dưới bo tròn.
    /// Khi `shoulder <= 0.0`, vẽ dạng viên thuốc nổi bo tròn cả 4 góc.
    pub fn notch(&mut self, body: Rect, radius: f32, shoulder: f32, fill: Color, border: Option<Color>) {
        if shoulder <= 0.0 {
            let r = radius.min(body.h / 2.0).min(body.w / 2.0).max(0.0);
            self.fill_rrect(body, r, fill);
            if let Some(b) = border {
                self.stroke_rrect(body, r, b, 1.0);
            }
            return;
        }
        self.path(&notch_segments(body, radius, shoulder), Some(fill), None);
        if let Some(b) = border {
            self.notch_border(body, radius, shoulder, b, 1.0);
        }
    }

    /// Vẽ viền bao trọn hai tai bo phía trên, hai cạnh bên và cạnh dưới của
    /// notch với độ dày tùy chỉnh (dp), không khép nét ngang sát mép trên màn hình.
    /// Khi `shoulder <= 0.0`, vẽ viền kín cả 4 cạnh bo tròn của viên thuốc nổi.
    pub fn notch_border(&mut self, body: Rect, radius: f32, shoulder: f32, border: Color, width: f32) {
        if shoulder <= 0.0 {
            let r = radius.min(body.h / 2.0).min(body.w / 2.0).max(0.0);
            self.stroke_rrect(body, r, border, width.max(0.5));
            return;
        }
        let mut segs = notch_segments(body, radius, shoulder);
        if matches!(segs.last(), Some(Seg::Close)) {
            segs.pop();
        }
        self.path(&segs, None, Some((border, width.max(0.5))));
    }

    /// Thân notch với Kính mờ hoặc Kính lỏng: lớp kính mà
    /// [`Gfx::prepare_glass`] đã vẽ trước khung hình trên `area`. Trả về false
    /// nếu không có (khi đó ứng dụng vẽ notch theo kiểu Khói mờ).
    pub fn glass(&mut self, area: Rect) -> bool {
        if !self.g.glass_drawn {
            return false;
        }
        let Some(bmp) = self.g.glass.as_ref().and_then(|x| x.output()).cloned() else {
            return false;
        };
        let r = rectf(area);
        unsafe {
            self.g.rt.DrawBitmap(
                &bmp,
                Some(&r),
                self.alpha,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                Some(&r),
            )
        };
        true
    }

    /// Lớp kính đóng băng của trạng thái nghỉ dài (O23), nếu thuộc cùng vùng này
    /// (pixel của bề mặt). Trả về false nếu không có: ứng dụng vẽ kiểu khói mờ.
    pub fn frozen_glass(&mut self, area_px: RECT) -> bool {
        let Some(img) = self.g.frozen_glass.as_ref().filter(|(_, a)| *a == area_px).map(|(i, _)| i.clone()) else {
            return false;
        };
        let Ok(bmp) = self.g.bitmap_for(&img) else { return false };
        let s = self.g.scale();
        let r = D2D_RECT_F {
            left: area_px.left as f32 / s,
            top: area_px.top as f32 / s,
            right: area_px.right as f32 / s,
            bottom: area_px.bottom as f32 / s,
        };
        unsafe {
            self.g
                .rt
                .DrawBitmap(&bmp, Some(&r), self.alpha, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None)
        };
        true
    }

    /// Cắt mặt nạ cho các lệnh vẽ sau theo hình dáng island (có khử răng cưa)
    /// cho tới [`Canvas::pop_shape_mask`]. Gọi trước mọi phép biến đổi tỉ lệ nội dung.
    pub fn push_shape_mask(&mut self, body: Rect, radius: f32, shoulder: f32) {
        self.push_outline_mask(&notch_segments(body, radius, shoulder));
    }

    /// Cắt mặt nạ cho các lệnh vẽ sau theo đường bao khép kín `segs` (có khử
    /// răng cưa) cho tới [`Canvas::pop_shape_mask`] (đường bao island nổi).
    pub fn push_outline_mask(&mut self, segs: &[Seg]) {
        let pushed = match self.g.shape(segs, true).and_then(|g| g.cast::<ID2D1Geometry>()) {
            Ok(geom) => unsafe {
                let params = D2D1_LAYER_PARAMETERS {
                    contentBounds: D2D_RECT_F {
                        left: -1.0e7,
                        top: -1.0e7,
                        right: 1.0e7,
                        bottom: 1.0e7,
                    },
                    geometricMask: ManuallyDrop::new(Some(geom)),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS_NONE,
                };
                self.g.rt.PushLayer(&params, None::<&ID2D1Layer>);
                drop(ManuallyDrop::into_inner(params.geometricMask));
                true
            },
            Err(_) => false,
        };
        self.g.mask_stack.push(pushed);
    }

    /// Cắt mặt nạ cho các lệnh vẽ sau theo hình chữ nhật bo góc `r` bán kính `radius`
    /// (có khử răng cưa) cho tới [`Canvas::pop_shape_mask`], tránh ánh sáng/gradient
    /// bị tràn ra góc vuông ngoài biên bo tròn.
    pub fn push_rrect_mask(&mut self, r: Rect, radius: f32) {
        let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        let rr = D2D1_ROUNDED_RECT {
            rect: rectf(r),
            radiusX: rad,
            radiusY: rad,
        };
        let pushed = match unsafe { self.g.d2d.CreateRoundedRectangleGeometry(&rr) }.and_then(|g| g.cast::<ID2D1Geometry>()) {
            Ok(geom) => unsafe {
                let params = D2D1_LAYER_PARAMETERS {
                    contentBounds: rectf(r),
                    geometricMask: ManuallyDrop::new(Some(geom)),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS_NONE,
                };
                self.g.rt.PushLayer(&params, None::<&ID2D1Layer>);
                drop(ManuallyDrop::into_inner(params.geometricMask));
                true
            },
            Err(_) => false,
        };
        self.g.mask_stack.push(pushed);
    }

    pub fn pop_shape_mask(&mut self) {
        if let Some(true) = self.g.mask_stack.pop() {
            unsafe { self.g.rt.PopLayer() };
        }
    }

    /// Vẽ văn bản trong `r`. Văn bản một dòng được rút gọn bằng dấu ba chấm; xem [`TextStyle`].
    pub fn text(&mut self, s: &str, r: Rect, st: &TextStyle) {
        if s.is_empty() || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if let Ok(layout) = self.g.layout(s, st, r.w, r.h) {
            self.set_text_brush(st.color);
            let opts = if self.snap_text {
                D2D1_DRAW_TEXT_OPTIONS_NONE
            } else {
                D2D1_DRAW_TEXT_OPTIONS_NO_SNAP
            };
            unsafe { self.g.rt.DrawTextLayout(pt(r.x, r.y), &layout, &self.g.brush, opts) };
        }
    }

    /// Vẽ văn bản kèm các dải định dạng rich text (in đậm, nghiêng, mã đơn dòng, màu nhấn, gạch chân).
    pub fn rich_text(&mut self, s: &str, r: Rect, st: &TextStyle, spans: &[RichSpan]) {
        if s.is_empty() || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if spans.is_empty() {
            self.text(s, r, st);
            return;
        }
        if let Ok(layout) = self.g.fresh_layout(s, st, r.w, r.h) {
            self.apply_rich_spans(&layout, st, spans);
            self.set_text_brush(st.color);
            let opts = if self.snap_text {
                D2D1_DRAW_TEXT_OPTIONS_NONE
            } else {
                D2D1_DRAW_TEXT_OPTIONS_NO_SNAP
            };
            unsafe { self.g.rt.DrawTextLayout(pt(r.x, r.y), &layout, &self.g.brush, opts) };
        }
    }

    /// Đo kích thước văn bản rich text dàn trong `max_w`.
    pub fn measure_rich(&mut self, s: &str, st: &TextStyle, max_w: f32, spans: &[RichSpan]) -> (f32, f32) {
        if spans.is_empty() {
            return self.measure(s, st, max_w);
        }
        let mut st = *st;
        st.align = Align::Left;
        match self.g.fresh_layout(s, &st, max_w.max(1.0), 10_000.0) {
            Ok(layout) => {
                self.apply_rich_spans(&layout, &st, spans);
                unsafe {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    if layout.GetMetrics(&mut m).is_ok() {
                        (m.widthIncludingTrailingWhitespace, m.height)
                    } else {
                        (0.0, st.size * 1.3)
                    }
                }
            }
            Err(_) => (0.0, st.size * 1.3),
        }
    }

    fn apply_rich_spans(&self, layout: &IDWriteTextLayout, st: &TextStyle, spans: &[RichSpan]) {
        for sp in spans {
            if sp.len_utf16 == 0 {
                continue;
            }
            let range = DWRITE_TEXT_RANGE {
                startPosition: sp.start_utf16,
                length: sp.len_utf16,
            };
            unsafe {
                if sp.bold {
                    let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range);
                }
                if sp.italic {
                    let _ = layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range);
                }
                if sp.mono {
                    let _ = layout.SetFontFamilyName(w!("Consolas"), range);
                    let _ = layout.SetFontSize((st.size - 0.5).max(9.0), range);
                }
                if sp.underline {
                    let _ = layout.SetUnderline(true, range);
                }
                if let Some(col) = sp.color {
                    let eff = d2d_color(col.with_alpha(col.a * self.alpha));
                    if let Ok(brush) = self.g.rt.CreateSolidColorBrush(&eff, None) {
                        let _ = layout.SetDrawingEffect(&brush, range);
                    }
                }
            }
        }
    }

    /// Đo kích thước văn bản: (chiều rộng, chiều cao) tính bằng DIP, dàn trong `max_w`.
    pub fn measure(&mut self, s: &str, st: &TextStyle, max_w: f32) -> (f32, f32) {
        let mut st = *st;
        st.align = Align::Left;
        match self.g.layout(s, &st, max_w.max(1.0), 10_000.0) {
            Ok(layout) => unsafe {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    (m.widthIncludingTrailingWhitespace, m.height)
                } else {
                    (0.0, st.size * 1.3)
                }
            },
            Err(_) => (0.0, st.size * 1.3),
        }
    }

    /// Tính các khung chữ nhật (tương đối theo góc trên-trái của layout) cho
    /// từng phạm vi UTF-16 `(start, len)` trên văn bản có thể xuống nhiều dòng.
    pub fn measure_word_ranges(&mut self, s: &str, st: &TextStyle, max_w: f32, ranges: &[(u32, u32)]) -> Vec<Vec<Rect>> {
        if s.is_empty() || ranges.is_empty() {
            return vec![Vec::new(); ranges.len()];
        }
        let mut st = *st;
        st.align = Align::Left;
        st.vcenter = false;
        let Ok(layout) = self.g.layout(s, &st, max_w.max(1.0), 10_000.0) else {
            return vec![Vec::new(); ranges.len()];
        };
        let mut out = Vec::with_capacity(ranges.len());
        let mut metrics = vec![DWRITE_HIT_TEST_METRICS::default(); 4];
        for &(start, len) in ranges {
            if len == 0 {
                out.push(Vec::new());
                continue;
            }
            let mut actual = 0u32;
            let mut res = unsafe { layout.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut metrics), &mut actual) };
            if res.is_err() && actual as usize > metrics.len() {
                metrics.resize(actual as usize, DWRITE_HIT_TEST_METRICS::default());
                res = unsafe { layout.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut metrics), &mut actual) };
            }
            if res.is_ok() {
                let n = (actual as usize).min(metrics.len());
                let boxes = metrics[..n]
                    .iter()
                    .filter(|m| m.width > 0.0 && m.height > 0.0)
                    .map(|m| Rect::new(m.left, m.top, m.width, m.height))
                    .collect();
                out.push(boxes);
            } else {
                out.push(Vec::new());
            }
        }
        out
    }

    /// Tọa độ x của mỗi ranh giới ký tự trong `s` trên một dòng (nhiều hơn số
    /// ký tự 1 đơn vị; `[0.0]` nếu rỗng): vị trí con trỏ và ký tự dưới con trỏ
    /// chuột trong ô văn bản. Chỉ một layout và một truy vấn cho mỗi ranh giới;
    /// mép cuối là phần trailing của ký tự cuối cùng.
    pub fn char_stops(&mut self, s: &str, st: &TextStyle) -> Vec<f32> {
        let bounds = notchneik_core::textedit::utf16_boundaries(s);
        if s.is_empty() {
            return vec![0.0];
        }
        let mut st = *st;
        st.align = Align::Left;
        let Ok(layout) = self.g.layout(s, &st, 100_000.0, 10_000.0) else {
            return vec![0.0; bounds.len()];
        };
        let n = bounds.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let (pos, trailing) = if i + 1 == n { (bounds[i - 1], true) } else { (bounds[i], false) };
            let (mut x, mut y) = (0.0f32, 0.0f32);
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            let ok = unsafe { layout.HitTestTextPosition(pos, BOOL::from(trailing), &mut x, &mut y, &mut m) }.is_ok();
            let prev = out.last().copied().unwrap_or(0.0);
            out.push(if ok { x.max(prev) } else { prev });
        }
        out
    }

    /// Độ dài theo UTF-16 của mỗi cụm DirectWrite trong `s` trên một dòng
    /// (`GetClusterMetrics`): một emoji ghép là một cụm; mỗi chữ cái trong
    /// văn bản phải-sang-trái là cụm riêng (D71, D76). Rỗng nếu thất bại.
    pub fn text_clusters(&mut self, s: &str, st: &TextStyle) -> Vec<u16> {
        if s.is_empty() {
            return Vec::new();
        }
        let mut st = *st;
        st.align = Align::Left;
        let Ok(layout) = self.g.layout(s, &st, 100_000.0, 10_000.0) else {
            return Vec::new();
        };
        // Không bao giờ có nhiều cụm hơn số đơn vị UTF-16.
        let mut metrics = vec![DWRITE_CLUSTER_METRICS::default(); s.encode_utf16().count()];
        let mut count = 0u32;
        if unsafe { layout.GetClusterMetrics(Some(&mut metrics), &mut count) }.is_err() {
            return Vec::new();
        }
        metrics.truncate(count as usize);
        metrics.iter().map(|m| m.length).collect()
    }

    /// Hit-test chuỗi nhiều dòng có xuống hàng tại `(px, py)` tương đối so với
    /// góc trên-trái của layout, trả về chỉ số ký tự Unicode scalar (`char`).
    #[allow(dead_code)]
    pub fn hit_test_text(&mut self, s: &str, st: &TextStyle, max_w: f32, px: f32, py: f32) -> usize {
        self.g.hit_test_text(s, st, max_w, px, py)
    }

    /// Khung hình chữ nhật của con trỏ tương đối so với góc trên-trái của layout nhiều dòng.
    pub fn caret_rect(&mut self, s: &str, st: &TextStyle, max_w: f32, char_idx: usize) -> Rect {
        let lh = (st.size * 1.35).max(12.0);
        if s.is_empty() {
            return Rect::new(0.0, 0.0, 1.5, lh);
        }
        let mut st = *st;
        st.align = Align::Left;
        let Ok(layout) = self.g.layout(s, &st, max_w.max(1.0), 10_000.0) else {
            return Rect::new(0.0, 0.0, 1.5, lh);
        };
        let bounds = notchneik_core::textedit::utf16_boundaries(s);
        let idx = char_idx.min(bounds.len().saturating_sub(1));
        let u16_pos = bounds[idx];
        let (mut x, mut y) = (0.0f32, 0.0f32);
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        if unsafe { layout.HitTestTextPosition(u16_pos, BOOL::from(false), &mut x, &mut y, &mut m) }.is_ok() {
            Rect::new(x, y, 1.5, m.height.max(lh))
        } else {
            Rect::new(0.0, 0.0, 1.5, lh)
        }
    }

    /// Các hình chữ nhật tô vùng chọn tương đối so với góc trên-trái của layout nhiều dòng.
    pub fn selection_rects(&mut self, s: &str, st: &TextStyle, max_w: f32, from_char: usize, to_char: usize) -> Vec<Rect> {
        if s.is_empty() || from_char >= to_char {
            return Vec::new();
        }
        let mut st = *st;
        st.align = Align::Left;
        let Ok(layout) = self.g.layout(s, &st, max_w.max(1.0), 10_000.0) else {
            return Vec::new();
        };
        let bounds = notchneik_core::textedit::utf16_boundaries(s);
        let max_idx = bounds.len().saturating_sub(1);
        let start_u16 = bounds[from_char.min(max_idx)];
        let end_u16 = bounds[to_char.min(max_idx)];
        let len_u16 = end_u16.saturating_sub(start_u16);
        if len_u16 == 0 {
            return Vec::new();
        }
        let mut actual = 0u32;
        let _ = unsafe { layout.HitTestTextRange(start_u16, len_u16, 0.0, 0.0, None, &mut actual) };
        if actual == 0 {
            return Vec::new();
        }
        let mut buf = vec![DWRITE_HIT_TEST_METRICS::default(); actual as usize];
        if unsafe { layout.HitTestTextRange(start_u16, len_u16, 0.0, 0.0, Some(&mut buf), &mut actual) }.is_err() {
            return Vec::new();
        }
        buf.truncate(actual as usize);
        buf.into_iter()
            .map(|m| Rect::new(m.left, m.top, m.width.max(3.0), m.height))
            .collect()
    }

    /// Vẽ ảnh chế độ cover vừa khít trong `r` với các góc bo tròn.
    pub fn image(&mut self, img: &Image, r: Rect, radius: f32) {
        if img.width == 0 || img.height == 0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Ok(bmp) = self.g.bitmap_for(img) else { return };
        unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let Ok(brush) = self.g.rt.CreateBitmapBrush(&bmp, Some(&props), None) else {
                return;
            };
            // Bitmap được tạo ở 96 DPI nên kích thước DIP bằng đúng kích thước pixel.
            let (iw, ih) = (img.width as f32, img.height as f32);
            let s = (r.w / iw).max(r.h / ih);
            let (dw, dh) = (iw * s, ih * s);
            let ox = r.x + (r.w - dw) / 2.0;
            let oy = r.y + (r.h - dh) / 2.0;
            brush.SetTransform(&Matrix3x2 {
                M11: s,
                M12: 0.0,
                M21: 0.0,
                M22: s,
                M31: ox,
                M32: oy,
            });
            brush.SetOpacity(self.alpha);
            let rr = D2D1_ROUNDED_RECT {
                rect: rectf(r),
                radiusX: radius,
                radiusY: radius,
            };
            self.g.rt.FillRoundedRectangle(&rr, &brush);
        }
    }

    /// Vẽ ảnh chế độ cover vừa khít trong hình tròn tâm `c`, xoay một góc `angle_rad`.
    pub fn image_circle_rotated(&mut self, img: &Image, c: Point, radius: f32, angle_rad: f32) {
        if img.width == 0 || img.height == 0 || radius <= 0.0 {
            return;
        }
        let Ok(bmp) = self.g.bitmap_for(img) else { return };
        unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let Ok(brush) = self.g.rt.CreateBitmapBrush(&bmp, Some(&props), None) else {
                return;
            };
            let (iw, ih) = (img.width as f32, img.height as f32);
            let d = radius * 2.0;
            let s = (d / iw).max(d / ih);
            let (sin, cos) = angle_rad.sin_cos();
            let (m11, m12, m21, m22) = (s * cos, s * sin, -s * sin, s * cos);
            let (cx_img, cy_img) = (iw * 0.5, ih * 0.5);
            brush.SetTransform(&Matrix3x2 {
                M11: m11,
                M12: m12,
                M21: m21,
                M22: m22,
                M31: c.x - (cx_img * m11 + cy_img * m21),
                M32: c.y - (cx_img * m12 + cy_img * m22),
            });
            brush.SetOpacity(self.alpha);
            let e = D2D1_ELLIPSE {
                point: pt(c.x, c.y),
                radiusX: radius,
                radiusY: radius,
            };
            self.g.rt.FillEllipse(&e, &brush);
        }
    }

    /// Vẽ biểu tượng vector (lưới thiết kế 24×24) co giãn vừa khít trong `r`.
    pub fn icon(&mut self, icon: Icon, r: Rect, color: Color) {
        if self.g.icon_geometry(icon).is_empty() {
            return;
        }
        let s = r.w.min(r.h) / 24.0;
        let ox = r.x + (r.w - 24.0 * s) / 2.0;
        let oy = r.y + (r.h - 24.0 * s) / 2.0;
        // Biểu tượng là glyph: dùng sắc độ của nhãn màu thay vì màu tô nền.
        self.set_text_brush(color);
        unsafe {
            let mut prev = Matrix3x2::identity();
            self.g.rt.GetTransform(&mut prev);
            let m = Matrix3x2 {
                M11: s,
                M12: 0.0,
                M21: 0.0,
                M22: s,
                M31: ox,
                M32: oy,
            };
            self.g.rt.SetTransform(&(m * prev));
            let geoms = self.g.icon_geoms.get(&icon).map_or(&[][..], Vec::as_slice);
            for (geo, fill) in geoms {
                if *fill {
                    self.g.rt.FillGeometry(geo, &self.g.brush, None);
                } else {
                    self.g.rt.DrawGeometry(geo, &self.g.brush, icons::STROKE, &self.g.round_stroke);
                }
            }
            self.g.rt.SetTransform(&prev);
        }
    }

    /// Cắt vùng vẽ theo hình chữ nhật `r` cho tới [`Canvas::unclip`].
    pub fn clip(&mut self, r: Rect) {
        unsafe { self.g.rt.PushAxisAlignedClip(&rectf(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn unclip(&mut self) {
        unsafe { self.g.rt.PopAxisAlignedClip() };
    }

    /// Tịnh tiến các lệnh vẽ sau thêm (dx, dy) cho tới [`Canvas::reset_transform`].
    pub fn translate(&mut self, dx: f32, dy: f32) {
        unsafe {
            let mut prev = Matrix3x2::identity();
            self.g.rt.GetTransform(&mut prev);
            self.g.rt.SetTransform(&(Matrix3x2::translation(dx, dy) * prev));
        }
    }

    pub fn reset_transform(&mut self) {
        unsafe { self.g.rt.SetTransform(&Matrix3x2::identity()) };
    }

    /// Phép biến đổi hiện tại (dùng cùng [`Canvas::restore_transform`] thay cho
    /// `reset_transform`, vì `reset_transform` sẽ xóa cả biến đổi bên ngoài).
    pub fn save_transform(&self) -> Matrix3x2 {
        let mut m = Matrix3x2::identity();
        unsafe { self.g.rt.GetTransform(&mut m) };
        m
    }

    pub fn restore_transform(&mut self, m: Matrix3x2) {
        unsafe { self.g.rt.SetTransform(&m) };
    }

    /// Co giãn các lệnh vẽ sau theo tỉ lệ `s` quanh điểm `p` (chồng lên biến đổi hiện tại).
    pub fn scale_about(&mut self, p: Point, s: f32) {
        let prev = self.save_transform();
        let m = Matrix3x2 {
            M11: s,
            M12: 0.0,
            M21: 0.0,
            M22: s,
            M31: p.x * (1.0 - s),
            M32: p.y * (1.0 - s),
        };
        unsafe { self.g.rt.SetTransform(&(m * prev)) };
    }

    /// Vẽ `f` vào một lớp offscreen phủ vùng `bounds`, sau đó ghép lớp đó ở
    /// độ mờ `alpha` với phép biến đổi `xf` (chồng lên biến đổi hiện tại).
    /// Cả nhóm mờ đi như một ảnh duy nhất (các phần chồng lấn không lộ qua nhau)
    /// và chữ chỉ được rasterize một lần ở kích thước nghỉ nên trượt mượt khi
    /// co giãn thay vì re-hint mỗi khung hình. `f` luôn chạy kể cả khi lớp cuối
    /// cùng vô hình, để vùng hit-test và trạng thái animation luôn liền mạch.
    pub fn layered<R>(&mut self, bounds: Rect, alpha: f32, xf: Matrix3x2, f: impl FnOnce(&mut Canvas<'a>) -> R) -> R {
        let s = self.scale().max(0.1);
        // Căn về pixel nguyên: với `xf` đơn vị, lớp sẽ đặt khít 1:1 lên khung hình.
        let (x0, y0) = ((bounds.x * s).floor() / s, (bounds.y * s).floor() / s);
        let (x1, y1) = ((bounds.right() * s).ceil() / s, (bounds.bottom() * s).ceil() / s);
        let b = rectf(Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)));
        let Ok(layer) = self.g.layer() else {
            // Không có đích offscreen: dùng độ mờ theo từng hình và biến đổi trực tiếp.
            let prev = self.save_transform();
            unsafe { self.g.rt.SetTransform(&(xf * prev)) };
            let r = self.with_alpha(alpha, f);
            self.restore_transform(prev);
            return r;
        };
        let Ok(layer_rt) = layer.cast::<ID2D1RenderTarget>() else {
            return self.with_alpha(alpha, f);
        };
        unsafe {
            layer_rt.BeginDraw();
            layer_rt.SetTransform(&Matrix3x2::identity());
            layer_rt.PushAxisAlignedClip(&b, D2D1_ANTIALIAS_MODE_ALIASED);
            layer_rt.Clear(Some(&CLEAR));
        }
        let outer = std::mem::replace(&mut self.g.rt, layer_rt.clone());
        let outer_alpha = self.alpha;
        let masks = self.g.mask_stack.len();
        self.alpha = 1.0;
        let r = f(self);
        while self.g.mask_stack.len() > masks {
            if self.g.mask_stack.pop() == Some(true) {
                unsafe { layer_rt.PopLayer() };
            }
        }
        self.alpha = outer_alpha;
        self.g.rt = outer;
        unsafe {
            layer_rt.PopAxisAlignedClip();
            let drawn = layer_rt.EndDraw(None, None).is_ok();
            let a = (alpha * outer_alpha).clamp(0.0, 1.0);
            if drawn && a > 0.002 {
                if let Ok(bmp) = layer.GetBitmap() {
                    let prev = self.save_transform();
                    self.g.rt.SetTransform(&(xf * prev));
                    self.g
                        .rt
                        .DrawBitmap(&bmp, Some(&b), a, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, Some(&b));
                    self.g.rt.SetTransform(&prev);
                }
            }
        }
        r
    }
}

/// Đường bao của island dưới dạng các đoạn path (đỉnh phẳng, vai lõm, đáy bo tròn).
/// Khi `shoulder <= 0.0`, xuất ra hình chữ nhật bo 4 góc khép kín quanh `body`.
pub fn notch_segments(body: Rect, radius: f32, shoulder: f32) -> Vec<Seg> {
    if shoulder <= 0.0 {
        let (x0, y0, x1, y1) = (body.x, body.y, body.right(), body.bottom());
        let r = radius.min(body.h / 2.0).min(body.w / 2.0).max(0.0);
        if r <= 0.0 {
            return vec![
                Seg::MoveTo(x0, y0),
                Seg::LineTo(x0, y1),
                Seg::LineTo(x1, y1),
                Seg::LineTo(x1, y0),
                Seg::Close,
            ];
        }
        return vec![
            Seg::MoveTo(x0 + r, y0),
            Seg::ArcTo(r, r, 0.0, false, false, x0, y0 + r),
            Seg::LineTo(x0, y1 - r),
            Seg::ArcTo(r, r, 0.0, false, false, x0 + r, y1),
            Seg::LineTo(x1 - r, y1),
            Seg::ArcTo(r, r, 0.0, false, false, x1, y1 - r),
            Seg::LineTo(x1, y0 + r),
            Seg::ArcTo(r, r, 0.0, false, false, x1 - r, y0),
            Seg::Close,
        ];
    }
    let s = shoulder.max(0.0);
    let r = radius.min(body.h).min(body.w / 2.0).max(0.0);
    let (x0, x1, y1) = (body.x, body.right(), body.bottom());
    let mut segs = vec![Seg::MoveTo(x0 - s, 0.0)];
    if s > 0.0 {
        segs.push(Seg::ArcTo(s, s, 0.0, false, true, x0, s.min(body.h)));
    }
    segs.push(Seg::LineTo(x0, (y1 - r).max(0.0)));
    segs.push(Seg::ArcTo(r, r, 0.0, false, false, x0 + r, y1));
    segs.push(Seg::LineTo(x1 - r, y1));
    segs.push(Seg::ArcTo(r, r, 0.0, false, false, x1, (y1 - r).max(0.0)));
    segs.push(Seg::LineTo(x1, s.min(body.h)));
    if s > 0.0 {
        segs.push(Seg::ArcTo(s, s, 0.0, false, true, x1 + s, 0.0));
    }
    segs.push(Seg::Close);
    segs
}
