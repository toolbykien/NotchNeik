//! Thủ tục cửa sổ, bộ đếm thời gian và điều tuyến sự kiện dịch vụ.

use super::*;

impl App {
    // ------------------------------------------------------------ thông điệp

    pub(super) fn handle_island(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        match msg {
            WM_APP_FRAME => {
                // Dọn `pending` sau khi vẽ khung hình, để một khung hình chậm không
                // khiến hàng đợi luôn bận (làm tắc WM_TIMER).
                let tick = self.clock.tick();
                self.frame(Some(tick));
                self.clock.frame_handled();
                // Tác vụ modal do lệnh trong khung hình yêu cầu (kéo ra từ Shelf).
                deferred.append(&mut self.pending_deferred);
                Some(LRESULT(0))
            }
            WM_APP_EVENT => {
                while let Ok(ev) = self.rx.try_recv() {
                    self.on_event(ev);
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.on_timer(wp.0);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if let Some((start, orig_x, orig_y)) = self.drag_island {
                    let mut cur = POINT::default();
                    if unsafe { GetCursorPos(&mut cur) }.is_ok() {
                        let s = self.gfx.scale().max(0.5);
                        let dx = ((cur.x - start.x) as f32 / s).round() as i32;
                        let dy = ((cur.y - start.y) as f32 / s).round() as i32;
                        self.st.settings.offset_x = (orig_x + dx).clamp(-2000, 2000);
                        if self.st.settings.shape == notchneik_core::settings::NotchShape::Floating {
                            self.st.settings.offset_y = (orig_y + dy).clamp(0, 1200);
                        }
                        self.layout_surface();
                        self.request_frame();
                    }
                    return Some(LRESULT(0));
                }
                let p = self.mouse_dip(lp);
                if self.over_stale_mask(p) {
                    // Con trỏ nằm trên phần mặt nạ cũ mà đường viền đã rời khỏi:
                    // không còn nằm trên notch nữa.
                    if self.hovering {
                        self.pointer_left();
                    }
                    return Some(LRESULT(0));
                }
                self.input.mouse = Some(p);
                if !self.hovering && !is_real_move(p, self.peek_end_at) {
                    // Thông điệp Windows gửi lại sau khi thông báo kết thúc mà
                    // con trỏ không hề di chuyển: không tính là đi vào (D78).
                    self.input.mouse = None;
                    return Some(LRESULT(0));
                }
                self.peek_end_at = None;
                if !self.hovering
                    && !counts_as_entering(
                        self.expanded,
                        self.peek.is_some(),
                        clock::mono() - self.left_at,
                        self.target_hover_rect().contains(p),
                    )
                {
                    // Nằm trên phần dư của thông báo đang thu nhỏ lại (D78).
                    self.input.mouse = None;
                    return Some(LRESULT(0));
                }
                if !self.hovering {
                    self.hovering = true;
                    self.cancel_tray_auto_close();
                    self.track_leave();
                    self.sync_leave_check_timer();
                    let now = clock::mono();
                    if !self.expanded && self.peek.is_some() {
                        // Khi đang trỏ vào thông báo: không tự mở trang và không
                        // hết hạn trong lúc người dùng đang đọc.
                        self.peek_held = false;
                        unsafe {
                            let _ = KillTimer(self.hwnd, TIMER_PEEK);
                        }
                    } else if !self.expanded && now - self.left_at < REOPEN_S {
                        // Quay lại notch ngay khi nó vẫn đang đóng lại.
                        self.expand();
                    } else {
                        self.hover.pointer_inside(now);
                        self.sync_hover_timer();
                    }
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.pointer_left();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if msg == WM_LBUTTONDOWN && unsafe { GetKeyState(VK_MENU.0 as i32) } < 0 {
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                        self.drag_island = Some((pt, self.st.settings.offset_x, self.st.settings.offset_y));
                        unsafe { SetCapture(self.hwnd) };
                    }
                    return Some(LRESULT(0));
                }
                let p = self.mouse_dip(lp);
                if !self.hovering && self.hovering_inside(p) {
                    self.hovering = true;
                    self.cancel_tray_auto_close();
                    self.track_leave();
                    self.sync_leave_check_timer();
                }
                self.dbl_press = msg == WM_LBUTTONDBLCLK;
                self.empty_press = false;
                self.input.mouse = Some(p);
                self.input.down = true;
                self.input.just_pressed = true;
                self.input.press_pos = Some(p);
                (self.input.ctrl, self.input.shift) = press_mods(wp.0);
                let hit = self.hit_at(p);
                self.input.pressed_id = hit.map(|h| h.id);
                if hit.is_some() {
                    self.cancel_empty_click();
                }
                unsafe { SetCapture(self.hwnd) };
                if !self.expanded && self.peek.is_some() && self.input.pressed_id.is_some() {
                    // Nút trên thông báo (Drink): giao diện xử lý lúc nhả chuột.
                } else if !self.expanded && !self.dbl_press {
                    if self.peek.is_none()
                        && self.st.mascot.is_some()
                        && self.st.settings.hover != notchneik_core::settings::HoverOpen::ClickOnly
                    {
                        if let Some(m) = self.st.mascot.as_mut() {
                            m.pet(clock::mono());
                        }
                        self.arm_mascot();
                    } else {
                        // Nhấp vào notch đang đóng sẽ mở ngay không chờ trễ; nhấp
                        // lên thông báo sẽ mở vào trang tương ứng (Nước, To-do).
                        // Nhấn lần hai của cú nhấp đúp thì không: nếu cần mở thì lần
                        // đầu đã mở rồi; nếu không thì lần đầu là bấm nút của thông
                        // báo như Drink (D78).
                        if let Some(page) = self.peek.as_ref().and_then(peek_page) {
                            self.set_page(page);
                            self.hover.pointer_inside(clock::mono());
                            self.expand();
                        } else {
                            self.hover.pointer_inside(clock::mono());
                            self.expand_default();
                        }
                    }
                } else if press_releases_focus(self.text_focus, hit.map(|h| h.cursor)) {
                    // Ngoài ô nhập: ô chữ mất con trỏ ngay, và bàn phím chỉ trả về
                    // cửa sổ kia khi nhả chuột kết thúc cú nhấp; nếu cú nhấp đó
                    // mở bảng kế hoạch thì giữ lại (D79). Nhấp sang ô chữ khác thì
                    // chuyển tiêu điểm sang đó mà không trả bàn phím.
                    self.input.focused = None;
                    self.input.edit = None;
                    self.blur_on_release = true;
                } else {
                    match empty_space_click(
                        self.expanded,
                        self.overlay_open(),
                        self.text_focus,
                        hit.is_some(),
                        self.st.pinned,
                        self.dbl_press,
                    ) {
                        EmptyClickAction::Pin => {
                            self.cancel_empty_click();
                            if !self.st.pinned {
                                self.st.pinned = true;
                                self.sync_leave_check_timer();
                                pinfo!("notch: pinned (double-click)");
                            }
                        }
                        EmptyClickAction::CloseAndUnpin => {
                            self.cancel_empty_click();
                            pinfo!("notch: unpinned and closed (double-click)");
                            self.collapse();
                        }
                        EmptyClickAction::ArmClose => {
                            self.empty_press = true;
                        }
                        EmptyClickAction::None => {}
                    }
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                if self.drag_island.take().is_some() {
                    self.release_mouse();
                    self.save_settings();
                    self.refresh_settings_window();
                    if !self.cursor_over_notch() {
                        if self.hovering {
                            self.pointer_left();
                        } else {
                            self.let_go();
                        }
                    } else if self.hovering {
                        self.track_leave();
                    }
                    return Some(LRESULT(0));
                }
                let p = self.mouse_dip(lp);
                self.input.mouse = Some(p);
                let hit = self.hit_at(p).map(|h| h.id);
                let empty_click = self.empty_press && hit.is_none() && !self.dbl_press;
                self.empty_press = false;
                if let (Some(pid), Some(h)) = (self.input.pressed_id, hit) {
                    if pid == h && press_clicks(self.dbl_press, h) {
                        self.input.clicked = Some((h, MouseButton::Left));
                    }
                }
                if self.input.down {
                    self.input.released = self.input.pressed_id.map(|id| (id, p));
                }
                self.dbl_press = false;
                self.release_mouse();
                if empty_click
                    && !self.blur_on_release
                    && empty_space_click(self.expanded, self.overlay_open(), self.text_focus, false, self.st.pinned, false)
                        == EmptyClickAction::ArmClose
                {
                    self.empty_click_due = Some(clock::mono() + EMPTY_CLICK_MS as f64 / 1000.0);
                    unsafe {
                        SetTimer(self.hwnd, TIMER_EMPTY_CLICK, EMPTY_CLICK_MS, None);
                    }
                }
                if !self.hovering_inside(p) {
                    self.input.mouse = None;
                    if self.hovering {
                        self.pointer_left();
                    } else if self.expanded {
                        self.let_go();
                    }
                } else {
                    if !self.hovering {
                        self.hovering = true;
                        self.sync_leave_check_timer();
                    }
                    // `ReleaseCapture()` có thể hủy `TME_LEAVE` trên Windows.
                    self.track_leave();
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED_ => {
                if self.drag_island.take().is_some() {
                    self.save_settings();
                }
                self.empty_press = false;
                if lp.0 != self.hwnd.0 as isize && (self.input.down || self.input.pressed_id.is_some()) {
                    self.input.down = false;
                    self.input.pressed_id = None;
                    if !self.cursor_over_notch() {
                        if self.hovering {
                            self.pointer_left();
                        } else if self.expanded {
                            self.let_go();
                        }
                    } else if self.hovering {
                        self.track_leave();
                    }
                    self.request_frame();
                }
                Some(LRESULT(0))
            }
            WM_SYSCOMMAND if (wp.0 & 0xFFF0) == SC_CLOSE as usize => {
                // Alt+F4 khi đang gõ trong ô chữ chỉ đóng notch chứ không thoát ứng dụng.
                self.blur_text();
                self.collapse();
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                // Menu chỉ hiện từ biểu tượng khay hệ thống (D115): nhấp chuột
                // phải vào notch sẽ bật/tắt chế độ tối giản (D117) hoặc chuyển
                // sang màn hình kế tiếp (D135) tùy cài đặt, trừ khi đang gõ
                // hoặc đang mở bảng kế hoạch.
                if right_click_acts(self.text_focus, self.overlay_open()) {
                    self.on_right_click();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / WHEEL_DELTA as f32;
                self.input.wheel += delta;
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                let kind = self
                    .input
                    .mouse
                    .and_then(|p| self.hit_at(p))
                    .map(|h| h.cursor)
                    .unwrap_or(CursorKind::Arrow);
                unsafe {
                    let id = match kind {
                        CursorKind::Arrow => IDC_ARROW,
                        CursorKind::Hand => IDC_HAND,
                        CursorKind::Text => IDC_IBEAM,
                    };
                    if let Ok(c) = LoadCursorW(None, id) {
                        SetCursor(c);
                    }
                }
                Some(LRESULT(1))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(if self.text_focus {
                MA_ACTIVATE as isize
            } else {
                MA_NOACTIVATE as isize
            })),
            WM_CHAR => {
                if self.text_focus {
                    let u = wp.0 as u32;
                    let c = if (0xD800..0xDC00).contains(&u) {
                        self.high_surrogate = Some(u as u16);
                        None
                    } else if (0xDC00..0xE000).contains(&u) {
                        self.high_surrogate
                            .take()
                            .and_then(|h| char::decode_utf16([h, u as u16]).next().and_then(|r| r.ok()))
                    } else {
                        self.high_surrogate = None;
                        char::from_u32(u)
                    };
                    if let Some(c) = c.filter(|c| !c.is_control()) {
                        self.input.keys.push(KeyInput::Char(c));
                        self.request_frame();
                    }
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                // Nhấn Escape khi không chọn ô chữ nào sẽ đóng menu hoặc trình
                // sửa danh sách đang mở, nếu không có thì đóng bảng kế hoạch (D63, D72).
                if self.panel_open.is_some() && vk == VK_ESCAPE && self.input.focused.is_none() {
                    if self.st.ui.panels.picker.take().is_none() && self.st.ui.panels.typing_ssid.is_none() {
                        self.close_panel(true);
                    } else {
                        self.st.ui.panels.clear_secret();
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                if self.weather_open && vk == VK_ESCAPE {
                    self.close_weather(true);
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                if self.planner_open && vk == VK_ESCAPE && self.input.focused.is_none() {
                    let p = &mut self.st.ui.planner;
                    if p.menu.take().is_none() && p.list_edit.take().is_none() {
                        self.close_planner(true);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                if self.text_focus {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let k = if wants_paste(vk, ctrl, self.input.focused.is_some()) {
                        // Ctrl+V trong một ô chữ: đọc văn bản clipboard ngay trên luồng UI (D55, D71).
                        services::clipboard::read_text(self.hwnd).map(KeyInput::Paste)
                    } else {
                        map_key(vk, ctrl, shift)
                    };
                    if let Some(k) = k {
                        self.input.keys.push(k);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                // Khi không có tiêu điểm văn bản, các phím mũi tên đổi trang.
                if self.expanded {
                    match vk {
                        VK_LEFT => self.set_page(self.st.page.prev_on(&self.st.settings.pages)),
                        VK_RIGHT => self.set_page(self.st.page.next_on(&self.st.settings.pages)),
                        _ => return None,
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                None
            }
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.text_focus {
                    self.text_focus = false;
                    self.input.focused = None;
                    self.input.edit = None;
                    self.set_noactivate(true);
                    if !self.overlay_open() {
                        if !self.cursor_over_notch() {
                            if self.hovering {
                                self.pointer_left();
                            } else {
                                self.let_go();
                            }
                        } else if self.hovering {
                            self.track_leave();
                        }
                    }
                    self.request_frame();
                }
                // Nhấp ra ngoài notch (cửa sổ khác được kích hoạt) sẽ đóng bảng
                // kế hoạch hoặc trang thời tiết; tiêu điểm đã thuộc về cửa sổ vừa kích hoạt (D63).
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.planner_open {
                    self.close_planner(false);
                }
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.weather_open {
                    self.close_weather(false);
                }
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.panel_open.is_some() {
                    self.close_panel(false);
                }
                None
            }
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION => {
                // Đặt cửa sổ gõ IME cạnh con trỏ văn bản (D56); phần còn lại do
                // DefWindowProc xử lý và trả kết quả về dưới dạng WM_CHAR.
                if let (true, Some(caret)) = (self.text_focus, self.ime_caret) {
                    let (x, y) = ime_point(caret, self.gfx.scale());
                    unsafe {
                        let himc = ImmGetContext(self.hwnd);
                        if !himc.is_invalid() {
                            let form = COMPOSITIONFORM {
                                dwStyle: CFS_POINT,
                                ptCurrentPos: POINT { x, y },
                                ..Default::default()
                            };
                            let _ = ImmSetCompositionWindow(himc, &form);
                            let _ = ImmReleaseContext(self.hwnd, himc);
                        }
                    }
                }
                None
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                self.refresh_monitor();
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                self.quit(0);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    pub(super) fn handle_helper(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        if msg == self.taskbar_created_msg && msg != 0 {
            // Explorer vừa khởi động lại: cần gắn lại biểu tượng khay hệ thống và
            // đăng ký lại AppBar theo dõi toàn màn hình.
            if let Some(w) = &self.fullscreen_watch {
                w.on_taskbar_created();
            }
            if let Some(t) = self.tray.take() {
                t.remove();
            }
            self.tray_retries = 0;
            self.try_add_tray();
            return Some(LRESULT(0));
        }
        match msg {
            WM_APP_TRAY => {
                let ev = (lp.0 & 0xffff) as u32;
                match ev {
                    WM_LBUTTONUP => {
                        if self.expanded {
                            self.collapse();
                        } else {
                            self.expand_default();
                            if self.expanded && !self.hovering {
                                self.arm_tray_auto_close();
                            }
                        }
                        self.request_frame();
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let mut pt = POINT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut pt);
                        }
                        deferred.push(Deferred::Menu(pt));
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_WTSSESSION_CHANGE => {
                // Khóa phiên làm việc sẽ dừng sao chép màn hình (Windows từ chối
                // quyền và sẽ thử lại suốt đêm); mở khóa sẽ bật lại ở khung hình
                // tiếp theo (D116).
                match wp.0 {
                    WTS_SESSION_LOCK => {
                        self.locked = true;
                        self.glass.stop(self.hwnd, &mut self.gfx);
                    }
                    WTS_SESSION_UNLOCK => {
                        self.locked = false;
                        self.request_frame();
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_POWERBROADCAST => {
                if wp.0 == PBT_APMRESUMEAUTOMATIC as usize {
                    self.on_event(AppEvent::Resumed);
                }
                let p = services::power::query();
                self.on_event(AppEvent::Power(p));
                self.request_frame();
                Some(LRESULT(1))
            }
            WM_COPYDATA if self.simulate => {
                // SAFETY: WM_COPYDATA mang COPYDATASTRUCT hợp lệ trong suốt thời
                // gian xử lý thông điệp; dữ liệu được sao chép trước khi trả về.
                let cds = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
                if cds.dwData != sim::COPYDATA_TAG || cds.lpData.is_null() {
                    return None;
                }
                let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
                match std::str::from_utf8(bytes).ok().and_then(sim::parse) {
                    Some(ev) => {
                        pinfo!("sim: {}", sim::kind(&ev));
                        if let (AppEvent::Media(_), Some(s)) = (&ev, self.services.as_mut()) {
                            s.simulate_media();
                        }
                        self.on_event(ev);
                        self.request_frame();
                    }
                    None => pwarn!("sim: unknown event"),
                }
                Some(LRESULT(1))
            }
            WM_CLIPBOARDUPDATE => {
                self.on_clipboard_update();
                Some(LRESULT(0))
            }
            WM_APP_REMOTE => {
                let Some(remote) = notchneik_core::instance::Remote::from_code(wp.0) else {
                    return Some(LRESULT(0));
                };
                let reply = notchneik_core::instance::reply(remote, lp.0 as u32, crate::instance::my_version());
                pinfo!("remote: {remote:?} -> {reply:?}");
                match reply {
                    notchneik_core::instance::Reply::OpenSettings => {
                        self.reapply_language();
                        self.open_settings();
                        Some(LRESULT(0))
                    }
                    notchneik_core::instance::Reply::Quit => {
                        self.quit(0);
                        Some(LRESULT(1))
                    }
                }
            }
            WM_APP_GPU_READY => {
                // Khung hình tiếp theo sẽ nhận lấy thiết bị này (O30).
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_APP_APPBAR => {
                // `on_appbar_message` cũng gửi sự kiện qua kênh channel.
                if let Some(w) = &self.fullscreen_watch {
                    w.on_appbar_message(wp, lp, self.monitor.handle);
                }
                Some(LRESULT(0))
            }
            WM_INPUT => {
                // Raw Input chỉ đăng ký khi đang nghỉ: thao tác chuột hoặc phím
                // đầu tiên sẽ đánh thức linh vật. Không cần đọc dữ liệu thô (D101).
                if let Some(m) = self.st.mascot.as_ref() {
                    if !self.mascot_preview {
                        let now = clock::mono();
                        if !self.st.settings.mascot_always || m.pose(now).asleep > 0.05 {
                            self.leave_rest(RestExit::Input);
                        }
                    }
                }
                None
            }
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            WM_ENDSESSION => {
                self.save_now();
                self.save_settings_now();
                self.save_clips();
                self.saver.flush(SAVE_FLUSH);
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                self.refresh_monitor();
                None
            }
            WM_TIMECHANGE => {
                self.on_time_change();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// Giờ hệ thống hoặc múi giờ vừa thay đổi: mọi thứ phụ thuộc thời gian được
    /// tính lại ngay, không đợi tới phút kế tiếp (D80).
    pub(super) fn on_time_change(&mut self) {
        pinfo!("clock: system time changed");
        self.schedule_minute_timer();
        self.pomodoro_tick();
        self.schedule_pomodoro();
        self.check_tasks();
        self.check_water();
        self.request_frame();
    }

    pub(super) fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_SHELF_RECHECK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SHELF_RECHECK);
                }
                self.refresh_shelf();
                if let Some(s) = next_recheck(clock::mono() - self.drag_out_at) {
                    unsafe {
                        SetTimer(self.hwnd, TIMER_SHELF_RECHECK, (s * 1000.0).ceil() as u32, None);
                    }
                }
            }
            TIMER_HOVER => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_HOVER);
                }
                match self.hover.tick(clock::mono()) {
                    Some(HoverEvent::Open) => self.expand_default(),
                    Some(HoverEvent::Close) if self.free_to_collapse() => {
                        self.collapse();
                        self.left_at = clock::mono();
                    }
                    Some(HoverEvent::Close) | None => {}
                }
                self.sync_hover_timer();
            }
            TIMER_WAKE => unsafe {
                let _ = KillTimer(self.hwnd, TIMER_WAKE);
            },
            TIMER_SAVE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SAVE);
                }
                self.save_now();
            }
            TIMER_SAVE_SETTINGS => self.save_settings_now(),
            TIMER_SERVICES => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SERVICES);
                }
                if self.services.is_none() {
                    let s = services::Services::start(&self.sink, &needs(&self.st.settings));
                    s.set_lyrics_options(
                        needs(&self.st.settings).lyrics,
                        self.st.settings.lyrics_sponsorblock,
                        self.st.settings.lyrics_netease,
                    );
                    let mut s = s;
                    s.set_weather_city(&self.st.settings.weather_city);
                    self.services = Some(s);
                }
            }
            TIMER_UPDATE_CHECK => {
                unsafe {
                    SetTimer(self.hwnd, TIMER_UPDATE_CHECK, UPDATE_CHECK_POLL_MS, None);
                }
                self.maybe_auto_check_update();
            }
            TIMER_CAPTURE_DELAY => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_CAPTURE_DELAY);
                }
                self.finish_begin_capture();
            }
            TIMER_LYRICS => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_LYRICS);
                }
                self.request_frame();
            }
            TIMER_LEAVE_CHECK => {
                let peek_hovered = !self.expanded && self.peek.is_some() && self.hovering;
                if !should_poll_leave(
                    self.expanded,
                    self.hovering,
                    self.free_to_collapse(),
                    self.tray_open_due.is_some(),
                    peek_hovered,
                ) {
                    self.sync_leave_check_timer();
                } else {
                    self.last_leave_check = clock::mono();
                    if self.expanded && self.st.page == PageKind::Devices {
                        self.maybe_refresh_devices();
                    }
                    if self.expanded && self.free_to_collapse() && self.tray_open_due.is_none() && !self.cursor_over_notch() {
                        if self.hovering {
                            self.pointer_left();
                        } else if self.hover.next_deadline().is_none() {
                            self.let_go();
                        }
                    } else if peek_hovered && !self.cursor_over_notch() {
                        self.pointer_left();
                    }
                }
            }
            TIMER_MINUTE => {
                self.schedule_minute_timer();
                // Lưới an toàn cho chế độ nghỉ: đề phòng có thao tác mà Raw Input
                // không bắt được (ví dụ một cửa sổ quyền cao hơn đang ở trước, UIPI; D101).
                let now = clock::mono();
                if self.st.settings.mascot_always && !self.mascot_preview {
                    let idle = idle_seconds();
                    let wake = self.st.mascot.as_ref().is_some_and(|m| m.pose(now).asleep > 0.05 && idle < 5.0);
                    if wake {
                        self.leave_rest(RestExit::Input);
                    } else if idle + 1.0 < notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S {
                        let need_extend = self
                            .st
                            .mascot
                            .as_ref()
                            .is_some_and(|m| m.pose(now).asleep <= 0.05 && m.sleep_at() - now < 65.0);
                        if need_extend {
                            if let Some(m) = self.st.mascot.as_mut() {
                                m.keep_awake(now, notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S - idle);
                            }
                            self.arm_mascot();
                        }
                    }
                } else if let Some(m) = self.st.mascot.as_ref() {
                    if !self.mascot_preview && m.pose(now).smile < 0.5 && missed_input(idle_seconds(), now - m.entered()) {
                        self.leave_rest(RestExit::Input);
                    }
                }
                // Đồng thời là lưới an toàn cho Pomodoro: sau khi máy ngủ, bộ đếm
                // của nó có thể đã bị lỡ. Chạy trước kiểm tra nước: nếu đến hạn
                // cùng lúc, thông báo nước sẽ đợi notch đóng lại.
                self.pomodoro_tick();
                self.check_tasks();
                self.check_water();
                self.maybe_auto_check_update();
            }
            TIMER_POMODORO => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_POMODORO);
                }
                self.pomodoro_due = None;
                self.pomodoro_tick();
                self.schedule_pomodoro();
            }
            TIMER_GLASS_FLIP => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GLASS_FLIP);
                }
                self.request_frame();
            }
            TIMER_PEEK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_PEEK);
                }
                let on_peek = self.peek.is_some() && self.cursor_on_target();
                match peek_expiry(self.peek.is_some(), self.expanded, on_peek, self.peek_held) {
                    // Thông điệp trễ khi không còn thông báo nữa (notch đã mở ra).
                    PeekExpiry::Ignore => {}
                    // Dưới con trỏ đứng yên thì không hết hạn: kiểm tra lại sau
                    // PEEK_LEAVE_S; khi con trỏ rời đi, còn thêm PEEK_LEAVE_S nữa
                    // (D78). Không dùng TrackMouseEvent: với con trỏ chưa từng đi
                    // vào, Windows sẽ báo rời đi ngay lập tức.
                    PeekExpiry::Hold | PeekExpiry::Grace => {
                        self.peek_held = on_peek;
                        unsafe {
                            SetTimer(self.hwnd, TIMER_PEEK, (PEEK_LEAVE_S * 1000.0) as u32, None);
                        }
                    }
                    // Khi một thông báo hết hạn, hiện thông báo tiếp theo đang chờ (D75).
                    PeekExpiry::End => self.end_peek(),
                }
            }
            TIMER_REST => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_REST);
                }
                if self.st.mascot.is_none() && can_rest(&self.rest_blockers()) && idle_seconds() + 0.05 >= self.rest_after {
                    self.enter_rest();
                } else {
                    self.schedule_rest();
                }
            }
            TIMER_MASCOT => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_MASCOT);
                }
                let now = clock::mono();
                if self.st.settings.mascot_always && !self.mascot_preview {
                    if self.st.mascot.as_ref().is_some_and(|m| m.greeting_done(now)) {
                        self.enter_always_mascot();
                    } else if self
                        .st
                        .mascot
                        .as_ref()
                        .is_some_and(|m| now + 0.05 >= m.sleep_at() && m.pose(now).asleep < 0.05)
                    {
                        let idle = idle_seconds();
                        if idle + 1.0 < notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S {
                            if let Some(m) = self.st.mascot.as_mut() {
                                m.keep_awake(now, notchneik_core::mascot::ALWAYS_SLEEP_AFTER_S - idle);
                            }
                            self.arm_mascot();
                        } else {
                            raw_input_sink(self.helper, true);
                            self.arm_mascot();
                        }
                    } else {
                        self.arm_mascot();
                    }
                } else if self.st.mascot.as_ref().is_some_and(|m| m.greeting_done(now)) {
                    // Đã vẫy chào xong: quay về trạng thái đóng (có mờ dần).
                    self.st.mascot = None;
                    self.schedule_rest();
                } else {
                    self.arm_mascot();
                }
            }
            TIMER_MASCOT_PREVIEW => self.stop_mascot_preview(),
            TIMER_EMPTY_CLICK => {
                self.cancel_empty_click();
                if self.expanded && !self.st.pinned && !self.overlay_open() && !self.text_focus {
                    self.collapse();
                }
            }
            TIMER_TRAY_OPEN => {
                self.cancel_tray_auto_close();
                if self.expanded && !self.hovering && self.free_to_collapse() {
                    self.collapse();
                }
            }
            TIMER_FULLSCREEN_RECHECK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_FULLSCREEN_RECHECK);
                }
                if self.fullscreen {
                    if let Some(w) = &self.fullscreen_watch {
                        w.recheck();
                    }
                    self.fullscreen_rechecks += 1;
                    self.arm_fullscreen_recheck();
                }
            }
            TIMER_NET => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_NET);
                }
                let news = self.net.tick(clock::mono());
                self.net_news(news);
            }
            TIMER_HUD => {
                // HUD hết hạn và hiện lời nhắc đang chờ (D92).
                self.dismiss_hud();
                self.show_next_alert();
                self.schedule_rest();
            }
            TIMER_AUTO_CLOSE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_AUTO_CLOSE);
                }
                if self.expanded && !self.hovering && self.free_to_collapse() {
                    self.collapse();
                }
            }
            TIMER_TRAY => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_TRAY);
                }
                self.try_add_tray();
            }
            TIMER_GPU_IDLE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GPU_IDLE);
                }
                self.gpu_idle_armed = false;
                // Vẽ đồng bộ khung hình phần mềm lên `hwnd` TRƯỚC khi ẩn cửa sổ visual
                // và giải phóng GPU để tránh lộ 1 khung trống gây chớp nháy.
                if gpu_idle_due(&self.mode, !self.last_motion, self.glass_live()) && self.gfx.begin_idle_gpu_release() {
                    // Ảnh thu nhỏ của Shelf sẽ được yêu cầu lại khi mở; worker cũng
                    // giải phóng bộ nhớ đệm của nó (D84, D86).
                    self.st.shelf_thumbs.clear();
                    shelf_worker::forget();
                    self.frame(None);
                    // Đảm bảo luôn giải phóng dù `frame` không present (ví dụ đang ẩn/toàn màn hình).
                    self.gfx.finish_idle_gpu_release();
                    return;
                }
            }
            _ => {}
        }
        // Việc lưu dữ liệu không làm đổi gì trên màn hình: không cần vẽ khung hình (O32).
        if !matches!(
            id,
            TIMER_SAVE | TIMER_SAVE_SETTINGS | TIMER_WAKE | TIMER_SERVICES | TIMER_UPDATE_CHECK | TIMER_CAPTURE_DELAY
        ) {
            self.request_frame();
        }
    }

    pub(super) fn on_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Update(status) => {
                let restart = matches!(status, notchneik_core::updater::UpdateStatus::ReadyToInstall { .. });
                self.st.update = status;
                self.refresh_settings_window();
                self.request_frame();
                if restart {
                    pinfo!("update: quitting to apply downloaded release");
                    self.quit(0);
                }
            }
            AppEvent::ReleaseNotes(notes) => {
                self.st.release_notes = notes;
                self.refresh_settings_window();
            }
            AppEvent::StartCapture { hide_notch } => self.begin_capture(hide_notch),
            AppEvent::RecordHotkey(combo) => {
                if let Some(win) = self.settings_win.as_mut() {
                    win.record_hotkey(combo);
                }
            }
            AppEvent::OcrDone { request_id, result } => {
                if let Some(win) = self.capture_win.as_mut() {
                    win.set_ocr_result(request_id, result);
                }
            }
            AppEvent::OcrDownload(progress) => {
                let done = progress.done;
                let has_err = progress.error.is_some();
                self.st.ocr_download = Some(progress.clone());
                if let Some(win) = self.capture_win.as_mut() {
                    win.set_ocr_download(if done { None } else { Some(progress.clone()) });
                }
                self.refresh_settings_window();
                if done {
                    self.st.ocr_download = None;
                    self.refresh_settings_window();
                } else if has_err {
                    // Giữ thông báo lỗi để người dùng đọc trong Cài đặt.
                }
            }
            AppEvent::CaptureHelperState(st) => {
                self.st.capture_helper_state = st;
                self.refresh_settings_window();
            }
            AppEvent::CaptureHelperSetupDone { enabled, ok } => {
                use services::capture_helper::CaptureHelperState;
                self.st.settings.capture.admin_helper_asked = true;
                if enabled {
                    if ok {
                        self.st.settings.capture.admin_helper = true;
                        if self.st.capture_helper_state == CaptureHelperState::Busy {
                            self.st.capture_helper_state = CaptureHelperState::Waiting;
                        }
                        self.st.cmd(Command::SaveSettings);
                    } else {
                        if let Some(h) = self.capture_helper.take() {
                            h.stop();
                        }
                        self.st.settings.capture.admin_helper = false;
                        self.st.capture_helper_state = CaptureHelperState::Off;
                        self.st.cmd(Command::SaveSettings);
                    }
                } else {
                    self.st.settings.capture.admin_helper = false;
                    self.st.capture_helper_state = CaptureHelperState::Off;
                    if !ok {
                        pwarn!("capture_helper: uninstall task failed or cancelled");
                    }
                }
                self.refresh_settings_window();
            }
            AppEvent::Power(p) => {
                self.st.power = p;
                if let Some(charging) = self.charger.update(p.has_battery, p.ac_online) {
                    self.charger_changed_at = Some(clock::mono());
                    self.offer_system(PeekKind::Charger {
                        charging,
                        percent: p.percent,
                    });
                }
            }
            AppEvent::Autostart(on) => {
                self.st.autostart = Some(on);
                self.refresh_settings_window();
            }
            AppEvent::Media(session) => {
                let prev = self.ext_media.take();
                self.ext_media = match (prev, session) {
                    (Some(p), Some(mut next)) => {
                        if p.track_key == next.track_key && next.art.is_none() {
                            next.art = p.art;
                            next.art_color = p.art_color;
                        }
                        Some(next)
                    }
                    (_, s) => s,
                };
                let ext_playing = self.ext_media.as_ref().is_some_and(|s| s.is_playing());
                let hub_active = self.hub_loading || self.hub_media.as_ref().is_some_and(|s| s.is_playing());
                if self.hub_owns_media && ext_playing && !hub_active {
                    self.hub_owns_media = false;
                }
                if !self.hub_owns_media {
                    if let Some(hub) = &self.musichub {
                        hub.on_external_media(self.ext_media.clone());
                    }
                    let chosen = self.ext_media.clone().or_else(|| {
                        if self.hub_media.is_some() {
                            self.hub_owns_media = true;
                        }
                        self.hub_media.clone()
                    });
                    let changed = state::apply_media(&mut self.st, chosen);
                    self.check_rest();
                    self.schedule_lyrics_deadline();
                    if changed {
                        self.request_lyrics();
                    }
                }
            }
            AppEvent::MediaTimeline { track_key, timeline } => {
                if let Some(ext) = self.ext_media.as_mut().filter(|m| m.track_key == track_key) {
                    ext.timeline = timeline;
                }
                let hub_active = self.hub_loading || self.hub_media.as_ref().is_some_and(|s| s.is_playing());
                if self.hub_owns_media && timeline.playing && !hub_active {
                    if let Some(ext) = self.ext_media.clone() {
                        self.hub_owns_media = false;
                        if state::apply_media(&mut self.st, Some(ext)) {
                            self.request_lyrics();
                        }
                    }
                }
                if !self.hub_owns_media {
                    if let Some(hub) = &self.musichub {
                        hub.on_external_timeline(track_key.clone(), timeline);
                    }
                    let mut duration_arrived = false;
                    if let Some(m) = self.st.media.as_mut().filter(|m| m.track_key == track_key) {
                        duration_arrived = !m.timeline.has_duration() && timeline.has_duration();
                        m.timeline = timeline;
                    }
                    let synced = self.st.lyrics.lyrics.as_ref().is_some_and(|l| l.synced);
                    if duration_arrived && !(self.st.lyrics.status == LyricsStatus::Found && synced) {
                        self.request_lyrics();
                    }
                    self.schedule_lyrics_deadline();
                    self.check_rest();
                }
            }
            AppEvent::MediaArt { track_key, art } => {
                if let Some(ext) = self.ext_media.as_mut().filter(|m| m.track_key == track_key) {
                    ext.art_color = art.as_ref().map(|i| i.accent_color());
                    ext.art = art.clone();
                }
                if !self.hub_owns_media {
                    if let Some(hub) = &self.musichub {
                        hub.on_external_art(track_key.clone(), art.clone());
                    }
                    state::apply_art(&mut self.st, &track_key, art);
                }
            }
            AppEvent::HubMedia {
                session,
                video_id,
                loading,
            } => {
                let prev_vid = self.hub_video_id.replace(video_id.clone().unwrap_or_default());
                self.hub_video_id = video_id.filter(|v| !v.is_empty());
                self.hub_loading = loading;
                let hub_starting = loading || session.as_ref().is_some_and(|s| s.is_playing());
                if hub_starting && self.ext_media.as_ref().is_some_and(|s| s.is_playing()) {
                    if let Some(ext) = self.ext_media.as_mut() {
                        ext.timeline.playing = false;
                    }
                    if let Some(s) = &self.services {
                        s.media_cmd(MediaCmd::PlayPause);
                    }
                }
                let prev = self.hub_media.take();
                self.hub_media = match (prev, session) {
                    (Some(p), Some(mut next)) => {
                        if p.track_key == next.track_key && next.art.is_none() {
                            next.art = p.art;
                            next.art_color = p.art_color;
                        }
                        Some(next)
                    }
                    (_, s) => s,
                };
                if self.hub_media.is_some() {
                    self.hub_owns_media = true;
                    let changed = state::apply_media(&mut self.st, self.hub_media.clone());
                    let vid_changed = prev_vid != self.hub_video_id;
                    self.check_rest();
                    self.schedule_lyrics_deadline();
                    if changed || (vid_changed && self.hub_video_id.is_some()) {
                        self.request_lyrics();
                    } else if let (Some(hub), Some(cur)) = (&self.musichub, &self.hub_media) {
                        if self.st.lyrics.track_key == cur.track_key {
                            if let Some(lyr) = &self.st.lyrics.lyrics {
                                hub.on_lyrics(
                                    cur.track_key.clone(),
                                    crate::events::LyricsResult::Found {
                                        lyrics: lyr.clone(),
                                        source: self.st.lyrics.source.clone(),
                                        alternatives: self.st.lyrics.alternatives.clone(),
                                    },
                                );
                            }
                        }
                    }
                } else if self.hub_owns_media {
                    self.hub_owns_media = false;
                    let changed = state::apply_media(&mut self.st, self.ext_media.clone());
                    self.check_rest();
                    self.schedule_lyrics_deadline();
                    if changed {
                        self.request_lyrics();
                    }
                }
            }
            AppEvent::HubMediaTimeline { track_key, timeline } => {
                if let Some(hub) = self.hub_media.as_mut().filter(|m| m.track_key == track_key) {
                    hub.timeline = timeline;
                }
                if !self.hub_owns_media && timeline.playing {
                    if let Some(hub) = self.hub_media.clone() {
                        self.hub_owns_media = true;
                        if state::apply_media(&mut self.st, Some(hub)) {
                            self.request_lyrics();
                        }
                    }
                }
                if self.hub_owns_media {
                    let mut duration_arrived = false;
                    if let Some(m) = self.st.media.as_mut().filter(|m| m.track_key == track_key) {
                        duration_arrived = !m.timeline.has_duration() && timeline.has_duration();
                        m.timeline = timeline;
                    }
                    let synced = self.st.lyrics.lyrics.as_ref().is_some_and(|l| l.synced);
                    if duration_arrived && !(self.st.lyrics.status == LyricsStatus::Found && synced) {
                        self.request_lyrics();
                    }
                    self.schedule_lyrics_deadline();
                    self.check_rest();
                }
            }
            AppEvent::HubMediaArt { track_key, art } => {
                if let Some(hub) = self.hub_media.as_mut().filter(|m| m.track_key == track_key) {
                    hub.art_color = art.as_ref().map(|i| i.accent_color());
                    hub.art = art.clone();
                }
                if self.hub_owns_media {
                    state::apply_art(&mut self.st, &track_key, art);
                }
            }
            AppEvent::HubExternalMediaCmd(cmd) => {
                if let Some(s) = &self.services {
                    s.media_cmd(cmd);
                }
            }
            AppEvent::HubSetVolume(level) => {
                let level = level.clamp(0.0, 1.0);
                self.st.volume.level = level;
                self.st.volume.muted = false;
                self.st.volume.known = true;
                if let Some(s) = &self.services {
                    s.set_volume(level);
                    s.set_mute(false);
                }
                if let Some(hub) = &self.musichub {
                    hub.on_system_volume(level, false);
                }
            }
            AppEvent::HubSetMute(muted) => {
                self.st.volume.muted = muted;
                self.st.volume.known = true;
                if let Some(s) = &self.services {
                    s.set_mute(muted);
                }
                if let Some(hub) = &self.musichub {
                    hub.on_system_volume(self.st.volume.level, muted);
                }
            }
            AppEvent::HubSelectLyricsSource { track_key, source } => {
                if self.st.lyrics.track_key == track_key && self.st.lyrics.select_source(&source) {
                    self.schedule_lyrics_deadline();
                }
            }
            AppEvent::HubTrackLyricsOffset { track_key, offset_s } => {
                if self.st.lyrics.track_key == track_key {
                    self.st.lyrics.track_offset_s = if offset_s.is_finite() { offset_s.clamp(-10.0, 10.0) } else { 0.0 };
                    self.schedule_lyrics_deadline();
                }
            }
            AppEvent::HubWebPush(json_str) => {
                if let Some(win) = self.musichub_win.as_mut() {
                    win.post_json(&json_str);
                }
            }
            AppEvent::HubThemeChanged(dark) => {
                self.musichub_dark = dark;
                if let Some(win) = self.musichub_win.as_mut() {
                    win.set_dark(dark);
                }
            }
            AppEvent::Lyrics { track_key, result } => {
                if let Some(hub) = &self.musichub {
                    hub.on_lyrics(track_key.clone(), result.clone());
                }
                state::apply_lyrics(&mut self.st, &track_key, result);
                self.schedule_lyrics_deadline();
            }
            AppEvent::Weather(info) => {
                self.st.weather = Some(info);
            }
            AppEvent::Telemetry(snap) => {
                self.st.telemetry = snap;
            }
            AppEvent::RecordTick { elapsed_s, paused } => {
                self.st.recording.active = true;
                self.st.recording.elapsed_s = elapsed_s;
                self.st.recording.paused = paused;
                if let Some(b) = &self.record_border {
                    b.set_paused(paused);
                }
            }
            AppEvent::RecordSaved(res) => {
                self.recorder = None;
                self.record_border = None;
                self.recording_region = None;
                window::hide_in_recording(self.hwnd, false);
                if window::layered_reset_pending() && self.shown && !self.fullscreen {
                    self.frame(None);
                }
                self.st.recording = Default::default();
                let saved_ok = res.is_ok();
                let mut added_to_shelf = false;
                match res {
                    Ok(path) => {
                        pinfo!("recorder: saved {path}");
                        if self.st.settings.capture.record_add_to_shelf && self.st.settings.pages.shelf {
                            let n = self.st.store.shelf.add(&[path], clock::local_now());
                            if n > 0 {
                                added_to_shelf = true;
                                self.sync_landrop_files();
                                self.refresh_shelf();
                                self.store_changed();
                                self.island.gulp();
                            }
                        }
                    }
                    Err(e) => pwarn!("recorder: failed ({e})"),
                }
                if self.st.page == PageKind::Recorder {
                    let next = if saved_ok && added_to_shelf && self.st.settings.pages.shelf {
                        PageKind::Shelf
                    } else {
                        pages::next_enabled_page(PageKind::Music, &self.st.settings.pages)
                    };
                    self.set_page(next);
                }
            }
            AppEvent::RecordCancelled => {
                self.recorder = None;
                self.record_border = None;
                self.recording_region = None;
                window::hide_in_recording(self.hwnd, false);
                if window::layered_reset_pending() && self.shown && !self.fullscreen {
                    self.frame(None);
                }
                self.st.recording = Default::default();
                pinfo!("recorder: cancelled");
                if self.st.page == PageKind::Recorder {
                    let next = pages::next_enabled_page(PageKind::Music, &self.st.settings.pages);
                    self.set_page(next);
                }
            }
            AppEvent::RecordFolderPicked(dir) => {
                let mut next = self.st.settings.clone();
                next.capture.record_save_dir = dir;
                self.apply_settings(next);
                self.refresh_settings_window();
            }
            AppEvent::LanDropFolderPicked(dir) => {
                let mut next = self.st.settings.clone();
                next.landrop_save_dir = dir;
                self.apply_settings(next);
                self.refresh_settings_window();
            }
            AppEvent::AppNotice(n) => {
                self.offer_system(PeekKind::AppNotice {
                    app: n.app,
                    title: n.title,
                    body: n.body,
                });
            }
            AppEvent::SongRecognized(res) => {
                self.st.recognize = match res {
                    Ok(Some(track)) => {
                        pinfo!("recognize: found track");
                        state::RecognizeState::Found(track)
                    }
                    Ok(None) => {
                        pinfo!("recognize: no match");
                        state::RecognizeState::NotFound
                    }
                    Err(e) => {
                        pwarn!("recognize: failed ({e})");
                        state::RecognizeState::Error(e)
                    }
                };
            }
            AppEvent::ShelfStat(found) => self.apply_shelf_stat(found),
            AppEvent::ShelfThumb { path, image } => {
                // Chỉ gán nếu vẫn đang chờ (một lần GPU nghỉ có thể đã xóa hết).
                if let Some(slot) = self.st.shelf_thumbs.get_mut(&path) {
                    *slot = image;
                }
            }
            AppEvent::LanDropReceived(path) => {
                let file_name = notchneik_core::shelf::path_name(&path);
                let n = self.st.store.shelf.add(&[path], clock::local_now());
                if n > 0 {
                    if let Some(ld) = self.st.landrop.as_mut() {
                        ld.received += n;
                        ld.last_received_name = file_name.clone();
                        ld.last_received_at = clock::mono();
                    }
                    pinfo!("landrop: received {n} file(s)");
                    self.sync_landrop_files();
                    self.refresh_shelf();
                    self.store_changed();
                    self.island.gulp();
                    self.offer_system(PeekKind::LanDropReceived { name: file_name });
                }
            }
            AppEvent::LanDropStopped => {
                if let Some(server) = self.landrop.take() {
                    server.stop();
                }
                if self.st.landrop.take().is_some() {
                    pinfo!("landrop: auto-stopped after idle timeout");
                    self.request_frame();
                }
            }
            AppEvent::Volume { level, muted, user } => {
                // Chỉ ghi log khi thay đổi từng bước 5 % (hoặc đổi trạng thái tắt tiếng).
                let v = &mut self.st.volume;
                let known = v.known;
                if !v.known || (self.volume_logged - level).abs() >= 0.05 || v.muted != muted {
                    pinfo!("volume: {:.2}{}", level, if muted { " (muted)" } else { "" });
                    self.volume_logged = level;
                }
                *v = state::VolumeState { level, muted, known: true };
                if let Some(hub) = &self.musichub {
                    hub.on_system_volume(level, muted);
                }
                // Giá trị đầu tiên và giá trị khi đổi sang thiết bị mới không bật HUD.
                if user && known {
                    let level = (level * 100.0).round() as u8;
                    self.offer_hud(HudKind::Volume { level, muted });
                }
            }
            // Nguồn dữ liệu của chúng sẽ đến ở các bước sau của kế hoạch A.
            AppEvent::CapsLock(on) => {
                if changed_after_first(&mut self.caps, on) {
                    self.offer_hud(HudKind::CapsLock(on));
                }
            }
            AppEvent::Language { short, layout } => {
                if changed_after_first(&mut self.lang, (short.clone(), layout.clone())) {
                    self.offer_hud(HudKind::Language { short, layout });
                }
            }
            AppEvent::Brightness(n) => {
                let before = self.brightness.replace(n);
                let calm = !brightness_news(clock::mono(), self.charger_changed_at, self.resumed_at);
                if before.is_some_and(|b| b != n) && !calm {
                    self.offer_hud(HudKind::Brightness(n));
                }
            }
            AppEvent::Fullscreen(on) => {
                if on && self.capture_win.is_some() {
                    return;
                }
                if on != self.fullscreen {
                    self.set_fullscreen(on);
                }
            }
            AppEvent::Foreground => {
                if !self.fullscreen {
                    self.raise();
                }
            }
            AppEvent::Backdrop => {
                // Một bản sao màn hình mới (hoặc việc sao chép vừa dừng): khung hình
                // tiếp theo sau sự kiện này sẽ vẽ nó.
                self.glass.on_backdrop(self.hwnd, &mut self.gfx);
            }
            AppEvent::SimSettings(v) => {
                // Dữ liệu đi kèm được trộn lên cài đặt hiện tại (D90).
                let mut base = serde_json::to_value(&self.st.settings).unwrap_or_default();
                merge_json(&mut base, v);
                match serde_json::from_value::<Settings>(base) {
                    Ok(s) => self.apply_settings(s),
                    Err(e) => pwarn!("sim: bad settings ({e})"),
                }
            }
            AppEvent::Panel { snapshot, done } => {
                if self.panel_service.as_ref().is_some_and(|svc| svc.is_current(done)) {
                    self.st.panels.apply(snapshot);
                    self.request_frame();
                }
            }
            AppEvent::CalendarsUpdated => {
                self.refresh_settings_window();
                self.request_frame();
            }
            AppEvent::Resumed => {
                self.resumed_at = Some(clock::mono());
                self.st.store.drain.pause();
                services::calendars::nudge();
                // Khi vừa thức dậy, quét lại pin một lượt (spec thiết bị, 5.3).
                if let Some(s) = &self.services {
                    s.refresh_devices();
                }
                self.net.forget();
                self.net_news(None);
            }
            AppEvent::Bluetooth {
                name,
                connected,
                battery,
                audio,
            } => {
                let calm = quiet(clock::mono(), self.resumed_at, RESUME_QUIET_S);
                if headphones_news(connected, audio, calm) {
                    self.offer_system(PeekKind::Headphones { name, battery });
                } else if connected && !audio && !calm {
                    let kind = services::bluetooth::kind_from(false, &name);
                    if battery.is_some() || kind != notchneik_core::devices::DeviceKind::Other {
                        self.offer_system(PeekKind::DeviceConnected { name, kind, battery });
                    }
                }
            }
            // Khi tính năng này tắt thì không ghi nhận thêm gì (một luồng dừng chậm
            // vẫn có thể gửi sự kiện tới).
            AppEvent::Device(_) | AppEvent::DeviceGone { .. } if !self.st.settings.devices.enabled => {}
            AppEvent::Device(r) => {
                let now = clock::mono();
                let id = r.id.clone();
                let was_known = self.st.devices.get(&id).is_some();
                let announce_source = !matches!(
                    r.source,
                    notchneik_core::devices::Source::Bluetooth | notchneik_core::devices::Source::Present
                );
                let (name, kind, battery, asleep) = (r.name.clone(), r.kind, r.battery.map(|b| b.percent), r.asleep);
                let changed = self.st.devices.upsert(r, now);
                if let Some(dev) = self.st.devices.get(&id) {
                    if self.st.store.drain.see(&dev, now) {
                        self.store_changed();
                    }
                }
                if changed {
                    self.check_low_battery(&id, now);
                    self.refresh_settings_window();
                    self.request_frame();
                }
                let calm = quiet(now, self.resumed_at, RESUME_QUIET_S);
                if !was_known && !asleep && announce_source && !calm && now - self.started_at >= 4.0 {
                    self.offer_system(PeekKind::DeviceConnected { name, kind, battery });
                }
            }
            AppEvent::DeviceGone { id, source } => {
                if self.st.devices.gone(&id, source) {
                    if self.st.devices.get(&id).is_none() {
                        self.st.store.drain.gone(&id);
                    }
                    self.refresh_settings_window();
                    self.request_frame();
                }
            }
            AppEvent::Network { online, wifi } => {
                if online {
                    self.last_wifi = wifi;
                    services::calendars::nudge();
                    if self.st.weather.is_none() {
                        if let Some(s) = &self.services {
                            s.refresh_weather();
                        }
                    }
                }
                let now = clock::mono();
                let news = self.net.update(online, now, quiet(now, self.resumed_at, RESUME_QUIET_S));
                self.net_news(news);
            }
        }
    }

    /// Yêu cầu lời bài hát cho bài hiện tại. Nếu không có dịch vụ lời bài hát
    /// (chưa khởi chạy) thì báo "không có lời" thay vì kẹt ở trạng thái đang tải.
    pub(super) fn request_lyrics(&mut self) {
        // Không có trang Nhạc (và không bật lời trên notch đóng) thì không cần tải lời (D105, O3, D121).
        if !(self.st.settings.pages.music || self.st.settings.closed_lyrics) {
            return;
        }
        let Some(m) = self.st.media.as_ref().filter(|m| !m.title.trim().is_empty()) else {
            return;
        };
        let duration = m.timeline.has_duration().then_some(m.timeline.duration_s);
        if m.untitled || !notchneik_core::lyrics_lookup::worth_lookup(&m.title, &m.artist, duration) {
            self.st.lyrics.track_key = m.track_key.clone();
            self.st.lyrics.status = LyricsStatus::NotFound;
            return;
        }
        let vid = if self.hub_owns_media { self.hub_video_id.clone() } else { None };
        let taken = self.services.as_ref().is_some_and(|s| s.request_lyrics(m, vid));
        self.st.lyrics.track_key = m.track_key.clone();
        if self.st.lyrics.status != LyricsStatus::Found || !taken {
            self.st.lyrics.status = if taken { LyricsStatus::Loading } else { LyricsStatus::NotFound };
        }
    }
}
