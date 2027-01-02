//! Trang Nhạc (mục 5.6 của thiết kế): ảnh bìa, tiêu đề và nghệ sĩ, thanh
//! tiến trình cho phép tua, trước / tạm dừng / tiếp theo, nút lời bài hát và
//! âm lượng chính khi di chuột qua biểu tượng loa. Vẽ trên toàn bộ phần thân
//! (phần đầu trang nằm trên) theo bố cục của `core::music_layout`; ở chế độ
//! Lời bài hát sẽ chiếm cột bên trái.

use crate::commands::{Command, MediaCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::{AppState, LyricsState, LyricsStatus, RecognizeState};
use crate::ui::{wid, PillStyle, Ui};
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::music_layout::{fmt_times, layout, mute_command, skip_target, video_layout, volume_command, Layout, SKIP_S};
use notchneik_core::nowplaying::video_line;
use notchneik_core::spring::Spring;
use notchneik_core::timeline::Timeline;

// Văn bản giao diện (D111).
const NOTHING_PLAYING: Text = Text::new("Nothing playing", "Không có nhạc đang phát");
const OPEN_MUSIC_HUB: Text = Text::new("Open Music Hub", "Mở Music Hub");
const LISTENING: Text = Text::new("Listening…", "Đang nghe…");
const NO_MATCH: Text = Text::new("No match found", "Không tìm thấy bài hát");

/// Các nút tua nhanh/lùi trong video, dùng chung cho mọi ngôn ngữ.
const BACK: &str = "−10";
const FORWARD: &str = "+10";

/// Cỡ chữ cho tên nghệ sĩ và album.
const ARTIST_SIZE: f32 = 11.5;
/// Bo góc ảnh bìa và tỷ lệ thu phóng khi tạm dừng.
const ART_RADIUS: f32 = 12.0;
const ART_PAUSED_SCALE: f32 = 0.94;
/// Độ dày của thanh tiến trình và thanh trượt âm lượng.
const BAR_THICK: f32 = 4.0;

/// Trạng thái hoạt ảnh của trang, nằm trong `PageUiState`.
#[derive(Clone, Debug)]
pub struct MusicUi {
    /// 0 = chỉ hiện biểu tượng loa, 1 = thanh trượt âm lượng đã mở ra.
    volume_reveal: Spring,
    /// Tỷ lệ ảnh bìa (1 khi đang phát, nhỏ hơn khi tạm dừng).
    art_scale: Spring,
    last_t: f64,
}

impl Default for MusicUi {
    fn default() -> Self {
        Self {
            volume_reveal: Spring::smooth(0.0),
            art_scale: Spring::smooth(1.0),
            last_t: 0.0,
        }
    }
}

/// Khung ảnh bìa và bán kính bo góc của trang Nhạc/Video tại `body` (dùng cho hiệu ứng bay chuyển tiếp).
pub fn open_art_rect(st: &AppState, body: Rect, lyrics_mode: bool) -> Option<(Rect, f32)> {
    let m = st.media.as_ref()?;
    m.art.as_ref()?;
    let video = !lyrics_mode && m.is_video();
    let l = if video { video_layout(body) } else { layout(body, lyrics_mode) };
    let scale = if m.is_playing() { 1.0 } else { ART_PAUSED_SCALE };
    let r = Rect::from_center(l.art.center(), l.art.w * scale, l.art.h * scale);
    Some((r, ART_RADIUS))
}

/// Vẽ trang trên `body` và xử lý đầu vào. `lyrics_mode`: cột bên trái của
/// chế độ Lời bài hát.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect, lyrics_mode: bool) {
    let now = ui.now;
    // Ở chế độ Lời bài hát không đủ chỗ cho ảnh thu nhỏ đầy đủ hoặc nút ±10 s.
    let video = !lyrics_mode && st.media.as_ref().is_some_and(|m| m.is_video());
    let l = if video { video_layout(body) } else { layout(body, lyrics_mode) };
    let mu = &mut st.ui.music;
    let dt = if mu.last_t == 0.0 {
        0.0
    } else {
        (now - mu.last_t).clamp(0.0, 0.1) as f32
    };
    mu.last_t = now;

    let Some(m) = st.media.as_ref() else {
        mu.art_scale.snap(1.0);
        mu.volume_reveal.snap(0.0);
        draw_nothing(ui, st, body, lyrics_mode);
        return;
    };
    let mut cmds = Vec::new();

    // --- ảnh bìa
    mu.art_scale.set_target(if m.is_playing() { 1.0 } else { ART_PAUSED_SCALE });
    mu.art_scale.step(dt);
    if !mu.art_scale.is_settled() {
        ui.request_anim();
    }
    let art_r = Rect::from_center(l.art.center(), l.art.w * mu.art_scale.value, l.art.h * mu.art_scale.value);
    if !st.hide_music_art {
        match &m.art {
            Some(img) => {
                if m.is_playing() {
                    ui.c.fill_circle_glow(art_r.center(), art_r.w.max(art_r.h) * 0.72, img.accent_color().with_alpha(0.28));
                }
                ui.c.fill_rrect(art_r.offset(0.0, 3.0), ART_RADIUS, Color::black(0.28));
                ui.c.image(img, art_r, ART_RADIUS);
                ui.c.stroke_rrect(art_r.inset(0.5, 0.5), ART_RADIUS - 0.5, Color::white(0.16), 1.0);
            }
            None => {
                ui.c.fill_rrect(art_r, ART_RADIUS, palette::SURFACE);
                ui.c.stroke_rrect(art_r.inset(0.5, 0.5), ART_RADIUS - 0.5, Color::white(0.13), 1.0);
                ui.c.icon(Icon::Music, Rect::from_center(art_r.center(), 26.0, 26.0), palette::TEXT_DIM);
            }
        }
    }

    // --- văn bản + thanh nhịp điệu nhỏ khi đang phát
    let playing = m.is_playing();
    let title_r = if playing {
        let eq_color = m.art_color.unwrap_or(palette::AURORA_CYAN);
        let bars = notchneik_core::equalizer::heights(now, true, 5);
        let eq_w = 18.0;
        let eq_h = 11.0;
        let eq_x = l.title.right() - eq_w;
        let eq_bottom = l.title.y + 14.0;
        for (i, h) in bars.into_iter().enumerate() {
            let bh = (h * eq_h).max(2.0);
            let bx = eq_x + i as f32 * 3.8;
            ui.c.fill_rrect(Rect::new(bx, eq_bottom - bh, 2.2, bh), 1.1, eq_color);
        }
        ui.request_live_fps(16.0);
        Rect::new(l.title.x, l.title.y, (l.title.w - eq_w - 6.0).max(0.0), l.title.h)
    } else {
        l.title
    };
    ui.c.text(&m.title, title_r, &TextStyle::headline().color(palette::TEXT));
    let artist_line = if video {
        // Không có tiêu đề, tên ứng dụng đã nằm ở dòng đầu tiên.
        video_line(&m.artist, if m.untitled { "" } else { &m.app_name })
    } else if m.album.trim().is_empty() {
        m.artist.clone()
    } else {
        format!("{} - {}", m.artist, m.album)
    };
    ui.c.text(&artist_line, l.artist, &TextStyle::new(ARTIST_SIZE).color(palette::TEXT_DIM));

    // --- thanh tiến trình và thời gian (chỉ khi biết thời lượng)
    if m.timeline.has_duration() {
        let bar = Rect::new(l.bar.x, l.bar.center().y - BAR_THICK / 2.0, l.bar.w, BAR_THICK);
        let fill = m.art_color.unwrap_or(palette::AURORA_SKY);
        let scrub = ui.progress_bar(wid("music.bar"), bar, m.timeline.progress_at(now), fill, m.can_seek);
        // Trong khi kéo, thời gian chạy theo vị trí con trỏ kéo.
        let shown = match scrub.held {
            Some(f) => Timeline::new(f as f64 * m.timeline.duration_s, m.timeline.duration_s, now, false),
            None => m.timeline,
        };
        let (elapsed, remaining) = fmt_times(&shown, now);
        let times = TextStyle::caption().tabular().color(palette::TEXT_DIM);
        ui.c.text(&elapsed, l.elapsed, &times);
        ui.c.text(&remaining, l.remaining, &times.right());
        if let Some(f) = scrub.released {
            cmds.push(Command::Media(MediaCmd::Seek(f as f64 * m.timeline.duration_s)));
        }
        if m.is_playing() && scrub.held.is_none() {
            // Chỉ vẽ những khung hình làm thanh di chuyển hoặc đổi giây (O7).
            ui.request_live_fps(notchneik_core::music_layout::progress_fps(bar.w, m.timeline.duration_s));
        }
    }

    // --- điều khiển phát: các nút viên giống Pomodoro (D132); nút phát là
    // hành động chính, mang màu của ảnh bìa.
    let skip = |on: bool| if on { PillStyle::Neutral } else { PillStyle::Disabled };
    if ui.pill(wid("music.prev"), l.prev, "", Some(Icon::Prev), skip(m.can_prev)).clicked && m.can_prev {
        cmds.push(Command::Media(MediaCmd::Prev));
    }
    let play_icon = if m.is_playing() { Icon::Pause } else { Icon::Play };
    if m.can_play_pause && m.is_playing() {
        let glow = m.art_color.unwrap_or(palette::AURORA_SKY);
        ui.c.fill_circle_glow(l.play.center(), l.play.w * 0.62, glow.with_alpha(0.24));
    }
    let play_style = if m.can_play_pause { PillStyle::Cta } else { PillStyle::Disabled };
    if ui.pill(wid("music.play"), l.play, "", Some(play_icon), play_style).clicked && m.can_play_pause {
        cmds.push(Command::Media(MediaCmd::PlayPause));
    }
    // Với video, nút "tiếp theo" nhường chỗ cho thanh trượt âm lượng
    // khi đang mở ra: mờ dần đi và không bấm được.
    let covered = if video && st.volume.known {
        mu.volume_reveal.value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if covered > 0.02 {
        let icon = Rect::from_center(l.next.center(), 13.0, 13.0);
        let color = if m.can_next { palette::TEXT } else { palette::DISABLED };
        ui.c.with_alpha(1.0 - covered, |c| {
            c.fill_rrect(l.next, l.next.h / 2.0, palette::SURFACE);
            c.icon(Icon::Next, icon, color);
        });
    } else if ui.pill(wid("music.next"), l.next, "", Some(Icon::Next), skip(m.can_next)).clicked && m.can_next {
        cmds.push(Command::Media(MediaCmd::Next));
    }
    if video {
        for (id, r, label, delta) in [("music.back", l.back, BACK, -SKIP_S), ("music.forward", l.forward, FORWARD, SKIP_S)] {
            let to = skip_target(&m.timeline, now, delta).filter(|_| m.can_seek);
            if ui.pill(wid(id), r, label, None, skip(to.is_some())).clicked {
                cmds.extend(to.map(|s| Command::Media(MediaCmd::Seek(s))));
            }
        }
    }

    // --- mở cửa sổ / tab trình duyệt đang phát
    if l.open_btn.w > 0.0
        && ui
            .pill(wid("music.open"), l.open_btn, "", Some(Icon::Open), PillStyle::Utility)
            .clicked
    {
        cmds.push(Command::ShowMediaWindow);
    }

    // --- lời bài hát
    let lyrics_style = lyrics_button_style(st.settings.lyrics_mode, &st.lyrics, &m.track_key);
    if ui
        .pill(wid("music.lyrics"), l.lyrics_btn, "", Some(Icon::Lyrics), lyrics_style)
        .clicked
    {
        cmds.push(Command::ToggleLyricsMode);
    }

    // --- âm lượng
    if l.volume_btn.w > 0.0 {
        draw_volume(ui, st, &l, &mut cmds, dt);
    }

    // --- mở cửa sổ Music Hub (nằm cạnh phía ngoài nút âm lượng)
    if l.hub_btn.w > 0.0
        && ui
            .pill(
                wid("music.hub"),
                l.hub_btn,
                "",
                Some(Icon::Expand),
                PillStyle::UtilityAccent(palette::AURORA_SKY),
            )
            .clicked
    {
        cmds.push(Command::OpenMusicHub);
    }

    // --- nhận diện bài hát (góc trên bên phải) + thanh kết quả cạnh dưới
    if l.recognize_btn.w > 0.0 {
        let is_listening = matches!(st.recognize, RecognizeState::Listening { .. });
        let col = if is_listening { palette::AURORA_CYAN } else { palette::TEXT_DIM };
        if ui
            .icon_button(wid("music.recognize"), l.recognize_btn, Icon::Search, col, 12.5)
            .clicked
        {
            cmds.push(Command::RecognizeSong);
        }
    }
    if !matches!(st.recognize, RecognizeState::Idle) {
        draw_recognize_strip(ui, &st.recognize, st.now, l.recognize_bar, &mut cmds);
    }

    st.cmds.extend(cmds);
}

/// Biểu tượng loa và khi di chuột qua sẽ hiện thanh trượt âm lượng bên trái.
fn draw_volume(ui: &mut Ui, st: &mut AppState, l: &Layout, cmds: &mut Vec<Command>, dt: f32) {
    let v = st.volume;
    let mu = &mut st.ui.music;
    let dragging = ui.input.down && ui.input.pressed_id == Some(wid("music.volume.slider"));
    let hovered = dragging || ui.hovered(l.volume_btn) || (mu.volume_reveal.value > 0.5 && ui.hovered(l.volume_slider.inset(-8.0, -10.0)));
    mu.volume_reveal.set_target(if hovered { 1.0 } else { 0.0 });
    mu.volume_reveal.step(dt);
    if !mu.volume_reveal.is_settled() {
        ui.request_anim();
    }
    let reveal = mu.volume_reveal.value.clamp(0.0, 1.0);
    let icon = if v.muted || v.level <= 0.001 {
        Icon::VolumeMute
    } else if v.level < 0.5 {
        Icon::VolumeLow
    } else {
        Icon::Volume
    };
    let style = if v.known { PillStyle::Utility } else { PillStyle::Disabled };
    // Nhấp vào loa để tắt hoặc bật lại tiếng, giống trong Windows.
    if ui.pill(wid("music.volume"), l.volume_btn, "", Some(icon), style).clicked {
        if let Some(muted) = mute_command(v.known, v.muted) {
            cmds.push(Command::SetMute(muted));
        }
    }
    if reveal > 0.02 && v.known {
        let slider = Rect::new(
            l.volume_slider.x,
            l.volume_slider.center().y - BAR_THICK / 2.0,
            l.volume_slider.w,
            BAR_THICK,
        );
        let prev_alpha = ui.c.alpha();
        ui.c.set_alpha(prev_alpha * reveal);
        // Khi tắt tiếng, mức âm lượng vẫn giữ nguyên nhưng mờ đi, giống trong Windows.
        let fill = if v.muted { palette::TEXT_FAINT } else { palette::TEXT };
        let scrub = ui.progress_bar(wid("music.volume.slider"), slider, v.level, fill, true);
        ui.c.set_alpha(prev_alpha);
        if let Some(f) = volume_command(scrub.held.or(scrub.released), v.level) {
            cmds.push(Command::SetVolume(f));
        }
    }
}

fn draw_recognize_strip(ui: &mut Ui, rec: &RecognizeState, now: f64, r: Rect, cmds: &mut Vec<Command>) {
    ui.c.fill_rrect(r, 11.0, palette::SURFACE);
    ui.c.stroke_rrect(r.inset(0.5, 0.5), 10.5, Color::white(0.14), 1.0);
    match rec {
        RecognizeState::Idle => {}
        RecognizeState::Listening { started_at } => {
            let secs = (now - *started_at).clamp(0.0, 99.0).floor() as u32;
            let pulse = 0.5 + 0.5 * ((now * 5.0).sin() * 0.5 + 0.5) as f32;
            ui.c.fill_circle(Point::new(r.x + 11.0, r.center().y), 3.2, palette::AURORA_CYAN.with_alpha(pulse));
            let label = format!("{LISTENING} ({secs}s)");
            ui.c.text(
                &label,
                Rect::new(r.x + 20.0, r.y, (r.w - 40.0).max(20.0), r.h),
                &TextStyle::new(10.5).weight(Weight::Semibold).color(palette::AURORA_CYAN),
            );
            ui.request_live_fps(10.0);
        }
        RecognizeState::Found(track) => {
            let summary = if track.artist.is_empty() {
                track.title.clone()
            } else {
                format!("{} — {}", track.title, track.artist)
            };
            let actions_w = if track.song_link.is_empty() { 40.0 } else { 58.0 };
            ui.c.text(
                &summary,
                Rect::new(r.x + 8.0, r.y, (r.w - 12.0 - actions_w).max(20.0), r.h),
                &TextStyle::new(10.5).weight(Weight::Semibold).color(palette::TEXT),
            );
            let mut ax = r.right() - 20.0;
            let ay = r.center().y - 9.0;
            if ui
                .icon_button(
                    wid("music.rec.close"),
                    Rect::new(ax, ay, 18.0, 18.0),
                    Icon::Close,
                    palette::TEXT_DIM,
                    10.5,
                )
                .clicked
            {
                cmds.push(Command::DismissRecognizedSong);
            }
            ax -= 18.0;
            if ui
                .icon_button(
                    wid("music.rec.copy"),
                    Rect::new(ax, ay, 18.0, 18.0),
                    Icon::Copy,
                    palette::TEXT,
                    10.5,
                )
                .clicked
            {
                cmds.push(Command::CopyText(summary));
            }
            if !track.song_link.is_empty() {
                ax -= 18.0;
                if ui
                    .icon_button(
                        wid("music.rec.open"),
                        Rect::new(ax, ay, 18.0, 18.0),
                        Icon::Open,
                        palette::AURORA_SKY,
                        10.5,
                    )
                    .clicked
                {
                    cmds.push(Command::OpenUrl(track.song_link.clone()));
                }
            }
        }
        RecognizeState::NotFound => {
            ui.c.text(
                &NO_MATCH,
                Rect::new(r.x + 8.0, r.y, (r.w - 50.0).max(20.0), r.h),
                &TextStyle::new(10.5).color(palette::TEXT_DIM),
            );
            let ay = r.center().y - 9.0;
            if ui
                .icon_button(
                    wid("music.rec.retry"),
                    Rect::new(r.right() - 38.0, ay, 18.0, 18.0),
                    Icon::Reset,
                    palette::TEXT,
                    10.5,
                )
                .clicked
            {
                cmds.push(Command::RecognizeSong);
            }
            if ui
                .icon_button(
                    wid("music.rec.close"),
                    Rect::new(r.right() - 20.0, ay, 18.0, 18.0),
                    Icon::Close,
                    palette::TEXT_DIM,
                    10.5,
                )
                .clicked
            {
                cmds.push(Command::DismissRecognizedSong);
            }
        }
        RecognizeState::Error(msg) => {
            ui.c.text(
                msg,
                Rect::new(r.x + 8.0, r.y, (r.w - 50.0).max(20.0), r.h),
                &TextStyle::new(10.0).color(palette::RED),
            );
            let ay = r.center().y - 9.0;
            if ui
                .icon_button(
                    wid("music.rec.retry"),
                    Rect::new(r.right() - 38.0, ay, 18.0, 18.0),
                    Icon::Reset,
                    palette::TEXT,
                    10.5,
                )
                .clicked
            {
                cmds.push(Command::RecognizeSong);
            }
            if ui
                .icon_button(
                    wid("music.rec.close"),
                    Rect::new(r.right() - 20.0, ay, 18.0, 18.0),
                    Icon::Close,
                    palette::TEXT_DIM,
                    10.5,
                )
                .clicked
            {
                cmds.push(Command::DismissRecognizedSong);
            }
        }
    }
}

fn lyrics_button_style(lyrics_mode: bool, lyrics: &LyricsState, track_key: &str) -> PillStyle {
    let found = lyrics.status == LyricsStatus::Found && lyrics.track_key == track_key && lyrics.lyrics.is_some();
    if lyrics_mode || found {
        PillStyle::UtilityAccent(palette::AURORA_SKY)
    } else {
        PillStyle::Utility
    }
}

/// Khi không có trình phát: biểu tượng, "Nothing playing" và nút nổi bật "Mở Music Hub" căn giữa bên dưới.
fn draw_nothing(ui: &mut Ui, st: &mut AppState, body: Rect, lyrics_mode: bool) {
    let w = if lyrics_mode {
        notchneik_core::music_layout::LYRICS_SPLIT_X
    } else {
        body.w
    };
    let cx = body.x + w * 0.5;
    let content_top = body.y + super::HEADER_H;
    let content_bottom = body.bottom() - super::DOTS_H;
    let content_h = (content_bottom - content_top).max(0.0);

    const BADGE_R: f32 = 18.0;
    const GAP_BADGE_TEXT: f32 = 6.0;
    const TEXT_H: f32 = 20.0;
    const GAP_TEXT_BTN: f32 = 8.0;
    const BTN_H: f32 = 30.0;
    const STACK_H: f32 = BADGE_R * 2.0 + GAP_BADGE_TEXT + TEXT_H + GAP_TEXT_BTN + BTN_H;

    let start_y = content_top + (content_h - STACK_H) * 0.5 - 1.0;
    let badge_c = Point::new(cx, start_y + BADGE_R);
    let text_y = start_y + BADGE_R * 2.0 + GAP_BADGE_TEXT;
    let btn_cy = text_y + TEXT_H + GAP_TEXT_BTN + BTN_H * 0.5;

    ui.c.fill_circle_glow(badge_c, 28.0, palette::AURORA_SKY.with_alpha(0.18));
    ui.c.fill_circle(badge_c, BADGE_R, palette::AURORA_SKY.with_alpha(0.14));
    ui.c.stroke_circle(badge_c, BADGE_R - 0.5, palette::AURORA_SKY.with_alpha(0.30), 1.0);
    ui.c.icon(Icon::Music, Rect::from_center(badge_c, 18.0, 18.0), palette::AURORA_SKY);
    ui.c.text(
        &NOTHING_PLAYING,
        Rect::new(body.x, text_y, w, TEXT_H),
        &TextStyle::headline().weight(Weight::Medium).color(palette::TEXT_DIM).center(),
    );
    let hub_r = Rect::from_center(Point::new(cx, btn_cy), 152.0, BTN_H);
    if ui
        .pill(
            wid("music.hub"),
            hub_r,
            &OPEN_MUSIC_HUB,
            Some(Icon::Expand),
            PillStyle::Gradient(Color::hex(0x2563EB), Color::hex(0x6366F1)),
        )
        .clicked
    {
        st.cmds.push(Command::OpenMusicHub);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchneik_core::lrc::Lyrics;

    #[test]
    fn lyrics_button_turns_blue_when_open_or_when_lrc_is_found() {
        let is_sky = |s: PillStyle| matches!(s, PillStyle::UtilityAccent(c) if c == palette::AURORA_SKY);
        let is_plain = |s: PillStyle| matches!(s, PillStyle::Utility);

        let empty = LyricsState::default();
        assert!(is_sky(lyrics_button_style(true, &empty, "a")));
        assert!(is_plain(lyrics_button_style(false, &empty, "a")));

        let found = LyricsState {
            track_key: "a".into(),
            status: LyricsStatus::Found,
            lyrics: Some(Lyrics::plain("hello")),
            source: "LRCLIB".into(),
            ..Default::default()
        };
        assert!(is_sky(lyrics_button_style(false, &found, "a")));
        assert!(is_plain(lyrics_button_style(false, &found, "b")));

        for status in [
            LyricsStatus::Idle,
            LyricsStatus::Loading,
            LyricsStatus::Instrumental,
            LyricsStatus::NotFound,
        ] {
            let st = LyricsState {
                track_key: "a".into(),
                status,
                lyrics: None,
                source: String::new(),
                ..Default::default()
            };
            assert!(is_plain(lyrics_button_style(false, &st, "a")));
        }
    }
}
