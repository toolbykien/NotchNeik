//! Cửa sổ overlay chỉnh sửa ảnh chụp màn hình 1:1 vẽ bằng Direct2D.

mod canvas;
mod toolbar;

use crate::gfx::{Gfx, Image, ImageData, TextStyle, Weight};
use crate::services::ocr::{self, OcrDownloadProgress, OcrLangChoice, OcrLangPack, OcrResult};
use crate::services::screenshot::CapturedScreen;
use crate::ui::{CursorKind, Hit, Input, MouseButton, Ui};
use crate::window::create_capture_window;
use canvas::BlurCacheKey;
use notchneik_core::capture::raster::{compute_blur_preview_rgba, rasterize_selection, AnnotationKind, CropRect, DrawTool};
use notchneik_core::capture::state::{lock_square, snap_endpoint_45, EditorState, Handle, OcrTextEditor};
use notchneik_core::geom::{Point, Rect};
use std::collections::HashMap;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, DestroyWindow, GetCursorPos, LoadCursorW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST,
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_SHOW, WM_CHAR, WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR,
};

/// Hành động trả về cho `App` sau khi người dùng tương tác trên overlay chụp màn hình.
#[derive(Clone, Debug)]
pub enum CaptureAction {
    Copy(image::RgbaImage),
    Save(image::RgbaImage),
    AddToShelf(image::RgbaImage),
    StartRecord(CropRect),
    RunOcr {
        request_id: u64,
        rgba: image::RgbaImage,
        choice: OcrLangChoice,
    },
    DownloadOcrPack(OcrLangPack),
    CopyText(String),
    Close,
}

#[derive(Clone, Copy, Debug)]
enum DragMode {
    Selecting { start_x: f32, start_y: f32, active: bool },
    MovingSelection { last_x: f32, last_y: f32 },
    ResizingSelection { handle: Handle },
    Drawing { start_x: f32, start_y: f32 },
    MovingAnnotation { id: u64, last_x: f32, last_y: f32, moved: bool },
    DraggingTail { id: u64, moved: bool },
    ResizingBubble { id: u64, moved: bool },
    MovingToolbar { offset_x: f32, offset_y: f32 },
}

pub struct CaptureWindow {
    pub hwnd: HWND,
    gfx: Gfx,
    input: Input,
    hits: Vec<Hit>,
    pub screen: CapturedScreen,
    pub state: EditorState,
    drag: Option<DragMode>,
    pub mouse_inside: bool,
    pub loupe_enabled: bool,
    blur_cache: HashMap<BlurCacheKey, Image>,
    last_ui_rects: Vec<Rect>,
    toolbar_pos: Option<(f32, f32)>,
    last_tb_rect: Option<Rect>,
    pub ocr_popup_open: bool,
    pub ocr_result: Option<OcrResult>,
    pub ocr_error: Option<String>,
    pub ocr_editor: OcrTextEditor,
    pub ocr_editing: bool,
    ocr_dragging_text: bool,
    ocr_text_box: Option<Rect>,
    ocr_text_inner: Option<Rect>,
    pub ocr_scroll: f32,
    ocr_scroll_to_caret: bool,
    ocr_copied_at: Option<f64>,
    high_surrogate: Option<u16>,
    pub ocr_download: Option<OcrDownloadProgress>,
    pub ocr_lang_setting: String,
    pub show_shelf_btn: bool,
    pub active_ocr_req: u64,
    pending_action: Option<CaptureAction>,
    ocr_seq: u64,
}

impl CaptureWindow {
    pub fn open(
        screen: CapturedScreen,
        ocr_lang_setting: String,
        show_shelf_btn: bool,
        ocr_download: Option<OcrDownloadProgress>,
    ) -> Result<Self> {
        let hwnd = create_capture_window(screen.origin_x, screen.origin_y, screen.width as i32, screen.height as i32)?;
        let dpi = (screen.scale_factor * 96.0).round().max(96.0);
        let gfx = Gfx::software(dpi, hwnd)?;
        let mut state = EditorState::new(screen.width as f32, screen.height as f32);
        let mut cur_pt = POINT::default();
        let (cx, cy) = if unsafe { GetCursorPos(&mut cur_pt).is_ok() } {
            (
                (cur_pt.x - screen.origin_x).clamp(0, screen.width.saturating_sub(1) as i32) as f32,
                (cur_pt.y - screen.origin_y).clamp(0, screen.height.saturating_sub(1) as i32) as f32,
            )
        } else {
            (screen.width as f32 * 0.5, screen.height as f32 * 0.5)
        };
        state.cursor_img = (cx, cy);
        unsafe {
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
        ocr::prewarm_async(&ocr_lang_setting);
        let s = (dpi / 96.0).max(0.5);
        let input = Input {
            mouse: Some(Point::new(cx / s, cy / s)),
            ..Default::default()
        };
        let win = Self {
            hwnd,
            gfx,
            input,
            hits: Vec::new(),
            screen,
            state,
            drag: None,
            mouse_inside: true,
            loupe_enabled: true,
            blur_cache: HashMap::new(),
            last_ui_rects: Vec::new(),
            toolbar_pos: None,
            last_tb_rect: None,
            ocr_popup_open: false,
            ocr_result: None,
            ocr_error: None,
            ocr_editor: OcrTextEditor::default(),
            ocr_editing: false,
            ocr_dragging_text: false,
            ocr_text_box: None,
            ocr_text_inner: None,
            ocr_scroll: 0.0,
            ocr_scroll_to_caret: false,
            ocr_copied_at: None,
            high_surrogate: None,
            ocr_download,
            ocr_lang_setting,
            show_shelf_btn,
            active_ocr_req: 0,
            pending_action: None,
            ocr_seq: 1,
        };
        win.invalidate();
        Ok(win)
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    pub fn take_action(&mut self) -> Option<CaptureAction> {
        self.pending_action.take()
    }

    pub fn set_ocr_download(&mut self, progress: Option<OcrDownloadProgress>) {
        self.ocr_download = progress;
        if self.ocr_popup_open {
            self.invalidate();
        }
    }

    pub fn set_ocr_result(&mut self, request_id: u64, result: std::result::Result<OcrResult, String>) {
        if request_id != self.active_ocr_req {
            return;
        }
        self.state.ocr_busy = false;
        self.ocr_popup_open = true;
        self.ocr_scroll = 0.0;
        self.ocr_editing = false;
        self.ocr_dragging_text = false;
        self.ocr_copied_at = None;
        match result {
            Ok(res) => {
                self.ocr_editor.set_text(&res.full_text);
                self.ocr_result = Some(res);
                self.ocr_error = None;
            }
            Err(err) => {
                self.ocr_editor.set_text("");
                self.ocr_result = None;
                self.ocr_error = Some(err);
            }
        }
        self.invalidate();
    }

    fn ocr_hit_index(&mut self, p: Point) -> usize {
        let Some(inner) = self.ocr_text_inner else {
            return self.ocr_editor.len();
        };
        let txt = self.ocr_editor.text();
        let st = toolbar::ocr_text_style();
        self.gfx
            .hit_test_text(&txt, &st, inner.w, p.x - inner.x, p.y - inner.y + self.ocr_scroll)
    }

    fn scale(&self) -> f32 {
        self.gfx.scale()
    }

    fn vp(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(self.hwnd, &mut rc);
        }
        let s = self.scale().max(0.5);
        (
            ((rc.right - rc.left) as f32 / s).max(1.0),
            ((rc.bottom - rc.top) as f32 / s).max(1.0),
        )
    }

    fn dip(&self, lp: LPARAM) -> Point {
        let x = (lp.0 & 0xffff) as u16 as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        let s = self.scale().max(0.5);
        Point::new(x / s, y / s)
    }

    fn hit_at(&self, p: Point) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    fn render_output(&self) -> image::RgbaImage {
        let crop = self.state.selection.unwrap_or(CropRect {
            x: 0.0,
            y: 0.0,
            w: self.screen.width as f32,
            h: self.screen.height as f32,
        });
        rasterize_selection(&self.screen.rgba, crop, &self.state.annotations, self.screen.scale_factor)
    }

    fn shift_down() -> bool {
        unsafe { (GetKeyState(i32::from(VK_SHIFT.0)) as u16) & 0x8000 != 0 }
    }

    fn ctrl_down() -> bool {
        unsafe { (GetKeyState(i32::from(VK_CONTROL.0)) as u16) & 0x8000 != 0 }
    }

    pub fn trigger_ocr(&mut self) {
        if self.state.ocr_busy {
            return;
        }
        self.ocr_popup_open = true;
        self.ocr_error = None;
        if !ocr::has_any_pack() {
            self.ocr_result = None;
            self.invalidate();
            return;
        }
        let rgba = self.render_output();
        self.ocr_seq += 1;
        let req_id = self.ocr_seq;
        self.active_ocr_req = req_id;
        self.state.ocr_busy = true;
        self.ocr_result = None;
        let choice = OcrLangChoice::from_setting(&self.ocr_lang_setting);
        self.pending_action = Some(CaptureAction::RunOcr {
            request_id: req_id,
            rgba,
            choice,
        });
        self.invalidate();
    }

    fn commit_text_edit(&mut self) {
        if let Some(id) = self.state.editing_text_id.take() {
            let empty = self.state.annotation(id).is_some_and(|a| match &a.kind {
                AnnotationKind::Text { text, .. } | AnnotationKind::SpeechBubble { text, .. } => text.trim().is_empty(),
                _ => false,
            });
            if empty {
                self.state.remove_annotation(id);
                self.state.pop_noop_snapshot();
                if self.state.selected_ann_id == Some(id) {
                    self.state.selected_ann_id = None;
                }
            }
        }
    }

    pub fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_CLOSE => {
                self.pending_action = Some(CaptureAction::Close);
                Some(LRESULT(0))
            }
            WM_PAINT => {
                self.paint();
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                let p = self.input.mouse;
                let (vp_w, vp_h) = self.vp();
                let cursor_id = if let Some(pt) = p {
                    if let Some(h) = self.hit_at(pt) {
                        if h.id == crate::ui::wid("cap.tb.drag") {
                            IDC_SIZEALL
                        } else {
                            match h.cursor {
                                CursorKind::Hand => IDC_HAND,
                                CursorKind::Text => IDC_IBEAM,
                                _ => IDC_ARROW,
                            }
                        }
                    } else if self.last_tb_rect.is_some_and(|r| r.contains(pt)) {
                        IDC_SIZEALL
                    } else {
                        let (ix, iy) = self.state.log_to_img(pt.x, pt.y, vp_w, vp_h);
                        if let Some(handle) = self.state.hit_handle(ix, iy, 10.0) {
                            match handle {
                                Handle::NW | Handle::SE => IDC_SIZENWSE,
                                Handle::NE | Handle::SW => IDC_SIZENESW,
                                Handle::N | Handle::S => IDC_SIZENS,
                                Handle::E | Handle::W => IDC_SIZEWE,
                            }
                        } else if !self.state.point_in_selection(ix, iy) {
                            IDC_CROSS
                        } else if self.state.tool == DrawTool::Text || self.state.tool == DrawTool::SpeechBubble {
                            IDC_IBEAM
                        } else if self.state.tool == DrawTool::Select {
                            IDC_SIZEALL
                        } else {
                            IDC_CROSS
                        }
                    }
                } else {
                    IDC_CROSS
                };
                unsafe {
                    if let Ok(c) = LoadCursorW(None, cursor_id) {
                        SetCursor(c);
                    }
                }
                Some(LRESULT(1))
            }
            WM_MOUSEMOVE => {
                let p = self.dip(lp);
                let (vp_w, vp_h) = self.vp();
                let (ix, iy) = self.state.log_to_img(p.x, p.y, vp_w, vp_h);
                self.input.mouse = Some(p);
                self.mouse_inside = true;
                self.state.cursor_img = (ix, iy);
                if self.ocr_dragging_text && self.ocr_popup_open && self.ocr_editing {
                    let idx = self.ocr_hit_index(p);
                    self.ocr_editor.drag_to(idx);
                    self.ocr_scroll_to_caret = true;
                    self.invalidate();
                    return Some(LRESULT(0));
                }
                if let Some(DragMode::MovingToolbar { offset_x, offset_y }) = self.drag {
                    let tb_h = self.last_tb_rect.map_or(75.0, |r| r.h);
                    let nx = (p.x - offset_x).clamp(4.0, (vp_w - toolbar::BAR_W - 4.0).max(4.0));
                    let ny = (p.y - offset_y).clamp(4.0, (vp_h - tb_h - 4.0).max(4.0));
                    self.toolbar_pos = Some((nx, ny));
                    self.invalidate();
                    return Some(LRESULT(0));
                }
                if let Some(drag) = self.drag {
                    self.update_drag(drag, ix, iy);
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let p = self.dip(lp);
                let (vp_w, vp_h) = self.vp();
                let (ix, iy) = self.state.log_to_img(p.x, p.y, vp_w, vp_h);
                self.input.mouse = Some(p);
                self.input.down = true;
                self.input.just_pressed = true;
                self.input.press_pos = Some(p);
                self.state.cursor_img = (ix, iy);
                if self.ocr_popup_open && self.ocr_text_box.is_some_and(|r| r.contains(p)) {
                    self.commit_text_edit();
                    self.ocr_editing = true;
                    let idx = self.ocr_hit_index(p);
                    self.ocr_editor.place(idx, Self::shift_down());
                    self.ocr_dragging_text = true;
                    self.ocr_scroll_to_caret = true;
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.invalidate();
                    return Some(LRESULT(0));
                }
                let hit = self.hit_at(p);
                if hit.map(|h| h.id) != Some(crate::ui::wid("cap.ocr.copy")) {
                    self.ocr_editing = false;
                }
                if hit.map(|h| h.id) == Some(crate::ui::wid("cap.tb.drag"))
                    || (hit.is_none() && self.last_tb_rect.is_some_and(|r| r.contains(p)))
                {
                    let tb = self.last_tb_rect.unwrap_or(Rect::new(p.x, p.y, toolbar::BAR_W, 75.0));
                    self.drag = Some(DragMode::MovingToolbar {
                        offset_x: p.x - tb.x,
                        offset_y: p.y - tb.y,
                    });
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.invalidate();
                    return Some(LRESULT(0));
                }
                if let Some(h) = hit {
                    self.input.pressed_id = Some(h.id);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.invalidate();
                    return Some(LRESULT(0));
                }
                self.commit_text_edit();
                self.begin_canvas_drag(ix, iy);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let p = self.dip(lp);
                let (vp_w, vp_h) = self.vp();
                let (ix, iy) = self.state.log_to_img(p.x, p.y, vp_w, vp_h);
                self.input.mouse = Some(p);
                self.ocr_dragging_text = false;
                if let Some(id) = self.input.pressed_id.take() {
                    if self.hit_at(p).map(|h| h.id) == Some(id) {
                        self.input.clicked = Some((id, MouseButton::Left));
                    }
                    self.input.released = Some((id, p));
                }
                self.input.down = false;
                if let Some(drag) = self.drag.take() {
                    self.finish_drag(drag, ix, iy);
                }
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_RBUTTONDOWN => {
                if self.state.editing_text_id.is_some() {
                    self.commit_text_edit();
                } else if self.ocr_popup_open {
                    self.ocr_popup_open = false;
                    self.ocr_editing = false;
                    self.ocr_dragging_text = false;
                } else if self.state.tool != DrawTool::Select {
                    self.state.set_tool(DrawTool::Select);
                } else {
                    self.pending_action = Some(CaptureAction::Close);
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / 120.0;
                if self.ocr_popup_open {
                    if let Some(p) = self.input.mouse {
                        if self.last_ui_rects.iter().any(|r| r.contains(p)) || self.ocr_text_box.is_some_and(|r| r.contains(p)) {
                            self.ocr_scroll = (self.ocr_scroll - delta * 32.0).max(0.0);
                            self.invalidate();
                            return Some(LRESULT(0));
                        }
                    }
                }
                self.state.on_loupe_scroll(delta > 0.0);
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_CHAR => {
                if self.ocr_popup_open && self.ocr_editing {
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
                        self.ocr_editor.insert_char(c);
                        self.ocr_scroll_to_caret = true;
                        self.invalidate();
                    }
                    return Some(LRESULT(0));
                }
                if let Some(id) = self.state.editing_text_id {
                    let ch = wp.0 as u16;
                    if let Some(c) = char::from_u32(u32::from(ch)) {
                        if c == '\x08' {
                            if let Some(ann) = self.state.annotation_mut(id) {
                                match &mut ann.kind {
                                    AnnotationKind::Text { text, .. } | AnnotationKind::SpeechBubble { text, .. } => {
                                        text.pop();
                                    }
                                    _ => {}
                                }
                            }
                        } else if c == '\r' || c == '\n' {
                            if Self::shift_down() {
                                if let Some(ann) = self.state.annotation_mut(id) {
                                    match &mut ann.kind {
                                        AnnotationKind::Text { text, .. } | AnnotationKind::SpeechBubble { text, .. } => {
                                            text.push('\n');
                                        }
                                        _ => {}
                                    }
                                }
                            } else {
                                self.commit_text_edit();
                            }
                        } else if c == '\x1b' {
                            self.commit_text_edit();
                        } else if !c.is_control() {
                            if let Some(ann) = self.state.annotation_mut(id) {
                                match &mut ann.kind {
                                    AnnotationKind::Text { text, .. } | AnnotationKind::SpeechBubble { text, .. } => {
                                        text.push(c);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        self.invalidate();
                    }
                    return Some(LRESULT(0));
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                self.handle_keydown(wp.0 as u32);
                self.invalidate();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn handle_keydown(&mut self, vk: u32) {
        let ctrl = Self::ctrl_down();
        let shift = Self::shift_down();
        if self.ocr_popup_open && self.ocr_editing {
            match vk {
                0x1B => self.ocr_editing = false,
                0x0D => {
                    self.ocr_editor.insert_char('\n');
                    self.ocr_scroll_to_caret = true;
                }
                0x08 => {
                    self.ocr_editor.backspace();
                    self.ocr_scroll_to_caret = true;
                }
                0x2E => {
                    self.ocr_editor.delete();
                    self.ocr_scroll_to_caret = true;
                }
                0x25 => {
                    self.ocr_editor.move_left(shift);
                    self.ocr_scroll_to_caret = true;
                }
                0x27 => {
                    self.ocr_editor.move_right(shift);
                    self.ocr_scroll_to_caret = true;
                }
                0x26 => {
                    self.ocr_editor.move_vertical(-1, shift);
                    self.ocr_scroll_to_caret = true;
                }
                0x28 => {
                    self.ocr_editor.move_vertical(1, shift);
                    self.ocr_scroll_to_caret = true;
                }
                0x24 => {
                    self.ocr_editor.move_line_home(shift);
                    self.ocr_scroll_to_caret = true;
                }
                0x23 => {
                    self.ocr_editor.move_line_end(shift);
                    self.ocr_scroll_to_caret = true;
                }
                0x41 if ctrl => self.ocr_editor.select_all(),
                0x43 if ctrl => {
                    let sel = self.ocr_editor.selected_text();
                    let text = if sel.is_empty() { self.ocr_editor.text() } else { sel };
                    if !text.is_empty() {
                        crate::services::clipboard::set_text(self.hwnd, &text);
                        self.ocr_copied_at = Some(crate::clock::mono());
                    }
                }
                0x58 if ctrl => {
                    if let Some(t) = self.ocr_editor.cut() {
                        crate::services::clipboard::set_text(self.hwnd, &t);
                        self.ocr_scroll_to_caret = true;
                    }
                }
                0x56 if ctrl => {
                    if let Some(t) = crate::services::clipboard::read_text(self.hwnd) {
                        self.ocr_editor.insert_str(&t);
                        self.ocr_scroll_to_caret = true;
                    }
                }
                _ => {}
            }
            return;
        }
        if self.state.editing_text_id.is_some() {
            if vk == 0x1B {
                self.commit_text_edit();
            }
            return;
        }
        match vk {
            0x1B => {
                // Esc
                if self.ocr_popup_open {
                    self.ocr_popup_open = false;
                    self.ocr_editing = false;
                    self.ocr_dragging_text = false;
                } else {
                    self.pending_action = Some(CaptureAction::Close);
                }
            }
            0x0D => {
                // Enter -> Sao chép
                self.pending_action = Some(CaptureAction::Copy(self.render_output()));
            }
            0x43 if ctrl => {
                // Ctrl+C -> Sao chép
                self.pending_action = Some(CaptureAction::Copy(self.render_output()));
            }
            0x53 if ctrl => {
                // Ctrl+S -> Lưu
                self.pending_action = Some(CaptureAction::Save(self.render_output()));
            }
            0x5A if ctrl && !shift => {
                self.state.undo();
            }
            0x59 if ctrl => {
                self.state.redo();
            }
            0x5A if ctrl && shift => {
                self.state.redo();
            }
            0x41 if ctrl => {
                self.state.select_all();
            }
            0x2E | 0x08 => {
                // Delete / Backspace: xóa chú thích đang chọn
                self.state.delete_selected();
            }
            0x25 => {
                let d = if shift { -10.0 } else { -1.0 };
                self.state.nudge(d, 0.0, ctrl);
            }
            0x27 => {
                let d = if shift { 10.0 } else { 1.0 };
                self.state.nudge(d, 0.0, ctrl);
            }
            0x26 => {
                let d = if shift { -10.0 } else { -1.0 };
                self.state.nudge(0.0, d, ctrl);
            }
            0x28 => {
                let d = if shift { 10.0 } else { 1.0 };
                self.state.nudge(0.0, d, ctrl);
            }
            0x41..=0x5A if !ctrl => {
                let ch = (vk as u8 - 0x41 + b'a') as char;
                if let Some(tool) = DrawTool::from_shortcut(ch) {
                    self.state.set_tool(tool);
                }
            }
            _ => {}
        }
    }

    fn clear_selection_for_reselect(&mut self) {
        self.state.selection = None;
        self.state.selected_ann_id = None;
        self.state.draft = None;
        self.toolbar_pos = None;
        self.ocr_popup_open = false;
        self.ocr_editing = false;
        self.ocr_dragging_text = false;
        self.ocr_result = None;
        self.ocr_error = None;
        self.state.ocr_busy = false;
        self.active_ocr_req = 0;
    }

    fn begin_canvas_drag(&mut self, ix: f32, iy: f32) {
        if self.state.selection.is_none() {
            self.state.draft_selection = Some(CropRect {
                x: ix,
                y: iy,
                w: 0.0,
                h: 0.0,
            });
            self.drag = Some(DragMode::Selecting {
                start_x: ix,
                start_y: iy,
                active: true,
            });
            return;
        }
        // Ưu tiên tay cầm resize vùng chọn.
        if let Some(handle) = self.state.hit_handle(ix, iy, 12.0) {
            self.drag = Some(DragMode::ResizingSelection { handle });
            return;
        }
        if !self.state.point_in_selection(ix, iy) {
            self.drag = Some(DragMode::Selecting {
                start_x: ix,
                start_y: iy,
                active: false,
            });
            return;
        }
        match self.state.tool {
            DrawTool::Select => {
                if let Some(id) = self.state.hit_test_tail(ix, iy, 12.0) {
                    self.state.selected_ann_id = Some(id);
                    self.drag = Some(DragMode::DraggingTail { id, moved: false });
                } else if let Some(id) = self.state.hit_test_bubble_resize(ix, iy, 12.0) {
                    self.state.selected_ann_id = Some(id);
                    self.drag = Some(DragMode::ResizingBubble { id, moved: false });
                } else if let Some(id) = self.state.hit_test(ix, iy, 10.0) {
                    self.state.selected_ann_id = Some(id);
                    self.drag = Some(DragMode::MovingAnnotation {
                        id,
                        last_x: ix,
                        last_y: iy,
                        moved: false,
                    });
                } else {
                    self.state.selected_ann_id = None;
                    self.drag = Some(DragMode::MovingSelection { last_x: ix, last_y: iy });
                }
            }
            DrawTool::StepNumber => {
                let id = self.state.add_step_number(ix, iy, None);
                self.state.selected_ann_id = Some(id);
            }
            DrawTool::Text => {
                let id = self.state.add_kind(AnnotationKind::Text {
                    x: ix,
                    y: iy,
                    text: String::new(),
                });
                self.state.selected_ann_id = Some(id);
                self.state.editing_text_id = Some(id);
            }
            DrawTool::SpeechBubble => {
                let id = self.state.add_kind(AnnotationKind::SpeechBubble {
                    x: ix,
                    y: iy,
                    w: 180.0,
                    h: 64.0,
                    tail_x: ix + 24.0,
                    tail_y: iy + 90.0,
                    text: String::new(),
                    style: self.state.bubble_style,
                });
                self.state.selected_ann_id = Some(id);
                self.state.editing_text_id = Some(id);
            }
            tool => {
                let kind = match tool {
                    DrawTool::Rect => AnnotationKind::Rect {
                        x1: ix,
                        y1: iy,
                        x2: ix,
                        y2: iy,
                    },
                    DrawTool::Ellipse => AnnotationKind::Ellipse {
                        x1: ix,
                        y1: iy,
                        x2: ix,
                        y2: iy,
                    },
                    DrawTool::Arrow => AnnotationKind::Arrow {
                        x1: ix,
                        y1: iy,
                        x2: ix,
                        y2: iy,
                    },
                    DrawTool::Line => AnnotationKind::Line {
                        x1: ix,
                        y1: iy,
                        x2: ix,
                        y2: iy,
                    },
                    DrawTool::Pen => AnnotationKind::Pen { points: vec![(ix, iy)] },
                    DrawTool::Highlighter => AnnotationKind::Highlighter { points: vec![(ix, iy)] },
                    DrawTool::Blur => AnnotationKind::Blur {
                        x1: ix,
                        y1: iy,
                        x2: ix,
                        y2: iy,
                        mode: self.state.blur_mode,
                        strength: self.state.blur_strength,
                    },
                    _ => return,
                };
                self.state.draft = Some(notchneik_core::capture::raster::Annotation {
                    id: 0,
                    color_rgb: self.state.current_color,
                    size_level: self.state.size_level,
                    kind,
                });
                self.drag = Some(DragMode::Drawing { start_x: ix, start_y: iy });
            }
        }
    }

    fn update_drag(&mut self, drag: DragMode, ix: f32, iy: f32) {
        let shift = Self::shift_down();
        match drag {
            DragMode::Selecting {
                start_x,
                start_y,
                mut active,
            } => {
                if !active {
                    if (ix - start_x).hypot(iy - start_y) < 3.0 {
                        return;
                    }
                    self.clear_selection_for_reselect();
                    active = true;
                    self.drag = Some(DragMode::Selecting { start_x, start_y, active });
                }
                self.state.draft_selection = Some(CropRect {
                    x: start_x,
                    y: start_y,
                    w: ix - start_x,
                    h: iy - start_y,
                });
            }
            DragMode::MovingSelection { last_x, last_y } => {
                self.state.move_selection_by(ix - last_x, iy - last_y);
                self.drag = Some(DragMode::MovingSelection { last_x: ix, last_y: iy });
            }
            DragMode::ResizingSelection { handle } => {
                self.state.resize_selection(handle, ix, iy);
            }
            DragMode::MovingAnnotation { id, last_x, last_y, moved } => {
                let (dx, dy) = (ix - last_x, iy - last_y);
                let mut did_move = moved;
                if dx != 0.0 || dy != 0.0 {
                    if !did_move {
                        self.state.snapshot();
                        did_move = true;
                    }
                    self.state.move_annotation_by(id, dx, dy);
                }
                self.drag = Some(DragMode::MovingAnnotation {
                    id,
                    last_x: ix,
                    last_y: iy,
                    moved: did_move,
                });
            }
            DragMode::DraggingTail { id, moved } => {
                if !moved {
                    self.state.snapshot();
                }
                self.state.set_annotation_tail(id, ix, iy);
                self.drag = Some(DragMode::DraggingTail { id, moved: true });
            }
            DragMode::ResizingBubble { id, moved } => {
                if !moved {
                    self.state.snapshot();
                }
                self.state.resize_bubble(id, ix, iy, 96.0, 44.0);
                self.drag = Some(DragMode::ResizingBubble { id, moved: true });
            }
            DragMode::MovingToolbar { .. } => {}
            DragMode::Drawing { start_x, start_y } => {
                if let Some(d) = self.state.draft.as_mut() {
                    match &mut d.kind {
                        AnnotationKind::Rect { x2, y2, .. } | AnnotationKind::Ellipse { x2, y2, .. } => {
                            let (ex, ey) = if shift { lock_square(start_x, start_y, ix, iy) } else { (ix, iy) };
                            *x2 = ex;
                            *y2 = ey;
                        }
                        AnnotationKind::Arrow { x2, y2, .. } | AnnotationKind::Line { x2, y2, .. } => {
                            let (ex, ey) = if shift {
                                snap_endpoint_45(start_x, start_y, ix, iy)
                            } else {
                                (ix, iy)
                            };
                            *x2 = ex;
                            *y2 = ey;
                        }
                        AnnotationKind::Pen { points } | AnnotationKind::Highlighter { points } => {
                            if points.last().is_none_or(|&(lx, ly)| (ix - lx).hypot(iy - ly) >= 1.5) {
                                points.push((ix, iy));
                            }
                        }
                        AnnotationKind::Blur { x2, y2, .. } => {
                            *x2 = ix;
                            *y2 = iy;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn finish_drag(&mut self, drag: DragMode, ix: f32, iy: f32) {
        match drag {
            DragMode::Selecting { start_x, start_y, active } => {
                if !active {
                    return;
                }
                let r = CropRect {
                    x: start_x,
                    y: start_y,
                    w: ix - start_x,
                    h: iy - start_y,
                }
                .clamped(self.screen.width as f32, self.screen.height as f32);
                self.state.draft_selection = None;
                if r.w >= 4.0 && r.h >= 4.0 {
                    self.state.selection = Some(r);
                }
            }
            DragMode::Drawing { .. } => {
                if let Some(mut d) = self.state.draft.take() {
                    if let AnnotationKind::Blur { x1, y1, x2, y2, .. } = &mut d.kind {
                        let (nx1, nx2) = (x1.min(*x2), x1.max(*x2));
                        let (ny1, ny2) = (y1.min(*y2), y1.max(*y2));
                        *x1 = nx1;
                        *y1 = ny1;
                        *x2 = nx2;
                        *y2 = ny2;
                    }
                    let keep = match &d.kind {
                        AnnotationKind::Rect { x1, y1, x2, y2 }
                        | AnnotationKind::Ellipse { x1, y1, x2, y2 }
                        | AnnotationKind::Arrow { x1, y1, x2, y2 }
                        | AnnotationKind::Line { x1, y1, x2, y2 } => (x2 - x1).hypot(y2 - y1) >= 4.0,
                        AnnotationKind::Pen { points } | AnnotationKind::Highlighter { points } => points.len() >= 2,
                        AnnotationKind::Blur { x1, y1, x2, y2, .. } => (x2 - x1).abs() >= 4.0 && (y2 - y1).abs() >= 4.0,
                        _ => true,
                    };
                    if keep {
                        let id = self.state.add_kind(d.kind);
                        self.state.selected_ann_id = Some(id);
                    }
                }
            }
            _ => {}
        }
    }

    fn prepare_blur_cache(&mut self) {
        if self.blur_cache.len() > 32 {
            self.blur_cache.clear();
        }
        let (sw, sh, sf) = (self.screen.width, self.screen.height, self.screen.scale_factor);
        let ensure = |cache: &mut HashMap<BlurCacheKey, Image>, rgba: &image::RgbaImage, kind: &AnnotationKind| {
            let AnnotationKind::Blur {
                x1,
                y1,
                x2,
                y2,
                mode,
                strength,
            } = *kind
            else {
                return;
            };
            let crop = CropRect {
                x: x1,
                y: y1,
                w: x2 - x1,
                h: y2 - y1,
            }
            .clamped(sw as f32, sh as f32);
            let Some(key) = BlurCacheKey::from_rect(crop, sw, sh, mode, strength) else {
                return;
            };
            if cache.contains_key(&key) {
                return;
            }
            let r = CropRect {
                x: key.x as f32,
                y: key.y as f32,
                w: key.w as f32,
                h: key.h as f32,
            };
            if let Some(blurred) = compute_blur_preview_rgba(rgba, r, mode, strength, sf) {
                let mut bgra = Vec::with_capacity(blurred.as_raw().len());
                for px in blurred.as_raw().as_chunks::<4>().0 {
                    bgra.push(px[2]);
                    bgra.push(px[1]);
                    bgra.push(px[0]);
                    bgra.push(255);
                }
                cache.insert(key, ImageData::new(blurred.width(), blurred.height(), bgra));
            }
        };
        for ann in &self.state.annotations {
            ensure(&mut self.blur_cache, &self.screen.rgba, &ann.kind);
        }
        if let Some(draft) = &self.state.draft {
            ensure(&mut self.blur_cache, &self.screen.rgba, &draft.kind);
        }
    }

    fn paint(&mut self) {
        let mut rc = RECT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(self.hwnd, &mut rc);
        }
        let (pw, ph) = (rc.right - rc.left, rc.bottom - rc.top);
        if pw <= 0 || ph <= 0 {
            return;
        }
        self.prepare_blur_cache();
        if self.gfx.set_surface(pw, ph).is_ok() {
            let s = self.scale().max(0.5);
            let (vp_w, vp_h) = (pw as f32 / s, ph as f32 / s);
            let full = RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            };
            self.hits.clear();
            let mut tb_cmd = None;
            let mut ui_rects = Vec::new();
            let mut tb_rect = None;
            let mut ocr_text_box = None;
            let mut ocr_text_inner = None;
            let now = crate::clock::mono();
            let ocr_copied_flash = self.ocr_copied_at.is_some_and(|t| now - t < 1.2);
            if let Ok(mut canvas) = self.gfx.begin(full) {
                let mut ui = Ui::new(&mut canvas, &mut self.input, &mut self.hits, now);
                canvas::draw(&mut ui, &self.screen, &self.state, &self.blur_cache, vp_w, vp_h);

                if self.state.selection.is_some() && self.state.draft_selection.is_none() {
                    let out = toolbar::draw(
                        &mut ui,
                        &mut self.state,
                        vp_w,
                        vp_h,
                        self.toolbar_pos,
                        self.show_shelf_btn,
                        self.loupe_enabled,
                        self.ocr_popup_open,
                        &self.ocr_result,
                        &self.ocr_error,
                        &self.ocr_download,
                        &self.ocr_editor,
                        self.ocr_editing,
                        ocr_copied_flash,
                        &mut self.ocr_scroll,
                        &mut self.ocr_scroll_to_caret,
                    );
                    tb_cmd = out.cmd;
                    ui_rects = out.ui_rects;
                    tb_rect = Some(out.tb_rect);
                    ocr_text_box = out.ocr_text_box;
                    ocr_text_inner = out.ocr_text_inner;
                } else if self.state.draft_selection.is_none() {
                    let hint = notchneik_core::t!("Drag to select · Esc to cancel", "Kéo chuột để chọn vùng · Esc để hủy");
                    let st = TextStyle::new(13.0).weight(Weight::Semibold).center();
                    let w = (ui.c.measure(hint, &st, 420.0).0 + 32.0).max(210.0);
                    let pill = Rect::from_center(Point::new(vp_w * 0.5, 36.0), w, 32.0);
                    ui.c.fill_rrect(pill.offset(0.0, 4.0), 16.0, notchneik_core::geom::Color::black(0.35));
                    ui.c.fill_rrect(pill, 16.0, notchneik_core::geom::Color::rgba(0.06, 0.08, 0.12, 0.90));
                    ui.c.stroke_rrect(pill, 16.0, notchneik_core::geom::Color::white(0.22), 1.0);
                    ui.c.text(hint, pill, &st);
                }

                // Kính lúp pixel luôn hiển thị ở tất cả các chức năng (trừ khi tắt hoặc trỏ lên thanh công cụ/popup).
                let over_ui = ui.input.mouse.is_some_and(|p| ui_rects.iter().any(|r| r.contains(p)));
                let show_loupe = self.loupe_enabled && self.mouse_inside && !over_ui;
                if show_loupe {
                    let anchor = match self.drag {
                        Some(DragMode::ResizingSelection { handle }) => {
                            self.state.handle_anchor_img(handle).unwrap_or(self.state.cursor_img)
                        }
                        _ => self.state.cursor_img,
                    };
                    canvas::draw_loupe(&mut ui, &self.screen, &self.state, anchor, vp_w, vp_h, &ui_rects);
                }
                let _ = self.gfx.end();
            }
            self.last_ui_rects = ui_rects;
            self.last_tb_rect = tb_rect;
            self.ocr_text_box = ocr_text_box;
            self.ocr_text_inner = ocr_text_inner;
            let had_tb_cmd = tb_cmd.is_some();
            if let Some(cmd) = tb_cmd {
                match cmd {
                    toolbar::TbCmd::Copy => self.pending_action = Some(CaptureAction::Copy(self.render_output())),
                    toolbar::TbCmd::Save => self.pending_action = Some(CaptureAction::Save(self.render_output())),
                    toolbar::TbCmd::AddToShelf => self.pending_action = Some(CaptureAction::AddToShelf(self.render_output())),
                    toolbar::TbCmd::RecordVideo => {
                        let crop = self.state.selection.unwrap_or(CropRect {
                            x: 0.0,
                            y: 0.0,
                            w: self.screen.width as f32,
                            h: self.screen.height as f32,
                        });
                        self.pending_action = Some(CaptureAction::StartRecord(crop));
                    }
                    toolbar::TbCmd::Cancel => self.pending_action = Some(CaptureAction::Close),
                    toolbar::TbCmd::Ocr => self.trigger_ocr(),
                    toolbar::TbCmd::DownloadOcrVi => self.pending_action = Some(CaptureAction::DownloadOcrPack(OcrLangPack::ViLatin)),
                    toolbar::TbCmd::CopyOcrText(t) => {
                        self.ocr_copied_at = Some(now);
                        self.pending_action = Some(CaptureAction::CopyText(t));
                    }
                    toolbar::TbCmd::CloseOcr => {
                        self.ocr_popup_open = false;
                        self.ocr_editing = false;
                        self.ocr_dragging_text = false;
                    }
                    toolbar::TbCmd::ToggleLoupe => self.loupe_enabled = !self.loupe_enabled,
                    toolbar::TbCmd::ResetSteps => self.state.reset_step_counter(),
                    toolbar::TbCmd::Undo => {
                        self.state.undo();
                    }
                    toolbar::TbCmd::Redo => {
                        self.state.redo();
                    }
                    toolbar::TbCmd::ClearAll => {
                        self.state.clear_annotations();
                    }
                }
            }
            let had_click = self.input.clicked.is_some();
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(self.hwnd, &mut ps);
                self.gfx.blit_to(hdc, ps.rcPaint);
                let _ = EndPaint(self.hwnd, &ps);
            }
            self.input.end_frame();
            if (had_click || had_tb_cmd) && self.pending_action.is_none() {
                self.invalidate();
            }
            return;
        }
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            self.gfx.blit_to(hdc, ps.rcPaint);
            let _ = EndPaint(self.hwnd, &ps);
        }
        self.input.end_frame();
    }
}

impl Drop for CaptureWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
