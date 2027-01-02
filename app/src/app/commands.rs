//! Áp dụng cài đặt và thực thi các lệnh trang.

use super::*;

impl App {
    pub(super) fn apply_settings(&mut self, new: Settings) {
        let new = new.sanitized();
        // Thứ đang kéo đã trở thành thật (hoặc đã thả): tắt xem trước.
        self.glass_preview = None;
        let old = std::mem::replace(&mut self.st.settings, new.clone());
        if old == new {
            return;
        }
        for field in changed_fields(&old, &new) {
            pinfo!("settings: {field} changed");
        }
        // Ngôn ngữ khác: các văn bản đã tính sẵn (khung nhìn công việc) được
        // dựng lại; phần còn lại vẽ bằng ngôn ngữ mới ở khung hình tiếp theo (D147).
        if (old.language_chosen, old.language) != (new.language_chosen, new.language) {
            self.reapply_language();
        }
        if old.landrop_save_dir != new.landrop_save_dir {
            if let Some(server) = &self.landrop {
                server.update_save_dir(services::landrop::resolved_save_dir(&new.landrop_save_dir));
            }
        }
        if (old.capture.hotkey_capture != new.capture.hotkey_capture) || (old.capture.hotkey_with_notch != new.capture.hotkey_with_notch) {
            services::hotkey::reload(new.capture.hotkey_capture.clone(), new.capture.hotkey_with_notch.clone());
            if let Some(h) = &self.capture_helper {
                h.reload(new.capture.hotkey_capture.clone(), new.capture.hotkey_with_notch.clone());
            }
        }
        if old.capture.record_border != new.capture.record_border {
            if let Some(region) = self.recording_region {
                if new.capture.record_border {
                    let overlay = services::recorder::RecordBorderOverlay::open(region);
                    if let Some(ref b) = overlay {
                        b.set_paused(self.st.recording.paused);
                    }
                    self.record_border = overlay;
                } else {
                    self.record_border = None;
                }
            }
        }
        if old.capture.record_show_notch != new.capture.record_show_notch && self.recorder.is_some() {
            window::hide_in_recording(self.hwnd, !new.capture.record_show_notch);
            if !new.capture.record_show_notch {
                if let Some(rec) = &self.recorder {
                    rec.set_notch_overlay(None);
                }
            }
            self.request_frame();
        }
        let e = settings_effects(&old, &new, self.st.page);
        if old.devices.enabled && !new.devices.enabled {
            self.st.forget_devices();
        }
        // Thứ đang hiển thị nhưng vừa bị tắt thì ẩn đi ngay.
        if self.hud.as_ref().is_some_and(|h| !hud_allowed(h, &new)) {
            self.dismiss_hud();
        }
        if self.peek.as_ref().is_some_and(|k| !system_peek_allowed(k, &new)) {
            self.dismiss_peek();
        }
        if let Some(p) = e.page_moves_to {
            self.set_page(p);
        }
        if e.pomodoro_stop {
            self.st.pomodoro = notchneik_core::pomodoro::Pomodoro::new(new.pomodoro.clone());
        } else {
            self.st.pomodoro.cfg = new.pomodoro.clone();
        }
        if !new.pages.water || !new.water.reminders {
            self.water_queue.clear();
        }
        if e.task_alerts_off {
            self.task_alerts = TaskAlerts::default();
        }
        // Không có dịch vụ media thì không ai báo nhạc đã dừng: xóa phiên
        // phát hiện tại (nếu không trạng thái "đang phát" sẽ chặn chế độ nghỉ mãi mãi).
        if e.media_off {
            state::apply_media(&mut self.st, None);
        }
        self.hover.set_open_delay(new.hover.open_delay_s());
        if !self.rest_env {
            self.rest_after = new.mascot_after_s as f64;
        }
        if let Some(s) = self.services.as_mut() {
            let n = needs(&new);
            s.reconcile(&n, &self.sink);
            s.set_lyrics_options(n.lyrics, new.lyrics_sponsorblock, new.lyrics_netease);
            s.set_weather_city(&new.weather_city);
        }
        self.sync_clip_listener();
        if old.keep_clipboard != new.keep_clipboard {
            if new.keep_clipboard {
                self.save_clips();
            } else {
                match std::fs::remove_file(paths::clipboard_path()) {
                    Ok(()) => pinfo!("clipboard: saved history removed"),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => pwarn!("clipboard: removing the saved history failed ({e})"),
                }
                let _ = std::fs::remove_dir_all(paths::clip_images_dir());
            }
        }
        if old.lyrics_sync_offset != new.lyrics_sync_offset {
            if let Some(hub) = &self.musichub {
                hub.set_lyrics_offset(crate::pages::lyrics::effective_sync_lag(new.lyrics_sync_offset));
            }
        }
        let want_lyrics = new.pages.music || new.closed_lyrics;
        let had_lyrics = old.pages.music || old.closed_lyrics;
        if want_lyrics
            && (!had_lyrics
                || !old.lyrics_online
                || old.lyrics_sponsorblock != new.lyrics_sponsorblock
                || old.lyrics_netease != new.lyrics_netease)
        {
            self.request_lyrics();
        }
        if old.hide_fullscreen != new.hide_fullscreen {
            if new.hide_fullscreen {
                match services::fullscreen::FullscreenWatcher::start(self.helper, self.sink.clone()) {
                    Ok(w) => self.fullscreen_watch = Some(w),
                    Err(e) => pwarn!("fullscreen: service not started ({e})"),
                }
            } else {
                if let Some(w) = self.fullscreen_watch.take() {
                    w.stop();
                }
                if self.fullscreen {
                    self.set_fullscreen(false);
                }
            }
        }
        if old.hide_in_capture != new.hide_in_capture {
            window::hide_in_capture(self.hwnd, new.hide_in_capture);
        }
        if old.shape != new.shape {
            self.mask = None;
            self.prev_canvas_px = None;
        }
        if old.style != new.style || old.hide_in_capture != new.hide_in_capture {
            self.mask = None;
            self.prev_canvas_px = None;
            if !self.glass_wanted() || !self.glass.can_run() {
                // Thoát khỏi chế độ kính thì dừng ngay: không chụp màn hình nữa và
                // notch xuất hiện lại trong ảnh chụp màn hình. Khi bật lại (hoặc sau
                // một lỗi cũ) sẽ khởi tạo lại ở khung hình tiếp theo (D113).
                self.glass.stop(self.hwnd, &mut self.gfx);
            }
        }
        if e.monitor_changed {
            self.refresh_monitor();
        }
        if e.scale_changed {
            self.set_dpi(self.monitor.dpi);
        }
        let mascot_changed = old.mascot_kind != new.mascot_kind;
        if old.autostart != new.autostart {
            self.st.cmd(Command::SetAutostart(new.autostart));
        }
        if old.mascot_always && !new.mascot_always && !self.mascot_preview {
            self.leave_rest(RestExit::Setting);
        }
        if mascot_changed {
            self.start_mascot_preview();
        } else {
            self.check_rest();
        }
        self.st.cmd(Command::SaveSettings);
        if window::layered_reset_pending() && self.shown && !self.fullscreen {
            self.frame(None);
        } else {
            self.request_frame();
        }
        self.refresh_settings_window();
    }

    /// Cửa sổ cài đặt (nếu đang mở) vẽ lại theo giá trị hiện tại (ví dụ đổi
    /// từ khay hệ thống hoặc đọc được khóa Run).
    pub(super) fn refresh_settings_window(&self) {
        if let Some(w) = &self.settings_win {
            w.invalidate();
        }
    }

    /// Những điều kiện đang chặn việc chuyển sang chế độ nghỉ (D101).
    pub(super) fn rest_blockers(&self) -> RestBlockers {
        RestBlockers {
            mascot_on: self.st.settings.mascot,
            minimal: self.st.settings.minimal,
            busy: self.expanded
                || self.peek.is_some()
                || self.hud.is_some()
                || self.st.drop_zone.is_some()
                || self.st.pomodoro.is_running()
                || self.st.clocks.any_running(),
            music_playing: self.st.media.as_ref().is_some_and(|m| m.is_playing()),
            fullscreen: self.fullscreen,
        }
    }

    /// Đặt `TIMER_REST` cho thời gian còn lại tới 90 s không thao tác, hoặc hủy
    /// nếu chưa thể nghỉ. Chỉ dùng một bộ đếm: khi người dùng dùng máy tính,
    /// chỉ đánh thức tối đa mỗi 90 s một lần (D101).
    pub(super) fn schedule_rest(&mut self) {
        if self.st.mascot.is_some() {
            return;
        }
        if self.st.settings.mascot && self.st.settings.mascot_always {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_REST);
            }
            if !self.expanded && !self.fullscreen && !self.st.settings.minimal {
                self.enter_always_mascot();
            }
            return;
        }
        unsafe {
            if can_rest(&self.rest_blockers()) {
                let wait = rest_wait(idle_seconds(), self.rest_after);
                SetTimer(self.hwnd, TIMER_REST, ((wait * 1000.0).ceil() as u32).max(50), None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_REST);
            }
        }
    }

    /// Bật linh vật ở chế độ luôn hiển thị: ngủ sau 3 phút không hoạt động,
    /// và ẩn đi khi đang phát nhạc để nhường chỗ cho thanh nhạc mặc định.
    pub(super) fn enter_always_mascot(&mut self) {
        let playing = self.st.media.as_ref().is_some_and(|m| m.is_playing());
        if self.expanded || self.fullscreen || self.st.settings.minimal || playing {
            return;
        }
        raw_input_sink(self.helper, false);
        let now = clock::mono();
        let seed = (clock::wall() * 1000.0) as u64 as u32;
        let rem = (notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S - idle_seconds()).max(1.0);
        self.st.mascot = Some(Mascot::new(now, seed, rem));
        self.asleep_logged = false;
        self.arm_mascot();
        self.request_frame();
    }

    /// Vào chế độ nghỉ: hiện linh vật và bật Raw Input để phát hiện thao tác
    /// chuột hoặc phím đầu tiên (D101).
    pub(super) fn enter_rest(&mut self) {
        // Không có Raw Input thì không biết khi nào người dùng quay lại: không nghỉ.
        if !raw_input_sink(self.helper, true) {
            return;
        }
        let now = clock::mono();
        let seed = (clock::wall() * 1000.0) as u64 as u32;
        self.st.mascot = Some(Mascot::new(now, seed, self.sleep_after));
        self.asleep_logged = false;
        pinfo!("rest: on");
        self.arm_mascot();
        self.request_frame();
    }

    /// Hiển thị tạm thời linh vật vừa chọn trong Cài đặt trên notch đang đóng.
    pub(super) fn start_mascot_preview(&mut self) {
        if self.expanded || self.fullscreen || self.st.settings.minimal {
            return;
        }
        raw_input_sink(self.helper, false);
        self.mascot_preview = true;
        let now = clock::mono();
        let seed = (clock::wall() * 1000.0) as u64 as u32;
        self.st.mascot = Some(Mascot::new(now, seed, self.sleep_after));
        self.asleep_logged = false;
        self.arm_mascot();
        unsafe {
            SetTimer(self.hwnd, TIMER_MASCOT_PREVIEW, MASCOT_PREVIEW_MS, None);
        }
        self.request_frame();
    }

    /// Kết thúc xem trước linh vật và quay lại notch đóng bình thường.
    pub(super) fn stop_mascot_preview(&mut self) {
        if !self.mascot_preview {
            return;
        }
        self.mascot_preview = false;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_MASCOT_PREVIEW);
            let _ = KillTimer(self.hwnd, TIMER_MASCOT);
        }
        self.st.mascot = None;
        self.schedule_rest();
        self.request_frame();
    }

    /// Thoát chế độ nghỉ. Với `Input`, linh vật vẫy chào (xong mới biến mất);
    /// với các lý do khác, tắt ngay không chào (D101).
    pub(super) fn leave_rest(&mut self, why: RestExit) {
        if why != RestExit::Input && self.mascot_preview {
            self.mascot_preview = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_MASCOT_PREVIEW);
            }
        }
        let Some(m) = self.st.mascot.as_mut() else { return };
        let now = clock::mono();
        if why == RestExit::Input && !m.greeting_done(now) {
            if m.pose(now).smile < 0.5 {
                raw_input_sink(self.helper, false);
                m.greet(now);
                pinfo!("rest: off (input)");
            }
            self.arm_mascot();
        } else {
            if m.pose(now).smile < 0.5 {
                raw_input_sink(self.helper, false);
                pinfo!("rest: off ({})", why.label());
            }
            self.st.mascot = None;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_MASCOT);
            }
        }
        self.request_frame();
    }

    /// Thoát chế độ nghỉ nếu có điều kiện yêu cầu: nhạc, notch mở, toàn màn
    /// hình hoặc tùy chọn từ khay hệ thống (D101).
    pub(super) fn check_rest(&mut self) {
        if self.mascot_preview {
            if self.expanded || self.fullscreen || self.st.settings.minimal {
                self.stop_mascot_preview();
            }
            return;
        }
        let playing = self.st.media.as_ref().is_some_and(|m| m.is_playing());
        if self.st.settings.mascot && self.st.settings.mascot_always {
            if self.expanded || self.fullscreen || self.st.settings.minimal || playing {
                if self.st.mascot.is_some() {
                    let why = if self.fullscreen {
                        RestExit::Fullscreen
                    } else if self.expanded {
                        RestExit::Open
                    } else if playing {
                        RestExit::Music
                    } else {
                        RestExit::Setting
                    };
                    self.leave_rest(why);
                }
            } else if self.st.mascot.is_none() {
                self.enter_always_mascot();
            }
            return;
        }
        let setting_off = !self.st.settings.mascot || self.st.settings.minimal;
        match rest_exit_for(playing, self.expanded, self.fullscreen, setting_off) {
            Some(why) => self.leave_rest(why),
            None => self.schedule_rest(),
        }
    }

    /// Đặt `TIMER_MASCOT` tới lần chuyển trạng thái tiếp theo của linh vật; nếu đã ngủ yên thì thôi.
    pub(super) fn arm_mascot(&mut self) {
        let now = clock::mono();
        let Some(m) = self.st.mascot.as_ref() else { return };
        match m.next_change(now) {
            Some(t) => unsafe {
                SetTimer(self.hwnd, TIMER_MASCOT, (((t - now) * 1000.0).ceil() as u32).max(1), None);
            },
            None => {
                if self.st.settings.mascot_always && !self.mascot_preview {
                    raw_input_sink(self.helper, true);
                }
                if !self.asleep_logged {
                    self.asleep_logged = true;
                    pinfo!("rest: asleep");
                }
            }
        }
        self.request_frame();
    }

    /// Lần kiểm tra lại toàn màn hình tiếp theo, nếu vẫn còn lượt (D93).
    pub(super) fn arm_fullscreen_recheck(&self) {
        if let Some(ms) = fullscreen_recheck_ms(self.fullscreen_rechecks) {
            unsafe {
                SetTimer(self.hwnd, TIMER_FULLSCREEN_RECHECK, ms, None);
            }
        }
    }

    /// Đặt lại notch (và cửa sổ visual của nó) lên trên các cửa sổ "luôn ở trên"
    /// khác mà không kích hoạt tiêu điểm (spec 6.3, D94).
    pub(super) fn raise(&self) {
        // O20: chỉ gọi khi có cửa sổ che mất notch; gọi SetWindowPos khi không có
        // gì ở trên sẽ khiến DWM tổng hợp lại vô ích mỗi lần đổi cửa sổ nền trước.
        let Some(class) = services::fullscreen::window_above(self.hwnd) else {
            return;
        };
        pinfo!("topmost: raised (above: {class})");
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            if let Some(v) = self.gfx.visual_hwnd() {
                let _ = SetWindowPos(v, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
        }
    }

    /// Lời nhắc đến hạn lúc này phải chờ tới lượt (D75, D88).
    pub(super) fn alert_must_wait(&self) -> bool {
        arrive(self.blocked(), self.showing(), Incoming::Reminder) == Verdict::Wait
    }

    /// Thông báo hệ thống: hiện ngay (thay thế thông báo hệ thống khác) hoặc
    /// bị bỏ qua (D88, D91). Không phát âm thanh.
    /// Cảnh báo pin yếu của một thiết bị vừa thay đổi (spec thiết bị, 6.4):
    /// bỏ qua nếu thiết bị đang bị ẩn.
    pub(super) fn check_low_battery(&mut self, id: &notchneik_core::devices::DeviceId, now: f64) {
        let s = &self.st.settings.devices;
        if s.hidden.contains(&id.0) {
            return;
        }
        let Some(d) = self.st.devices.get(id) else {
            return;
        };
        let threshold = s.low_threshold;
        let calm = quiet(now, self.resumed_at, RESUME_QUIET_S);
        if self.st.low_battery.observe(&d, threshold, calm) {
            if let Some(b) = d.battery {
                self.offer_system(PeekKind::LowBattery {
                    name: d.name.clone(),
                    kind: d.kind,
                    percent: b.percent,
                });
            }
        }
    }

    pub(super) fn offer_system(&mut self, kind: PeekKind) {
        if !system_peek_allowed(&kind, &self.st.settings) {
            return;
        }
        if arrive(self.blocked(), self.showing(), Incoming::System) == Verdict::Show {
            pinfo!("peek: {}", system_log_name(&kind));
            self.dismiss_peek();
            self.show_peek(kind, false);
        }
    }

    /// Hiện một thông báo khi notch đóng, kèm thời hạn và phát chuông nếu `sound`.
    pub(super) fn show_peek(&mut self, kind: PeekKind, sound: bool) {
        let secs = peek_secs(&kind);
        self.peek = Some(kind);
        self.peek_held = false;
        self.peek_until = clock::mono() + secs;
        if sound {
            services::sound::chime();
        }
        unsafe {
            SetTimer(self.hwnd, TIMER_PEEK, (secs * 1000.0) as u32, None);
        }
        self.sync_leave_check_timer();
        self.request_frame();
    }

    /// Thông báo kết thúc mà không mở notch (hết hạn, Drink, Done, Snooze):
    /// việc hover chỉ bắt đầu lại ở lần di chuột tiếp theo (có thể con trỏ đã
    /// ra ngoài phần còn lại), và hiện thông báo tiếp theo (D75, D78).
    pub(super) fn end_peek(&mut self) {
        self.dismiss_peek();
        if self.hovering {
            self.pointer_left();
        }
        self.peek_end_at = self.cursor_dip();
        self.show_next_alert();
        self.schedule_rest();
    }

    /// Vùng nơi notch sẽ bắt chuột sau khi di chuyển xong: phần thân ở chế độ
    /// đích kèm hai vai (D78).
    pub(super) fn target_hover_rect(&self) -> Rect {
        let mode = self.target_mode();
        let g = self.geom_for(&mode);
        let top = top_gap_for(&mode, &self.st);
        let s = if self.st.settings.shape == notchneik_core::settings::NotchShape::Floating {
            0.0
        } else {
            shoulder_for(g.r)
        };
        Rect::new(self.cx - g.w / 2.0, (top - 2.0).max(0.0), g.w, g.h + 4.0).inset(-s - 2.0, 0.0)
    }

    /// Yêu cầu gửi `WM_MOUSELEAVE` khi con trỏ rời khỏi cửa sổ.
    pub(super) fn track_leave(&self) {
        unsafe {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    /// Vị trí hiện tại của con trỏ, tính theo dp của cửa sổ.
    pub(super) fn cursor_dip(&self) -> Option<Point> {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() || !ScreenToClient(self.hwnd, &mut pt).as_bool() {
                return None;
            }
        }
        let s = self.gfx.scale();
        Some(Point::new(pt.x as f32 / s, pt.y as f32 / s))
    }

    /// Con trỏ có đang nằm trên phần thân của chế độ đích hay không, chứ không
    /// phải phần viền đang chuyển động dở (D78).
    pub(super) fn cursor_on_target(&self) -> bool {
        let mode = self.target_mode();
        let g = self.geom_for(&mode);
        let top = top_gap_for(&mode, &self.st);
        self.cursor_dip()
            .is_some_and(|p| Rect::new(self.cx - g.w / 2.0, top, g.w, g.h).contains(p))
    }

    pub(super) fn dismiss_peek(&mut self) {
        self.peek_held = false;
        if self.peek.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_PEEK);
            }
            self.sync_leave_check_timer();
            self.request_frame();
        }
    }

    /// Bắt đầu quay video MP4 một vùng cụ thể trên màn hình.
    pub(super) fn start_record_region(&mut self, region: services::recorder::RecordRegion) {
        if self.recorder.is_some() {
            return;
        }
        let path = services::recorder::record_path_for(&self.st.settings.capture.record_save_dir);
        let opts = services::recorder::RecordOptions {
            fps: self.st.settings.capture.record_fps,
            capture_cursor: self.st.settings.capture.record_cursor,
            record_system_audio: self.st.settings.capture.record_system_audio,
            record_mic_audio: self.st.settings.capture.record_mic_audio,
        };
        match services::recorder::RecorderHandle::start(region, path, opts, self.sink.clone()) {
            Ok(h) => {
                self.recorder = Some(h);
                self.recording_region = Some(region);
                if self.st.settings.capture.record_border {
                    self.record_border = services::recorder::RecordBorderOverlay::open(region);
                }
                window::hide_in_recording(self.hwnd, !self.st.settings.capture.record_show_notch);
                self.st.recording = state::RecordingState {
                    active: true,
                    paused: false,
                    elapsed_s: 0,
                };
                if self.expanded {
                    self.collapse();
                }
                if window::layered_reset_pending() && self.shown && !self.fullscreen {
                    self.frame(None);
                } else {
                    self.request_frame();
                }
            }
            Err(e) => pwarn!("recorder: failed to start ({e})"),
        }
    }

    /// Bắt đầu quay video MP4 toàn bộ màn hình hiện tại (từ menu khay hệ thống).
    pub(super) fn start_record_fullscreen(&mut self) {
        let r = self.monitor.rect;
        let w = (r.right - r.left).max(4) as u32;
        let h = (r.bottom - r.top).max(4) as u32;
        self.start_record_region(services::recorder::RecordRegion { x: r.left, y: r.top, w, h });
    }

    /// Đặt `TIMER_LYRICS` đánh thức đúng thời điểm đổi câu hát trên Notch đóng.
    pub(super) fn schedule_lyrics_deadline(&mut self) {
        let wait = if !self.expanded {
            activities::next_closed_lyric_wait_ms(&self.st)
        } else {
            None
        };
        unsafe {
            match wait {
                Some(ms) => {
                    SetTimer(self.hwnd, TIMER_LYRICS, ms, None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, TIMER_LYRICS);
                }
            }
        }
    }

    /// Đặt `TIMER_POMODORO` đúng lúc cần thiết, hoặc hủy nếu không có bộ đếm nào đang chạy.
    pub(super) fn schedule_pomodoro(&mut self) {
        use notchneik_core::stopclock::{earliest, Choice, Seen};
        let hidden = self.fullscreen || self.locked;
        let seen = if hidden {
            Seen::Nowhere
        } else if self.expanded && !self.overlay_open() && self.st.page == PageKind::Pomodoro {
            Seen::Page
        } else if !self.expanded && !self.st.settings.minimal && !self.st.closed_title.showing_lyric {
            Seen::Closed
        } else {
            Seen::Nowhere
        };
        let now = clock::wall();
        let pomo_vis = seen == Seen::Page && self.st.clocks.chosen == Choice::Focus || seen == Seen::Closed;
        let wake = earliest(self.st.pomodoro.next_wake(now, pomo_vis), self.st.clocks.next_wake(now, seen));
        // Được gọi ở mỗi khung hình: chỉ chạm vào bộ đếm khi thời điểm báo thức
        // tiếp theo thực sự thay đổi (O32).
        let due = wake.map(|w| now + w);
        if same_due(due, self.pomodoro_due) {
            return;
        }
        self.pomodoro_due = due;
        unsafe {
            match pomodoro_timer_ms(wake) {
                Some(ms) => {
                    SetTimer(self.hwnd, TIMER_POMODORO, ms, None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, TIMER_POMODORO);
                }
            }
        }
    }

    /// Đóng các pha Pomodoro hoặc Timer tự do đã hết giờ; báo chuông hoặc hoãn nếu đang toàn màn hình.
    pub(super) fn pomodoro_tick(&mut self) {
        let now = clock::wall();
        let timer_rang = if self.st.clocks.timer.tick(now) {
            pinfo!("timer: ended");
            match pomodoro_on_phase_end(self.fullscreen) {
                PomodoroAction::Alert => {
                    self.timer_alert();
                    true
                }
                PomodoroAction::Defer => {
                    self.timer_pending = true;
                    false
                }
            }
        } else {
            false
        };
        let Some(e) = self.st.pomodoro.tick(now) else {
            if timer_rang {
                self.request_frame();
            }
            return;
        };
        pinfo!(
            "pomodoro: {:?} ended, {:?} {}",
            e.ended,
            e.next,
            if e.auto_started { "started" } else { "waiting" }
        );
        match pomodoro_on_phase_end(self.fullscreen) {
            PomodoroAction::Alert if !timer_rang => self.pomodoro_alert(),
            PomodoroAction::Alert => {}
            PomodoroAction::Defer => self.pomodoro_pending = true,
        }
    }

    pub(super) fn timer_alert(&mut self) {
        self.st.clocks.chosen = notchneik_core::stopclock::Choice::Timer;
        if self.expanded {
            if self.st.settings.pomodoro.sound {
                services::sound::chime();
            }
        } else if self.st.settings.pomodoro.open_on_end {
            match self.peek {
                Some(PeekKind::Water) => self.water_queue.hidden_by_auto_open(),
                Some(PeekKind::Task(id)) => self.task_alerts.requeue_front(id),
                _ => {}
            }
            self.dismiss_peek();
            self.show_peek(PeekKind::TimerOver, self.st.settings.pomodoro.sound);
        } else if self.st.settings.pomodoro.sound {
            services::sound::chime();
        }
        self.request_frame();
    }

    /// Thông báo hết pha: phát âm thanh và nếu notch đang đóng thì mở trong 3 s
    /// tại trang Pomodoro (D47).
    pub(super) fn pomodoro_alert(&mut self) {
        if self.st.settings.pomodoro.sound {
            services::sound::chime();
        }
        // Khi đã mở, người dùng đang nhìn sẵn rồi: chỉ phát chuông.
        if !self.expanded && self.st.settings.pomodoro.open_on_end {
            // Thông báo đang hiện lúc đó sẽ hiện lại khi đóng, không phát chuông (D53, D75).
            match self.peek {
                Some(PeekKind::Water) => self.water_queue.hidden_by_auto_open(),
                Some(PeekKind::Task(id)) => self.task_alerts.requeue_front(id),
                _ => {}
            }
            self.set_page(PageKind::Pomodoro);
            self.expand();
            unsafe {
                SetTimer(self.hwnd, TIMER_AUTO_CLOSE, AUTO_OPEN_MS, None);
            }
        }
        self.request_frame();
    }

    pub(super) fn schedule_minute_timer(&mut self) {
        let t = clock::local_now();
        let ms = (60 - t.second as u32).max(1) * 1000 + 20;
        unsafe {
            SetTimer(self.hwnd, TIMER_MINUTE, ms, None);
        }
    }

    // ------------------------------------------------------------ lệnh

    pub(super) fn set_page(&mut self, p: PageKind) {
        if p != self.st.page {
            self.st.page = p;
            // Đi kèm lần lưu kế tiếp hoặc lúc thoát: chuyển trang không ghi lại
            // `data.json` ngay lập tức (O16). Không lưu tab tạm thời `Recorder`.
            if p != PageKind::Recorder {
                self.st.store.last_page = p.key().to_string();
            }
            // Cho tools/verify.py, vì không thể đọc từ data.json được nữa.
            pdebug!("page: {}", p.key());
            if self.text_focus {
                self.blur_text();
            }
        }
        if p == PageKind::Devices {
            self.maybe_refresh_devices();
        } else if p == PageKind::Pomodoro {
            self.st.clocks.open(self.st.pomodoro.is_running());
        }
    }

    pub(super) fn run_commands(&mut self) {
        let cmds = std::mem::take(&mut self.st.cmds);
        for c in cmds {
            match c {
                Command::SaveSettings => self.save_settings(),
                Command::Clip(c) => self.clip_cmd(c),
                Command::Note(c) => self.note_cmd(c),
                Command::SaveStore => self.store_changed(),
                Command::SetAutostart(on) => {
                    autostart::report(self.sink.clone(), Some(on));
                }
                Command::SetPage(p) => self.set_page(p),
                Command::Drink => self.drink(),
                Command::Undrink => self.undrink(),
                Command::RefreshDevices => {
                    if let Some(s) = &self.services {
                        s.refresh_devices();
                    }
                }
                Command::LinkBtDevice { address, on } => {
                    self.st.panels.mark_linking(address.clone(), on, clock::mono());
                    let sink = self.sink.clone();
                    services::panels::bt::link_soon(
                        address,
                        on,
                        Some(Box::new(move || {
                            std::thread::sleep(std::time::Duration::from_millis(800));
                            // Kích hoạt làm mới khung hình sau khi driver chuyển trạng thái.
                            let _ = sink;
                        })),
                    );
                    if let Some(s) = &self.services {
                        s.refresh_devices();
                    }
                    self.request_frame();
                }
                Command::RefreshWeather => {
                    if let Some(s) = &self.services {
                        s.refresh_weather();
                    }
                }
                Command::RecordTogglePause => {
                    if let Some(r) = &self.recorder {
                        let paused = r.toggle_pause();
                        self.st.recording.paused = paused;
                        if let Some(b) = &self.record_border {
                            b.set_paused(paused);
                        }
                        self.request_frame();
                    }
                }
                Command::RecordStop => {
                    if let Some(r) = &self.recorder {
                        r.stop();
                    }
                }
                Command::RecordCancel => {
                    if let Some(r) = &self.recorder {
                        r.cancel();
                    }
                }
                Command::RecognizeSong => {
                    if !matches!(self.st.recognize, state::RecognizeState::Listening { .. }) {
                        self.st.recognize = state::RecognizeState::Listening { started_at: clock::mono() };
                        services::recognize::start_once(self.st.settings.audd_api_key.clone(), self.sink.clone());
                    }
                }
                Command::DismissRecognizedSong => {
                    self.st.recognize = state::RecognizeState::Idle;
                }
                Command::CopyText(txt) => {
                    services::clipboard::set_text(self.hwnd, &txt);
                }
                Command::OpenUrl(url) => {
                    shell::open_url(&url);
                }
                Command::Todo(c) => self.todo_cmd(c),
                Command::Shelf(c) => self.shelf_cmd(c),
                Command::OpenPlanner(task) => self.open_planner(task),
                Command::OpenMusicHub => {
                    self.collapse();
                    self.open_musichub();
                }
                Command::OpenSettings => {
                    // Từ biểu tượng bánh răng: đóng notch và mở cửa sổ cài đặt.
                    self.collapse();
                    self.open_settings();
                }
                Command::ClosePlanner => self.close_planner(true),
                Command::OpenWeather => self.open_weather(),
                Command::CloseWeather => self.close_weather(true),
                Command::OpenPanel(kind) => self.open_panel(kind),
                Command::ClosePanel => self.close_panel(true),
                Command::Panel(act) => self.run_panel_action(act),
                Command::OpenSettingsUri(uri) => {
                    self.close_panel(false);
                    self.collapse();
                    crate::platform::shell::open_settings_uri(uri);
                }
                Command::SetWaterReminders(on) => {
                    if !on {
                        self.water_queue.clear();
                        if self.peek == Some(PeekKind::Water) {
                            self.dismiss_peek();
                        }
                    }
                    self.st.settings.water.reminders = on;
                    self.save_settings();
                    pinfo!("water: reminders {}", if on { "on" } else { "off" });
                }
                Command::Pomodoro(c) => {
                    let wall = clock::wall();
                    let p = &mut self.st.pomodoro;
                    match c {
                        PomodoroCmd::Toggle => p.toggle(wall),
                        PomodoroCmd::Reset => p.reset(),
                        PomodoroCmd::SetPhase(phase) => p.set_phase(phase),
                        PomodoroCmd::Adjust(min) => p.adjust(min as f64 * 60.0, wall),
                    }
                    self.check_rest();
                }
                Command::Clock(c) => {
                    let wall = clock::wall();
                    let clocks = &mut self.st.clocks;
                    match c {
                        ClockCmd::Choose(ch) => clocks.chosen = ch,
                        ClockCmd::ToggleTimer => clocks.timer.toggle(wall),
                        ClockCmd::ResetTimer => clocks.timer.reset(),
                        ClockCmd::Snooze(m) => clocks.timer.snooze(wall, m),
                        ClockCmd::SetMinutes(m) => clocks.timer.set_minutes(m),
                        ClockCmd::Turn(n) => clocks.timer.turn(n),
                        ClockCmd::ToggleWatch => clocks.watch.toggle(wall),
                        ClockCmd::ResetWatch => clocks.watch.reset(),
                    }
                    self.check_rest();
                }
                Command::DismissPeek => self.end_peek(),
                Command::Media(cmd) => {
                    // Phản hồi lạc quan: nút đổi trạng thái ngay; báo cáo từ trình phát
                    // sẽ xác nhận hoặc chỉnh lại sau.
                    let now = self.st.now;
                    match (cmd, self.st.media.as_mut()) {
                        (MediaCmd::PlayPause, Some(m)) => {
                            let pos = m.timeline.position_at(now);
                            m.timeline = Timeline {
                                position_s: pos,
                                sampled_at: now,
                                playing: !m.timeline.playing,
                                ..m.timeline
                            };
                        }
                        // Thanh trượt giữ nguyên vị trí vừa thả tới khi trình phát xác nhận.
                        (MediaCmd::Seek(s), Some(m)) => {
                            m.timeline = Timeline {
                                position_s: s.max(0.0),
                                sampled_at: now,
                                ..m.timeline
                            };
                        }
                        _ => {}
                    }
                    if self.hub_owns_media {
                        if let Some(h) = &self.musichub {
                            h.media_cmd(cmd);
                        }
                    } else if let Some(s) = &self.services {
                        s.media_cmd(cmd);
                    }
                }
                Command::ShowMediaWindow => {
                    if self.hub_owns_media {
                        self.collapse();
                        self.open_musichub();
                    } else if let Some(m) = &self.st.media {
                        let title = if m.untitled { "" } else { &m.title };
                        crate::shell::show_media_window(&m.app_id, title);
                    }
                }
                Command::SetVolume(level) => {
                    let level = level.clamp(0.0, 1.0);
                    self.st.volume.level = level;
                    if let Some(s) = &self.services {
                        s.set_volume(level);
                    }
                    if let Some(hub) = &self.musichub {
                        hub.on_system_volume(level, self.st.volume.muted);
                    }
                }
                Command::SetMute(muted) => {
                    // Hiển thị ngay lập tức; thông báo từ Windows sẽ xác nhận sau.
                    self.st.volume.muted = muted;
                    if let Some(s) = &self.services {
                        s.set_mute(muted);
                    }
                    if let Some(hub) = &self.musichub {
                        hub.on_system_volume(self.st.volume.level, muted);
                    }
                }
                Command::ToggleLyricsMode => {
                    self.st.settings.lyrics_mode = !self.st.settings.lyrics_mode;
                    self.save_settings();
                    self.refresh_settings_window();
                    if self.st.settings.lyrics_mode {
                        let ready = self.st.media.as_ref().is_some_and(|m| {
                            self.st.lyrics.track_key == m.track_key
                                && matches!(self.st.lyrics.status, LyricsStatus::Found | LyricsStatus::Loading)
                        });
                        if !ready {
                            self.request_lyrics();
                        }
                    }
                }
                Command::CycleLyricsSource => {
                    if let Some((new_source, new_lyrics)) = self.st.lyrics.cycle_source() {
                        let track_key = self.st.lyrics.track_key.clone();
                        let alts = self.st.lyrics.alternatives.clone();
                        self.schedule_lyrics_deadline();
                        if let Some(hub) = &self.musichub {
                            hub.on_lyrics(
                                track_key,
                                crate::events::LyricsResult::Found {
                                    lyrics: new_lyrics,
                                    source: new_source,
                                    alternatives: alts,
                                },
                            );
                        }
                    }
                }
                Command::TogglePin => {
                    self.st.pinned = !self.st.pinned;
                    pinfo!("notch: {}", if self.st.pinned { "pinned" } else { "unpinned" });
                    self.sync_leave_check_timer();
                    if !self.st.pinned {
                        if !self.cursor_over_notch() {
                            if self.hovering {
                                self.pointer_left();
                            } else {
                                self.let_go();
                            }
                        } else if self.hovering {
                            self.track_leave();
                            self.sync_leave_check_timer();
                        }
                    }
                    self.request_frame();
                }
                Command::Quit => self.quit(0),
            }
        }
    }

    pub(super) fn run_panel_action(&mut self, act: notchneik_core::panels::PanelAction) {
        use notchneik_core::panels::{PanelAction, RadioState};
        match &act {
            PanelAction::SetOutput(id) => {
                if let Some(s) = self.st.panels.sound.as_mut() {
                    for o in &mut s.outputs {
                        o.current = o.id == *id;
                    }
                }
            }
            PanelAction::SetInput(id) => {
                if let Some(s) = self.st.panels.sound.as_mut() {
                    for i in &mut s.inputs {
                        i.current = i.id == *id;
                    }
                }
            }
            PanelAction::SetMicLevel(lv) => {
                if let Some(m) = self.st.panels.sound.as_mut().and_then(|s| s.mic.as_mut()) {
                    m.level = lv.clamp(0.0, 1.0);
                    if *lv > 0.0 {
                        m.muted = false;
                    }
                }
            }
            PanelAction::SetMicMute(on) => {
                if let Some(m) = self.st.panels.sound.as_mut().and_then(|s| s.mic.as_mut()) {
                    m.muted = *on;
                }
            }
            PanelAction::SetAppVolume(app, lv) => {
                if let Some(s) = self.st.panels.sound.as_mut() {
                    if let Some(a) = s.apps.iter_mut().find(|a| a.name == *app) {
                        a.level = lv.clamp(0.0, 1.0);
                        if *lv > 0.0 {
                            a.muted = false;
                        }
                    }
                }
            }
            PanelAction::SetAppMute(app, on) => {
                if let Some(s) = self.st.panels.sound.as_mut() {
                    if let Some(a) = s.apps.iter_mut().find(|a| a.name == *app) {
                        a.muted = *on;
                    }
                }
            }
            PanelAction::SetWifi(on) => {
                if let Some(n) = self.st.panels.network.as_mut() {
                    n.wifi = Some(if *on { RadioState::On } else { RadioState::Off });
                }
            }
            PanelAction::SetBluetooth(on) => {
                if let Some(n) = self.st.panels.network.as_mut() {
                    n.bluetooth = Some(if *on { RadioState::On } else { RadioState::Off });
                }
            }
            PanelAction::SetAirplane(on) => {
                if let Some(n) = self.st.panels.network.as_mut() {
                    if n.wifi.is_some_and(|r| r != RadioState::Locked) {
                        n.wifi = Some(if *on { RadioState::Off } else { RadioState::On });
                    }
                    if *on && n.bluetooth.is_some_and(|r| r != RadioState::Locked) {
                        n.bluetooth = Some(RadioState::Off);
                    }
                }
            }
            PanelAction::SetDarkMode(on) => {
                if let Some(n) = self.st.panels.network.as_mut() {
                    n.dark_mode = *on;
                }
            }
            PanelAction::SetNightLight(on) => {
                if let Some(n) = self.st.panels.network.as_mut() {
                    if n.night_light.is_some() {
                        n.night_light = Some(*on);
                    }
                }
            }
            PanelAction::SetPowerMode(mode) => {
                if let Some(n) = self.st.panels.network.as_mut() {
                    n.power_mode = Some(*mode);
                }
            }
            PanelAction::ScanWifi => {
                if let Some(n) = self.st.panels.network.as_mut() {
                    n.searching = true;
                }
            }
            _ => {}
        }
        if let Some(svc) = self.panel_service.as_mut() {
            svc.ask(act);
        }
        self.request_frame();
    }

    #[allow(dead_code)] // dùng cho các kế hoạch sau
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
}
