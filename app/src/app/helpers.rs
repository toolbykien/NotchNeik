//! Các hàm hỗ trợ thuần túy và enum quyết định cho `App`.

use super::*;

pub(super) fn top_gap_for(m: &Mode, st: &AppState) -> f32 {
    if st.settings.shape != notchneik_core::settings::NotchShape::Floating {
        return 0.0;
    }
    if st.settings.minimal && matches!(m, Mode::Rest | Mode::Closed) {
        crate::island::FLOATING_MINIMAL_TOP_GAP
    } else {
        crate::island::FLOATING_TOP_GAP
    }
}

pub(super) fn geom_for_mode(m: &Mode, st: &AppState, lifted: bool) -> Geom {
    let floating = st.settings.shape == notchneik_core::settings::NotchShape::Floating;
    let g = match m {
        Mode::Rest | Mode::Closed => {
            if st.settings.minimal {
                Geom::new(150.0, 6.0, 3.0)
            } else if matches!(m, Mode::Closed) {
                // Văn bản dài (ngày đầy đủ, giờ 12 h, tên bài hát, lời bài hát)
                // làm notch đóng rộng ra (D126, D128); linh vật thì không.
                let has_parallel_clocks = st.pomodoro.is_running() || st.clocks.any_running();
                let max_w = if st.closed_title.showing_lyric || has_parallel_clocks {
                    activities::CLOSED_LYRIC_MAX_W
                } else {
                    activities::CLOSED_MAX_W
                };
                Geom::new(
                    activities::closed_width_max(st.closed_text_w, activities::closed_side(st), max_w),
                    30.0,
                    if floating { 15.0 } else { 14.0 },
                )
            } else {
                Geom::new(150.0, 30.0, if floating { 15.0 } else { 14.0 })
            }
        }
        Mode::Open(_) | Mode::Lyrics => {
            let rec_extra = if matches!(m, Mode::Open(PageKind::Music) | Mode::Lyrics)
                && st.media.is_some()
                && !matches!(st.recognize, state::RecognizeState::Idle)
            {
                pages::RECOGNIZE_EXTRA_H
            } else {
                0.0
            };
            let w = if matches!(m, Mode::Lyrics) {
                pages::LYRICS_W
            } else {
                pages::PAGE_W
            };
            Geom::new(w, pages::PAGE_H + rec_extra, 32.0)
        }
        Mode::Peek(_) => Geom::new(310.0, 60.0, if floating { 26.0 } else { 19.0 }),
        Mode::Hud(_) => Geom::new(220.0, 36.0, if floating { 18.0 } else { 16.0 }),
        Mode::Planner => Geom::new(st.planner_size.0, st.planner_size.1, 32.0),
        Mode::Weather => Geom::new(
            st.planner_size.0.min(pages::WEATHER_W),
            st.planner_size.1.min(pages::WEATHER_H),
            32.0,
        ),
        Mode::Panel(kind) => Geom::new(
            st.planner_size.0.min(pages::panels::PANEL_W),
            st.planner_size.1.min(pages::panels::height(*kind, st)),
            32.0,
        ),
    };
    if lifted && matches!(m, Mode::Rest | Mode::Closed) && !st.settings.minimal && st.settings.lift_on_hover {
        Geom::new(g.w + HOVER_LIFT.0, g.h + HOVER_LIFT.1, g.r + HOVER_LIFT.2)
    } else {
        g
    }
}

/// Nội dung của một chế độ, khi mở (một trang) hoặc khi đóng.
pub(super) fn draw_mode(ui: &mut Ui, st: &mut AppState, m: &Mode, body: Rect) {
    match m {
        Mode::Open(page) => pages::draw_open(ui, st, body, *page),
        Mode::Lyrics => pages::draw_lyrics_mode(ui, st, body),
        Mode::Peek(PeekKind::Water) => activities::draw_water_peek(ui, st, body),
        Mode::Peek(PeekKind::TimerOver) => activities::draw_timer_peek(ui, st, body),
        Mode::Peek(PeekKind::Task(id)) => activities::draw_task_peek(ui, st, body, *id),
        Mode::Peek(k) => activities::draw_system_peek(ui, body, k),
        Mode::Hud(k) => activities::draw_hud(ui, body, k),
        Mode::Rest => {
            if let Some(m) = &st.mascot {
                let now = clock::mono();
                crate::mascot::draw_mascot(ui, body, st.settings.mascot_kind, m.pose(now));
                if m.animating(now) {
                    ui.request_live();
                }
            }
        }
        Mode::Planner => pages::planner::draw(ui, st, body),
        Mode::Weather => pages::weather::draw(ui, st, body),
        Mode::Panel(kind) => pages::panels::draw(ui, st, body, *kind),
        _ => {
            activities::update_closed_title(st);
            // Notch đóng tự đo kích thước chữ nếu vượt quá kích thước mặc định
            // (D126, D128): nếu thay đổi (sang ngày mới, đổi định dạng, đổi bài/lời), khung hình
            // tiếp theo sẽ co giãn theo. Layout nằm trong bộ nhớ đệm.
            if st.recording.active {
                st.closed_text_w = if st.recording.elapsed_s >= 3600 { 68.0 } else { 56.0 };
            } else {
                let style = activities::closed_style_for(st.closed_title.showing_lyric);
                let w = ui.c.measure(&activities::closed_label(st), &style, 10_000.0).0 + activities::closed_clocks_extra_w(ui.c, st);
                if (w - st.closed_text_w).abs() > 0.5 {
                    st.closed_text_w = w;
                    ui.request_repaint();
                }
            }
            activities::draw_closed(ui, st, body)
        }
    }
}

/// Nội dung hiện tại của notch. Trả về (repaint, anim, focus, live, fps nền)
/// đúng như mã vẽ đã yêu cầu.
pub(super) fn draw_content(
    c: &mut Canvas,
    input: &mut Input,
    hits: &mut Vec<Hit>,
    st: &mut AppState,
    mode: &Mode,
    lay: Rect,
    now: f64,
) -> (bool, bool, Option<bool>, bool, Option<f64>) {
    let mut ui = Ui::new(c, input, hits, now);
    draw_mode(&mut ui, st, mode, lay);
    (
        ui.repaint_requested(),
        ui.anim_requested(),
        ui.focus_request(),
        ui.live_requested(),
        ui.live_fps(),
    )
}

/// Kích thước cửa sổ theo pixel cho phần thân tối đa `body_w`×`body_h` dp ở tỉ lệ
/// `scale`, trên màn hình rộng `mon_w` px: chừa chỗ cho độ nảy lò xo, hai vai và
/// vùng đệm nhấp chuột.
pub(super) fn surface_size(island: &Island, body_w: f32, body_h: f32, scale: f32, mon_w: i32) -> (i32, i32) {
    let mut w = ((body_w * OVERSHOOT + 2.0 * island.side_room()) * scale).ceil() as i32;
    // Lề chẵn ở hai bên giúp tâm cửa sổ trùng với tâm màn hình.
    if (mon_w - w) % 2 != 0 {
        w += 1;
    }
    let h = ((body_h * OVERSHOOT + island.top_room() + island.bottom_room()) * scale).ceil() as i32;
    (w, h)
}

/// Chiều rộng tối thiểu của bảng kế hoạch: nhỏ hơn mức này cột phải không vừa (D72).
const PLANNER_MIN_W: f32 = 600.0;

/// Kích thước bảng kế hoạch (dp) trong vùng làm việc `avail_w`×`avail_h` dp dưới
/// mép notch: 760×460, hoặc tối đa vừa khít với hai vai, vùng đệm nhấp và độ
/// nảy lò xo; tối thiểu 600×360 (D64, D72).
pub(super) fn planner_size(avail_w: f32, avail_h: f32) -> (f32, f32) {
    let w = pages::PLANNER_W.min(avail_w - 2.0 * (MAX_SHOULDER + HIT_MARGIN)).max(PLANNER_MIN_W);
    let h = pages::PLANNER_H.min((avail_h - HIT_MARGIN) / OVERSHOOT).max(360.0);
    (w, h)
}

/// Cửa sổ giữ kích thước bảng kế hoạch khi đang mở hoặc khi đường viền vẫn
/// đang di chuyển lúc đóng lại (D62).
pub(super) fn keep_big_surface(planner_open: bool, settled: bool) -> bool {
    planner_open || !settled
}

/// Hành động khi nhấn/thả chuột trên khoảng trống của notch đang mở.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EmptyClickAction {
    None,
    ArmClose,
    Pin,
    CloseAndUnpin,
}

pub(super) fn empty_space_click(
    expanded: bool,
    planner_open: bool,
    text_focus: bool,
    hit_widget: bool,
    pinned: bool,
    dbl_click: bool,
) -> EmptyClickAction {
    if !expanded || planner_open || text_focus || hit_widget {
        return EmptyClickAction::None;
    }
    if dbl_click {
        if pinned {
            EmptyClickAction::CloseAndUnpin
        } else {
            EmptyClickAction::Pin
        }
    } else if pinned {
        EmptyClickAction::None
    } else {
        EmptyClickAction::ArmClose
    }
}

/// Chỉ bật watchdog kiểm tra rời chuột khi notch đang mở và được đánh dấu hovering,
/// để lúc đóng tốn 0% CPU và không ảnh hưởng auto-open Pomodoro hay mở từ khay hệ thống.
pub(super) fn should_poll_leave(expanded: bool, _hovering: bool, free_to_collapse: bool, tray_open: bool, peek_hovered: bool) -> bool {
    (expanded && free_to_collapse && !tray_open) || peek_hovered
}

/// Vùng cửa sổ notch bắt chuột (dp, tọa độ cửa sổ).
/// Luôn bám đúng đường bao của notch (kể cả hai vai); khi thanh tab nổi
/// tách rời đang hiện thì cộng thêm vùng cầu nối xuống thanh đó để mọi
/// khoảng trống hai bên và phía dưới xuyên chuột hoàn toàn xuống nền.
pub(super) fn hit_mask_for(island: &Island, cx: f32, dock_hit: Option<Rect>) -> HitMask {
    let body = island.body_rect_at(cx);
    let r = island.current().r;
    HitMask {
        rect: dock_hit,
        notch: Some((body, r, island.shoulder())),
    }
}

/// Số mili-giây của `TIMER_POMODORO` để đánh thức sau `next_wake` giây: làm tròn
/// lên và cộng thêm 5 ms để đảm bảo đã qua mốc thời gian.
/// Hai thời điểm coi như trùng nhau (sai số 20 ms) hoặc cùng vắng mặt.
pub(super) fn same_due(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < 0.02,
        _ => false,
    }
}

pub(super) fn pomodoro_timer_ms(next_wake: Option<f64>) -> Option<u32> {
    next_wake.map(|s| ((s * 1000.0 - 1e-6).ceil().max(0.0) as u32).saturating_add(5))
}

/// Sau khi đổi ngày, giờ hoặc chu kỳ lặp của một công việc, thời điểm báo
/// thức đã qua được đánh dấu là đã báo (D70). Luôn trả về true vì thay đổi
/// đã được thực hiện.
pub(super) fn settle(todo: &mut notchneik_core::todo::Todo, id: u64, now: &LocalDateTime) -> bool {
    todo.settle_alert(id, now);
    true
}

/// Phím `vk` cho ô đang lấy tiêu điểm, kèm Ctrl và Shift. Không có Ctrl+V ở đây:
/// ứng dụng tự đọc clipboard riêng. Ký tự chữ đi qua `WM_CHAR`.
/// Ctrl+V chỉ đọc clipboard khi có ô chữ đang lấy tiêu điểm: khi mở bảng kế
/// hoạch mà không chọn ô nào thì không (D55, D71).
pub(super) fn wants_paste(vk: VIRTUAL_KEY, ctrl: bool, field_focused: bool) -> bool {
    ctrl && field_focused && vk == VIRTUAL_KEY(0x56)
}

/// Vị trí cửa sổ gõ IME: con trỏ `caret` (dp của cửa sổ) đổi sang pixel vùng client.
pub(super) fn ime_point(caret: Rect, scale: f32) -> (i32, i32) {
    ((caret.x * scale).round() as i32, (caret.y * scale).round() as i32)
}

/// Các thẻ được theo dõi sau khi kéo ra ngoài: chỉ khi đã thả vào đích và chỉ
/// những tệp thực sự được đưa ra. Nếu nhấn Escape hoặc lỗi thì không theo dõi
/// thẻ nào, để một USB rút ra sau đó vẫn giữ thẻ ở trạng thái "Missing" (6.6)
/// thay vì xóa mất (D85).
pub(super) fn watched_after_drag(dropped: bool, parsed: &[String], items: &[(u64, &str)]) -> Vec<u64> {
    if !dropped {
        return Vec::new();
    }
    items
        .iter()
        .filter(|(_, p)| parsed.iter().any(|q| q == p))
        .map(|(id, _)| *id)
        .collect()
}

/// Một thẻ không thể kéo ra nếu bị thiếu hoặc nằm trên thư mục mạng đang
/// tạm ngưng kiểm tra (D85).
pub(super) fn drag_skips(info: Option<&PathInfo>, blocked: bool) -> bool {
    blocked || info == Some(&PathInfo::Missing)
}

/// Số giây tới lần kiểm tra lại tiếp theo của tệp đã kéo ra (`RECHECK_S`,
/// tính từ lúc kết thúc kéo), hoặc None sau mốc 60 s. Một bộ đếm đến sớm
/// hơn một chút sẽ không lặp lại cùng một lần kiểm tra (D85).
pub(super) fn next_recheck(elapsed: f64) -> Option<f64> {
    notchneik_core::shelf::RECHECK_S
        .iter()
        .find(|&&t| t > elapsed + 0.05)
        .map(|t| t - elapsed)
}

/// Liệu thao tác kéo vào có mở notch và có được chấp nhận không: từ chối khi
/// đang mở bảng kế hoạch hoặc đang kéo từ chính Shelf ra; nếu không đủ chỗ,
/// mở ra để báo rồi từ chối (D83).
pub(super) fn accepts_drop(shelf_on: bool, planner_open: bool, dragging_out: bool, v: notchneik_core::shelf::DropVerdict) -> (bool, bool) {
    use notchneik_core::shelf::DropVerdict::*;
    // Khi Shelf đang tắt thì không có chỗ để thả (spec cài đặt, 5.4).
    if !shelf_on || planner_open || dragging_out {
        return (false, false);
    }
    match v {
        Keep(_) => (true, true),
        Room(_) | Full => (true, false),
        Nothing => (false, false),
    }
}

/// Trạng thái Ctrl và Shift từ cú nhấn chuột (cờ `MK_*` của `WM_LBUTTONDOWN`):
/// Shelf đọc trực tiếp mà không chiếm quyền bàn phím (D82).
pub(super) fn press_mods(wp: usize) -> (bool, bool) {
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
    (wp & MK_CONTROL.0 as usize != 0, wp & MK_SHIFT.0 as usize != 0)
}

/// Liệu nhả chuột trên nút `id` có tính là một cú nhấp không. Lần nhấn thứ hai
/// của cú nhấp đúp không kích hoạt lại, trừ các nút thiết kế để bấm liên tiếp
/// nhanh (−10/+10, uống nước và lịch/trình chỉnh sửa).
pub(super) fn press_clicks(double: bool, id: crate::ui::WidgetId) -> bool {
    use crate::ui::{wid, wid_n};
    if !double {
        return true;
    }
    if [
        wid("music.back"),
        wid("music.forward"),
        wid("water.drink"),
        wid("water.undrink"),
        wid("pomodoro.minus"),
        wid("pomodoro.plus"),
        wid("planner.prev"),
        wid("planner.next"),
        wid("planner.edit.minus"),
        wid("planner.edit.plus"),
    ]
    .contains(&id)
    {
        return true;
    }
    (0..42u64).any(|i| wid_n("planner.cell", i) == id)
}

/// Liệu cú nhấn chuột có giải phóng tiêu điểm bàn phím: khi đang giữ bàn phím,
/// mọi vùng không phải ô chữ đều nhả (nhấn sang ô chữ khác thì chuyển tiêu
/// điểm luôn mà không nhả).
pub(super) fn press_releases_focus(text_focus: bool, pressed: Option<CursorKind>) -> bool {
    text_focus && pressed != Some(CursorKind::Text)
}

/// Hành động cho thông báo khi hết hạn `TIMER_PEEK` (D78).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PeekExpiry {
    /// Không có thông báo để hết hạn (một `WM_TIMER` đến trễ sau khi notch đã mở).
    Ignore,
    /// Vẫn nằm dưới con trỏ: giữ nguyên và kiểm tra lại sau.
    Hold,
    /// Đang giữ và con trỏ vừa rời đi: còn `PEEK_LEAVE_S`.
    Grace,
    /// Hết hạn và hiện thông báo tiếp theo.
    End,
}

pub(super) fn peek_expiry(peek: bool, expanded: bool, cursor_on_peek: bool, held: bool) -> PeekExpiry {
    match (peek && !expanded, cursor_on_peek, held) {
        (false, _, _) => PeekExpiry::Ignore,
        (true, true, _) => PeekExpiry::Hold,
        (true, false, true) => PeekExpiry::Grace,
        (true, false, false) => PeekExpiry::End,
    }
}

/// `p` có phải là di chuyển thực sự của con trỏ chứ không phải `WM_MOUSEMOVE`
/// mà Windows gửi lại tại cùng điểm (`still_at`) khi cửa sổ đổi kích thước
/// bên dưới (D78).
pub(super) fn is_real_move(p: Point, still_at: Option<Point>) -> bool {
    still_at.is_none_or(|q| (q.x - p.x).abs() >= 0.5 || (q.y - p.y).abs() >= 0.5)
}

/// Con trỏ đi vào cửa sổ có tính là bước vào notch không. Khi notch đóng và
/// không có thông báo, chỉ tính trên hình dáng cuối cùng: phần dư của một
/// thông báo đang thu nhỏ không tính (nếu không notch sẽ tự mở dưới con trỏ đứng
/// yên sau khi bấm Drink). Quay lại trong chưa tới `REOPEN_S` lúc notch đang
/// đóng lại thì vẫn tính (D78).
pub(super) fn counts_as_entering(expanded: bool, peek: bool, since_left: f64, in_target: bool) -> bool {
    expanded || peek || since_left < REOPEN_S || in_target
}

/// Lưu `v` và cho biết đây có phải tin mới: giá trị đầu tiên từ một nguồn
/// không phải tin mới (chỉ là lúc khởi động); các lần sau mới tính (D98).
/// Luồng phím chỉ gửi các lần nhấn Caps Lock và đổi kiểu gõ trong cùng một cửa
/// sổ (`LayoutWatch`).
pub(super) fn changed_after_first<T>(slot: &mut Option<T>, v: T) -> bool {
    slot.replace(v).is_some()
}

/// Thay đổi độ sáng có bật HUD không: bỏ qua trong `BRIGHTNESS_QUIET_S` giây
/// sau khi cắm/rút sạc hoặc thức dậy từ sleep, vì lúc đó do Windows tự đổi
/// chứ không phải người dùng (D97).
pub(super) fn brightness_news(now: f64, charger_changed_at: Option<f64>, resumed_at: Option<f64>) -> bool {
    !quiet(now, charger_changed_at, BRIGHTNESS_QUIET_S) && !quiet(now, resumed_at, BRIGHTNESS_QUIET_S)
}

/// Thay đổi Bluetooth có phải tin mới không: chỉ báo tai nghe (audio) vừa
/// kết nối, và không báo trong khoảng lặng sau khi thức dậy từ sleep (D96).
pub(super) fn headphones_news(connected: bool, audio: bool, quiet: bool) -> bool {
    connected && audio && !quiet
}

/// Thông báo cho tin tức mạng: không ghi tên khi mất mạng; khi có lại thì
/// hiện tên Wi-Fi (hoặc "Ethernet" do phần vẽ tự điền) (D95).
pub(super) fn net_peek(news: NetNews, wifi: Option<String>) -> PeekKind {
    match news {
        NetNews::Lost => PeekKind::Network { online: false, name: None },
        NetNews::Back => PeekKind::Network { online: true, name: wifi },
    }
}

/// Bao lâu thì kiểm tra lại toàn màn hình lần thứ `n` (từ 0) sau khi ẩn đi:
/// ở các mốc 1, 3 và 6 s, rồi thôi (D93).
pub(super) fn fullscreen_recheck_ms(n: u32) -> Option<u32> {
    [1000, 2000, 3000].get(n as usize).copied()
}

/// Đồng hồ khung hình có chạy tiếp không: chạy khi có chuyển động, hoặc khi có
/// khung hình nền (bộ cân bằng âm thanh) trừ lúc bị ẩn do toàn màn hình (D93).
pub(super) fn clock_active(moving: bool, ambient: bool, fullscreen: bool) -> bool {
    moving || (ambient && !fullscreen)
}

/// Đang mở hoặc đang toàn màn hình: lời nhắc xếp hàng chờ còn các thông báo
/// khác bị bỏ qua (D88, D93).
pub(super) fn blocked_by(expanded: bool, fullscreen: bool) -> bool {
    expanded || fullscreen
}

/// Việc cần làm khi kết thúc một pha Pomodoro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PomodoroAction {
    /// Phát chuông và mở 3 s (D47).
    Alert,
    /// Đang toàn màn hình: không chuông, không mở cho tới khi thoát (D93).
    Defer,
}

pub(super) fn pomodoro_on_phase_end(fullscreen: bool) -> PomodoroAction {
    if fullscreen {
        PomodoroAction::Defer
    } else {
        PomodoroAction::Alert
    }
}

/// Thời lượng hiển thị thông báo ứng dụng Windows (đủ dài để đọc tiêu đề và nội dung).
const APP_NOTICE_PEEK_S: f64 = 4.5;

/// Thời lượng hiển thị của thông báo: 20 s với lời nhắc (D52), 4,5 s với thông báo ứng dụng, 2,5 s với thông báo hệ thống.
pub(super) fn peek_secs(kind: &PeekKind) -> f64 {
    if is_reminder(kind) {
        PEEK_S
    } else if matches!(kind, PeekKind::AppNotice { .. }) {
        APP_NOTICE_PEEK_S
    } else {
        SYSTEM_PEEK_S
    }
}

/// Cách ghi thông báo hệ thống vào log: không ghi tên thiết bị hay tên mạng.
pub(super) fn system_log_name(kind: &PeekKind) -> &'static str {
    match kind {
        PeekKind::Charger { charging: true, .. } => "charger on",
        PeekKind::Charger { charging: false, .. } => "charger off",
        PeekKind::Headphones { .. } => "headphones",
        PeekKind::DeviceConnected { .. } => "device connected",
        PeekKind::LowBattery { .. } => "low battery",
        PeekKind::Network { online: false, .. } => "network lost",
        PeekKind::Network { online: true, .. } => "network back",
        PeekKind::AppNotice { .. } => "app notice",
        PeekKind::LanDropReceived { .. } => "landrop received",
        PeekKind::Water => "water",
        PeekKind::TimerOver => "timer over",
        PeekKind::Task(_) => "task",
    }
}

/// Thông báo có phải là lời nhắc (uống nước hoặc "Time's up") kèm nút bấm và hàng đợi không.
pub(super) fn is_reminder(kind: &PeekKind) -> bool {
    matches!(kind, PeekKind::Water | PeekKind::TimerOver | PeekKind::Task(_))
}

/// Trang sẽ mở khi nhấp vào thông báo ở vùng ngoài các nút bấm.
pub(super) fn peek_page(kind: &PeekKind) -> Option<PageKind> {
    match kind {
        PeekKind::Water => Some(PageKind::Water),
        PeekKind::TimerOver => Some(PageKind::Pomodoro),
        PeekKind::Task(_) => Some(PageKind::Todo),
        PeekKind::DeviceConnected { .. } => Some(PageKind::Devices),
        PeekKind::LanDropReceived { .. } => Some(PageKind::Shelf),
        _ => None,
    }
}

/// Chế độ notch cần hiển thị: đang mở thắng thông báo; khi đóng thì hiện thông báo nếu có.
#[allow(clippy::too_many_arguments)]
pub(super) fn target_mode_for(
    expanded: bool,
    planner: bool,
    page: PageKind,
    lyrics_mode: bool,
    has_media: bool,
    peek: Option<&PeekKind>,
    hud: Option<&HudKind>,
    rest: bool,
) -> Mode {
    match (expanded, peek, hud) {
        (true, _, _) if planner => Mode::Planner,
        (true, _, _) => open_mode(page, lyrics_mode, has_media),
        (false, Some(k), _) => Mode::Peek(k.clone()),
        (false, None, Some(h)) => Mode::Hud(h.clone()),
        (false, None, None) if rest => Mode::Rest,
        (false, None, None) => Mode::Closed,
    }
}

/// Lý do thoát chế độ nghỉ (D101).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RestExit {
    /// Chuột hoặc bàn phím: linh vật vẫy chào.
    Input,
    Open,
    Music,
    Setting,
    Fullscreen,
}

impl RestExit {
    pub(super) fn label(self) -> &'static str {
        match self {
            RestExit::Input => "input",
            RestExit::Open => "open",
            RestExit::Music => "music",
            RestExit::Setting => "setting",
            RestExit::Fullscreen => "fullscreen",
        }
    }
}

/// Điều kiện buộc phải thoát chế độ nghỉ, nếu có (D101).
pub(super) fn rest_exit_for(music_playing: bool, expanded: bool, fullscreen: bool, setting_off: bool) -> Option<RestExit> {
    if setting_off {
        Some(RestExit::Setting)
    } else if fullscreen {
        Some(RestExit::Fullscreen)
    } else if expanded {
        Some(RestExit::Open)
    } else if music_playing {
        Some(RestExit::Music)
    } else {
        None
    }
}

/// Số giây kể từ lần thao tác chuột hoặc bàn phím cuối (`GetLastInputInfo`).
pub(super) fn idle_seconds() -> f64 {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0.0;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    now.wrapping_sub(info.dwTime) as f64 / 1000.0
}

/// Đăng ký (hoặc gỡ) Raw Input cho chuột và bàn phím trên `hwnd` với
/// `RIDEV_INPUTSINK` để nhận biết thao tác đầu tiên khi đang nghỉ.
/// Trả về có thành công hay không.
pub(super) fn raw_input_sink(hwnd: HWND, on: bool) -> bool {
    let (flags, target) = if on {
        (RIDEV_INPUTSINK, hwnd)
    } else {
        (RIDEV_REMOVE, HWND::default())
    };
    let dev = |usage: u16| RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: target,
    };
    let devices = [dev(2), dev(6)];
    match unsafe { RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => true,
        Err(e) => {
            pwarn!("rest: raw input {} failed ({e})", if on { "register" } else { "remove" });
            false
        }
    }
}

/// Tốc độ khung hình nền khi đứng yên: 30 fps khi mở (thanh tiến trình),
/// [`MASCOT_FPS`] khi hiện linh vật (chớp mắt 150 ms thành các đợt ngắn), và
/// tốc độ bộ cân bằng âm thanh khi đóng (D39, D101).
pub(super) fn ambient_fps(expanded: bool, resting: bool, hz: f64) -> f64 {
    if expanded {
        30.0
    } else if resting {
        hz.min(MASCOT_FPS)
    } else {
        equalizer::FPS
    }
}

/// Có thao tác xảy ra trong lúc nghỉ mà Raw Input không bắt được không: lần
/// thao tác cuối xảy ra sau lúc bắt đầu nghỉ (kèm biên độ nửa giây) (D101).
pub(super) fn missed_input(idle_s: f64, rested_for: f64) -> bool {
    idle_s + 0.5 < rested_for
}

/// Loại của HUD (để gộp hai HUD cùng loại thành một).
pub(super) fn hud_tag(k: &HudKind) -> HudTag {
    match k {
        HudKind::Volume { .. } => HudTag::Volume,
        HudKind::Brightness(_) => HudTag::Brightness,
        HudKind::CapsLock(_) => HudTag::CapsLock,
        HudKind::Language { .. } => HudTag::Language,
    }
}

/// HUD có đang được bật trong cài đặt hay không (D105).
pub(super) fn hud_allowed(k: &HudKind, s: &Settings) -> bool {
    match k {
        HudKind::Volume { .. } => s.huds.volume,
        HudKind::Brightness(_) => s.huds.brightness,
        HudKind::CapsLock(_) => s.huds.caps_lock,
        HudKind::Language { .. } => s.huds.language,
    }
}

/// Thông báo có đang được bật trong cài đặt không: thông báo hệ thống theo công
/// tắc riêng; lời nhắc theo trang và tùy chọn của nó (D105).
pub(super) fn system_peek_allowed(k: &PeekKind, s: &Settings) -> bool {
    match k {
        PeekKind::Charger { .. } => s.notices.charger,
        PeekKind::Headphones { .. } => s.notices.headphones,
        PeekKind::DeviceConnected { .. } => s.devices.enabled,
        PeekKind::LowBattery { .. } => s.devices.enabled && s.devices.low_alert,
        PeekKind::Network { .. } => s.notices.network,
        PeekKind::AppNotice { .. } => s.notices.app_notifications,
        PeekKind::LanDropReceived { .. } => s.pages.shelf,
        PeekKind::Water => s.pages.water && s.water.reminders,
        PeekKind::TimerOver => s.pages.pomodoro,
        PeekKind::Task(_) => s.pages.todo && s.todo.alerts,
    }
}

/// Cài đặt hiển thị trên cửa sổ: lấy từ ứng dụng, kèm "Start with Windows"
/// theo đúng trạng thái thật trong khóa Run (`autostart`, nếu đã đọc xong).
pub(super) fn shown_settings(s: &Settings, autostart: Option<bool>) -> Settings {
    let mut shown = s.clone();
    if let Some(on) = autostart {
        shown.autostart = on;
    }
    shown
}

/// Những gì thay đổi khi chuyển từ bộ cài đặt cũ sang mới (D105).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Effects {
    /// Trang hiện tại vừa bị tắt: notch chuyển sang trang này.
    pub(super) page_moves_to: Option<PageKind>,
    pub(super) monitor_changed: bool,
    pub(super) scale_changed: bool,
    /// Pomodoro vừa bị tắt: bộ đếm dừng lại.
    pub(super) pomodoro_stop: bool,
    /// To-do hoặc thông báo của nó bị tắt: xóa các "Time's up" đang chờ.
    pub(super) task_alerts_off: bool,
    /// Không còn cần media nữa: xóa phiên nhạc hiện tại.
    pub(super) media_off: bool,
}

pub(super) fn settings_effects(old: &Settings, new: &Settings, page: PageKind) -> Effects {
    let page_moves_to = if page == PageKind::Recorder {
        None
    } else {
        let next = pages::next_enabled_page(page, &new.pages);
        (next != page).then_some(next)
    };
    Effects {
        page_moves_to,
        monitor_changed: old.monitor != new.monitor,
        scale_changed: old.scale != new.scale,
        pomodoro_stop: old.pages.pomodoro && !new.pages.pomodoro,
        task_alerts_off: (old.pages.todo && old.todo.alerts) && !(new.pages.todo && new.todo.alerts),
        media_off: needs(old).media && !needs(new).media,
    }
}

/// Các trường cấp một đã thay đổi để ghi log (không kèm giá trị).
pub(super) fn changed_fields(old: &Settings, new: &Settings) -> Vec<String> {
    let (a, b) = (
        serde_json::to_value(old).unwrap_or_default(),
        serde_json::to_value(new).unwrap_or_default(),
    );
    match (a, b) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            b.iter().filter(|(k, v)| a.get(*k) != Some(v)).map(|(k, _)| k.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// Trộn `patch` lên `base`: object được trộn theo từng trường, các kiểu khác
/// được thay thế trực tiếp.
pub(super) fn merge_json(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                merge_json(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, p) => *b = p,
    }
}

/// Cách ghi một HUD vào log (`hud: …`).
pub(super) fn hud_log(k: &HudKind) -> String {
    match k {
        HudKind::Volume { muted: true, .. } => "volume mute".to_string(),
        HudKind::Volume { level, .. } => format!("volume {level}"),
        HudKind::Brightness(n) => format!("brightness {n}"),
        HudKind::CapsLock(on) => format!("caps {}", if *on { "on" } else { "off" }),
        HudKind::Language { short, .. } => format!("language {short}"),
    }
}

/// Chế độ mở cho `page`: Lời bài hát (520 dp) chỉ bật ở trang Nhạc khi bật
/// chế độ lời và có phiên nhạc; nếu không thì mở trang ở mức 420 dp.
/// Nhấp chuột phải lên notch có thực hiện hành động (tối giản hoặc đổi màn
/// hình) hay không: không khi đang gõ vào ô chữ hoặc đang mở bảng kế hoạch,
/// tránh một cú nhấp nhầm đóng mất thứ đang làm.
pub(super) fn right_click_acts(text_focus: bool, planner_open: bool) -> bool {
    !text_focus && !planner_open
}

/// Một khung hình có chuyển động có đánh thức GPU đang nhả hay không (O11):
/// chỉ khi mở, đang di chuột lên trên (để làm nóng trước khi mở, D25) hoặc
/// mở bảng kế hoạch; thông báo hệ thống trên notch đóng thì không.
pub(super) fn gpu_wanted_for_motion(expanded: bool, hovering: bool, planner: bool) -> bool {
    expanded || hovering || planner
}

/// Mã băm FNV-1a 64-bit: dùng để kiểm tra một mảng byte đã lưu chưa (O16).
pub(super) fn fnv64(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

pub(super) fn open_mode(page: PageKind, lyrics_mode: bool, has_media: bool) -> Mode {
    if page == PageKind::Music && lyrics_mode && has_media {
        Mode::Lyrics
    } else {
        Mode::Open(page)
    }
}

/// Có thể nhả thiết bị GPU: notch đang đóng (hoặc đang nghỉ) và không có gì
/// chuyển động (`parked`). Khi mở hoặc đang hoạt ảnh thì giữ GPU; khi hiệu
/// ứng kính đang chạy cũng vậy vì không có GPU thì không có kính (D113).
/// Pomodoro có tự chạy khi mở ứng dụng không: khi trang của nó đang bật (D126).
pub(super) fn launch_starts_pomodoro(s: &Settings) -> bool {
    s.pages.pomodoro && s.pomodoro.start_on_launch
}

/// Nghỉ sâu: linh vật đã ngủ yên (không còn thay đổi nào cần chờ). Kính được
/// đóng băng và có thể nhả GPU (O23).
pub(super) fn deep_rest(m: Option<&Mascot>, now: f64) -> bool {
    m.is_some_and(|m| m.next_change(now).is_none())
}

/// Mực tối (D133): lớp kính gần nhất là sáng và thứ đang hiển thị là kính,
/// dạng sống hoặc đã đóng băng (cả khi mới thức dậy cho tới khi có khung kính
/// sống đầu tiên). Nếu không thì dùng nền khói với mực trắng.
pub(super) fn ink_is_dark(last_dark: bool, glass_ready: bool, frozen_shown: bool) -> bool {
    last_dark && (glass_ready || frozen_shown)
}

/// Kính bị đóng băng: trong lúc nghỉ sâu, nếu người dùng giữ tùy chọn này (D134).
pub(super) fn glass_frozen(prefs: &GlassPrefs, m: Option<&Mascot>, now: f64) -> bool {
    prefs.freeze_in_rest && deep_rest(m, now)
}

pub(super) fn gpu_idle_due(mode: &Mode, parked: bool, glass: bool) -> bool {
    parked && !glass && matches!(mode, Mode::Closed | Mode::Rest)
}

/// Kiểm thử chụp ảnh kính (D113): chỉ khi có cả `NOTCHNEIK_SIMULATE=1` và
/// `NOTCHNEIK_GLASS_CAPTURE=1` thì notch mới xuất hiện lại trong ảnh chụp sau
/// lần sao chép màn hình đầu tiên.
pub(super) fn glass_capture_test(simulate: Option<&str>, capture: Option<&str>) -> bool {
    simulate == Some("1") && capture == Some("1")
}
