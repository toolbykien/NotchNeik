//! Bố cục, hoạt ảnh, ghép lớp kính, vẽ khung hình và vòng lặp hiển thị.

use super::*;

fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::new(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.w + (b.w - a.w) * t,
        a.h + (b.h - a.h) * t,
    )
}

fn art_morph_ease(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

fn is_music_mode(m: &Mode) -> bool {
    matches!(m, Mode::Open(PageKind::Music) | Mode::Lyrics)
}

fn art_morph_target(st: &AppState, mode: &Mode, body: Rect, lay: Rect) -> Option<(Rect, f32)> {
    match mode {
        Mode::Closed => activities::closed_art_rect(st, body),
        Mode::Open(PageKind::Music) => pages::music::open_art_rect(st, lay, false),
        Mode::Lyrics => pages::music::open_art_rect(st, lay, true),
        _ => None,
    }
}

impl App {
    // ------------------------------------------------------------ frame

    pub(super) fn refresh_time(&mut self) {
        self.st.now = clock::mono();
        self.st.local = clock::local_now();
        self.st.wall = clock::wall();
    }

    /// Vẽ và hiển thị một khung hình. `tick` là vblank đã kích hoạt nó.
    pub(super) fn frame(&mut self, tick: Option<FrameTick>) {
        if self.capture_restore_notch {
            self.clock.set_active(false);
            return;
        }
        let rendered_at = clock::mono();
        self.refresh_time();
        if tick.is_some() {
            self.tick_hover_in_frame();
        }
        let shelf_visible = self.expanded && !self.overlay_open() && self.st.page == PageKind::Shelf;
        if shelf_visible && !self.shelf_visible {
            self.refresh_shelf();
        }
        self.shelf_visible = shelf_visible;
        let target = self.target_mode();
        let floating = self.st.settings.shape == notchneik_core::settings::NotchShape::Floating;
        self.island.set_floating(floating, top_gap_for(&target, &self.st));
        // Cửa sổ phóng to hoặc thu nhỏ ngay trước một khung hình hoàn chỉnh,
        // không bao giờ giữa chừng hai khung hình (D62).
        self.layout_surface();
        // Khung hình được gắn mốc theo vblank sau đó sẽ hiển thị, để mỗi bước
        // hoạt ảnh là bội số nguyên của chu kỳ làm tươi.
        let period = tick.map_or_else(|| self.clock.period(), |t| t.period);
        let anim_t = tick.map_or(rendered_at, |t| t.vblank + t.period).max(self.last_frame_t);
        let resumed = tick.is_some_and(|t| t.resumed) || self.last_frame_t == 0.0;
        // Khi thoát chế độ nghỉ, một chuyển động tiến thêm một nhịp làm tươi,
        // không cộng dồn toàn bộ thời gian đồng hồ đã dừng.
        let mut dt = if resumed { period } else { anim_t - self.last_frame_t };
        self.last_frame_t = anim_t;
        self.st.now = self.st.now.max(anim_t);
        let now = self.st.now;

        let mut retarget = false;
        if target != self.mode {
            let new_content = activities::content_key(&target) != activities::content_key(&self.mode);
            let prev_body = self.island.body_rect_at(self.cx);
            let prev_tgt = self.island.target();
            let prev_lay = match self.mode {
                Mode::Open(_) | Mode::Lyrics | Mode::Planner | Mode::Weather | Mode::Panel(_) => {
                    Rect::new(prev_body.center().x - prev_tgt.w / 2.0, prev_body.y, prev_tgt.w, prev_tgt.h)
                }
                _ => prev_body,
            };
            let eligible = !self.st.settings.minimal
                && ((matches!(self.mode, Mode::Closed) && is_music_mode(&target))
                    || (is_music_mode(&self.mode) && matches!(target, Mode::Closed))
                    || (is_music_mode(&self.mode) && is_music_mode(&target)));
            if eligible {
                let sample = self.art_morph.as_ref().and_then(|am| {
                    let t = ((now - am.started_at) / ART_MORPH_S).clamp(0.0, 1.0) as f32;
                    let e = art_morph_ease(t);
                    let to = art_morph_target(&self.st, &self.mode, prev_body, prev_lay)?;
                    Some((lerp_rect(am.from_rect, to.0, e), am.from_radius + (to.1 - am.from_radius) * e))
                });
                let start = sample.or_else(|| art_morph_target(&self.st, &self.mode, prev_body, prev_lay));
                self.art_morph = start.map(|(from_rect, from_radius)| ArtMorph {
                    from_rect,
                    from_radius,
                    started_at: now,
                    opening: is_music_mode(&target),
                    from_music: is_music_mode(&self.mode),
                });
            } else {
                self.art_morph = None;
            }
            // Một chuyển đổi quay đầu giữa lúc mờ dần (con trỏ quay lại trong
            // lúc notch đang đóng): nội dung quay lại là thứ vẫn đang thoát ra,
            // nên hiện tiếp từ mức alpha hiện tại chứ không từ đầu.
            let back = self
                .outgoing
                .as_ref()
                .filter(|o| new_content && activities::content_key(&o.0) == activities::content_key(&target))
                .map(|(_, t0, _, from)| from * outgoing_left(now - t0));
            if new_content {
                self.outgoing = Some((self.mode.clone(), now, self.island.target(), self.island.content_alpha()));
            }
            self.island.set_target(self.geom_for(&target), now, new_content);
            if let Some(a) = back {
                self.island.resume_content(a);
            }
            self.mode = target;
            retarget = true;
        } else {
            // Kích thước có thể thay đổi bên trong cùng một chế độ (độ nhô lên khi hover).
            let g = self.geom_for(&self.mode);
            if g != self.island.target() {
                self.island.set_target(g, now, false);
                retarget = true;
            }
        }
        // Một chuyển động bắt đầu ở khung hình này chỉ tiến một nhịp làm tươi,
        // dù khung hình trước đó là nhịp nền chậm hơn.
        if retarget {
            dt = dt.min(period);
        }
        let dt = dt.clamp(0.0, 0.05) as f32;
        self.island.step(dt, now);

        let scale = self.gfx.scale();
        let (sw, sh) = (self.surface.w, self.surface.h);
        let body = self.island.body_rect_at(self.cx);
        let canvas_r = self.island.canvas_rect_at(self.cx);
        let geom = self.island.current();
        let shoulder = self.island.shoulder();
        let content_alpha = self.island.content_alpha();
        // Xóa vùng notch đã che ở khung hình trước và khung hình này.
        let canvas_px = px_rect(canvas_r, scale, 1, sw, sh);
        let full = RECT {
            left: 0,
            top: 0,
            right: sw,
            bottom: sh,
        };
        let dirty = px_union(self.prev_canvas_px.unwrap_or(full), canvas_px);
        self.prev_canvas_px = Some(canvas_px);
        // Các nút của khung hình này; nếu khung hình không bắt đầu được, giữ lại
        // danh sách từ lần hiển thị gần nhất (D80).
        let mut hits = std::mem::take(&mut self.hits);

        // Nội dung chỉ được cắt theo đường bao khi viền hoặc nội dung đang
        // chuyển động. Khi đứng yên mọi thứ nằm gọn bên trong thân, nên bỏ
        // qua lớp mặt nạ giúp các khung hình nền nhẹ nhàng.
        let mode = self.mode.clone();
        // Các trang được bố trí theo kích thước cuối cùng và căn giữa trong
        // viền đang chuyển động, để phần đầu và thân không bị trượt theo mép:
        // viền sẽ mở rộng ra để để lộ chúng.
        let lay = match mode {
            Mode::Open(_) | Mode::Lyrics | Mode::Planner | Mode::Weather | Mode::Panel(_) => {
                let tgt = self.island.target();
                Rect::new(body.center().x - tgt.w / 2.0, body.y, tgt.w, tgt.h)
            }
            _ => body,
        };
        let morph_draw = self.art_morph.as_ref().and_then(|am| {
            let elapsed = now - am.started_at;
            if elapsed >= ART_MORPH_S || am.opening != is_music_mode(&mode) {
                return None;
            }
            let m = self.st.media.as_ref()?;
            let img = m.art.clone()?;
            let (to_rect, to_radius) = art_morph_target(&self.st, &mode, body, lay)?;
            let e = art_morph_ease((elapsed / ART_MORPH_S) as f32);
            let rect = lerp_rect(am.from_rect, to_rect, e);
            let radius = am.from_radius + (to_radius - am.from_radius) * e;
            let glow_alpha = if am.from_music && am.opening {
                1.0
            } else if am.opening {
                e
            } else {
                1.0 - e
            };
            let accent = m.art_color.unwrap_or_else(|| img.accent_color());
            Some((img, rect, radius, glow_alpha, m.is_playing(), accent))
        });
        if self.art_morph.is_some() && morph_draw.is_none() {
            self.art_morph = None;
        }
        self.st.hide_music_art = morph_draw.is_some();
        let morphing = !self.island.settled() || self.outgoing.is_some() || morph_draw.is_some();
        let style = self.style();
        let tuning = notchneik_core::glass::tuning_for(style);
        let prefs = self.glass_prefs();
        let glass_live = self.glass_live();
        if glass_live {
            // Nếu GPU đã được nhả lúc nghỉ (kiểu khác hoặc bị ẩn), đánh thức
            // lại: không có GPU thì không có kính.
            self.gfx.wake();
        } else if self.glass_running() {
            // Nghỉ sâu (O23): lớp kính cuối cùng được lưu vào bộ nhớ trước khi
            // dừng sao chép màn hình; vẫn hiển thị được, kể cả khi vẽ bằng phần mềm.
            self.gfx.freeze_glass(canvas_px);
        }
        let copy_on = glass_live && self.gfx.renderer() == Renderer::Gpu { warp: false } && !self.gfx.software_gpu();
        let window_px = RECT {
            left: self.surface.x,
            top: self.surface.y,
            right: self.surface.x + sw,
            bottom: self.surface.y + sh,
        };
        self.glass
            .sync(copy_on, self.hwnd, &self.sink, self.monitor.handle, window_px, &mut self.gfx);
        self.glass.set_pace(&prefs, self.expanded, !self.island.settled());
        let mut glass_fading = false;
        let mut glass_flip_due = None;
        let glass_ready = match tuning.filter(|_| copy_on) {
            Some(t) => match self
                .glass
                .frame(body, geom.r, shoulder, scale, &prefs, t, self.expanded, now, dt, &mut self.gfx)
            {
                Some(g) => {
                    glass_fading = g.fading;
                    glass_flip_due = g.flip_due;
                    self.glass_dark_ink = g.dark_ink;
                    self.gfx.prepare_glass(&g.params, canvas_px)
                }
                None => false,
            },
            None => false,
        };
        // Kiểu được chọn quyết định nền, mực và viền (D112). Kính sáng (và
        // kính đóng băng khi đang là sáng) dùng mực tối (D133); khi không có
        // kính, nền khói dùng mực trắng.
        let frozen_shown = !glass_ready && self.gfx.has_frozen_glass(canvas_px);
        let dark_ink = ink_is_dark(self.glass_dark_ink, glass_ready, frozen_shown);
        self.gfx.set_look(if dark_ink {
            &notchneik_core::look::GLASS_LIGHT
        } else {
            notchneik_core::look::look_for(style)
        });
        // Một lần đổi mặt sáng/tối đang chờ: chỉ vẽ một khung hình khi đến hạn,
        // không chạy theo nhịp liên tục.
        if let Some(due) = glass_flip_due {
            let ms = ((due - now) * 1000.0).ceil().max(1.0) as u32;
            unsafe {
                SetTimer(self.hwnd, TIMER_GLASS_FLIP, ms, None);
            }
        }
        let overlay = self.overlay_open();
        let mut drawn = false;
        let (repaint, anim, focus, ui_live, live_fps) = match self.gfx.begin(dirty) {
            Ok(mut canvas) => {
                hits.clear();
                if self.expanded && !overlay && !canvas.on_gpu() {
                    // Chỉ giữ bắt chuột cho vùng cầu nối xuống thanh tab nổi khi thanh
                    // này đang hiện; mọi lề trống bên ngoài notch xuyên chuột hoàn toàn.
                    if let Some(dock_r) = self.st.ui.header.dock_hit {
                        canvas.fill_rect(dock_r, Color::black(1.0 / 255.0));
                    }
                }
                // Khi kính sẵn sàng, dùng kết cấu của nó; nếu không (kiểu khác,
                // hoặc kính chưa có bản sao hay shader), vẽ thân bằng `Look` của
                // kiểu đó: khi ấy Mờ và Lỏng trông giống Khói, không bao giờ bị
                // trắng xóa (D113).
                let glassy = if glass_ready {
                    canvas.glass(canvas_r)
                } else {
                    canvas.frozen_glass(canvas_px)
                };
                let music_glow = if self.expanded
                    && matches!(mode, Mode::Open(PageKind::Music) | Mode::Lyrics)
                    && self.st.media.as_ref().is_some_and(|m| m.is_playing())
                    && self.st.settings.music_border_width > 0.05
                {
                    let accent = self.st.media.as_ref().and_then(|m| m.art_color).unwrap_or(palette::AURORA_CYAN);
                    let pulse = 0.36 + 0.18 * ((self.st.now * 2.4).sin() * 0.5 + 0.5) as f32;
                    Some((accent.with_alpha(pulse), self.st.settings.music_border_width))
                } else {
                    None
                };
                if !glassy {
                    let is_classic_dark = !dark_ink && style == notchneik_core::settings::Style::Classic;
                    let is_smoke_dark = !dark_ink && style == notchneik_core::settings::Style::Smoke;
                    if is_classic_dark {
                        canvas.notch(body, geom.r, shoulder, palette::ISLAND, None);
                        canvas.push_shape_mask(body, geom.r, shoulder);
                        canvas.unthemed(|c| {
                            if shoulder <= 0.0 {
                                c.fill_rrect_gradient(
                                    body,
                                    0.0,
                                    Color::hex(0x070A12).with_alpha(0.46),
                                    Color::hex(0x020306).with_alpha(0.24),
                                    false,
                                );
                                let inset_x = geom.r.min(body.w * 0.45);
                                if body.right() - inset_x > body.x + inset_x + 4.0 {
                                    c.line(
                                        Point::new(body.x + inset_x, body.y + 1.0),
                                        Point::new(body.right() - inset_x, body.y + 1.0),
                                        Color::white(0.11),
                                        1.0,
                                    );
                                }
                            } else if body.h >= 36.0 {
                                c.fill_rrect_gradient(
                                    Rect::new(body.x - shoulder, body.y, body.w + 2.0 * shoulder, body.h),
                                    0.0,
                                    Color::rgba(0.016, 0.022, 0.040, 0.0),
                                    Color::rgba(0.018, 0.025, 0.046, 0.34),
                                    false,
                                );
                            }
                            if self.expanded && body.h >= 100.0 {
                                let left_glow = if matches!(mode, Mode::Open(PageKind::Music) | Mode::Lyrics) {
                                    self.st.media.as_ref().and_then(|m| m.art_color).unwrap_or(palette::AURORA_SKY)
                                } else {
                                    palette::AURORA_SKY
                                };
                                c.fill_circle_glow(
                                    Point::new(body.x + body.w * 0.18, body.y + 14.0),
                                    (body.w * 0.42).min(240.0),
                                    left_glow.with_alpha(0.042),
                                );
                                c.fill_circle_glow(
                                    Point::new(body.x + body.w * 0.84, body.y + 12.0),
                                    (body.w * 0.36).min(200.0),
                                    Color::hex(0x818CF8).with_alpha(0.028),
                                );
                            }
                        });
                        canvas.pop_shape_mask();
                        if music_glow.is_none() {
                            canvas.notch_border(body, geom.r, shoulder, Color::white(0.11), 1.0);
                        }
                    } else {
                        let border = if music_glow.is_some() { None } else { Some(canvas.look().border) };
                        canvas.notch(body, geom.r, shoulder, palette::ISLAND, border);
                        if is_smoke_dark {
                            canvas.push_shape_mask(body, geom.r, shoulder);
                            canvas.unthemed(|c| {
                                let sheen_h = (body.h * 0.45).max(12.0);
                                c.fill_rrect_gradient(
                                    Rect::new(body.x - shoulder, body.y, body.w + 2.0 * shoulder, sheen_h),
                                    0.0,
                                    Color::white(0.08),
                                    Color::white(0.0),
                                    false,
                                );
                                if self.expanded && body.h >= 100.0 {
                                    let left_glow = if matches!(mode, Mode::Open(PageKind::Music) | Mode::Lyrics) {
                                        self.st.media.as_ref().and_then(|m| m.art_color).unwrap_or(palette::AURORA_SKY)
                                    } else {
                                        palette::AURORA_SKY
                                    };
                                    c.fill_circle_glow(
                                        Point::new(body.x + body.w * 0.18, body.y + 14.0),
                                        (body.w * 0.42).min(240.0),
                                        left_glow.with_alpha(0.09),
                                    );
                                    c.fill_circle_glow(
                                        Point::new(body.x + body.w * 0.84, body.y + 12.0),
                                        (body.w * 0.36).min(200.0),
                                        Color::hex(0x818CF8).with_alpha(0.065),
                                    );
                                }
                            });
                            canvas.pop_shape_mask();
                        }
                    }
                }
                if let Some((color, width)) = music_glow {
                    canvas.notch_border(body, geom.r, shoulder, color, width);
                }

                // Nội dung thu phóng quanh tâm cạnh trên, nơi notch treo xuống.
                let pivot = Point::new(body.center().x, body.y);
                if morphing {
                    canvas.clip(body);
                    canvas.push_shape_mask(body, geom.r, shoulder);
                }

                // Nội dung đang thoát ra: bố trí theo kích thước cũ, căn giữa,
                // thu nhỏ cùng viền thay vì bị cắt xén, và mờ dần bằng smoothstep.
                // Dùng một lớp duy nhất để thu nhỏ mượt như một tấm ảnh.
                if let Some((m, t0, g, from)) = self.outgoing.clone() {
                    if now - t0 >= OUTGOING_FADE {
                        self.outgoing = None;
                    } else {
                        let old_body = Rect::new(body.center().x - g.w / 2.0, body.y, g.w, g.h);
                        let alpha = from * outgoing_left(now - t0);
                        let shrink = (geom.w / g.w.max(1.0)).clamp(GHOST_MIN_SCALE, 1.0);
                        let xf = scale_about(pivot, shrink);
                        let st = &mut self.st;
                        canvas.layered(old_body, alpha, xf, |c| {
                            let mut ghost_input = Input::default();
                            let mut ghost_hits = Vec::new();
                            let mut ghost = Ui::new(c, &mut ghost_input, &mut ghost_hits, now);
                            draw_mode(&mut ghost, st, &m, old_body);
                        });
                    }
                }

                // Nội dung đi vào hạ xuống từ mép trên khi xuất hiện, gom trong
                // một lớp để chữ không bị re-hint ở mỗi khung hình.
                let mut out = if content_alpha < 1.0 {
                    let grow = scale_about(pivot, CONTENT_SCALE_FROM + (1.0 - CONTENT_SCALE_FROM) * content_alpha);
                    let xf = grow * windows::Foundation::Numerics::Matrix3x2::translation(0.0, -CONTENT_DROP * (1.0 - content_alpha));
                    let (input, st) = (&mut self.input, &mut self.st);
                    canvas.layered(union_rect(lay, body), content_alpha, xf, |c| {
                        draw_content(c, input, &mut hits, st, &mode, lay, now)
                    })
                } else {
                    draw_content(&mut canvas, &mut self.input, &mut hits, &mut self.st, &mode, lay, now)
                };
                if let Some((img, rect, radius, glow_alpha, playing, accent)) = morph_draw.as_ref() {
                    if *playing && *glow_alpha > 0.02 {
                        canvas.fill_circle_glow(rect.center(), rect.w.max(rect.h) * 0.72, accent.with_alpha(0.28 * *glow_alpha));
                    }
                    canvas.image(img, *rect, *radius);
                    canvas.stroke_rrect(rect.inset(0.5, 0.5), (*radius - 0.5).max(0.0), Color::white(0.16), 1.0);
                }
                if morphing {
                    canvas.pop_shape_mask();
                    canvas.unclip();
                }
                if self.expanded && !overlay && matches!(mode, Mode::Open(_) | Mode::Lyrics) && body.h >= 100.0 {
                    let mut dock_ui = Ui::new(&mut canvas, &mut self.input, &mut hits, now);
                    pages::header::draw_dock(&mut dock_ui, &mut self.st, body);
                    out.0 |= dock_ui.repaint_requested();
                    out.1 |= dock_ui.anim_requested();
                    if out.2.is_none() {
                        out.2 = dock_ui.focus_request();
                    }
                    out.3 |= dock_ui.live_requested();
                    if let Some(fps) = dock_ui.live_fps() {
                        out.4 = Some(out.4.map_or(fps, |f| f.max(fps)));
                    }
                }
                drawn = true;
                out
            }
            Err(e) => {
                pwarn!("begin frame failed: {e}");
                (false, false, None, false, None)
            }
        };
        self.st.hide_music_art = false;
        if drawn {
            if let Err(e) = self.gfx.end() {
                pwarn!("EndDraw failed: {e}");
            }
        } else {
            // Thứ đang hiển thị không phải canvas này: khung hình sau sẽ xóa
            // sạch toàn bộ bề mặt (D80).
            self.prev_canvas_px = None;
        }
        self.hits = hits;
        // Đưa văn bản vừa chép hoặc cắt từ ô nhập vào clipboard (D55); gửi vị
        // trí con trỏ cho cửa sổ gõ IME (D56).
        if let Some(t) = self.input.copy_out.take() {
            services::clipboard::set_text(self.hwnd, &t);
        }
        self.ime_caret = self.input.caret_rect.take();

        self.input.end_frame();

        // Chỉ trình bày những gì đã vẽ: khung hình không bắt đầu được thì không
        // trình bày cũng không đổi mặt nạ (D80). Khi đổi renderer sẽ còn nội
        // dung của renderer cũ trong bitmap cửa sổ: cần gửi lại toàn bộ mặt nạ
        // và vẽ lại tất cả.
        let mut renderer_changed = false;
        if drawn {
            renderer_changed = self.gfx.take_renderer_changed();
            let (x, y) = (self.surface.x, self.surface.y);
            let rec_need_overlay = self.need_record_notch_overlay();
            let rec_requested_snap = rec_need_overlay && !self.gfx.has_pending_snapshot();
            if rec_requested_snap {
                self.gfx.request_snapshot();
            }
            if let Err(e) = self.gfx.present(x, y) {
                pwarn!("present failed: {e}");
            }
            if let Some(rec) = &self.recorder {
                if rec_requested_snap {
                    if let Some((nw, nh, px)) = self.gfx.take_snapshot() {
                        rec.set_notch_overlay(Some(services::recorder::NotchOverlayFrame {
                            x,
                            y,
                            w: nw,
                            h: nh,
                            bgra: px,
                        }));
                    }
                } else if !rec_need_overlay {
                    rec.set_notch_overlay(None);
                }
            }
            renderer_changed |= self.gfx.take_renderer_changed();
            if renderer_changed {
                self.mask = None;
                self.prev_canvas_px = None;
            }
            if self.gfx.needs_hit_mask() {
                self.update_hit_mask(now);
            }
        }
        if drawn && !self.shown && !self.fullscreen && !self.capture_restore_notch {
            self.shown = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            self.gfx.set_shown(true);
        }

        match focus {
            Some(true) => self.focus_text(),
            Some(false) => self.blur_text(),
            None => {}
        }
        // Một lệnh có thể đổi nội dung hiển thị ở khung hình tiếp theo (sang
        // trang khác): khung hình đó vẫn phải chạy dù không có gì khác chuyển động.
        let had_cmds = !self.st.cmds.is_empty();
        self.run_commands();
        if self.blur_on_release && !self.input.down {
            self.blur_on_release = false;
            if !self.overlay_open() {
                self.blur_text();
            }
        }
        self.schedule_pomodoro();
        self.schedule_lyrics_deadline();

        // Quyết định xem đồng hồ khung hình có chạy tiếp không. Chuyển động
        // thật chạy ở tần số đầy đủ; khung hình nền (bộ cân bằng âm thanh) chạy
        // mỗi n nhịp làm tươi.
        // Chuyển động thật: không tính việc vẽ lại do đổi renderer hay các
        // khung hình nền (`ui_live`, bộ cân bằng âm thanh).
        let motion =
            !self.island.settled() || anim || repaint || had_cmds || self.outgoing.is_some() || self.art_morph.is_some() || glass_fading;
        let moving = motion || renderer_changed;
        // Nhịp nền: thanh tiến trình khi mở ở ~30 fps, bộ cân bằng âm thanh khi
        // đóng ở ~8 fps (D39).
        let hz = self.clock.nominal_hz();
        let ambient_fps = live_fps.unwrap_or_else(|| ambient_fps(self.expanded, self.st.mascot.is_some(), hz));
        self.clock.set_divisor(if moving { 1 } else { ambient_divisor(hz, ambient_fps) });
        self.last_motion = motion;
        self.clock.set_active(clock_active(moving, ui_live, self.fullscreen));
        // Có thứ chuyển động: khung hình sau quay lại GPU nếu trước đó đã nhả.
        // Đứng yên và đang đóng: GPU được nhả sau `GPU_IDLE_MS`; các khung hình
        // rời rạc (sang phút mới) hay khung hình nền không làm đặt lại mốc này.
        if motion {
            // GPU chỉ quay lại khi người dùng mở hoặc trỏ vào; HUD, thông báo hay
            // linh vật trên notch đóng sẽ vẽ bằng renderer đang hoạt động (O11):
            // khởi tạo lại GPU tốn 60-120 ms và ~30 MB.
            if gpu_wanted_for_motion(self.expanded, self.hovering, self.overlay_open()) {
                self.gfx.wake();
            }
            if self.gpu_idle_armed {
                self.gpu_idle_armed = false;
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GPU_IDLE);
                }
            }
        } else if !self.gpu_idle_armed && gpu_idle_due(&self.mode, true, self.glass_live()) && self.gfx.gpu_active() {
            self.gpu_idle_armed = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_GPU_IDLE, GPU_IDLE_MS, None);
            }
        }
        // Khi bảng kế hoạch đã đóng và viền đã đứng yên, cửa sổ trở lại kích
        // thước bình thường ở khung hình tiếp theo (D62).
        if self.big_surface && !keep_big_surface(self.overlay_open(), self.island.settled()) {
            self.big_surface = false;
            self.request_frame();
        }
    }

    /// Renderer GPU: giữ mặt nạ nhấp chuột vô hình khớp với notch.
    /// Khi đường viền đang chuyển động thì cập nhật theo nhịp [`MASK_INTERVAL`];
    /// khi đứng yên thì khớp chính xác.
    pub(super) fn update_hit_mask(&mut self, now: f64) {
        let mask = self.hit_mask();
        let due = match &self.mask {
            None => true,
            Some((m, at)) => *m != mask && (self.island.settled() || now - at >= MASK_INTERVAL),
        };
        if !due {
            return;
        }
        let prev = self.mask.map(|(m, _)| m);
        match self.gfx.push_hit_mask(self.surface.x, self.surface.y, &mask, prev.as_ref()) {
            Ok(()) => self.mask = Some((mask, now)),
            Err(e) => {
                pwarn!("hit mask update failed: {e}");
                self.mask = None;
            }
        }
    }

    /// Ghi nhận một ngụm nước vừa uống, tỉa bớt dữ liệu cũ và lưu (có debounce).
    pub(super) fn drink(&mut self) {
        let now = clock::local_now();
        let ml = self.st.settings.water.sip_ml;
        let log = &mut self.st.store.water;
        log.push(WaterEntry { at: now, ml });
        water::prune(log, &now);
        pinfo!(
            "water: +{ml} ml ({} of {} today)",
            water::today_ml(&self.st.store.water, &now),
            self.st.settings.water.goal_ml
        );
        self.store_changed();
        self.water_queue.clear();
        if self.peek == Some(PeekKind::Water) {
            self.end_peek();
        }
    }

    /// Bớt tối đa một ngụm nước của ngày hôm nay (phòng khi bấm nhầm nút +).
    pub(super) fn undrink(&mut self) {
        let now = clock::local_now();
        let sip = self.st.settings.water.sip_ml;
        let removed = water::remove_sip(&mut self.st.store.water, &now, sip);
        if removed > 0 {
            pinfo!(
                "water: -{removed} ml ({} of {} today)",
                water::today_ml(&self.st.store.water, &now),
                self.st.settings.water.goal_ml
            );
            self.store_changed();
        }
    }

    /// Các công việc đến giờ nhắc ("Time's up", D70, D75): đánh dấu đã nhắc
    /// ngay trên công việc (để khởi động lại không báo trùng) và hiển thị ngay,
    /// hoặc chờ tới lượt nếu notch đang mở hay đã có thông báo khác.
    pub(super) fn check_tasks(&mut self) {
        // Nếu không bật trang To-do hoặc tắt thông báo của nó thì không có "Time's up" (D105).
        if !(self.st.settings.pages.todo && self.st.settings.todo.alerts) {
            return;
        }
        let now = clock::local_now();
        let due = self.st.store.todo.due_alerts(&now);
        if due.is_empty() {
            return;
        }
        for (id, at) in due {
            self.st.store.todo.mark_alerted(id, at);
            pinfo!("todo: alert #{id}");
            self.offer_task(id);
        }
        self.store_changed();
    }

    /// Hiển thị thông báo của `id` ngay lập tức hoặc đưa vào hàng đợi.
    pub(super) fn offer_task(&mut self, id: u64) {
        if self.alert_must_wait() {
            self.task_alerts.push(id, true);
        } else {
            self.show_peek(PeekKind::Task(id), true);
        }
    }

    /// Khi notch đóng và rảnh, lấy thông báo tiếp theo đang chờ: ưu tiên các
    /// công việc mà thông báo vẫn còn hiệu lực (chưa xong và cùng thời điểm;
    /// D76), sau đó mới tới nhắc uống nước nếu vẫn cần (D75).
    pub(super) fn show_next_alert(&mut self) {
        if self.alert_must_wait() {
            return;
        }
        let now = clock::local_now();
        let wanted = water::reminder_still_wanted(&now, &self.st.store.water, self.last_water_reminder, &self.st.settings.water);
        let todo = &self.st.store.todo;
        let still_open = |id| todo.alert_pending(id);
        match next_alert(&mut self.task_alerts, &mut self.water_queue, still_open, wanted) {
            Some(Alert::Task { id, sound }) => self.show_peek(PeekKind::Task(id), sound),
            Some(Alert::Water { sound }) => {
                // Tính từ lúc bắt đầu hiển thị, không phải từ lúc đến hạn.
                self.last_water_reminder = Some(now);
                self.show_peek(PeekKind::Water, sound);
            }
            None => {}
        }
    }

    /// Áp dụng một lệnh lên danh sách việc và lưu với debounce 500 ms (spec 6.2).
    /// Log chỉ ghi hành động và id, không bao giờ ghi tiêu đề hay ghi chú (D60);
    /// các thao tác sửa từng phím không được ghi log.
    pub(super) fn todo_cmd(&mut self, c: TodoCmd) {
        let now = clock::local_now();
        // Done hoặc Snooze trên công việc đang hiện thông báo: tắt nó và hiện thông báo kế tiếp.
        let mut peek_done = None;
        let todo = &mut self.st.store.todo;
        let (changed, note) = match c {
            TodoCmd::Add { title, date } => match todo.add(&title, date, now) {
                Some(id) => (true, Some(("added", id))),
                None => {
                    if todo.open_count() >= notchneik_core::todo::MAX_OPEN {
                        pwarn!("todo: {} open tasks; not adding", notchneik_core::todo::MAX_OPEN);
                    }
                    (false, None)
                }
            },
            TodoCmd::Check(id) => {
                peek_done = Some(id);
                (todo.check(id, now), Some(("done", id)))
            }
            TodoCmd::Snooze(id) => {
                peek_done = Some(id);
                let minutes = self.st.settings.todo.snooze_min as i64;
                (todo.snooze_for(id, &now, minutes), Some(("snoozed", id)))
            }
            TodoCmd::SetTitle(id, s) => (todo.set_title(id, &s), None),
            // Ngày, giờ hoặc chu kỳ lặp đưa thời điểm nhắc về quá khứ sẽ không
            // báo nữa (D70); mở lại công việc đã qua giờ cũng vậy (D77).
            TodoCmd::Uncheck(id, day) => (todo.uncheck(id, day) && settle(todo, id, &now), Some(("reopened", id))),
            TodoCmd::SetDate(id, d) => (todo.set_date(id, d) && settle(todo, id, &now), None),
            TodoCmd::SetTime(id, t) => (todo.set_time(id, t) && settle(todo, id, &now), None),
            TodoCmd::SetRepeat(id, r) => (todo.set_repeat(id, r, Date::of(&now)) && settle(todo, id, &now), None),
            TodoCmd::SetNote(id, s) => (todo.set_note(id, &s), None),
            TodoCmd::SetList(id, list) => (todo.set_list(id, list), None),
            TodoCmd::Delete(id) => (todo.delete(id), Some(("deleted", id))),
            TodoCmd::AddList { for_task, name } => {
                let color = todo.next_free_color();
                match todo.add_list(&name, color) {
                    Some(list) => {
                        todo.set_list(for_task, list);
                        pinfo!("todo: list added #{list}");
                        // Mở trình sửa danh sách với tên đang hiển thị sẵn.
                        let p = &mut self.st.ui.planner;
                        p.list_edit = Some(list);
                        p.list_name_buf = name;
                        p.menu = None;
                        (true, None)
                    }
                    None => (false, None),
                }
            }
            TodoCmd::RenameList(list, name) => (todo.rename_list(list, &name), None),
            TodoCmd::RecolorList(list, color) => (todo.recolor_list(list, color), None),
            TodoCmd::DeleteList(list) => {
                let ok = todo.delete_list(list);
                if ok {
                    pinfo!("todo: list deleted #{list}");
                }
                (ok, None)
            }
        };
        if !changed {
            return;
        }
        if let Some((what, id)) = note {
            pinfo!("todo: {what} #{id}");
        }
        self.store_changed();
        if let Some(id) = peek_done.filter(|id| self.peek == Some(PeekKind::Task(*id))) {
            self.task_alerts.remove(id);
            self.end_peek();
        }
    }

    /// Nếu đến lúc nhắc uống nước (D46): notch đóng thì hiện ngay; đang mở thì
    /// giữ chờ tới khi đóng lại.
    /// Áp dụng lệnh của trang Shelf lên `store.shelf` và lưu với debounce như
    /// thường lệ. Log chỉ ghi số lượng, không bao giờ ghi đường dẫn hay văn bản.
    pub(super) fn shelf_cmd(&mut self, c: ShelfCmd) {
        let shelf = &mut self.st.store.shelf;
        let changed = match c {
            ShelfCmd::Remove(ids) => {
                let n = shelf.remove(&ids);
                if n > 0 {
                    pinfo!("shelf: removed {n}");
                }
                n > 0
            }
            ShelfCmd::Open(id) => {
                if let Some(item) = shelf.get(id) {
                    shell::open(&item.path);
                }
                false
            }
            ShelfCmd::WantThumbs(paths) => {
                let px = (notchneik_core::shelf_layout::THUMB * self.gfx.scale()).ceil() as u32;
                for p in paths {
                    if !self.st.shelf_thumbs.contains_key(&p) {
                        self.st.shelf_thumbs.insert(p.clone(), None);
                        shelf_worker::request_thumb(p, px, self.sink.clone());
                    }
                }
                false
            }
            ShelfCmd::DragOut(ids) => {
                // Chỉ một lượt tại một thời điểm: lượt thứ hai sẽ bắt đầu khi nút
                // chuột đã thả và tự thả nhầm ngay tại chỗ.
                if !self.pending_deferred.iter().any(|d| matches!(d, Deferred::DragOut(_))) {
                    self.pending_deferred.push(Deferred::DragOut(ids));
                }
                false
            }
            ShelfCmd::Clear => {
                let n = shelf.clear();
                if n > 0 {
                    pinfo!("shelf: cleared");
                }
                n > 0
            }
            ShelfCmd::ToggleLanDrop => {
                self.toggle_landrop();
                false
            }
            ShelfCmd::CopyLanUrl => {
                if let Some(ld) = self.st.landrop.as_mut() {
                    services::clipboard::set_text(self.hwnd, &ld.url);
                    ld.copied_until = self.st.now + 1.5;
                    self.request_frame();
                }
                false
            }
        };
        if changed {
            self.sync_landrop_files();
            self.store_changed();
        }
    }

    pub(super) fn sync_landrop_files(&self) {
        if let Some(server) = &self.landrop {
            server.update_files(self.shared_shelf_files());
        }
    }

    fn shared_shelf_files(&self) -> Vec<services::landrop::SharedFile> {
        self.st
            .store
            .shelf
            .items
            .iter()
            .map(|i| {
                let path = std::path::PathBuf::from(&i.path);
                let is_dir = i.kind == notchneik_core::shelf::ItemKind::Folder || path.is_dir();
                services::landrop::SharedFile {
                    id: i.id,
                    name: notchneik_core::shelf::path_name(&i.path),
                    path,
                    is_dir,
                }
            })
            .collect()
    }

    fn toggle_landrop(&mut self) {
        if let Some(server) = self.landrop.take() {
            server.stop();
            self.st.landrop = None;
            self.request_frame();
            return;
        }
        let files = self.shared_shelf_files();
        let save_dir = services::landrop::resolved_save_dir(&self.st.settings.landrop_save_dir);
        match services::landrop::LanDropServer::start(files, save_dir, self.sink.clone()) {
            Ok(server) => {
                let url = server.url().to_string();
                if let Some(qr) = notchneik_core::qrcode::QrCode::encode(url.as_bytes()) {
                    self.st.landrop = Some(state::LanDropUi {
                        url,
                        qr,
                        received: 0,
                        last_received_name: String::new(),
                        last_received_at: 0.0,
                        copied_until: 0.0,
                    });
                    self.landrop = Some(server);
                } else {
                    pwarn!("landrop: url too long for QR ({})", url.len());
                    server.stop();
                }
            }
            Err(e) => pwarn!("landrop: failed to start ({e})"),
        }
        self.request_frame();
    }

    pub(super) fn check_water(&mut self) {
        // Không có trang Nước thì không có lời nhắc uống nước (D105).
        if !self.st.settings.pages.water {
            return;
        }
        let now = clock::local_now();
        if !water::reminder_due(&now, &self.st.store.water, self.last_water_reminder, &self.st.settings.water) {
            return;
        }
        self.last_water_reminder = Some(now);
        pinfo!("water: reminder");
        // Khi notch đang mở hoặc đã có thông báo khác thì xếp hàng chờ (D75).
        if let Some(sound) = self.water_queue.due(self.alert_must_wait()) {
            self.show_peek(PeekKind::Water, sound);
        }
    }

    /// Trạng thái hiện tại đang hiển thị khi notch đóng (spec thông báo và HUD, 6.1).
    pub(super) fn showing(&self) -> Showing {
        match (&self.peek, &self.hud) {
            (Some(k), _) if is_reminder(k) => Showing::Reminder,
            (Some(_), _) => Showing::System,
            (None, Some(h)) => Showing::Hud(hud_tag(h)),
            (None, None) => Showing::Nothing,
        }
    }

    /// Một HUD: hiện ngay (thay thế thông báo hệ thống hoặc HUD khác), đặt lại
    /// thời gian nếu cùng loại, hoặc bị bỏ qua (D88, D92).
    pub(super) fn offer_hud(&mut self, k: HudKind) {
        if !hud_allowed(&k, &self.st.settings) {
            return;
        }
        match arrive(self.blocked(), self.showing(), Incoming::Hud(hud_tag(&k))) {
            Verdict::Show | Verdict::Restart => {
                if self.hud.as_ref() != Some(&k) {
                    pinfo!("hud: {}", hud_log(&k));
                }
                self.dismiss_peek();
                self.hud = Some(k);
                unsafe {
                    SetTimer(self.hwnd, TIMER_HUD, (HUD_S * 1000.0) as u32, None);
                }
                self.request_frame();
            }
            Verdict::Wait | Verdict::Drop => {}
        }
    }

    /// Kết quả từ `NetWatch`: hiện thông báo nếu có tin mới, và đặt bộ đếm cho
    /// lần kiểm tra tiếp theo nếu đang mất mạng (D95).
    pub(super) fn net_news(&mut self, news: Option<NetNews>) {
        unsafe {
            match self.net.due() {
                Some(t) => {
                    let ms = ((t - clock::mono()).max(0.0) * 1000.0).ceil() as u32;
                    SetTimer(self.hwnd, TIMER_NET, ms.max(1), None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, TIMER_NET);
                }
            }
        }
        if let Some(n) = news {
            self.offer_system(net_peek(n, self.last_wifi.clone()));
        }
    }

    pub(super) fn dismiss_hud(&mut self) {
        if self.hud.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HUD);
            }
            self.request_frame();
        }
    }

    /// Kính cần hoạt động: đang chọn kiểu kính (Mờ / Lỏng) và notch đang hiển thị (D113).
    /// `Glass::sync` tự động đặt `GLASS_WANTS` (`WDA_EXCLUDEFROMCAPTURE`) trong thời gian kính chạy
    /// và gỡ ra khi chuyển sang kiểu khác, không phụ thuộc tùy chọn `hide_in_capture`.
    pub(super) fn glass_wanted(&self) -> bool {
        notchneik_core::glass::glass_wanted(self.style(), !self.fullscreen && !self.locked, true)
    }

    /// Kính có thể vẽ thật sự: kiểu hiện tại yêu cầu, không bị vô hiệu hóa
    /// (Remote Desktop, màn hình xoay…) và shader chạy được. Chỉ khi đó GPU mới
    /// giữ hoạt động và màn hình mới được sao chép (D116).
    pub(super) fn glass_running(&self) -> bool {
        self.glass_wanted() && self.glass.can_run() && self.gfx.glass_available()
    }

    /// Kính đang hoạt động thực sự: đang chạy và không nằm trong trạng thái
    /// nghỉ sâu. Khi linh vật ngủ thì kính đóng băng, ngừng sao chép màn hình và
    /// không giữ GPU (O23), trừ khi người dùng tắt tùy chọn Đóng băng (D134).
    pub(super) fn glass_live(&self) -> bool {
        self.glass_running() && !glass_frozen(&self.glass_prefs(), self.st.mascot.as_ref(), clock::mono())
    }

    /// Tùy chỉnh của loại kính đang chọn, hoặc giá trị đang kéo trong Cài đặt
    /// (xem trước trực tiếp, D133). Nếu không dùng kính thì trả mặc định Lỏng (không dùng tới).
    pub(super) fn glass_prefs(&self) -> GlassPrefs {
        let style = self.st.settings.style;
        self.glass_preview
            .or_else(|| self.st.settings.glass_prefs(style).copied())
            .unwrap_or_else(|| GlassPrefs::defaults(style))
    }

    pub(super) fn style(&self) -> notchneik_core::settings::Style {
        self.st.settings.style
    }

    /// Notch đang mở hoặc toàn màn hình: lời nhắc chờ tới lượt, mọi thứ khác bị bỏ qua (D88).
    pub(super) fn blocked(&self) -> bool {
        blocked_by(self.expanded, self.fullscreen)
    }

    /// Vào hoặc thoát chế độ toàn màn hình (spec 6.2, D93). Khi vào sẽ đóng mọi
    /// thứ đang mở, đưa lời nhắc đang hiện về lại hàng đợi và ẩn các cửa sổ;
    /// khi thoát thì hiện lại không kích hoạt tiêu điểm, đưa lên trên cùng, và
    /// hiển thị Pomodoro bị hoãn cùng các thông báo đang chờ.
    pub(super) fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        if on {
            if self.planner_open {
                self.close_planner(false);
            }
            if self.weather_open {
                self.close_weather(false);
            }
            if self.panel_open.is_some() {
                self.close_panel(false);
            }
            if self.text_focus {
                self.blur_text();
            }
            self.let_go();
            if self.expanded {
                self.collapse();
            }
            match self.peek {
                Some(PeekKind::Water) => self.water_queue.hidden_by_auto_open(),
                Some(PeekKind::Task(id)) => self.task_alerts.requeue_front(id),
                _ => {}
            }
            self.dismiss_peek();
            self.dismiss_hud();
            // Hover đang chạy sẽ không mở được gì khi đang ẩn, và khi hiện lại
            // con trỏ bắt đầu lại từ đầu.
            self.hover.force_close();
            self.sync_hover_timer();
            self.hovering = false;
            self.sync_leave_check_timer();
            self.input.mouse = None;
            // Không chạy hoạt ảnh khi đang ẩn: khi hiện lại thì đã ở trạng thái đóng.
            let g = self.geom_for(&Mode::Closed);
            self.island.snap(g);
            self.mode = Mode::Closed;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.gfx.set_shown(false);
            self.shown = false;
            // Khi bị ẩn, kính không tốn tài nguyên: dừng sao chép màn hình (D113).
            self.glass.stop(self.hwnd, &mut self.gfx);
            self.leave_rest(RestExit::Fullscreen);
            pinfo!("fullscreen: notch hidden");
            self.fullscreen_rechecks = 0;
            self.arm_fullscreen_recheck();
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.gfx.set_shown(true);
            self.shown = true;
            self.raise();
            pinfo!("fullscreen: notch shown");
            if std::mem::take(&mut self.timer_pending) && self.st.clocks.timer.rang() {
                self.timer_alert();
            } else if std::mem::take(&mut self.pomodoro_pending) {
                self.pomodoro_alert();
            }
            self.show_next_alert();
            self.schedule_rest();
        }
        self.request_frame();
    }

    /// Chỉ lắng nghe clipboard khi trang Clipboard đang bật (D142): Windows tự
    /// thông báo khi có người sao chép, không cần luồng hay thăm dò định kỳ.
    pub(super) fn sync_clip_listener(&mut self) {
        let want = needs(&self.st.settings).clipboard;
        if want != self.clip_listening && services::clipboard::listen(self.helper, want) {
            self.clip_listening = want;
            pinfo!("clipboard: listener {}", if want { "on" } else { "off" });
        }
    }

    /// Loại bỏ các ảnh không còn nằm trong lịch sử bộ nhớ tạm (bị xóa hoặc đẩy ra).
    fn sync_clip_images(&mut self) {
        let alive: std::collections::HashSet<u64> = self.st.clips.items.iter().filter(|c| c.is_image()).map(|c| c.id).collect();
        self.st.clip_images.retain(|id, _| alive.contains(id));
    }

    fn has_pending_drag(&self) -> bool {
        self.pending_deferred
            .iter()
            .any(|d| matches!(d, Deferred::DragOut(_) | Deferred::DragOutText(_) | Deferred::DragOutImage { .. }))
    }

    /// Có nội dung vừa được sao chép: thêm vào lịch sử (văn bản hoặc ảnh), trừ
    /// dữ liệu riêng tư (D142). Log không ghi nội dung văn bản.
    pub(super) fn on_clipboard_update(&mut self) {
        if !self.clip_listening {
            return;
        }
        match services::clipboard::read_for_history(self.helper) {
            services::clipboard::HistoryRead::Text(t) => {
                if self.st.clips.add(&t, clock::wall() as i64).is_some() {
                    self.sync_clip_images();
                    pdebug!("clipboard: added");
                    if self.expanded && self.st.page == PageKind::Clipboard {
                        self.request_frame();
                    }
                }
            }
            services::clipboard::HistoryRead::Image(rgba) => {
                let (w, h) = rgba.dimensions();
                let hash = services::clipboard::hash_rgba(&rgba);
                let Some(png) = services::clipboard::encode_clip_png(&rgba) else {
                    return;
                };
                let thumb = services::clipboard::make_clip_thumbnail(&rgba);
                if let Some(id) = self.st.clips.add_image(w, h, hash, clock::wall() as i64) {
                    self.st.clip_images.insert(id, state::ClipImageData { png, thumb });
                    self.sync_clip_images();
                    pdebug!("clipboard: image added ({w}x{h})");
                    if self.expanded && self.st.page == PageKind::Clipboard {
                        self.request_frame();
                    }
                }
            }
            services::clipboard::HistoryRead::Private => pdebug!("clipboard: skipped (private)"),
            services::clipboard::HistoryRead::Nothing => {}
        }
    }

    pub(super) fn note_cmd(&mut self, c: crate::commands::NoteCmd) {
        use crate::commands::NoteCmd;
        match c {
            NoteCmd::Add(text) => {
                if self.st.store.notes.add(text, self.st.wall as i64).is_some() {
                    self.store_changed();
                }
            }
            NoteCmd::TogglePin(id) => {
                if self.st.store.notes.toggle_pin(id) {
                    self.store_changed();
                }
            }
            NoteCmd::Remove(id) => {
                if self.st.store.notes.remove(id) {
                    self.store_changed();
                }
            }
            NoteCmd::OpenUrl(url) => {
                shell::open_url(&url);
            }
            NoteCmd::Copy(text) => {
                services::clipboard::set_text(self.hwnd, &text);
                pinfo!("notes: copied");
            }
            NoteCmd::DragOut(text) => {
                if !text.is_empty() && !self.has_pending_drag() {
                    self.pending_deferred.push(Deferred::DragOutText(text));
                }
            }
        }
        self.request_frame();
    }

    pub(super) fn clip_cmd(&mut self, c: ClipCmd) {
        match c {
            ClipCmd::Copy(id) => {
                let is_img = self.st.clips.get(id).is_some_and(|c| c.is_image());
                if is_img {
                    if let Some(rgba) = self
                        .st
                        .clip_images
                        .get(&id)
                        .and_then(|d| services::clipboard::decode_clip_png(&d.png))
                    {
                        if services::clipboard::set_image(self.hwnd, &rgba) {
                            pinfo!("clipboard: image copied again");
                        }
                    }
                } else if let Some(text) = self.st.clips.get(id).map(|c| c.text.clone()) {
                    // Quay lại qua WM_CLIPBOARDUPDATE và đưa lên đầu mà không bị trùng.
                    services::clipboard::set_text(self.hwnd, &text);
                    pinfo!("clipboard: copied again");
                }
            }
            ClipCmd::Pin(id, on) => {
                if !self.st.clips.set_pinned(id, on) {
                    pinfo!("clipboard: pin refused (full)");
                }
            }
            ClipCmd::Remove(id) => {
                self.st.clips.remove(id);
                self.sync_clip_images();
            }
            ClipCmd::Clear => {
                self.st.clips.clear_unpinned();
                self.sync_clip_images();
                pinfo!("clipboard: cleared");
            }
            ClipCmd::DragOut(id) => {
                if self.has_pending_drag() {
                    return;
                }
                let Some(clip) = self.st.clips.get(id) else {
                    return;
                };
                if clip.is_image() {
                    if let Some(img) = self.st.clip_images.get(&id) {
                        let dir = paths::clip_drag_dir();
                        if std::fs::create_dir_all(&dir).is_ok() {
                            let path = dir.join(format!("clip_{}_{id}.png", self.st.wall));
                            if std::fs::write(&path, &img.png).is_ok() {
                                self.pending_deferred.push(Deferred::DragOutImage {
                                    path: path.to_string_lossy().to_string(),
                                    png: img.png.clone(),
                                });
                            }
                        }
                    }
                } else if !clip.text.is_empty() {
                    self.pending_deferred.push(Deferred::DragOutText(clip.text.clone()));
                }
            }
        }
        self.request_frame();
    }

    /// Khi bật "Lưu lịch sử", ghi dữ liệu vào `clipboard.json` cùng các ảnh PNG
    /// trong `clipboard_images/` (lúc thoát, khi bật tùy chọn và khi đăng xuất).
    pub(super) fn save_clips(&mut self) {
        if !self.st.settings.keep_clipboard {
            return;
        }
        match serde_json::to_vec(&self.st.clips) {
            Ok(bytes) => self.saver.save(paths::clipboard_path(), bytes),
            Err(e) => pwarn!("clipboard: saving the history failed ({e})"),
        }
        let img_dir = paths::clip_images_dir();
        let img_ids: std::collections::HashSet<u64> = self.st.clips.items.iter().filter(|c| c.is_image()).map(|c| c.id).collect();
        if img_ids.is_empty() {
            let _ = std::fs::remove_dir_all(&img_dir);
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&img_dir) {
            pwarn!("clipboard: creating image dir failed ({e})");
            return;
        }
        for &id in &img_ids {
            let path = img_dir.join(format!("{id}.png"));
            if !path.exists() {
                if let Some(data) = self.st.clip_images.get(&id) {
                    if let Err(e) = std::fs::write(&path, &data.png) {
                        pwarn!("clipboard: saving image #{id} failed ({e})");
                    }
                }
            }
        }
        if let Ok(entries) = std::fs::read_dir(&img_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let keep = path
                    .extension()
                    .is_some_and(|ext| ext == "png")
                    .then(|| path.file_stem()?.to_str()?.parse::<u64>().ok())
                    .flatten()
                    .is_some_and(|id| img_ids.contains(&id));
                if !keep {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }

    /// Mở cửa sổ cài đặt hoặc đưa ra phía trước nếu đã mở sẵn (D106).
    pub(super) fn open_settings(&mut self) {
        if let Some(w) = &self.settings_win {
            w.bring_to_front();
            return;
        }
        match crate::settings_window::SettingsWindow::open(&self.monitor, self.simulate) {
            Ok(w) => {
                pinfo!("settings: open");
                self.settings_win = Some(w);
                self.check_update_on_settings_open();
            }
            Err(e) => pwarn!("settings: window not created ({e})"),
        }
    }

    /// Mở cửa sổ Music Hub độc lập (hiển thị lại tức thì nếu đã giữ ấm sẵn).
    pub(super) fn open_musichub(&mut self) {
        if let Some(w) = &mut self.musichub_win {
            // Đánh thức WebView2 trước khi đẩy trạng thái mới nhất để không bị bỏ qua lúc đang ẩn/ngủ đông.
            w.bring_to_front();
            if let Some(svc) = &self.musichub {
                if self.st.volume.known {
                    svc.on_system_volume(self.st.volume.level, self.st.volume.muted);
                }
                svc.set_lyrics_offset(crate::pages::lyrics::effective_sync_lag(self.st.settings.lyrics_sync_offset));
                if !self.hub_owns_media {
                    svc.on_external_media(self.ext_media.clone());
                    if let Some(lyrics) = &self.st.lyrics.lyrics {
                        svc.on_lyrics(
                            self.st.lyrics.track_key.clone(),
                            crate::events::LyricsResult::Found {
                                lyrics: lyrics.clone(),
                                source: self.st.lyrics.source.clone(),
                                alternatives: self.st.lyrics.alternatives.clone(),
                            },
                        );
                    }
                }
                svc.set_window_open(true);
            }
            return;
        }
        let default_dark = crate::settings_window::windows_dark(self.simulate);
        if self.musichub.is_none() {
            match services::musichub::MusicHubService::start(self.sink.clone(), default_dark) {
                Ok(svc) => {
                    self.musichub_dark = default_dark;
                    if self.st.volume.known {
                        svc.on_system_volume(self.st.volume.level, self.st.volume.muted);
                    }
                    svc.set_lyrics_offset(crate::pages::lyrics::effective_sync_lag(self.st.settings.lyrics_sync_offset));
                    self.musichub = Some(svc);
                }
                Err(e) => {
                    pwarn!("musichub: service failed to start ({e})");
                    return;
                }
            }
        }
        let Some(svc) = &self.musichub else { return };
        if self.st.volume.known {
            svc.on_system_volume(self.st.volume.level, self.st.volume.muted);
        }
        svc.set_lyrics_offset(crate::pages::lyrics::effective_sync_lag(self.st.settings.lyrics_sync_offset));
        if !self.hub_owns_media {
            svc.on_external_media(self.ext_media.clone());
        }
        if let Some(lyrics) = &self.st.lyrics.lyrics {
            svc.on_lyrics(
                self.st.lyrics.track_key.clone(),
                crate::events::LyricsResult::Found {
                    lyrics: lyrics.clone(),
                    source: self.st.lyrics.source.clone(),
                    alternatives: self.st.lyrics.alternatives.clone(),
                },
            );
        }
        let app_url = svc.app_url().to_string();
        match crate::musichub_window::MusicHubWindow::open(&self.monitor, &app_url, self.musichub_dark) {
            Ok(w) => {
                pinfo!("musichub: window opened");
                svc.set_window_open(true);
                self.musichub_win = Some(w);
            }
            Err(e) => pwarn!("musichub: window not created ({e})"),
        }
    }

    pub(crate) fn attach_musichub_webview(
        &mut self,
        hwnd: HWND,
        ctrl: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
        wv: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    ) {
        if let Some(win) = self.musichub_win.as_mut().filter(|w| w.hwnd == hwnd) {
            win.attach_webview(ctrl, wv);
        } else {
            unsafe {
                let _ = ctrl.Close();
            }
        }
    }

    pub(crate) fn mark_musichub_nav_ready(&mut self, hwnd: HWND) {
        if let Some(win) = self.musichub_win.as_mut().filter(|w| w.hwnd == hwnd) {
            win.on_navigation_completed();
        }
    }

    pub(crate) fn forward_musichub_ui_cmd(&mut self, json_str: &str) {
        if let Some(svc) = &self.musichub {
            svc.send_ui_json(json_str);
        }
    }

    pub(super) fn handle_musichub(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let (res, status) = {
            let win = self.musichub_win.as_mut().filter(|w| w.hwnd == hwnd)?;
            win.handle_wndproc(msg, wp, lp)
        };
        match status {
            crate::musichub_window::HubWinStatus::Active => {}
            crate::musichub_window::HubWinStatus::Restored => {
                pinfo!("musichub: window restored from taskbar");
                if let Some(svc) = &self.musichub {
                    if self.st.volume.known {
                        svc.on_system_volume(self.st.volume.level, self.st.volume.muted);
                    }
                    svc.set_lyrics_offset(crate::pages::lyrics::effective_sync_lag(self.st.settings.lyrics_sync_offset));
                    if !self.hub_owns_media {
                        svc.on_external_media(self.ext_media.clone());
                    }
                    svc.set_window_open(true);
                }
            }
            crate::musichub_window::HubWinStatus::Hidden => {
                pinfo!("musichub: window hidden (kept warm)");
                if let Some(svc) = &self.musichub {
                    svc.set_window_open(false);
                }
            }
            crate::musichub_window::HubWinStatus::Destroyed => {
                pinfo!("musichub: window destroyed");
                self.musichub_win = None;
                if let Some(svc) = &self.musichub {
                    svc.set_window_open(false);
                }
            }
        }
        res
    }

    pub(crate) fn open_yt_login(&mut self) {
        if let Some(w) = &self.yt_login_win {
            w.bring_to_front();
            return;
        }
        match crate::musichub_window::yt_auth::YtLoginWindow::open(&self.monitor, self.musichub_dark) {
            Ok(w) => {
                pinfo!("yt_login: window opened");
                self.yt_login_win = Some(w);
            }
            Err(e) => pwarn!("yt_login: window not created ({e})"),
        }
    }

    pub(crate) fn attach_yt_login_webview(
        &mut self,
        hwnd: HWND,
        ctrl: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
        wv: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    ) {
        if let Some(win) = self.yt_login_win.as_mut().filter(|w| w.hwnd == hwnd) {
            win.attach_webview(ctrl, wv);
        } else {
            unsafe {
                let _ = ctrl.Close();
            }
        }
    }

    pub(crate) fn complete_yt_login(&mut self, hwnd: HWND, session: crate::musichub_window::yt_auth::YtAuthSession) {
        if let Some(svc) = &self.musichub {
            svc.set_yt_auth(Some(session));
        }
        // Không đóng/hủy `ICoreWebView2Controller` đồng bộ ngay bên trong callback COM của WebView2
        // (gây crash re-entrant); ẩn ngay lập tức rồi gửi `WM_CLOSE` bất đồng bộ qua hàng đợi Win32.
        if self.yt_login_win.as_ref().is_some_and(|w| w.hwnd == hwnd) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        if let Some(win) = &mut self.musichub_win {
            win.bring_to_front();
        }
    }

    pub(crate) fn logout_yt(&mut self) {
        self.yt_login_win = None;
        crate::musichub_window::yt_auth::clear_session();
        if let Some(svc) = &self.musichub {
            svc.set_yt_auth(None);
        }
    }

    pub(super) fn handle_yt_login(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let (res, closed) = {
            let win = self.yt_login_win.as_mut().filter(|w| w.hwnd == hwnd)?;
            win.handle_wndproc(msg, wp, lp)
        };
        if closed {
            self.yt_login_win = None;
        }
        res
    }

    pub(crate) fn open_sp_login(&mut self) {
        if let Some(w) = &self.sp_login_win {
            w.bring_to_front();
            return;
        }
        match crate::musichub_window::sp_auth::SpLoginWindow::open(&self.monitor, self.musichub_dark) {
            Ok(w) => {
                pinfo!("sp_login: window opened");
                self.sp_login_win = Some(w);
            }
            Err(e) => pwarn!("sp_login: window not created ({e})"),
        }
    }

    pub(crate) fn attach_sp_login_webview(
        &mut self,
        hwnd: HWND,
        ctrl: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
        wv: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    ) {
        if let Some(win) = self.sp_login_win.as_mut().filter(|w| w.hwnd == hwnd) {
            win.attach_webview(ctrl, wv);
        } else {
            unsafe {
                let _ = ctrl.Close();
            }
        }
    }

    pub(crate) fn complete_sp_login(&mut self, hwnd: HWND, session: crate::musichub_window::sp_auth::SpAuthSession) {
        if let Some(svc) = &self.musichub {
            svc.set_sp_auth(Some(session));
        }
        // Ẩn ngay và đóng bất đồng bộ qua `PostMessageW(WM_CLOSE)` để tránh crash re-entrant COM.
        if self.sp_login_win.as_ref().is_some_and(|w| w.hwnd == hwnd) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        if let Some(win) = &mut self.musichub_win {
            win.bring_to_front();
        }
    }

    pub(crate) fn logout_sp(&mut self) {
        self.sp_login_win = None;
        crate::musichub_window::sp_auth::clear_session();
        if let Some(svc) = &self.musichub {
            svc.set_sp_auth(None);
        }
    }

    pub(super) fn handle_sp_login(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let (res, closed) = {
            let win = self.sp_login_win.as_mut().filter(|w| w.hwnd == hwnd)?;
            win.handle_wndproc(msg, wp, lp)
        };
        if closed {
            self.sp_login_win = None;
        }
        res
    }

    /// Xử lý thông điệp của cửa sổ cài đặt. Vẽ lại với cài đặt hiện tại và áp
    /// dụng thay đổi; khi đóng cửa sổ thì giải phóng hoàn toàn.
    pub(super) fn begin_capture(&mut self, hide_notch: bool) {
        if self.capture_win.is_some() {
            return;
        }
        if hide_notch && self.shown && !self.fullscreen {
            if self.capture_restore_notch {
                return;
            }
            self.capture_restore_notch = true;
            self.clock.set_active(false);
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.gfx.set_shown(false);
            self.shown = false;
            unsafe {
                SetTimer(self.hwnd, TIMER_CAPTURE_DELAY, CAPTURE_DELAY_MS, None);
            }
        } else {
            self.capture_restore_notch = false;
            self.finish_begin_capture();
        }
    }

    fn need_record_notch_overlay(&self) -> bool {
        let Some(region) = self.recording_region else {
            return false;
        };
        if !self.st.settings.capture.record_show_notch || !self.shown || self.fullscreen {
            return false;
        }
        if self.gfx.renderer() == Renderer::Software && !window::is_excluded_from_capture() {
            return false;
        }
        let sx1 = self.surface.x;
        let sy1 = self.surface.y;
        let sx2 = sx1 + self.surface.w;
        let sy2 = sy1 + self.surface.h;
        let rx1 = region.x;
        let ry1 = region.y;
        let rx2 = rx1 + region.w as i32;
        let ry2 = ry1 + region.h as i32;
        sx1 < rx2 && sx2 > rx1 && sy1 < ry2 && sy2 > ry1
    }

    pub(super) fn finish_begin_capture(&mut self) {
        if self.capture_win.is_some() {
            return;
        }
        if self.capture_restore_notch {
            unsafe {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
        }
        let mut screen = match services::screenshot::capture_active_monitor() {
            Ok(s) => s,
            Err(e) => {
                pwarn!("capture: failed ({e})");
                self.restore_notch_after_capture();
                return;
            }
        };
        if !self.capture_restore_notch
            && self.shown
            && !self.fullscreen
            && (self.gfx.renderer() != Renderer::Software || window::is_excluded_from_capture())
        {
            self.gfx.request_snapshot();
            self.frame(None);
            if let Some((nw, nh, px)) = self.gfx.take_snapshot() {
                services::screenshot::composite_premul_bgra(&mut screen, &px, nw, nh, self.surface.x, self.surface.y);
            }
        }
        let show_shelf = self.st.settings.pages.shelf;
        let ocr_lang = self.st.settings.capture.ocr_lang.clone();
        match crate::capture_window::CaptureWindow::open(screen, ocr_lang, show_shelf, self.st.ocr_download.clone()) {
            Ok(win) => {
                self.capture_win = Some(win);
            }
            Err(e) => {
                pwarn!("capture: window open failed ({e})");
                self.restore_notch_after_capture();
            }
        }
    }

    fn restore_notch_after_capture(&mut self) {
        if self.capture_restore_notch {
            self.capture_restore_notch = false;
            if !self.fullscreen {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
                self.gfx.set_shown(true);
                self.shown = true;
                self.raise();
                self.request_frame();
            }
        }
    }

    fn close_capture_window(&mut self) {
        self.capture_win = None;
        self.restore_notch_after_capture();
    }

    fn save_capture_to_dir(&mut self, rgba: &image::RgbaImage) -> Option<std::path::PathBuf> {
        let dir = crate::paths::data_dir().join("captures");
        if std::fs::create_dir_all(&dir).is_err() {
            return None;
        }
        let path = dir.join(services::screenshot::default_filename());
        let bytes = services::screenshot::encode_png(rgba).ok()?;
        std::fs::write(&path, bytes).ok()?;
        Some(path)
    }

    pub(super) fn handle_capture(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let res = self.capture_win.as_mut()?.handle(msg, wp, lp);
        let action = self.capture_win.as_mut().and_then(|w| w.take_action());
        if let Some(action) = action {
            use crate::capture_window::CaptureAction;
            match action {
                CaptureAction::Copy(rgba) => {
                    let _ = services::clipboard::set_image(self.hwnd, &rgba);
                    self.close_capture_window();
                }
                CaptureAction::Save(rgba) => {
                    let owner = self.capture_win.as_ref().map(|w| w.hwnd).unwrap_or(self.hwnd);
                    self.close_capture_window();
                    let _ = owner;
                    let def_name = services::screenshot::default_filename();
                    if let Some(path) = services::screenshot::save_png_dialog(self.hwnd, &def_name) {
                        match services::screenshot::encode_png(&rgba).and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
                            Ok(()) => {
                                pinfo!("capture: saved {}", path.display());
                                if self.st.settings.capture.add_to_shelf && self.st.settings.pages.shelf {
                                    self.st.store.shelf.add(&[path.to_string_lossy().to_string()], clock::local_now());
                                    self.refresh_shelf();
                                    self.st.save();
                                }
                            }
                            Err(e) => pwarn!("capture: save failed ({e})"),
                        }
                    }
                }
                CaptureAction::AddToShelf(rgba) => {
                    if let Some(path) = self.save_capture_to_dir(&rgba) {
                        self.st.store.shelf.add(&[path.to_string_lossy().to_string()], clock::local_now());
                        self.refresh_shelf();
                        self.st.save();
                    }
                    self.close_capture_window();
                }
                CaptureAction::StartRecord(crop) => {
                    let region = services::recorder::RecordRegion {
                        x: self.capture_win.as_ref().map_or(0, |w| w.screen.origin_x) + crop.x.round() as i32,
                        y: self.capture_win.as_ref().map_or(0, |w| w.screen.origin_y) + crop.y.round() as i32,
                        w: crop.w.round().max(4.0) as u32,
                        h: crop.h.round().max(4.0) as u32,
                    };
                    self.close_capture_window();
                    self.start_record_region(region);
                }
                CaptureAction::RunOcr { request_id, rgba, choice } => {
                    services::ocr::run_ocr_async(request_id, rgba, choice, self.sink.clone());
                }
                CaptureAction::DownloadOcrPack(pack) => {
                    services::ocr::download_pack_async(pack, self.sink.clone());
                }
                CaptureAction::CopyText(text) => {
                    services::clipboard::set_text(self.hwnd, &text);
                }
                CaptureAction::CopyTextAndClose(text) => {
                    services::clipboard::set_text(self.hwnd, &text);
                    self.close_capture_window();
                }
                CaptureAction::Close => {
                    self.close_capture_window();
                }
            }
        }
        res
    }

    pub(super) fn handle_settings(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let win = self.settings_win.as_mut()?;
        if msg == WM_PAINT {
            let settings = shown_settings(&self.st.settings, self.st.autostart);
            win.set_devices(self.st.devices.all());
            win.set_update_status(self.st.update.clone());
            win.set_release_notes(self.st.release_notes.clone());
            win.set_ocr_download(self.st.ocr_download.clone());
            win.set_capture_helper_state(self.st.capture_helper_state);
            let new = win.paint(&settings, clock::mono());
            // Thanh trượt kính đang được kéo: notch hiển thị thử mà chưa lưu; khi
            // thả ra, `apply_settings` sẽ áp dụng chính thức (D133).
            let preview = win.take_preview().and_then(|s| s.glass_prefs(s.style).copied());
            let action = win.take_action();
            if let Some(new) = new {
                self.apply_settings(new);
            }
            if let Some(action) = action {
                use crate::settings_window::SettingsAction;
                use notchneik_core::updater::UpdateStatus;
                match action {
                    SettingsAction::CheckUpdate => {
                        if !matches!(
                            self.st.update,
                            UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::ReadyToInstall { .. }
                        ) {
                            self.st.update = UpdateStatus::Checking;
                            services::updater::check_for_updates(self.sink.clone(), false);
                            if matches!(
                                self.st.release_notes,
                                notchneik_core::updater::ReleaseNotesState::Idle | notchneik_core::updater::ReleaseNotesState::Error(_)
                            ) {
                                self.st.release_notes = notchneik_core::updater::ReleaseNotesState::Loading;
                                services::updater::fetch_release_notes(self.sink.clone());
                            }
                            self.refresh_settings_window();
                        }
                    }
                    SettingsAction::FetchReleaseNotes => {
                        if !matches!(self.st.release_notes, notchneik_core::updater::ReleaseNotesState::Loading) {
                            self.st.release_notes = notchneik_core::updater::ReleaseNotesState::Loading;
                            services::updater::fetch_release_notes(self.sink.clone());
                            self.refresh_settings_window();
                        }
                    }
                    SettingsAction::InstallUpdate(info) => {
                        if !matches!(
                            self.st.update,
                            UpdateStatus::Downloading { .. } | UpdateStatus::ReadyToInstall { .. }
                        ) {
                            self.st.update = UpdateStatus::Downloading {
                                version: info.version.clone(),
                                downloaded: 0,
                                total: info.asset_size,
                            };
                            services::updater::download_and_install(self.sink.clone(), info);
                            self.refresh_settings_window();
                        }
                    }
                    SettingsAction::StartCaptureNow => {
                        self.begin_capture(true);
                    }
                    SettingsAction::SetHotkeyRecording(on) => {
                        services::hotkey::set_suspended(on);
                        if let Some(h) = &self.capture_helper {
                            h.set_suspended(on);
                        }
                    }
                    SettingsAction::SetCaptureAdminHelper(enable) => {
                        use services::capture_helper::CaptureHelperState;
                        self.st.settings.capture.admin_helper_asked = true;
                        if enable {
                            if self.st.capture_helper_state == CaptureHelperState::Connected {
                                self.st.settings.capture.admin_helper = true;
                                self.st.cmd(Command::SaveSettings);
                            } else {
                                self.start_capture_helper_host();
                                self.st.capture_helper_state = CaptureHelperState::Busy;
                                self.refresh_settings_window();
                                services::capture_helper::setup_async(true, self.sink.clone());
                            }
                        } else {
                            if let Some(h) = self.capture_helper.take() {
                                h.request_helper_quit();
                                h.stop();
                            }
                            self.st.settings.capture.admin_helper = false;
                            self.st.capture_helper_state = CaptureHelperState::Busy;
                            self.st.cmd(Command::SaveSettings);
                            self.refresh_settings_window();
                            services::capture_helper::setup_async(false, self.sink.clone());
                        }
                    }
                    SettingsAction::DownloadOcrPack(pack) => {
                        services::ocr::download_pack_async(pack, self.sink.clone());
                    }
                    SettingsAction::DeleteOcrPack(pack) => {
                        let _ = services::ocr::delete_pack(pack);
                        self.refresh_settings_window();
                    }
                    SettingsAction::PickRecordFolder => {
                        let cur = services::recorder::resolved_record_dir(&self.st.settings.capture.record_save_dir);
                        services::recorder::pick_record_folder_async(cur, self.sink.clone());
                    }
                    SettingsAction::PickLanDropFolder => {
                        let cur = services::landrop::resolved_save_dir(&self.st.settings.landrop_save_dir);
                        let sink = self.sink.clone();
                        services::recorder::pick_folder_async(cur, move |path| {
                            sink.send(AppEvent::LanDropFolderPicked(path));
                        });
                    }
                    SettingsAction::RefreshWeather => {
                        if let Some(s) = &self.services {
                            s.refresh_weather();
                        }
                    }
                    SettingsAction::RefreshDevices => {
                        self.st.devices_round_s = Some(clock::mono());
                        if let Some(s) = &self.services {
                            s.refresh_devices();
                        }
                    }
                }
            }
            if preview != self.glass_preview {
                self.glass_preview = preview;
                self.request_frame();
            }
            return Some(LRESULT(0));
        }
        let (res, close) = win.handle(msg, wp, lp);
        if close {
            services::hotkey::set_suspended(false);
            if let Some(h) = &self.capture_helper {
                h.set_suspended(false);
            }
            self.settings_win = None;
            pinfo!("settings: closed");
            if self.glass_preview.take().is_some() {
                self.request_frame();
            }
            return Some(LRESULT(0));
        }
        res
    }

    pub(super) fn reapply_language(&mut self) {
        let before = notchneik_core::i18n::lang();
        let now = crate::language::apply(self.st.settings.language_chosen, self.st.settings.language);
        if now != before {
            self.st.store_rev += 1;
            self.request_frame();
        }
    }
}
