//! Máy trạng thái di chuột, kéo-thả kệ tệp, tiêu điểm nhập liệu/IME, màn hình và xử lý chuột.

use super::*;

impl App {
    // ------------------------------------------------------------ hover

    /// Đặt bộ đếm cho mốc thời gian kế tiếp của máy trạng thái hover.
    pub(super) fn sync_hover_timer(&mut self) {
        match self.hover.next_deadline() {
            Some(t) => {
                let ms = (((t - clock::mono()) * 1000.0).ceil() as u32).clamp(1, 10_000);
                unsafe {
                    SetTimer(self.hwnd, TIMER_HOVER, ms, None);
                }
            }
            None => unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HOVER);
            },
        }
    }

    /// Bật/tắt watchdog kiểm tra rời chuột phòng trường hợp Windows bỏ lỡ `WM_MOUSELEAVE`
    /// hoặc notch bị kẹt mở khi con trỏ đã ở bên ngoài.
    pub(super) fn sync_leave_check_timer(&mut self) {
        let peek_hovered = !self.expanded && self.peek.is_some() && self.hovering;
        let want = should_poll_leave(
            self.expanded,
            self.hovering,
            self.free_to_collapse(),
            self.tray_open_due.is_some(),
            peek_hovered,
        );
        if want && !self.leave_check_armed {
            unsafe {
                SetTimer(self.hwnd, TIMER_LEAVE_CHECK, LEAVE_CHECK_MS, None);
            }
            self.leave_check_armed = true;
        } else if !want && self.leave_check_armed {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_LEAVE_CHECK);
            }
            self.leave_check_armed = false;
        }
    }

    /// Con trỏ hiện tại có nằm trên vùng bắt chuột (thân, vai, thanh tab tách rời)
    /// hoặc vùng đích của notch đang mở dở hay không.
    pub(super) fn cursor_over_notch(&self) -> bool {
        self.cursor_dip().is_some_and(|p| {
            self.hit_mask().contains(p) || (!self.island.settled() && self.expanded && self.target_hover_rect().contains(p))
        })
    }

    /// Con trỏ vừa rời khỏi phần bắt chuột của cửa sổ.
    pub(super) fn pointer_left(&mut self) {
        self.hovering = false;
        self.last_leave_check = 0.0;
        self.sync_leave_check_timer();
        self.input.mouse = None;
        if self.peek.is_some() {
            // Thông báo bắt đầu đếm ngược hết hạn lại, ít nhất còn vài giây.
            let left = (self.peek_until - clock::mono()).max(PEEK_LEAVE_S);
            unsafe {
                SetTimer(self.hwnd, TIMER_PEEK, (left * 1000.0) as u32, None);
            }
        }
        if self.free_to_collapse() {
            self.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    /// Hủy bộ đếm chờ đóng notch khi click đơn vào khoảng trống.
    pub(super) fn cancel_empty_click(&mut self) {
        if self.empty_click_due.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_EMPTY_CLICK);
            }
        }
    }

    /// Đặt bộ đếm tự đóng notch sau 3 giây khi mở từ khay hệ thống.
    pub(super) fn arm_tray_auto_close(&mut self) {
        self.tray_open_due = Some(clock::mono() + TRAY_OPEN_MS as f64 / 1000.0);
        unsafe {
            SetTimer(self.hwnd, TIMER_TRAY_OPEN, TRAY_OPEN_MS, None);
        }
        self.sync_leave_check_timer();
    }

    /// Hủy bộ đếm tự đóng khi người dùng rê chuột vào notch hoặc notch đóng sớm.
    pub(super) fn cancel_tray_auto_close(&mut self) {
        if self.tray_open_due.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_TRAY_OPEN);
            }
            self.sync_leave_check_timer();
        }
    }

    /// Đánh giá các hạn hover / rời chuột / click khoảng trống ngay trong khung
    /// hình vblank để `WM_APP_FRAME` liên tục (vd. lời bài hát 60 FPS) không bao
    /// giờ bỏ đói `WM_TIMER` trên hàng đợi thông điệp Windows.
    pub(super) fn tick_hover_in_frame(&mut self) {
        let now = self.st.now;
        if now - self.last_leave_check >= 0.2 {
            self.last_leave_check = now;
            if self.expanded && self.st.page == PageKind::Devices {
                self.maybe_refresh_devices();
            }
            if self.expanded && self.free_to_collapse() && self.tray_open_due.is_none() && !self.cursor_over_notch() {
                if self.hovering {
                    self.pointer_left();
                } else if self.hover.next_deadline().is_none() {
                    self.let_go();
                }
            } else if !self.expanded && self.peek.is_some() && self.hovering && !self.cursor_over_notch() {
                self.pointer_left();
            }
        }
        if !self.expanded && self.peek.is_some() && !self.hovering && now + 1e-9 >= self.peek_until {
            let on_peek = self.cursor_on_target();
            match peek_expiry(true, false, on_peek, self.peek_held) {
                PeekExpiry::Ignore => {}
                PeekExpiry::Hold | PeekExpiry::Grace => {
                    self.peek_held = on_peek;
                    self.peek_until = now + PEEK_LEAVE_S;
                    unsafe {
                        SetTimer(self.hwnd, TIMER_PEEK, (PEEK_LEAVE_S * 1000.0) as u32, None);
                    }
                }
                PeekExpiry::End => self.end_peek(),
            }
        }
        if self.hover.next_deadline().is_some_and(|due| now + 1e-9 >= due) {
            match self.hover.tick(now) {
                Some(HoverEvent::Open) => self.expand_default(),
                Some(HoverEvent::Close) if self.free_to_collapse() => {
                    self.collapse();
                    self.left_at = now;
                }
                Some(HoverEvent::Close) | None => {}
            }
            self.sync_hover_timer();
        }
        if self.empty_click_due.is_some_and(|due| now + 1e-9 >= due) {
            self.cancel_empty_click();
            if self.expanded && !self.st.pinned && !self.overlay_open() && !self.text_focus {
                self.collapse();
            }
        }
        if self.tray_open_due.is_some_and(|due| now + 1e-9 >= due) {
            self.cancel_tray_auto_close();
            if self.expanded && !self.hovering && self.free_to_collapse() {
                self.collapse();
            }
        }
    }

    /// Mở notch theo cách thông thường (di chuột, nhấp vào notch đóng, khay hệ thống):
    /// chuyển sang trang mặc định nếu người dùng đã chọn trang cố định trong cài đặt.
    pub(super) fn expand_default(&mut self) {
        if !self.expanded {
            if let Some(p) = pages::default_open_page(&self.st.settings) {
                self.set_page(p);
            } else if self.st.page == PageKind::Recorder {
                let back = PageKind::from_key(&self.st.store.last_page).unwrap_or(PageKind::Music);
                self.set_page(pages::next_enabled_page(back, &self.st.settings.pages));
            }
        }
        self.expand();
    }

    pub(super) fn expand(&mut self) {
        // Khi đang bị ẩn bởi chế độ toàn màn hình thì không mở (D93): cả từ
        // khay hệ thống lẫn thao tác hover đang diễn ra.
        if self.fullscreen {
            return;
        }
        self.cancel_empty_click();
        self.leave_rest(RestExit::Open);
        // Mở notch sẽ bỏ qua thông báo hoặc HUD đang hiển thị (tính là đã xem).
        self.dismiss_peek();
        self.dismiss_hud();
        if !self.expanded {
            self.expanded = true;
            if self.st.page == PageKind::Pomodoro {
                self.st.clocks.open(self.st.pomodoro.is_running());
            }
        }
        if self.hovering {
            self.track_leave();
        }
        self.sync_leave_check_timer();
        // Mở do con trỏ quay lại, nhấp chuột hoặc từ khay hệ thống: máy trạng
        // thái phải biết, nếu không lần rời chuột tới sẽ không đóng được notch.
        self.hover.open_now();
        self.sync_hover_timer();
        self.gfx.wake();
        self.request_frame();
        // Các chỉ số pin đã cũ hơn một phút: quét lại một lượt (spec thiết bị, 5.3).
        self.maybe_refresh_devices();
    }

    /// Kích hoạt làm mới pin thiết bị nếu lượt đọc gần nhất đã cũ hơn `STALE_AFTER_S` (60 giây).
    pub(super) fn maybe_refresh_devices(&mut self) {
        if !self.st.settings.devices.enabled {
            return;
        }
        let now = clock::mono();
        if notchneik_core::devices::schedule::stale(self.st.devices_round_s, now) {
            self.st.devices_round_s = Some(now);
            self.st.cmd(Command::RefreshDevices);
        }
    }

    pub(super) fn collapse(&mut self) {
        self.cancel_empty_click();
        self.cancel_tray_auto_close();
        self.st.pinned = false;
        self.st.ui.header.reset();
        self.st.ui.devices.back();
        if self.expanded {
            self.expanded = false;
            if self.planner_open {
                self.planner_open = false;
                pinfo!("planner: closed");
            }
            if self.weather_open {
                self.weather_open = false;
                pinfo!("weather: detail closed");
            }
            if self.panel_open.take().is_some() {
                self.panel_service = None;
                self.st.ui.panels.reset_on_close();
                pinfo!("panel: closed");
            }
            if self.text_focus {
                self.blur_text();
            }
        }
        self.sync_leave_check_timer();
        self.hover.force_close();
        self.sync_hover_timer();
        // Những gì đang chờ notch đóng sẽ hiện ra lúc này (D53, D75).
        self.show_next_alert();
        self.schedule_rest();
        self.request_frame();
    }

    /// Đang mở một trang mở rộng (Bảng kế hoạch, Thời tiết chi tiết hoặc Bảng điều khiển nhanh).
    pub(super) fn overlay_open(&self) -> bool {
        self.planner_open || self.weather_open || self.panel_open.is_some()
    }

    /// Không có gì giữ notch mở: không có ô nhập chữ, không có nút đang nhấn,
    /// không mở bảng kế hoạch/thời tiết (vốn không đóng khi rời chuột), không có tệp đang
    /// kéo thả phía trên (D83) và không đang ghim (pin).
    pub(super) fn free_to_collapse(&self) -> bool {
        !self.text_focus && self.input.pressed_id.is_none() && !self.overlay_open() && self.st.drop_zone.is_none() && !self.st.pinned
    }

    // ------------------------------------------------------------ shelf

    /// Có thao tác kéo tệp đi vào (được drop target gọi): mở notch ở trang
    /// Shelf với vùng thả và trả về xem có chấp nhận không. Khi bảng kế hoạch
    /// đang mở hoặc đang kéo từ chính Shelf thì không mở cũng không nhận; nếu
    /// không đủ chỗ thì mở ra để báo và không nhận (D83).
    pub(crate) fn drag_enter(&mut self, paths: &[String]) -> bool {
        let v = self.st.store.shelf.verdict(paths);
        let (open, accept) = accepts_drop(self.st.settings.pages.shelf, self.overlay_open(), dragdrop::is_dragging_out(), v);
        if !open {
            return false;
        }
        self.set_page(PageKind::Shelf);
        self.st.drop_zone = Some(v);
        // Mở bằng cách này được tính như mở bằng chuột (thông báo, hover).
        self.expand();
        accept
    }

    /// Thao tác kéo đã rời đi mà không thả.
    pub(crate) fn drag_leave(&mut self) {
        if self.st.drop_zone.take().is_some() {
            self.let_go();
        }
    }

    /// Các tệp vừa thả vừa khít: thêm vào Shelf, tệp đầu ở bên trái, và đường
    /// viền có hiệu ứng "nuốt" (D81, D83).
    pub(crate) fn drop_in(&mut self, paths: Vec<String>) -> usize {
        self.st.drop_zone = None;
        let n = self.st.store.shelf.add(&paths, clock::local_now());
        pinfo!("shelf: added {n}");
        self.sync_landrop_files();
        self.refresh_shelf();
        self.store_changed();
        self.island.gulp();
        if !self.cursor_on_target() {
            self.let_go();
        }
        self.request_frame();
        n
    }

    /// Bắt đầu kéo thẻ ra ngoài: nhả chuột (OLE sẽ bắt chuột), loại các thẻ
    /// bị thiếu và coi như con trỏ đã rời khỏi để notch đóng lại không che
    /// đích thả. Trả về None nếu không còn gì để kéo ra.
    pub(crate) fn begin_drag_out(&mut self, ids: &[u64]) -> Option<Vec<String>> {
        // Nếu nút chuột đã nhả sẵn, `DoDragDrop` sẽ thả ngay lập tức tại vị trí
        // con trỏ hiện tại.
        if !self.input.down {
            return None;
        }
        self.release_mouse();
        let shelf = &self.st.store.shelf;
        let items: Vec<&notchneik_core::shelf::ShelfItem> = ids.iter().filter_map(|id| shelf.get(*id)).collect();
        let info = &self.st.shelf_info;
        // Bỏ qua tệp bị thiếu hoặc nằm trên thư mục mạng đang lỗi: đọc đường
        // dẫn của nó sẽ làm treo notch suốt thời gian mạng chờ hết giờ (D85).
        let paths = notchneik_core::shelf::drag_payload(&items, |p| drag_skips(info.get(p), shelf_worker::is_blocked(p)));
        if paths.is_empty() {
            return None;
        }
        self.hovering = false;
        self.cancel_tray_auto_close();
        self.sync_leave_check_timer();
        self.input.mouse = None;
        self.let_go();
        Some(paths)
    }

    /// Chuẩn bị trạng thái chuột/hover trước khi chạy thao tác kéo-thả OLE dạng
    /// modal cho văn bản hoặc ảnh từ trang Bộ nhớ tạm. Tự thu gọn tạm thời cả
    /// khi notch đang ghim để không che đích thả; trả về `Some(was_pinned)` nếu
    /// có thể bắt đầu kéo.
    pub(crate) fn begin_drag_out_input(&mut self) -> Option<bool> {
        if !self.input.down {
            return None;
        }
        self.release_mouse();
        let was_pinned = self.st.pinned;
        self.hovering = false;
        self.input.mouse = None;
        self.cancel_empty_click();
        self.expanded = false;
        self.sync_leave_check_timer();
        self.hover.force_close();
        self.sync_hover_timer();
        self.request_frame();
        Some(was_pinned)
    }

    pub(crate) fn end_drag_out_input(&mut self, restore_pinned: bool) {
        if restore_pinned && self.st.pinned {
            self.expand();
        } else {
            if self.expanded && self.cursor_over_notch() {
                self.hovering = true;
                self.track_leave();
                self.sync_leave_check_timer();
            }
            self.request_frame();
        }
    }

    /// Đã kết thúc kéo ra ngoài. Nếu đã thả vào đích, theo dõi các thẻ thực
    /// sự đã ra (không tính khi nhấn Escape hay tệp Shell không đọc được) và
    /// kiểm tra lại đường dẫn ngay lập tức cùng các mốc 1, 5, 20 và 60 s (D85).
    pub(crate) fn end_drag_out(&mut self, ids: &[u64], outcome: &dragdrop::DragOutcome) {
        let items: Vec<(u64, &str)> = ids
            .iter()
            .filter_map(|id| self.st.store.shelf.get(*id))
            .map(|i| (i.id, i.path.as_str()))
            .collect();
        for id in watched_after_drag(outcome.dropped, &outcome.parsed, &items) {
            if !self.moved_watch.contains(&id) {
                self.moved_watch.push(id);
            }
        }
        if outcome.dropped {
            pinfo!("shelf: dragged out {}", outcome.parsed.len());
        } else {
            pinfo!("shelf: drag out cancelled");
        }
        self.drag_out_at = clock::mono();
        self.refresh_shelf();
        if let Some(s) = next_recheck(0.0) {
            unsafe {
                SetTimer(self.hwnd, TIMER_SHELF_RECHECK, (s * 1000.0) as u32, None);
            }
        }
        self.request_frame();
    }

    /// Yêu cầu worker kiểm tra tất cả đường dẫn của Shelf: khi trang hiện lên,
    /// sau khi thêm vào và sau khi kéo ra (D84).
    pub(super) fn refresh_shelf(&mut self) {
        let paths: Vec<String> = self.st.store.shelf.items.iter().map(|i| i.path.clone()).collect();
        shelf_worker::request_stat(paths, self.sink.clone());
    }

    /// Kết quả từ worker trả về: kích thước, trạng thái thiếu và tệp nào là
    /// thư mục (lúc thêm vào mọi mục đều tạm tính là tệp, D81).
    pub(super) fn apply_shelf_stat(&mut self, found: Vec<(String, PathInfo)>) {
        let mut fixed = false;
        let mut missing = Vec::new();
        for (path, info) in found {
            if info == PathInfo::Missing {
                missing.extend(self.st.store.shelf.items.iter().filter(|i| i.path == path).map(|i| i.id));
            }
            if info != PathInfo::Missing {
                let ids: Vec<u64> = self.st.store.shelf.items.iter().filter(|i| i.path == path).map(|i| i.id).collect();
                for id in ids {
                    fixed |= self.st.store.shelf.set_folder(id, info == PathInfo::Folder);
                }
            }
            self.st.shelf_info.insert(path, info);
        }
        // Mục đã kéo ra không còn ở đường dẫn cũ nữa nghĩa là đích đã di chuyển nó (D85).
        let moved = self.st.store.shelf.remove_moved(&mut self.moved_watch, &missing);
        if moved > 0 {
            pinfo!("shelf: moved away {moved}");
        }
        if fixed || moved > 0 {
            self.sync_landrop_files();
            self.store_changed();
        }
        self.request_frame();
    }

    /// Khi không có con trỏ phía trên, notch đóng lại như lúc di chuột ra ngoài
    /// (trong khi kéo OLE sẽ không nhận được `WM_MOUSELEAVE`).
    pub(super) fn let_go(&mut self) {
        if !self.hovering && self.free_to_collapse() {
            self.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    /// Mở bảng kế hoạch (mở sẵn `task` trong trình sửa nếu được truyền): notch
    /// phình to và nhận bàn phím giống như khi nhấp vào một ô chữ (D62, D63).
    pub(super) fn open_planner(&mut self, task: Option<u64>) {
        if !self.expanded {
            self.expand();
        }
        let today = Date::of(&clock::local_now());
        self.st.ui.planner = pages::planner::PlannerUi::open_at(today, task.and_then(|id| self.st.store.todo.task(id)));
        if !self.planner_open {
            self.weather_open = false;
            self.panel_open = None;
            self.panel_service = None;
            self.st.ui.panels.reset_on_close();
            self.planner_open = true;
            // Cửa sổ phình to ở khung hình tiếp theo, trước khi lò xo bắt đầu chạy.
            self.big_surface = true;
            pinfo!("planner: open");
        }
        self.focus_text();
        self.request_frame();
    }

    /// Đóng bảng kế hoạch và quay lại trang To-do; với `restore_focus` thì trả
    /// tiêu điểm bàn phím về cửa sổ trước đó (nếu cửa sổ khác đã lấy thì thôi).
    /// Cửa sổ thu nhỏ lại sau khi đường viền đứng yên.
    pub(super) fn close_planner(&mut self, restore_focus: bool) {
        if !self.planner_open {
            return;
        }
        self.planner_open = false;
        pinfo!("planner: closed");
        if restore_focus {
            self.blur_text();
        } else {
            self.input.focused = None;
            self.input.edit = None;
        }
        // Khi con trỏ ở ngoài, hover tự quyết định như bình thường.
        if !self.hovering {
            self.pointer_left();
        }
        self.request_frame();
    }

    /// Mở trang xem thời tiết chi tiết từ thẻ Thời tiết trên Dashboard.
    pub(super) fn open_weather(&mut self) {
        if !self.expanded {
            self.expand();
        }
        if !self.weather_open {
            self.planner_open = false;
            self.panel_open = None;
            self.panel_service = None;
            self.st.ui.panels.reset_on_close();
            self.weather_open = true;
            self.big_surface = true;
            pinfo!("weather: detail open");
        }
        if self.st.weather.is_none() {
            self.st.cmds.push(Command::RefreshWeather);
        }
        self.focus_text();
        self.request_frame();
    }

    /// Đóng trang xem thời tiết chi tiết và quay lại trang trước đó.
    pub(super) fn close_weather(&mut self, restore_focus: bool) {
        if !self.weather_open {
            return;
        }
        self.weather_open = false;
        pinfo!("weather: detail closed");
        if restore_focus {
            self.blur_text();
        } else {
            self.input.focused = None;
            self.input.edit = None;
        }
        if !self.hovering {
            self.pointer_left();
        }
        self.request_frame();
    }

    /// Mở hoặc chuyển Bảng điều khiển nhanh (`PanelKind::Sound` / `PanelKind::Network`).
    pub(super) fn open_panel(&mut self, kind: notchneik_core::panels::PanelKind) {
        if !self.expanded {
            self.expand();
        }
        self.planner_open = false;
        self.weather_open = false;
        if self.panel_open != Some(kind) {
            self.panel_open = Some(kind);
            self.st.ui.panels.reset_on_close();
            self.panel_service = services::panels::PanelService::start(kind, self.sink.clone());
            self.big_surface = true;
            pinfo!("panel: {:?} open", kind);
        }
        self.focus_text();
        self.request_frame();
    }

    /// Đóng Bảng điều khiển nhanh và dừng ngay luồng `PanelService`.
    pub(super) fn close_panel(&mut self, restore_focus: bool) {
        if self.panel_open.take().is_none() {
            return;
        }
        self.panel_service = None;
        self.st.ui.panels.reset_on_close();
        pinfo!("panel: closed");
        if restore_focus {
            self.blur_text();
        } else {
            self.input.focused = None;
            self.input.edit = None;
        }
        if !self.hovering {
            self.pointer_left();
        }
        self.request_frame();
    }

    // ------------------------------------------------------------ tiêu điểm văn bản

    pub(super) fn set_noactivate(&self, on: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let new = if on { ex | flag } else { ex & !flag };
            if new != ex {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new);
            }
        }
    }

    pub(super) fn focus_text(&mut self) {
        if self.text_focus {
            return;
        }
        self.text_focus = true;
        unsafe {
            self.prev_foreground = GetForegroundWindow();
            self.set_noactivate(false);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    pub(super) fn blur_text(&mut self) {
        self.input.focused = None;
        self.input.edit = None;
        // Khi bảng kế hoạch/thời tiết đang mở, rời một ô chữ không trả lại quyền bàn phím (D63).
        if !self.text_focus || self.overlay_open() {
            return;
        }
        self.text_focus = false;
        self.set_noactivate(true);
        unsafe {
            if !self.prev_foreground.is_invalid() && IsWindow(self.prev_foreground).as_bool() && GetForegroundWindow() == self.hwnd {
                let _ = SetForegroundWindow(self.prev_foreground);
            }
        }
        if !self.hovering {
            self.pointer_left();
        }
    }

    // ------------------------------------------------------------ màn hình và chuột

    pub(super) fn refresh_monitor(&mut self) {
        let m = window::pick_monitor(&self.st.settings.monitor);
        if m != self.monitor {
            pinfo!("monitor: {:?} dpi {}", m.rect, m.dpi);
            self.monitor = m;
            self.set_dpi(m.dpi);
            self.layout_surface();
        }
        // Tần số quét cũng có thể đã thay đổi (60 <-> 144 Hz).
        self.clock.set_monitor(m.handle);
        self.request_frame();
    }

    pub(super) fn mouse_dip(&self, lp: LPARAM) -> Point {
        let x = (lp.0 & 0xffff) as u16 as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        let s = self.gfx.scale();
        Point::new(x / s, y / s)
    }

    pub(super) fn hit_at(&self, p: Point) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    /// Kiểm tra `p` có nằm trên phần bắt chuột hiện tại của notch không.
    pub(super) fn hovering_inside(&self, p: Point) -> bool {
        self.hit_mask().contains(p)
    }

    /// Vùng mà cửa sổ hiện đang bắt chuột.
    pub(super) fn hit_mask(&self) -> HitMask {
        let dock = (self.expanded && !self.overlay_open())
            .then_some(self.st.ui.header.dock_hit)
            .flatten();
        hit_mask_for(&self.island, self.cx, dock)
    }

    /// Kiểm tra `p` (nơi cửa sổ vừa bắt chuột) đã nằm ngoài notch chưa. Renderer
    /// GPU: mặt nạ vô hình đi chậm hơn đường viền đang chuyển động tối đa
    /// [`MASK_INTERVAL`], nên con trỏ nằm trên phần mà notch vừa rời khỏi sẽ
    /// không tính là hover.
    pub(super) fn over_stale_mask(&self, p: Point) -> bool {
        if self.input.down || !self.gfx.needs_hit_mask() || self.island.settled() {
            return false;
        }
        !self.hit_mask().contains(p)
    }

    pub(super) fn target_mode(&self) -> Mode {
        if self.expanded {
            if let Some(kind) = self.panel_open {
                return Mode::Panel(kind);
            }
            if self.weather_open {
                return Mode::Weather;
            }
        }
        target_mode_for(
            self.expanded,
            self.planner_open,
            self.st.page,
            self.st.settings.lyrics_mode,
            self.st.media.is_some(),
            self.peek.as_ref(),
            self.hud.as_ref(),
            self.st.mascot.is_some(),
        )
    }

    /// Hình học của notch cho chế độ `m`. Khi đóng, nhô lên một chút dưới con
    /// trỏ: phản hồi tức thì trong lúc chờ độ trễ mở.
    pub(super) fn geom_for(&self, m: &Mode) -> Geom {
        geom_for_mode(m, &self.st, self.hovering && !self.expanded)
    }
}
