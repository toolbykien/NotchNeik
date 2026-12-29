//! Mục Cài đặt: Quay/Chụp màn hình (tách rõ 2 nhóm Chụp màn hình và Quay màn hình).

use super::{dropdown, link_button, row, segmented, switch_row, toggle_switch, Ctl, Panel, RowKind, SWITCH_W};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::services::capture_helper::CaptureHelperState;
use crate::services::hotkey::{self, HotkeySlot};
use crate::services::ocr::{self, OcrDownloadProgress, OcrLangPack};
use crate::services::recorder;
use crate::settings_window::SettingsAction;
use crate::ui::{wid, wid_n, CursorKind, Ui};
use notchneik_core::capture::hotkey::{format_combo_display, is_single_key_combo, normalize_combo, HotkeyStatus};
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::settings::{Settings, DEFAULT_HOTKEY_CAPTURE, DEFAULT_HOTKEY_WITH_NOTCH};
use notchneik_core::updater::format_bytes;
use notchneik_core::{t, tf};

fn group_banner(ui: &mut Ui, ctl: &Ctl, p: &mut Panel, icon: Icon, accent: Color, title: &str, with_divider: bool) {
    let c = ctl.c();
    let x = p.x + super::BENTO_PAD;
    let w = p.w - 2.0 * super::BENTO_PAD;
    if with_divider {
        p.y += 10.0;
        ui.c.fill_rect(Rect::new(x, p.y, w, 1.0), c.separator);
        p.y += 16.0;
    }
    let badge = Rect::new(x, p.y, 28.0, 28.0);
    ui.c.fill_rrect(badge, 9.0, accent.with_alpha(0.16));
    ui.c.stroke_rrect(badge.inset(0.5, 0.5), 8.5, accent.with_alpha(0.30), 1.0);
    ui.c.icon(icon, Rect::from_center(badge.center(), 14.5, 14.5), accent);
    ui.c.text(
        title,
        Rect::new(badge.right() + 10.0, p.y + 4.0, (w - 38.0).max(40.0), 20.0),
        &TextStyle::new(14.5).weight(Weight::Bold).color(c.text),
    );
    p.y += 36.0;
    p.after_card = false;
}

fn shorten_path_start(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_string();
    }
    let tail: String = path.chars().skip(count.saturating_sub(max_chars.saturating_sub(1))).collect();
    format!("…{tail}")
}

/// `recording`: `None` = không ghi; `Some(0)` = ghi phím chụp ẩn Notch; `Some(1)` = ghi phím chụp kèm Notch.
#[allow(clippy::too_many_arguments)]
pub(super) fn capture_section(
    ui: &mut Ui,
    ctl: &mut Ctl,
    p: &mut Panel,
    s: &mut Settings,
    ocr_download: &Option<OcrDownloadProgress>,
    helper_state: CaptureHelperState,
    recording: &mut Option<u8>,
) {
    let c = ctl.c();

    // =========================================================================
    // NHÓM 1: CHỤP MÀN HÌNH
    // =========================================================================
    group_banner(ui, ctl, p, Icon::Camera, c.selected, t!("Screenshot", "Chụp màn hình"), false);

    // --- 1.1. Phím tắt toàn cục ---
    p.header(ui, ctl, t!("Global hotkeys", "Phím tắt toàn cục"));
    let hk_rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine, RowKind::Plain]);

    for (slot_idx, (title, sub, combo_ref, default_combo, slot)) in [
        (
            0u8,
            (
                t!("Take screenshot (hide Notch)", "Chụp màn hình (ẩn Notch)"),
                t!(
                    "Temporarily hides the notch before capturing",
                    "Tạm ẩn Notch trước khi chụp toàn màn hình"
                ),
                &mut s.capture.hotkey_capture,
                DEFAULT_HOTKEY_CAPTURE,
                HotkeySlot::HideNotch,
            ),
        ),
        (
            1u8,
            (
                t!("Take screenshot (with Notch)", "Chụp màn hình (kèm Notch)"),
                t!("Includes the notch in the screenshot", "Giữ nguyên Notch trong ảnh chụp"),
                &mut s.capture.hotkey_with_notch,
                DEFAULT_HOTKEY_WITH_NOTCH,
                HotkeySlot::WithNotch,
            ),
        ),
    ] {
        let r = hk_rows[slot_idx as usize];
        let is_rec = *recording == Some(slot_idx);
        let status = hotkey::probe_status(combo_ref, slot);
        let right = row(ui, r, Some((Icon::Camera, c.selected)), title, Some(sub), 210.0, c);

        // Chấm trạng thái khả dụng (xanh lá = sẵn sàng, đỏ = bị app khác chiếm).
        let dot_c = Point::new(right.x + 8.0, right.center().y);
        let dot_col = match status {
            HotkeyStatus::Available => palette::GREEN,
            HotkeyStatus::Occupied => palette::RED,
        };
        ui.c.fill_circle(dot_c, 4.0, dot_col);

        // Nút ghi phím tắt dạng viên thuốc `.pill-btn`.
        let btn_r = Rect::new(right.x + 22.0, right.center().y - 14.0, 148.0, 28.0);
        let resp = ui.interact(wid_n("set.cap.hk", u64::from(slot_idx)), btn_r, CursorKind::Hand);
        let label = if is_rec {
            t!("Press a key…", "Nhấn tổ hợp phím…").to_string()
        } else if combo_ref.trim().is_empty() {
            t!("Unassigned", "Chưa gán").to_string()
        } else {
            format_combo_display(combo_ref)
        };
        let bg = if is_rec {
            c.selected.with_alpha(0.22)
        } else if resp.hovered {
            c.hover
        } else {
            Color::rgba(c.card.r, c.card.g, c.card.b, 0.55)
        };
        ui.c.fill_rrect(btn_r, btn_r.h / 2.0, bg);
        ui.c.stroke_rrect(
            btn_r.inset(0.5, 0.5),
            btn_r.h / 2.0 - 0.5,
            if is_rec { c.selected } else { c.border },
            1.0,
        );
        ui.c.text(
            &label,
            btn_r,
            &TextStyle::new(11.5)
                .weight(if is_rec { Weight::Semibold } else { Weight::Medium })
                .color(if is_rec { c.selected } else { c.text })
                .center(),
        );
        if resp.clicked {
            *recording = if is_rec { None } else { Some(slot_idx) };
            ctl.action = Some(SettingsAction::SetHotkeyRecording(recording.is_some()));
        }

        // Nút đặt lại về tổ hợp phím mặc định (chỉ hiện khi đã thay đổi).
        let modified = normalize_combo(combo_ref).as_deref() != Some(default_combo);
        if modified {
            let rst_r = Rect::new(btn_r.right() + 6.0, right.center().y - 12.0, 24.0, 24.0);
            let rst_resp = ui.interact(wid_n("set.cap.hkrst", u64::from(slot_idx)), rst_r, CursorKind::Hand);
            if rst_resp.hovered {
                ui.c.fill_circle(rst_r.center(), 11.0, c.hover);
            }
            ui.c.icon(
                Icon::Reset,
                Rect::from_center(rst_r.center(), 11.0, 11.0),
                if rst_resp.hovered { c.selected } else { c.text2 },
            );
            if rst_resp.clicked {
                *combo_ref = default_combo.to_string();
                if *recording == Some(slot_idx) {
                    *recording = None;
                    ctl.action = Some(SettingsAction::SetHotkeyRecording(false));
                }
            }
        }
    }

    // Hàng chú thích trạng thái + nút Chụp ngay.
    let legend_r = hk_rows[2];
    ui.c.fill_circle(Point::new(legend_r.x + 18.0, legend_r.center().y), 3.5, palette::GREEN);
    ui.c.text(
        t!("Available", "Sẵn sàng"),
        Rect::new(legend_r.x + 28.0, legend_r.y, 90.0, legend_r.h),
        &TextStyle::new(11.0).color(c.text2),
    );
    ui.c.fill_circle(Point::new(legend_r.x + 114.0, legend_r.center().y), 3.5, palette::RED);
    ui.c.text(
        t!("Occupied", "Đang bị chiếm"),
        Rect::new(legend_r.x + 124.0, legend_r.y, 120.0, legend_r.h),
        &TextStyle::new(11.0).color(c.text2),
    );
    let now_slot = Rect::new(legend_r.right() - 128.0, legend_r.center().y - 13.0, 114.0, 26.0);
    if link_button(ui, ctl, wid("set.cap.now"), now_slot, t!("Capture now", "Chụp ngay")) {
        ctl.action = Some(SettingsAction::StartCaptureNow);
    }

    // --- 1.2. Hỗ trợ cửa sổ quyền Admin (chỉ hiện và cần UAC khi chụp bằng 1 phím đơn) ---
    let show_admin = is_single_key_combo(&s.capture.hotkey_capture) || is_single_key_combo(&s.capture.hotkey_with_notch);
    if show_admin {
        let admin_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
        let admin_sub = match helper_state {
            CaptureHelperState::Connected => t!("Active: elevated capture helper is connected", "Đã có quyền Admin"),
            CaptureHelperState::Busy => t!("Configuring helper in Task Scheduler…", "Đang thiết lập tiến trình phụ"),
            CaptureHelperState::Waiting => t!(
                "Waiting for helper process (connects on logon or reinstall)",
                "Đang chờ tiến trình phụ"
            ),
            CaptureHelperState::NotElevated => t!(
                "Helper connected without administrator privileges",
                "Tiến trình phụ chưa có quyền Admin"
            ),
            CaptureHelperState::Off => t!(
                "Needs UAC once for single-key capture over admin windows",
                "Cần UAC (hỏi 1 lần) để chụp bằng 1 phím trên cửa sổ quyền Admin"
            ),
        };
        let icon_col = match helper_state {
            CaptureHelperState::Connected => palette::GREEN,
            CaptureHelperState::NotElevated | CaptureHelperState::Waiting => palette::ORANGE,
            _ => c.selected,
        };
        let slot = row(
            ui,
            admin_rows[0],
            Some((Icon::Bolt, icon_col)),
            t!("Capture over administrator windows", "Hỗ trợ chụp cửa sổ quyền Admin"),
            Some(admin_sub),
            SWITCH_W,
            c,
        );
        let shown_on = s.capture.admin_helper || helper_state == CaptureHelperState::Connected;
        if let Some(next) = toggle_switch(ui, ctl, wid("set.cap.admin"), slot, shown_on) {
            if helper_state != CaptureHelperState::Busy {
                ctl.action = Some(SettingsAction::SetCaptureAdminHelper(next));
            }
        }
        if s.capture.admin_helper && matches!(helper_state, CaptureHelperState::Waiting | CaptureHelperState::NotElevated) {
            let fix_rows = p.card(ui, ctl, &[RowKind::Plain]);
            let fix_slot = row(
                ui,
                fix_rows[0],
                None,
                t!(
                    "If you moved the .exe, reinstall the helper task",
                    "Nếu bạn đã di chuyển tệp .exe, hãy cài lại tác vụ"
                ),
                None,
                136.0,
                c,
            );
            if link_button(ui, ctl, wid("set.cap.admin.reinstall"), fix_slot, t!("Reinstall", "Cài lại")) {
                ctl.action = Some(SettingsAction::SetCaptureAdminHelper(true));
            }
        }
    }

    // --- 1.3. Lưu ảnh ---
    p.header(ui, ctl, t!("Saving", "Lưu ảnh"));
    let save_rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        save_rows[0],
        "set.cap.shelf",
        Some((Icon::Tray, c.selected)),
        t!("Add saved screenshots to Shelf", "Tự đưa ảnh đã lưu lên Kệ tệp"),
        Some(t!(
            "Automatically places saved PNG files onto the Shelf",
            "Tự động thêm tệp PNG vừa lưu vào Kệ tệp để chia sẻ nhanh"
        )),
        &mut s.capture.add_to_shelf,
    );

    // --- 1.4. Nhận diện chữ (OCR cục bộ — PaddleOCR v5) ---
    p.header(ui, ctl, t!("Local OCR (PaddleOCR v5)", "Nhận diện chữ (OCR cục bộ)"));
    let mut kinds = vec![RowKind::Plain];
    for _ in OcrLangPack::ALL {
        kinds.push(RowKind::TwoLine);
    }
    let ocr_rows = p.card(ui, ctl, &kinds);

    let lang_slot = row(
        ui,
        ocr_rows[0],
        Some((Icon::ScanText, c.selected)),
        t!("Default OCR language", "Ngôn ngữ OCR mặc định"),
        None,
        196.0,
        c,
    );
    let opts = [
        t!("Auto", "Tự động"),
        t!("Vi / En", "Việt · Anh"),
        t!("CJK / JP", "Trung · Nhật"),
        t!("Korean", "Tiếng Hàn"),
        t!("Cyrillic", "Nga / Cyrillic"),
        t!("Thai", "Tiếng Thái"),
    ];
    let codes = ["auto", "vi", "cjk", "ko", "cyr", "th"];
    let cur_idx = codes.iter().position(|&k| k == s.capture.ocr_lang).unwrap_or(0);
    if let Some(new_idx) = dropdown(ui, ctl, wid("set.cap.ocrlang"), lang_slot, &opts, cur_idx) {
        if let Some(&code) = codes.get(new_idx) {
            s.capture.ocr_lang = code.to_string();
        }
    }

    let dl_active = ocr_download.as_ref().filter(|d| !d.done && d.error.is_none());
    for (i, pack) in OcrLangPack::ALL.iter().enumerate() {
        let installed = ocr::is_pack_installed(*pack);
        let is_dl = dl_active.is_some_and(|d| d.pack == *pack);
        let size_lbl = format_bytes(pack.approx_size_bytes());
        let sub = if is_dl {
            let d = dl_active.unwrap();
            let pct = if d.total_bytes > 0 {
                ((d.downloaded_bytes as f64 / d.total_bytes as f64) * 100.0).round() as u32
            } else {
                0
            };
            tf!(
                "Downloading… {}% ({} / {})",
                "Đang tải… {}% ({} / {})",
                pct,
                format_bytes(d.downloaded_bytes),
                format_bytes(d.total_bytes)
            )
        } else if installed {
            tf!("Installed (~{})", "Đã cài đặt (~{})", size_lbl)
        } else {
            tf!("Not installed (~{})", "Chưa cài đặt (~{})", size_lbl)
        };
        let slot = row(
            ui,
            ocr_rows[i + 1],
            Some((Icon::File, if installed { palette::GREEN } else { c.text2 })),
            pack.label(),
            Some(&sub),
            106.0,
            c,
        );
        if is_dl {
            let d = dl_active.unwrap();
            let frac = if d.total_bytes > 0 {
                (d.downloaded_bytes as f64 / d.total_bytes as f64).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let bar = Rect::new(slot.x, slot.center().y - 3.0, slot.w - 4.0, 6.0);
            ui.c.fill_rrect(bar, 3.0, c.text2.with_alpha(0.18));
            ui.c.fill_rrect_gradient(
                Rect::new(bar.x, bar.y, (bar.w * frac).max(5.0), bar.h),
                3.0,
                palette::AURORA_CYAN,
                c.selected,
                true,
            );
        } else if installed {
            if link_button(ui, ctl, wid_n("set.cap.ocrdel", i as u64), slot, t!("Remove", "Xóa")) {
                ctl.action = Some(SettingsAction::DeleteOcrPack(*pack));
            }
        } else if dl_active.is_none() && link_button(ui, ctl, wid_n("set.cap.ocrdl", i as u64), slot, t!("Download", "Tải về")) {
            ctl.action = Some(SettingsAction::DownloadOcrPack(*pack));
        }
    }
    if let Some(err) = ocr_download.as_ref().and_then(|d| d.error.as_deref()) {
        p.note(ui, ctl, &tf!("OCR error: {}", "Lỗi tải OCR: {}", err));
    } else {
        p.note(
            ui,
            ctl,
            t!(
                "Models are downloaded once from Hugging Face (SHA-256 verified) and run 100% offline.",
                "Mô hình chỉ tải 1 lần từ Hugging Face (kiểm tra SHA-256) và chạy hoàn toàn ngoại tuyến trên máy."
            ),
        );
    }

    // =========================================================================
    // NHÓM 2: QUAY MÀN HÌNH
    // =========================================================================
    group_banner(ui, ctl, p, Icon::Video, palette::RED, t!("Screen recording", "Quay màn hình"), true);
    let rec_rows = p.card(
        ui,
        ctl,
        &[
            RowKind::TwoLine,
            RowKind::TwoLine,
            RowKind::TwoLine,
            RowKind::TwoLine,
            RowKind::TwoLine,
            RowKind::TwoLine,
            RowKind::TwoLine,
            RowKind::TwoLine,
        ],
    );

    // 1. Quay con trỏ chuột (mặc định bật)
    switch_row(
        ui,
        ctl,
        rec_rows[0],
        "set.rec.cursor",
        Some((Icon::Cursor, c.selected)),
        t!("Record mouse cursor", "Quay con trỏ chuột"),
        Some(t!(
            "Show the mouse pointer in recorded videos",
            "Hiển thị con trỏ chuột trong video xuất ra"
        )),
        &mut s.capture.record_cursor,
    );

    // 2. Khung đỏ báo vùng đang quay (mặc định bật)
    switch_row(
        ui,
        ctl,
        rec_rows[1],
        "set.rec.border",
        Some((Icon::Square, palette::RED)),
        t!("Red recording border", "Khung đỏ báo vùng đang quay"),
        Some(t!(
            "Shown on screen for alignment only; hidden from the video",
            "Chỉ hiện trên màn hình để dễ căn chỉnh, không xuất hiện trong video"
        )),
        &mut s.capture.record_border,
    );

    // 3. Hiện Notch khi quay video (mặc định bật)
    switch_row(
        ui,
        ctl,
        rec_rows[2],
        "set.rec.shownotch",
        Some((Icon::Monitor, c.selected)),
        t!("Show Notch in video", "Hiện Notch khi quay video"),
        Some(t!(
            "Turn off to hide the notch from the recorded video (still visible on screen)",
            "Tắt để ẩn Notch khỏi video xuất ra (vẫn hiển thị trên màn hình)"
        )),
        &mut s.capture.record_show_notch,
    );

    // 4. Ghi âm thanh hệ thống (mặc định bật)
    switch_row(
        ui,
        ctl,
        rec_rows[3],
        "set.rec.sysaudio",
        Some((Icon::Volume, c.selected)),
        t!("Record system audio", "Ghi âm thanh hệ thống"),
        Some(t!(
            "Capture desktop audio via WASAPI Loopback (AAC)",
            "Thu âm thanh đang phát trên máy qua WASAPI Loopback (AAC)"
        )),
        &mut s.capture.record_system_audio,
    );

    // 5. Ghi âm Micro mặc định (mặc định tắt)
    switch_row(
        ui,
        ctl,
        rec_rows[4],
        "set.rec.micaudio",
        Some((Icon::Mic, palette::AURORA_CYAN)),
        t!("Record microphone", "Ghi âm Micro"),
        Some(t!(
            "Mix default microphone input into the recorded video",
            "Thu và trộn giọng nói từ Micro mặc định vào video quay"
        )),
        &mut s.capture.record_mic_audio,
    );

    // 6. Chất lượng quay 30 / 60 fps
    let fps_slot = row(
        ui,
        rec_rows[5],
        Some((Icon::Video, c.selected)),
        t!("Video quality (FPS)", "Chất lượng quay (FPS)"),
        Some(t!(
            "Higher frame rate looks smoother with larger files",
            "60 fps mượt hơn nhưng dung lượng video lớn hơn"
        )),
        152.0,
        c,
    );
    let cur_fps_idx = usize::from(s.capture.record_fps >= 60);
    if let Some(idx) = segmented(ui, ctl, wid("set.rec.fps"), fps_slot, &["30 fps", "60 fps"], cur_fps_idx) {
        s.capture.record_fps = if idx == 1 { 60 } else { 30 };
    }

    // 7. Đường dẫn lưu video sau khi quay
    let has_custom_dir = !s.capture.record_save_dir.trim().is_empty();
    let dir_sub = if has_custom_dir {
        shorten_path_start(s.capture.record_save_dir.trim(), 44)
    } else {
        let def_str = recorder::default_record_dir().to_string_lossy().into_owned();
        tf!("Default: {}", "Mặc định: {}", shorten_path_start(&def_str, 34))
    };
    let dir_ctrl_w = if has_custom_dir { 120.0 } else { 90.0 };
    let dir_slot = row(
        ui,
        rec_rows[6],
        Some((Icon::Folder, c.selected)),
        t!("Video save folder", "Đường dẫn lưu video"),
        Some(&dir_sub),
        dir_ctrl_w,
        c,
    );
    let browse_r = if has_custom_dir {
        Rect::new(dir_slot.x, dir_slot.y, (dir_slot.w - 30.0).max(60.0), dir_slot.h)
    } else {
        dir_slot
    };
    if link_button(ui, ctl, wid("set.rec.folder"), browse_r, t!("Browse…", "Chọn…")) {
        ctl.action = Some(SettingsAction::PickRecordFolder);
    }
    if has_custom_dir {
        let clr_r = Rect::new(dir_slot.right() - 24.0, dir_slot.center().y - 12.0, 24.0, 24.0);
        let clr_resp = ui.interact(wid("set.rec.folder.clr"), clr_r, CursorKind::Hand);
        if clr_resp.hovered {
            ui.c.fill_circle(clr_r.center(), 11.0, c.hover);
        }
        ui.c.icon(Icon::Close, Rect::from_center(clr_r.center(), 11.0, 11.0), c.text2);
        if clr_resp.clicked {
            s.capture.record_save_dir.clear();
        }
    }

    // 8. Tự động đưa video lên kệ tệp (mặc định bật)
    switch_row(
        ui,
        ctl,
        rec_rows[7],
        "set.rec.shelf",
        Some((Icon::Tray, c.selected)),
        t!("Add recorded videos to Shelf", "Tự động đưa video lên Kệ tệp"),
        Some(t!(
            "Automatically places saved MP4 videos onto the Shelf",
            "Tự động thêm tệp MP4 sau khi quay vào Kệ tệp để chia sẻ nhanh"
        )),
        &mut s.capture.record_add_to_shelf,
    );

    p.note(
        ui,
        ctl,
        t!(
            "Videos are saved as MP4 (H.264 + AAC) via Windows Media Foundation.",
            "Video được xuất định dạng MP4 (H.264 + AAC) bằng Windows Media Foundation. "
        ),
    );
}
