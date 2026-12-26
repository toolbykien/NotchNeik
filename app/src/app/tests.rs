//! Kiểm thử đơn vị cho các hàm điều phối của `App`.

use super::*;

use crate::island::{HIT_MARGIN, MAX_SHOULDER};
use crate::state::HudKind;
use notchneik_core::activity::HudTag;
use notchneik_core::sysnews::NetNews;

const CX: f32 = 336.6;

#[test]
fn only_a_finished_drop_watches_what_went_out() {
    let items = [(1, r"C:\a.txt"), (2, r"E:\b.jpg"), (3, r"C:\c.txt")];
    let parsed = vec![r"C:\a.txt".to_string(), r"C:\c.txt".to_string()];
    // Đã thả: chỉ giữ những mục thực sự kéo ra được (E:\b.jpg không đọc được).
    assert_eq!(watched_after_drag(true, &parsed, &items), vec![1, 3]);
    // Đã hủy bằng Escape hoặc thất bại: không theo dõi gì.
    assert!(watched_after_drag(false, &parsed, &items).is_empty());
    assert!(watched_after_drag(true, &[], &items).is_empty());
}

#[test]
fn drag_skips_missing_and_dead_shares() {
    assert!(drag_skips(Some(&PathInfo::Missing), false));
    assert!(drag_skips(Some(&PathInfo::File(3)), true));
    assert!(drag_skips(None, true));
    assert!(!drag_skips(None, false));
    assert!(!drag_skips(Some(&PathInfo::Folder), false));
}

#[test]
fn next_recheck_stops_after_a_minute() {
    assert_eq!(next_recheck(0.0), Some(1.0));
    assert_eq!(next_recheck(1.0), Some(4.0));
    assert_eq!(next_recheck(30.0), Some(30.0));
    assert_eq!(next_recheck(60.0), None);
    // Một bộ đếm đến sớm hơn một chút không lặp lại cùng một lần kiểm tra.
    assert!(next_recheck(0.99).is_some_and(|s| s > 3.9));
}

#[test]
fn accepts_drop_refuses_with_the_planner_open() {
    use notchneik_core::shelf::DropVerdict::*;
    assert_eq!(accepts_drop(true, true, false, Keep(1)), (false, false));
    assert_eq!(accepts_drop(true, false, true, Keep(1)), (false, false));
    assert_eq!(accepts_drop(true, false, false, Full), (true, false));
    assert_eq!(accepts_drop(true, false, false, Room(2)), (true, false));
    assert_eq!(accepts_drop(true, false, false, Keep(3)), (true, true));
    assert_eq!(accepts_drop(true, false, false, Nothing), (false, false));
}

#[test]
fn open_wins_over_peek() {
    let peek = PeekKind::Water;
    assert_eq!(
        target_mode_for(true, false, PageKind::Water, false, false, Some(&peek), None, false),
        Mode::Open(PageKind::Water)
    );
}

#[test]
fn planner_wins_when_open() {
    let peek = PeekKind::Water;
    assert_eq!(
        target_mode_for(true, true, PageKind::Todo, false, false, None, None, false),
        Mode::Planner
    );
    assert_eq!(
        target_mode_for(true, true, PageKind::Todo, false, false, Some(&peek), None, false),
        Mode::Planner
    );
    assert_eq!(
        target_mode_for(true, false, PageKind::Todo, false, false, None, None, false),
        Mode::Open(PageKind::Todo)
    );
}

#[test]
fn planner_size_fits_the_work_area() {
    let near = |(w, h): (f32, f32), (ew, eh): (f32, f32)| (w - ew).abs() < 0.1 && (h - eh).abs() < 0.1;
    assert_eq!(planner_size(1920.0, 1040.0), (760.0, 460.0));
    assert!(near(planner_size(910.0, 480.0), (760.0, 445.7)), "{:?}", planner_size(910.0, 480.0));
    assert!(near(planner_size(700.0, 400.0), (632.0, 369.5)), "{:?}", planner_size(700.0, 400.0));
    assert_eq!(planner_size(400.0, 200.0), (600.0, 360.0));
}

#[test]
fn keep_big_surface_until_the_outline_settles() {
    assert!(keep_big_surface(true, true));
    assert!(keep_big_surface(true, false));
    assert!(keep_big_surface(false, false));
    assert!(!keep_big_surface(false, true));
}

#[test]
fn empty_space_click_handles_close_pin_and_unpin() {
    assert_eq!(
        empty_space_click(true, false, false, false, false, false),
        EmptyClickAction::ArmClose
    );
    assert_eq!(empty_space_click(true, false, false, false, false, true), EmptyClickAction::Pin);
    assert_eq!(
        empty_space_click(true, false, false, false, true, true),
        EmptyClickAction::CloseAndUnpin
    );
    assert_eq!(empty_space_click(true, false, false, false, true, false), EmptyClickAction::None);
    // Không tác động khi đóng, đang mở planner, đang gõ chữ, hoặc bấm trúng widget.
    assert_eq!(empty_space_click(false, false, false, false, false, false), EmptyClickAction::None);
    assert_eq!(empty_space_click(true, true, false, false, false, false), EmptyClickAction::None);
    assert_eq!(empty_space_click(true, false, true, false, false, false), EmptyClickAction::None);
    assert_eq!(empty_space_click(true, false, false, true, false, false), EmptyClickAction::None);
}

#[test]
fn peek_shows_while_closed() {
    let peek = PeekKind::Water;
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, Some(&peek), None, false),
        Mode::Peek(PeekKind::Water)
    );
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, None, None, false),
        Mode::Closed
    );
    let task = PeekKind::Task(3);
    assert_eq!(
        target_mode_for(false, false, PageKind::Todo, false, false, Some(&task), None, false),
        Mode::Peek(PeekKind::Task(3))
    );
}

#[test]
fn a_stale_peek_timer_does_nothing() {
    // Một TIMER_PEEK gửi lại sau khi notch đã mở (hoặc không còn thông báo)
    // không động tới con trỏ hay notch (D78).
    assert_eq!(peek_expiry(false, false, true, true), PeekExpiry::Ignore);
    assert_eq!(peek_expiry(false, true, true, false), PeekExpiry::Ignore);
    assert_eq!(peek_expiry(false, false, false, false), PeekExpiry::Ignore);
}

#[test]
fn a_peek_under_the_pointer_holds_and_one_away_ends() {
    assert_eq!(peek_expiry(true, false, true, false), PeekExpiry::Hold);
    assert_eq!(peek_expiry(true, false, true, true), PeekExpiry::Hold);
    assert_eq!(peek_expiry(true, false, false, false), PeekExpiry::End);
}

#[test]
fn a_held_peek_gets_its_grace_when_the_pointer_leaves() {
    // Đang được giữ và con trỏ rời đi: còn PEEK_LEAVE_S trước khi hết hạn (D78).
    assert_eq!(peek_expiry(true, false, false, true), PeekExpiry::Grace);
}

#[test]
fn a_mouse_move_resent_at_the_same_spot_is_not_a_move() {
    // Khi một thông báo kết thúc, Windows gửi lại một WM_MOUSEMOVE tại nơi
    // con trỏ vốn đang đứng: không phải di chuyển và không mở notch (D78).
    let at = Point::new(404.0, 25.0);
    assert!(!is_real_move(at, Some(at)));
    assert!(is_real_move(Point::new(396.0, 15.0), Some(at)));
    assert!(is_real_move(at, None));
}

#[test]
fn a_pointer_over_what_a_closing_peek_leaves_does_not_enter() {
    // Đóng, không thông báo và nằm ngoài hình dáng cuối của notch: đây là
    // phần dư của một thông báo đang thu nhỏ (D78).
    assert!(!counts_as_entering(false, false, 10.0, false));
    assert!(counts_as_entering(false, false, 10.0, true));
    // Quay lại trong chưa tới REOPEN_S lúc notch đang đóng thì vẫn tính.
    assert!(counts_as_entering(false, false, 0.1, false));
    assert!(counts_as_entering(false, true, 10.0, false));
    assert!(counts_as_entering(true, false, 10.0, false));
}

#[test]
fn peek_page_opens_the_right_page() {
    assert_eq!(peek_page(&PeekKind::Water), Some(PageKind::Water));
    assert_eq!(peek_page(&PeekKind::Task(3)), Some(PageKind::Todo));
    let net = PeekKind::Network { online: true, name: None };
    assert_eq!(peek_page(&net), None);
    let charger = PeekKind::Charger {
        charging: true,
        percent: None,
    };
    assert_eq!(peek_page(&charger), None);
}

#[test]
fn hud_shows_while_closed() {
    let hud = HudKind::Volume { level: 45, muted: false };
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, None, Some(&hud), false),
        Mode::Hud(hud.clone())
    );
    assert_eq!(
        target_mode_for(true, false, PageKind::Music, false, false, None, Some(&hud), false),
        Mode::Open(PageKind::Music)
    );
    assert_eq!(hud_tag(&hud), HudTag::Volume);
}

#[test]
fn a_held_volume_key_is_one_hud() {
    // Mỗi sự kiện của một phím được giữ đều tới khi HUD đang hiển thị.
    let showing = Showing::Hud(HudTag::Volume);
    for _ in 0..30 {
        assert_eq!(arrive(false, showing, Incoming::Hud(HudTag::Volume)), Verdict::Restart);
    }
}

#[test]
fn a_hud_counts_as_closed_for_the_pointer() {
    // Khi có HUD và không có thông báo, con trỏ đi vào notch giống như lúc
    // đóng: nằm trên hình dáng cuối thì tính, ngoài thì không (D92).
    assert!(counts_as_entering(false, false, 10.0, true));
    assert!(!counts_as_entering(false, false, 10.0, false));
}

#[test]
fn fullscreen_blocks_like_an_open_notch() {
    assert!(blocked_by(true, false) && blocked_by(false, true) && !blocked_by(false, false));
    // Khi toàn màn hình, lời nhắc phải chờ và mọi thứ khác bị bỏ qua (D93).
    let blocked = blocked_by(false, true);
    assert_eq!(arrive(blocked, Showing::Nothing, Incoming::Reminder), Verdict::Wait);
    assert_eq!(arrive(blocked, Showing::Nothing, Incoming::System), Verdict::Drop);
    assert_eq!(arrive(blocked, Showing::Nothing, Incoming::Hud(HudTag::CapsLock)), Verdict::Drop);
}

#[test]
fn pomodoro_waits_out_the_fullscreen() {
    assert_eq!(pomodoro_on_phase_end(false), PomodoroAction::Alert);
    assert_eq!(pomodoro_on_phase_end(true), PomodoroAction::Defer);
}

#[test]
fn network_news_becomes_the_right_peek() {
    assert_eq!(
        net_peek(NetNews::Lost, Some("TestNet".into())),
        PeekKind::Network { online: false, name: None }
    );
    assert_eq!(
        net_peek(NetNews::Back, Some("TestNet".into())),
        PeekKind::Network {
            online: true,
            name: Some("TestNet".into())
        }
    );
    assert_eq!(net_peek(NetNews::Back, None), PeekKind::Network { online: true, name: None });
}

#[test]
fn only_connected_audio_is_news() {
    assert!(headphones_news(true, true, false));
    assert!(!headphones_news(false, true, false), "ngắt kết nối không thông báo");
    assert!(!headphones_news(true, false, false), "chuột hoặc bàn phím không thông báo");
    assert!(
        !headphones_news(true, true, true),
        "trong khoảng lặng sau khi thức dậy từ sleep không thông báo"
    );
}

#[test]
fn brightness_is_quiet_after_charger_or_resume() {
    assert!(!brightness_news(104.9, Some(100.0), None), "cách lúc đổi sạc 4,9 s");
    assert!(brightness_news(105.0, Some(100.0), None));
    assert!(!brightness_news(102.0, None, Some(100.0)), "sau khi thức dậy từ sleep 2 s");
    assert!(brightness_news(50.0, None, None));
}

#[test]
fn caps_and_language_become_huds() {
    // Giá trị đầu tiên từ một nguồn được lưu mà không báo; các giá trị sau mới báo.
    let mut caps = None;
    assert!(!changed_after_first(&mut caps, false));
    assert!(changed_after_first(&mut caps, true));
    assert!(changed_after_first(&mut caps, true), "nhấn Caps Lock vẫn thông báo dù đang bật");
    let mut lang = None;
    assert!(!changed_after_first(&mut lang, ("SPA".to_string(), "Spanish".to_string())));
    assert!(changed_after_first(&mut lang, ("ENG".to_string(), "US".to_string())));
}

#[test]
fn fullscreen_is_looked_at_again_three_times() {
    // Trạng thái của shell (`SHQueryUserNotificationState`) thay đổi không báo
    // trước: kiểm tra lại ở các mốc 1, 3 và 6 s sau khi ẩn, rồi dừng.
    assert_eq!(fullscreen_recheck_ms(0), Some(1000));
    assert_eq!(fullscreen_recheck_ms(1), Some(2000));
    assert_eq!(fullscreen_recheck_ms(2), Some(3000));
    assert_eq!(fullscreen_recheck_ms(3), None);
}

#[test]
fn nothing_ambient_draws_while_hidden_by_a_fullscreen() {
    // Bộ cân bằng âm thanh yêu cầu khung hình nền; khi ẩn thì không vẽ.
    assert!(clock_active(false, true, false));
    assert!(!clock_active(false, true, true));
    assert!(clock_active(true, false, true), "một hoạt ảnh thật vẫn chạy cho tới hết");
    assert!(!clock_active(false, false, false));
}

#[test]
fn rest_shows_only_when_closed_and_free() {
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, None, None, true),
        Mode::Rest
    );
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, None, None, false),
        Mode::Closed
    );
    assert_eq!(
        target_mode_for(true, false, PageKind::Music, false, false, None, None, true),
        Mode::Open(PageKind::Music)
    );
}

#[test]
fn a_peek_in_rest_returns_to_rest() {
    let peek = PeekKind::Water;
    let hud = HudKind::CapsLock(true);
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, Some(&peek), None, true),
        Mode::Peek(peek.clone())
    );
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, None, Some(&hud), true),
        Mode::Hud(hud.clone())
    );
    assert_eq!(
        target_mode_for(false, false, PageKind::Music, false, false, None, None, true),
        Mode::Rest
    );
}

#[test]
fn the_pomodoro_starts_at_launch_only_if_asked_and_its_page_is_on() {
    let mut s = Settings::default();
    assert!(!launch_starts_pomodoro(&s), "mặc định là không");
    s.pomodoro.start_on_launch = true;
    assert!(launch_starts_pomodoro(&s));
    s.pages.pomodoro = false;
    assert!(!launch_starts_pomodoro(&s), "không có trang thì không có Pomodoro");
}

#[test]
fn the_mascot_blinks_at_thirty_fps() {
    // Một cái chớp mắt 150 ms ở 8 fps (nhịp bộ cân bằng) không thấy rõ;
    // ở 30 fps được 4-5 khung hình, và vẽ bằng phần mềm chỉ tốn một nửa so với 60 (O47).
    assert_eq!(ambient_fps(false, true, 60.0), MASCOT_FPS);
    assert_eq!(ambient_fps(false, true, 144.0), MASCOT_FPS);
    assert_eq!(ambient_fps(false, true, 24.0), 24.0);
    assert_eq!(ambient_fps(false, false, 60.0), equalizer::FPS);
    assert_eq!(ambient_fps(true, false, 60.0), 30.0);
}

#[test]
fn input_during_rest_is_noticed_even_without_raw_input() {
    // Nghỉ 30 s và lần thao tác cuối cách đây 5 s: có thao tác mà Raw Input
    // không mang tới được (một cửa sổ quyền cao hơn nằm phía trước).
    assert!(missed_input(5.0, 30.0));
    assert!(!missed_input(30.5, 30.0), "không có thao tác nào từ lúc bắt đầu");
    assert!(!missed_input(29.5, 30.0), "biên độ nửa giây");
}

#[test]
fn music_ends_rest() {
    assert_eq!(rest_exit_for(true, false, false, false), Some(RestExit::Music));
    assert_eq!(rest_exit_for(false, true, false, false), Some(RestExit::Open));
    assert_eq!(rest_exit_for(false, false, true, false), Some(RestExit::Fullscreen));
    assert_eq!(rest_exit_for(false, false, false, true), Some(RestExit::Setting));
    assert_eq!(rest_exit_for(false, false, false, false), None);
}

#[test]
fn system_peeks_last_two_and_a_half_seconds() {
    let charger = PeekKind::Charger {
        charging: true,
        percent: Some(64),
    };
    assert_eq!(peek_secs(&charger), 2.5);
    assert_eq!(peek_secs(&PeekKind::Water), 20.0);
    assert_eq!(peek_secs(&PeekKind::Task(1)), 20.0);
    assert!(is_reminder(&PeekKind::Water) && is_reminder(&PeekKind::Task(1)));
    // Câu hỏi tự khởi chạy (D148) chờ như một lời nhắc và không tắt được bằng
    // bất kỳ cài đặt nào: chỉ cần trả lời nó.
    assert!(is_reminder(&PeekKind::AskAutostart));
    assert_eq!(peek_secs(&PeekKind::AskAutostart), 20.0);
    assert!(system_peek_allowed(&PeekKind::AskAutostart, &Settings::default()));
    assert_eq!(peek_page(&PeekKind::AskAutostart), None);
    assert!(!is_reminder(&charger));
}

#[test]
fn the_pomodoro_timer_is_rearmed_only_when_its_due_time_moves() {
    assert!(same_due(None, None));
    assert!(same_due(Some(100.0), Some(100.01)));
    assert!(!same_due(Some(100.0), Some(101.0)));
    assert!(!same_due(Some(100.0), None));
}

#[test]
fn pomodoro_timer_ms_rounds_up_past_the_boundary() {
    assert_eq!(pomodoro_timer_ms(None), None);
    assert_eq!(pomodoro_timer_ms(Some(0.2)), Some(205));
    assert_eq!(pomodoro_timer_ms(Some(1500.0)), Some(1_500_005));
}

#[test]
fn right_click_acts_unless_busy() {
    assert!(right_click_acts(false, false));
    assert!(!right_click_acts(true, false));
    assert!(!right_click_acts(false, true));
}

#[test]
fn system_news_on_the_closed_notch_do_not_wake_the_gpu() {
    assert!(
        !gpu_wanted_for_motion(false, false, false),
        "HUD hoặc thông báo khi notch đang đóng"
    );
    assert!(gpu_wanted_for_motion(false, true, false), "con trỏ di lên trên sẽ khởi động trước");
    assert!(gpu_wanted_for_motion(true, false, false));
    assert!(gpu_wanted_for_motion(false, false, true));
}

#[test]
fn identical_saves_share_their_fingerprint() {
    assert_eq!(fnv64(b"{\"version\":5}"), fnv64(b"{\"version\":5}"));
    assert_ne!(fnv64(b"{\"version\":5}"), fnv64(b"{\"version\":6}"));
}

#[test]
fn lyrics_mode_widens_only_with_music() {
    assert_eq!(open_mode(PageKind::Music, true, true), Mode::Lyrics);
    assert_eq!(open_mode(PageKind::Music, true, false), Mode::Open(PageKind::Music));
    assert_eq!(open_mode(PageKind::Music, false, true), Mode::Open(PageKind::Music));
    assert_eq!(open_mode(PageKind::Water, true, true), Mode::Open(PageKind::Water));
}

#[test]
fn glass_capture_tests_need_both_switches() {
    assert!(glass_capture_test(Some("1"), Some("1")));
    assert!(!glass_capture_test(None, Some("1")), "không có NOTCHNEIK_SIMULATE thì không đọc");
    assert!(!glass_capture_test(Some("1"), None));
    assert!(!glass_capture_test(Some("1"), Some("0")));
}

#[test]
fn waking_over_frozen_light_glass_keeps_dark_ink() {
    // Khi thức dậy, cho tới khi có lớp kính sống đầu tiên thì vẫn thấy kính
    // đóng băng (nền sáng): mực vẫn giữ tối.
    assert!(ink_is_dark(true, false, true));
    // Không có kính sống lẫn kính đóng băng: dùng nền khói với mực trắng.
    assert!(!ink_is_dark(true, false, false));
    assert!(ink_is_dark(true, true, false));
    assert!(!ink_is_dark(false, true, true));
}

#[test]
fn glass_live_respects_freeze_pref() {
    use notchneik_core::glass_prefs::GlassPrefs;
    let m = Mascot::new(0.0, 7, 60.0);
    let mut p = GlassPrefs::defaults(notchneik_core::settings::Style::Liquid);
    assert!(glass_frozen(&p, Some(&m), 120.0), "đang ngủ: đóng băng như bình thường");
    assert!(!glass_frozen(&p, Some(&m), 5.0), "đang thức: sống động");
    p.freeze_in_rest = false;
    assert!(!glass_frozen(&p, Some(&m), 120.0), "tắt đóng băng: vẫn sống dù đang ngủ");
}

#[test]
fn gpu_idle_timer_arms_only_when_closed_and_parked() {
    assert!(gpu_idle_due(&Mode::Closed, true, false));
    // Khi linh vật ngủ thì kính không giữ GPU (O23).
    let m = Mascot::new(0.0, 7, 60.0);
    assert!(!deep_rest(Some(&m), 5.0), "đang thức, chớp mắt");
    assert!(deep_rest(Some(&m), 120.0), "đang ngủ và đứng yên");
    let mut greeting = m.clone();
    greeting.greet(120.0);
    assert!(!deep_rest(Some(&greeting), 120.1), "khi chào, kính trở lại sống động");
    assert!(!deep_rest(None, 120.0));
    assert!(gpu_idle_due(&Mode::Rest, true, false));
    assert!(!gpu_idle_due(&Mode::Open(PageKind::Music), true, false));
    assert!(!gpu_idle_due(&Mode::Closed, false, false));
    // Khi kính đang chạy thì giữ GPU (D113).
    assert!(!gpu_idle_due(&Mode::Closed, true, true));
}

#[test]
fn geometry_follows_the_spec() {
    let st = AppState::new(Settings::default(), Store::default());
    assert_eq!(geom_for_mode(&Mode::Closed, &st, false), Geom::new(150.0, 30.0, 14.0));
    assert_eq!(geom_for_mode(&Mode::Planner, &st, false), Geom::new(760.0, 460.0, 32.0));
    assert_eq!(
        geom_for_mode(&Mode::Open(PageKind::Music), &st, false),
        Geom::new(pages::PAGE_W, pages::PAGE_H, 32.0)
    );
    assert_eq!(
        geom_for_mode(&Mode::Lyrics, &st, false),
        Geom::new(pages::LYRICS_W, pages::PAGE_H, 32.0)
    );
    // Khi đang phát nhạc và đang nhận diện bài hát, trang Nhạc tự động mở rộng thêm RECOGNIZE_EXTRA_H.
    let mut searching = AppState::new(Settings::default(), Store::default());
    searching.recognize = state::RecognizeState::Listening { started_at: 0.0 };
    assert_eq!(
        geom_for_mode(&Mode::Open(PageKind::Music), &searching, false),
        Geom::new(pages::PAGE_W, pages::PAGE_H, 32.0),
        "không mở rộng khi chưa có phiên nhạc"
    );
    searching.media = Some(state::MediaSession {
        app_id: "spotify".into(),
        app_name: "Spotify".into(),
        title: "Track".into(),
        artist: "Artist".into(),
        album: String::new(),
        art: None,
        art_color: None,
        timeline: notchneik_core::timeline::Timeline::new(0.0, 100.0, 0.0, true),
        can_prev: true,
        can_next: true,
        can_play_pause: true,
        can_seek: true,
        reported_video: false,
        untitled: false,
        video_pending: false,
        track_key: "Track\u{1}Artist".into(),
    });
    assert_eq!(
        geom_for_mode(&Mode::Open(PageKind::Music), &searching, false),
        Geom::new(pages::PAGE_W, pages::PAGE_H + pages::RECOGNIZE_EXTRA_H, 32.0)
    );
    assert_eq!(
        geom_for_mode(&Mode::Hud(HudKind::CapsLock(true)), &st, false),
        Geom::new(220.0, 36.0, 16.0)
    );
    let charger = PeekKind::Charger {
        charging: true,
        percent: None,
    };
    assert_eq!(geom_for_mode(&Mode::Peek(charger), &st, false), Geom::new(310.0, 60.0, 19.0));
    assert_eq!(geom_for_mode(&Mode::Closed, &st, true), Geom::new(162.0, 34.0, 16.0));
    let mut minimal = AppState::new(Settings::default(), Store::default());
    minimal.settings.minimal = true;
    assert_eq!(geom_for_mode(&Mode::Closed, &minimal, true), Geom::new(150.0, 6.0, 3.0));
}

#[test]
fn closed_mask_is_the_notch_and_open_mask_the_canvas() {
    let mut i = Island::new(Geom::new(150.0, 30.0, 14.0));
    i.snap(Geom::new(150.0, 30.0, 14.0));
    let body = i.body_rect_at(CX);
    assert_eq!(
        hit_mask_for(&i, CX, None),
        HitMask {
            rect: None,
            notch: Some((body, 14.0, 10.0))
        }
    );
    let dock = Rect::new(CX - 90.0, body.bottom() - 10.0, 180.0, 44.0);
    let open_with_dock = hit_mask_for(&i, CX, Some(dock));
    assert_eq!(
        open_with_dock,
        HitMask {
            rect: Some(dock),
            notch: Some((body, 14.0, 10.0))
        }
    );
    let m = hit_mask_for(&i, CX, None);
    assert!(m.contains(Point::new(CX, 15.0)) && !m.contains(Point::new(CX, 31.0)));
    assert!(!m.contains(Point::new(CX - 75.0 - 11.0, 0.5)), "past the shoulder");
    assert!(open_with_dock.contains(Point::new(CX, body.bottom() + 12.0)), "dock bridge");
    assert!(
        !open_with_dock.contains(Point::new(CX - 75.0 - 11.0, 15.0)),
        "side margin passes clicks through"
    );
}

#[test]
fn surface_is_centred_on_whole_pixels() {
    let i = Island::new(Geom::new(150.0, 30.0, 14.0));
    for s in [1.0, 1.25, 1.5, 2.0] {
        for mon_w in [1920, 1366, 2560, 3841] {
            for (bw, bh) in [(pages::LYRICS_W, pages::PAGE_H), (760.0, 460.0)] {
                let (w, h) = surface_size(&i, bw, bh, s, mon_w);
                assert_eq!((mon_w - w) % 2, 0, "{bw}x{bh} at scale {s} on {mon_w}");
                assert!(w as f32 >= (bw * OVERSHOOT + 2.0 * (MAX_SHOULDER + HIT_MARGIN)) * s);
                assert_eq!(h, ((bh * OVERSHOOT + i.bottom_room()) * s).ceil() as i32);
            }
        }
    }
}

#[test]
fn keys_map_to_edits() {
    use notchneik_core::textedit::Motion;
    assert_eq!(map_key(VK_LEFT, false, true), Some(KeyInput::Move(Motion::Left, true)));
    assert_eq!(map_key(VK_HOME, false, false), Some(KeyInput::Move(Motion::Home, false)));
    assert_eq!(map_key(VIRTUAL_KEY(0x41), true, false), Some(KeyInput::SelectAll));
    assert_eq!(map_key(VIRTUAL_KEY(0x43), true, false), Some(KeyInput::Copy));
    assert_eq!(map_key(VIRTUAL_KEY(0x58), true, true), Some(KeyInput::Cut));
    assert_eq!(map_key(VIRTUAL_KEY(0x41), false, false), None);
    assert_eq!(map_key(VK_RETURN, false, false), Some(KeyInput::Enter));
}

#[test]
fn paste_needs_a_focused_field() {
    assert!(wants_paste(VIRTUAL_KEY(0x56), true, true));
    assert!(!wants_paste(VIRTUAL_KEY(0x56), true, false));
    assert!(!wants_paste(VIRTUAL_KEY(0x56), false, true));
    assert!(!wants_paste(VIRTUAL_KEY(0x43), true, true));
}

#[test]
fn ime_point_is_in_window_pixels() {
    assert_eq!(ime_point(Rect::new(100.4, 20.0, 1.5, 16.0), 1.25), (126, 25));
}

#[test]
fn press_mods_reads_ctrl_and_shift() {
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};
    assert_eq!(press_mods((MK_LBUTTON.0 | MK_CONTROL.0) as usize), (true, false));
    assert_eq!(press_mods((MK_LBUTTON.0 | MK_SHIFT.0) as usize), (false, true));
    assert_eq!(press_mods(MK_LBUTTON.0 as usize), (false, false));
}

#[test]
fn press_on_a_field_keeps_the_keyboard() {
    assert!(!press_releases_focus(true, Some(CursorKind::Text)));
    assert!(press_releases_focus(true, Some(CursorKind::Hand)));
    assert!(press_releases_focus(true, None));
    assert!(!press_releases_focus(false, Some(CursorKind::Hand)));
}

#[test]
fn outgoing_content_holds_then_leaves() {
    assert_eq!(outgoing_left(0.0), 1.0);
    assert!(outgoing_left(OUTGOING_FADE / 2.0) > 0.4 && outgoing_left(OUTGOING_FADE / 2.0) < 0.6);
    assert_eq!(outgoing_left(OUTGOING_FADE), 0.0);
}

#[test]
fn apply_settings_dismisses_what_was_turned_off() {
    let mut s = Settings::default();
    assert!(hud_allowed(&HudKind::Volume { level: 5, muted: false }, &s));
    s.huds.volume = false;
    assert!(!hud_allowed(&HudKind::Volume { level: 5, muted: false }, &s));
    assert!(hud_allowed(&HudKind::CapsLock(true), &s));
    s.notices.charger = false;
    assert!(!system_peek_allowed(
        &PeekKind::Charger {
            charging: true,
            percent: None
        },
        &s
    ));
    assert!(system_peek_allowed(&PeekKind::Water, &s), "lời nhắc không phải thông báo hệ thống");
    let old = Settings::default();
    let mut new = Settings::default();
    new.pages.water = false;
    assert_eq!(settings_effects(&old, &new, PageKind::Water).page_moves_to, Some(PageKind::Shelf));
    assert_eq!(settings_effects(&old, &new, PageKind::Music).page_moves_to, None);
    new.scale = 1.4;
    new.monitor = notchneik_core::settings::MonitorChoice::Named("x".into());
    let e = settings_effects(&old, &new, PageKind::Music);
    assert!(e.scale_changed && e.monitor_changed && !e.pomodoro_stop);
}

#[test]
fn turned_off_reminders_go_away() {
    let mut s = Settings::default();
    s.water.reminders = true;
    assert!(system_peek_allowed(&PeekKind::Water, &s));
    assert!(system_peek_allowed(&PeekKind::Task(1), &s));
    s.pages.water = false;
    s.todo.alerts = false;
    assert!(!system_peek_allowed(&PeekKind::Water, &s));
    assert!(!system_peek_allowed(&PeekKind::Task(1), &s));
    let mut t = Settings::default();
    t.pages.todo = false;
    assert!(!system_peek_allowed(&PeekKind::Task(1), &t));
    let e = settings_effects(&Settings::default(), &t, PageKind::Music);
    assert!(e.task_alerts_off);
    assert!(!settings_effects(&Settings::default(), &Settings::default(), PageKind::Music).task_alerts_off);
}

#[test]
fn quick_presses_on_the_skip_buttons_all_count() {
    use crate::ui::wid;
    assert!(press_clicks(false, wid("music.next")));
    assert!(!press_clicks(true, wid("music.next")), "nhấp đúp chỉ tính một lần");
    assert!(press_clicks(true, wid("music.back")) && press_clicks(true, wid("music.forward")));
}

#[test]
fn music_off_forgets_the_session() {
    let old = Settings::default();
    let mut new = Settings::default();
    new.pages.music = false;
    new.equalizer = false;
    assert!(settings_effects(&old, &new, PageKind::Pomodoro).media_off);
    new.equalizer = true;
    assert!(
        !settings_effects(&old, &new, PageKind::Pomodoro).media_off,
        "bộ cân bằng âm thanh vẫn cần media"
    );
}

#[test]
fn shelf_off_takes_no_drops() {
    use notchneik_core::shelf::DropVerdict::*;
    assert_eq!(accepts_drop(false, false, false, Keep(1)), (false, false));
    assert_eq!(accepts_drop(true, false, false, Keep(1)), (true, true));
}

#[test]
fn the_window_shows_the_real_autostart() {
    let s = Settings::default();
    assert!(s.autostart);
    assert!(
        !shown_settings(&s, Some(false)).autostart,
        "Windows (hoặc phần mềm diệt virus) không cho phép"
    );
    assert!(
        shown_settings(&s, None).autostart,
        "cho đến khi đọc khóa, giữ giá trị trong cài đặt"
    );
}

#[test]
fn floating_pill_geometry_mask_and_surface() {
    use notchneik_core::settings::NotchShape;
    let mut st = AppState::new(Settings::default(), Store::default());
    st.settings.shape = NotchShape::Floating;
    assert_eq!(top_gap_for(&Mode::Closed, &st), crate::island::FLOATING_TOP_GAP);
    assert_eq!(geom_for_mode(&Mode::Closed, &st, false), Geom::new(150.0, 30.0, 15.0));
    assert_eq!(geom_for_mode(&Mode::Closed, &st, true), Geom::new(162.0, 34.0, 17.0));
    assert_eq!(
        geom_for_mode(&Mode::Hud(HudKind::CapsLock(true)), &st, false),
        Geom::new(220.0, 36.0, 18.0)
    );
    let charger = PeekKind::Charger {
        charging: true,
        percent: None,
    };
    assert_eq!(geom_for_mode(&Mode::Peek(charger), &st, false), Geom::new(310.0, 60.0, 26.0));
    st.settings.minimal = true;
    assert_eq!(top_gap_for(&Mode::Closed, &st), crate::island::FLOATING_MINIMAL_TOP_GAP);
    assert_eq!(geom_for_mode(&Mode::Closed, &st, false), Geom::new(150.0, 6.0, 3.0));

    let mut i = Island::new(Geom::new(150.0, 30.0, 15.0));
    i.snap_floating(true, crate::island::FLOATING_TOP_GAP);
    let m = hit_mask_for(&i, CX, None);
    assert_eq!(
        m,
        HitMask {
            rect: None,
            notch: Some((Rect::new(CX - 75.0, crate::island::FLOATING_TOP_GAP, 150.0, 30.0), 15.0, 0.0)),
        }
    );
    assert!(!m.contains(Point::new(CX, 2.0)), "top gap passes clicks through");
    assert!(m.contains(Point::new(CX, crate::island::FLOATING_TOP_GAP + 15.0)));

    let (_, h_float) = surface_size(&i, pages::LYRICS_W, pages::PAGE_H, 1.0, 1920);
    let classic = Island::new(Geom::new(150.0, 30.0, 14.0));
    let (_, h_classic) = surface_size(&classic, pages::LYRICS_W, pages::PAGE_H, 1.0, 1920);
    assert_eq!(h_float, h_classic + crate::island::FLOATING_TOP_GAP.ceil() as i32);
}

#[test]
fn turning_pomodoro_off_stops_it() {
    let old = Settings::default();
    let mut new = Settings::default();
    new.pages.pomodoro = false;
    assert!(settings_effects(&old, &new, PageKind::Music).pomodoro_stop);
}

#[test]
fn leave_watchdog_runs_when_open_free_or_peek_hovered() {
    assert!(!should_poll_leave(false, false, true, false, false));
    assert!(!should_poll_leave(false, true, true, false, false));
    assert!(should_poll_leave(false, true, true, false, true));
    assert!(should_poll_leave(true, true, true, false, false));
    assert!(should_poll_leave(true, false, true, false, false));
    assert!(!should_poll_leave(true, true, false, false, false));
    assert!(!should_poll_leave(true, false, true, true, false));
}
