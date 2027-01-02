//! Trình lập kế hoạch (đặc tả trình lập kế hoạch, 6.2): notch mở rộng lên
//! 760×460 dp (`Mode::Planner`) với tháng, ngày đã chọn, "No date" và
//! trình chỉnh sửa một công việc. Mở từ trang To-do và giữ bàn phím
//! khi đang mở (D63). Bố cục nằm trong `core::planner_layout`.

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::todo::{check_cmd, entry_row, RowResp};
use crate::services::calendars;
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui, WidgetId};
use notchneik_core::datetime::{add_months, month_grid, Date};
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::ical::Occurrence;
use notchneik_core::memo::Memo;
use notchneik_core::planner_layout::{
    is_drag, layout, list_editor, menu_item, menu_rect, DropTarget, PlannerLayout, AGENDA_HEADER_H, ROW_H,
};
use notchneik_core::todo::{
    default_time, fmt_day, fmt_heading, fmt_month, fmt_time, step_time, weekday_name, DayEntry, DayMark, EntrySource, EntryState,
    ListColor, Repeat, Task, MAX_LISTS, MAX_LIST_NAME, MAX_NOTE, MAX_OPEN, MAX_TITLE,
};

// Chuỗi văn bản giao diện (tiếng Tây Ban Nha, D111).
const TODAY: Text = Text::new("Today", "Hôm nay");
const NO_DATE: Text = Text::new("No date", "Chưa có ngày");
const NOTHING_ON_DAY: Text = Text::new("Nothing on this day", "Không có việc ngày này");
const ADD_NO_DATE: Text = Text::new("Add without a date…", "Thêm việc chưa có ngày…");
const WEEKDAYS: [Text; 7] = [
    Text::new("M", "T2"),
    Text::new("T", "T3"),
    Text::new("W", "T4"),
    Text::new("T", "T5"),
    Text::new("F", "T6"),
    Text::new("S", "T7"),
    Text::new("S", "CN"),
];
const BACK: Text = Text::new("Back", "Quay lại");
const DAY: Text = Text::new("Day", "Ngày");
const TIME: Text = Text::new("Time", "Giờ");
const NOTE: Text = Text::new("Note", "Ghi chú");
const TITLE_PLACEHOLDER: Text = Text::new("Task title", "Tiêu đề công việc");
const NOTE_PLACEHOLDER: Text = Text::new("Add a note…", "Thêm ghi chú…");
const HINT: Text = Text::new("Click a day in the calendar to move it", "Nhấn một ngày trên lịch để dời");
const DELETE: Text = Text::new("Delete", "Xóa");
const SAVE: Text = Text::new("Save", "Lưu");
const COMPLETE: Text = Text::new("Complete", "Hoàn thành");
// Nút đóng trình chỉnh sửa danh sách (không đánh dấu hoàn thành gì cả).
const LIST_DONE: Text = Text::new("Done", "Xong");
const REOPEN: Text = Text::new("Reopen", "Mở lại");
const NO_TIME: &str = "—";
const LIST: Text = Text::new("List", "Danh sách");
const REPEAT: Text = Text::new("Repeat", "Lặp lại");
const NEW_LIST_ITEM: Text = Text::new("New list…", "Danh sách mới…");
const RENAME: Text = Text::new("Rename", "Đổi tên");
const MONTH: Text = Text::new("Month", "Tháng");
const NEXT_7_DAYS: Text = Text::new("Next 7 days", "7 ngày tới");
const NOTHING_THIS_WEEK: Text = Text::new("Nothing in the next 7 days", "Không có việc trong 7 ngày tới");
const ALL_DAY: Text = Text::new("All day", "Cả ngày");
/// Độ mờ của chấm đánh dấu một lần lặp trong tương lai.
const GHOST_ALPHA: f32 = 0.45;
/// Kéo thả: màu nền của ngày đích và chiều rộng của hàng bóng mờ.
const DROP_ALPHA: f32 = 0.25;
const GHOST_W: f32 = 220.0;
/// Tên của một danh sách mới.
const NEW_LIST: Text = Text::new("New list", "Danh sách mới");

/// Bộ chọn, menu và trình chỉnh sửa danh sách (D72).
const CHIP_SIZE: f32 = 12.5;
const CHIP_RADIUS: f32 = 8.0;
const MENU_RADIUS: f32 = 13.0;
/// Nền đục của các menu theo `--bg-panel` của Music Hub (`#0B0F19`).
const MENU_BG: Color = Color::rgba(0.043, 0.059, 0.098, 0.98);

/// Cỡ chữ và kích thước chấm của mỗi ngày.
const TITLE_SIZE: f32 = 15.0;
const DAY_SIZE: f32 = 12.0;
const ROW_SIZE: f32 = 13.0;
const SECTION_SIZE: f32 = 12.0;
const LABEL_SIZE: f32 = 11.5;
const VALUE_SIZE: f32 = 13.0;
const HINT_SIZE: f32 = 9.5;
const ARROW_ICON: f32 = 14.0;
const DOT: f32 = 5.0;
/// Chấm nằm cách cạnh dưới của ô khoảng cách này.
const DOT_FROM_BOTTOM: f32 = 9.0;
const CELL_RADIUS: f32 = 8.0;

/// Trạng thái mà trình lập kế hoạch ghi nhớ khi đang mở.
#[derive(Debug, Default)]
pub struct PlannerUi {
    /// Tháng đang hiển thị trên lịch.
    pub year: i32,
    pub month: u8,
    /// Ngày đang được chọn.
    pub selected: Date,
    /// Nội dung đang nhập trong "Add to …" và "Add without a date…".
    pub day_buf: String,
    pub nodate_buf: String,
    /// Hàng đầu tiên hiển thị của mỗi danh sách.
    pub day_scroll: usize,
    pub nodate_scroll: usize,
    /// Công việc đang mở trong trình chỉnh sửa và công việc đã nạp trường.
    pub editing: Option<u64>,
    pub loaded: Option<u64>,
    /// Nội dung hiện tại của các trường trong trình chỉnh sửa.
    pub title_buf: String,
    pub note_buf: String,
    /// Chế độ xem của cột bên phải và mức cuộn của lịch trình.
    pub view: PlannerView,
    pub agenda_scroll: usize,
    /// Hàng đang được kéo (D74).
    pub drag: Option<Drag>,
    /// Menu thả xuống đang mở trong trình chỉnh sửa, nếu có.
    pub menu: Option<Menu>,
    /// Danh sách đang được chỉnh sửa (tên và màu) và tên của nó.
    pub list_edit: Option<u32>,
    pub list_name_buf: String,
    /// Các dấu mốc của lịch theo (phiên bản kho lưu trữ, ngày đầu tiên,
    /// số ngày, hôm nay): duyệt qua tất cả công việc và lịch sử của chúng (O25).
    pub marks: Memo<(u64, Date, usize, Date), Vec<DayMark>>,
    /// Sự kiện iCal đã trải trong khoảng ngày hiện tại (cache theo `(cal_rev, from, to)`).
    pub ical_month: Memo<(u64, Date, Date), Vec<Occurrence>>,
    pub ical_week: Memo<(u64, Date, Date), Vec<Occurrence>>,
}

/// Nội dung cột bên phải hiển thị khi không mở trình chỉnh sửa: ngày đã chọn (kèm "No
/// date") hoặc "Next 7 days" (D73).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlannerView {
    #[default]
    Month,
    Week,
}

/// Một hàng đang kéo: công việc, tiêu đề và màu danh sách của nó (D74).
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub id: u64,
    pub title: String,
    pub color: ListColor,
}

/// Các menu thả xuống của trình chỉnh sửa (D72).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    List,
    Repeat,
}

impl PlannerUi {
    /// Khi mở: ngày của công việc nếu có, nếu không thì hôm nay, và tháng của nó; nếu có
    /// một công việc thì mở trình chỉnh sửa của nó.
    pub fn open_at(today: Date, task: Option<&Task>) -> PlannerUi {
        let mut p = PlannerUi::default();
        p.select(task.and_then(|t| t.date).unwrap_or(today));
        p.editing = task.map(|t| t.id);
        p
    }

    /// Chọn `day` và hiển thị tháng của nó.
    fn select(&mut self, day: Date) {
        self.selected = day;
        self.year = day.year;
        self.month = day.month;
    }

    fn close_editor(&mut self) {
        self.editing = None;
        self.loaded = None;
        self.menu = None;
        self.list_edit = None;
    }
}

/// Vẽ trình lập kế hoạch lên `body` và xử lý đầu vào của nó.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let l = layout(body.w, body.h);
    let today = Date::of(&st.local);
    let mut cmds = Vec::new();

    // Ánh sáng nền Aurora tinh tế bên trong trình lập kế hoạch.
    ui.c.push_rrect_mask(body, 32.0);
    ui.c.fill_circle_glow(
        Point::new(body.x + 110.0, body.y + 40.0),
        220.0,
        palette::AURORA_CYAN.with_alpha(0.06),
    );
    ui.c.fill_circle_glow(
        Point::new(body.right() - 100.0, body.bottom() - 40.0),
        240.0,
        palette::AURORA_VIOLET.with_alpha(0.06),
    );
    ui.c.pop_shape_mask();

    // Thẻ kính tinh tế phía sau lịch bên trái.
    let cal_card = Rect::new(
        body.x + l.grid.x - 10.0,
        body.y + l.weekdays.y - 6.0,
        l.grid.w + 20.0,
        l.grid.bottom() - l.weekdays.y + 14.0,
    );
    ui.c.fill_rrect(cal_card, 14.0, Color::white(0.035));
    ui.c.stroke_rrect(cal_card.inset(0.5, 0.5), 13.5, Color::white(0.08), 1.0);

    top_bar(ui, st, &l, body, today, &mut cmds);
    calendar(ui, st, &l, body, today, &mut cmds);
    let top = Point::new(body.x + l.divider_x, body.y + 50.0);
    ui.c.line(top, Point::new(top.x, body.bottom() - 28.0), Color::white(0.08), 1.0);

    // Ở bên phải, mở trình chỉnh sửa nếu có công việc đang mở (và còn tồn tại); nếu không thì hiển thị các danh sách.
    match st.ui.planner.editing.filter(|id| st.store.todo.task(*id).is_some()) {
        Some(id) => {
            let er = editor_rects(&l, body.h);
            editor(ui, st, &er, body, today, id, &mut cmds);
            overlays(ui, st, &er, &l, body, id, &mut cmds);
        }
        None => {
            st.ui.planner.close_editor();
            match st.ui.planner.view {
                PlannerView::Month => lists(ui, st, &l, body, today, &mut cmds),
                PlannerView::Week => week(ui, st, &l, body, today, &mut cmds),
            }
            drag_layer(ui, st, &l, body, &mut cmds);
        }
    }
    st.cmds.extend(cmds);
}

/// Ngày đã chọn cùng danh sách và ô nhập của nó, và "No date" cùng phần của nó.
fn lists(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let p = &mut st.ui.planner;
    let title_r = at(l.day_title);
    let day_text = fmt_heading(p.selected);
    let heading = TextStyle::new(TITLE_SIZE).weight(Weight::Bold);
    ui.c.text(&day_text, title_r, &heading);
    let mut next_x = title_r.x + ui.c.measure(&day_text, &heading, title_r.w).0;
    if st.settings.lunar_planner {
        let lunar = notchneik_core::lunar::solar_to_lunar(p.selected);
        let sep = " · ";
        let sep_style = TextStyle::new(13.0).weight(Weight::Semibold).color(palette::TEXT_DIM);
        let sep_w = ui.c.measure(sep, &sep_style, (title_r.right() - next_x).max(0.0)).0;
        ui.c.text(
            sep,
            Rect::new(next_x, title_r.y, sep_w.min((title_r.right() - next_x).max(0.0)), title_r.h),
            &sep_style,
        );
        next_x += sep_w;

        let lunar_text = if notchneik_core::lunar::is_hoang_dao(p.selected, lunar) {
            format!(
                "{} {} · {}",
                notchneik_core::lunar::format_short(lunar),
                notchneik_core::t!("Lunar", "ÂL"),
                notchneik_core::t!("Auspicious", "Hoàng Đạo")
            )
        } else {
            format!(
                "{} {}",
                notchneik_core::lunar::format_short(lunar),
                notchneik_core::t!("Lunar", "ÂL")
            )
        };
        let lunar_style = TextStyle::new(13.0).weight(Weight::Semibold).color(palette::AURORA_CYAN);
        let rem_w = (title_r.right() - next_x).max(0.0);
        let lunar_w = ui.c.measure(&lunar_text, &lunar_style, rem_w).0;
        ui.c.text(
            &lunar_text,
            Rect::new(next_x, title_r.y, lunar_w.min(rem_w), title_r.h),
            &lunar_style,
        );
        next_x += lunar_w;
    }
    let entries = st.store.todo.day_view(p.selected, today);
    let (cal_rev, cal_events) = calendars::snapshot();
    let day_events: Vec<Occurrence> = if cal_events.is_empty() {
        Vec::new()
    } else {
        p.ical_month
            .get((cal_rev, p.selected, p.selected), || {
                calendars::occurrences_between(&cal_events, p.selected, p.selected)
            })
            .iter()
            .filter(|o| o.day == p.selected)
            .cloned()
            .collect()
    };
    if !entries.is_empty() {
        let done_count = entries.iter().filter(|e| e.state == EntryState::Done).count();
        let count_text = format!("{done_count}/{}", entries.len());
        let badge_w = (count_text.len() as f32 * 7.2 + 12.0).max(28.0);
        let badge = Rect::new(next_x + 8.0, title_r.center().y - 9.0, badge_w, 18.0);
        ui.c.fill_rrect(badge, 9.0, palette::AURORA_CYAN.with_alpha(0.16));
        ui.c.stroke_rrect(badge.inset(0.5, 0.5), 8.5, palette::AURORA_CYAN.with_alpha(0.32), 1.0);
        ui.c.text(
            &count_text,
            badge,
            &TextStyle::new(10.5).weight(Weight::Semibold).color(palette::AURORA_CYAN).center(),
        );
    }
    let full = st.store.todo.open_count() >= MAX_OPEN;
    let day_rows = at(l.day_rows);
    let day = day_list(
        ui,
        "planner.day",
        &day_events,
        &entries,
        day_rows,
        &mut p.day_scroll,
        (today, p.selected),
        cmds,
    );
    if entries.is_empty() && day_events.is_empty() {
        let ic = Rect::from_center(Point::new(day_rows.center().x, day_rows.center().y - 12.0), 18.0, 18.0);
        ui.c.icon(Icon::ListChecks, ic, palette::TEXT_FAINT.with_alpha(0.65));
        let empty_r = Rect::new(day_rows.x, ic.bottom() + 4.0, day_rows.w, 18.0);
        let empty = TextStyle::new(SECTION_SIZE).color(palette::TEXT_DIM).center();
        ui.c.text(&NOTHING_ON_DAY, empty_r, &empty);
    }
    let w = weekday_name(p.selected);
    let placeholder = notchneik_core::tf!("Add on {w}…", "Thêm vào {w}…");
    let field = ui.text_field(wid("planner.day.add"), at(l.day_add), &mut p.day_buf, &placeholder, MAX_TITLE);
    // Khi đủ 200 việc đang mở, ô nhập vẫn giữ lại nội dung đã gõ (D72).
    if field.submitted && !full {
        let title = std::mem::take(&mut p.day_buf);
        cmds.push(Command::Todo(TodoCmd::Add {
            title,
            date: Some(p.selected),
        }));
    }

    let nt = at(l.nodate_title);
    ui.c.line(
        Point::new(nt.x, nt.y - 4.0),
        Point::new(nt.right(), nt.y - 4.0),
        Color::white(0.07),
        1.0,
    );
    let dot = Point::new(nt.x + 4.0, nt.center().y);
    ui.c.fill_circle_glow(dot, 5.5, palette::AURORA_VIOLET.with_alpha(0.45));
    ui.c.fill_circle(dot, 2.5, palette::AURORA_VIOLET);
    let section = TextStyle::new(SECTION_SIZE).weight(Weight::Semibold).color(palette::TEXT_DIM);
    ui.c.text(&NO_DATE, Rect::new(nt.x + 12.0, nt.y, (nt.w - 12.0).max(0.0), nt.h), &section);
    let entries = st.store.todo.no_date_view();
    let nodate_rows = at(l.nodate_rows);
    let nodate = list(
        ui,
        "planner.nodate",
        &entries,
        nodate_rows,
        &mut p.nodate_scroll,
        (today, today),
        cmds,
    );
    let field = ui.text_field(
        wid("planner.nodate.add"),
        at(l.nodate_add),
        &mut p.nodate_buf,
        &ADD_NO_DATE,
        MAX_TITLE,
    );
    if field.submitted && !full {
        let title = std::mem::take(&mut p.nodate_buf);
        cmds.push(Command::Todo(TodoCmd::Add { title, date: None }));
    }
    // Trong khi kéo, thả lên tiêu đề không mở trình chỉnh sửa (D74).
    if p.drag.is_none() {
        if let Some(id) = day.opened.or(nodate.opened) {
            p.editing = Some(id);
        }
        p.drag = day.drag.or(nodate.drag);
    }
}

/// Các hình chữ nhật được nhóm của trình chỉnh sửa công việc ở cột bên phải.
struct EditorRects {
    back: Rect,
    title_card: Rect,
    title: Rect,
    sched_card: Rect,
    day_label: Rect,
    day_value: Rect,
    no_date: Rect,
    hint: Rect,
    sched_div_y: f32,
    time_label: Rect,
    minus: Rect,
    time_value: Rect,
    plus: Rect,
    clear: Rect,
    org_card: Rect,
    list_label: Rect,
    list_value: Rect,
    org_div_y: f32,
    repeat_label: Rect,
    repeat_value: Rect,
    note_card: Rect,
    note_label: Rect,
    note: Rect,
    delete: Rect,
    toggle_done: Rect,
    save: Rect,
}

fn editor_rects(l: &PlannerLayout, body_h: f32) -> EditorRects {
    let x = l.day_rows.x;
    let w = l.day_rows.w;
    let right = x + w;
    let pad = 12.0;
    let label_w = 82.0;
    let val_x = x + pad + label_w;
    let val_w = (right - pad - val_x).max(60.0);
    let compact = body_h < 420.0;
    let gap = if compact { 6.0 } else { 10.0 };
    let r = |rx: f32, ry: f32, rw: f32, rh: f32| Rect::new(rx, ry, rw, rh);

    let back_h = if compact { 22.0 } else { 24.0 };
    let back = r(x, 46.0, 78.0, back_h);

    let title_card_y = back.bottom() + gap;
    let title_card_h = if compact { 36.0 } else { 44.0 };
    let title_h = if compact { 28.0 } else { 30.0 };
    let title_card = r(x, title_card_y, w, title_card_h);
    let title = r(
        x + 18.0,
        title_card_y + (title_card_h - title_h) * 0.5,
        (w - 28.0).max(40.0),
        title_h,
    );

    let sched_y = title_card.bottom() + gap;
    let row_h = if compact { 22.0 } else { 24.0 };
    let day_y = sched_y + if compact { 6.0 } else { 10.0 };
    let no_date_w = 94.0;
    let no_date = r(right - pad - no_date_w, day_y, no_date_w, row_h);
    let day_value = r(val_x, day_y, (no_date.x - 6.0 - val_x).max(60.0), row_h);
    let hint_h = if compact { 11.0 } else { 12.0 };
    let hint = r(x + pad, day_y + row_h + 2.0, (w - pad * 2.0).max(40.0), hint_h);
    let sched_div_y = hint.bottom() + if compact { 3.0 } else { 4.0 };
    let time_y = sched_div_y + if compact { 5.0 } else { 8.0 };
    let step_w = 112.0;
    let step_x = right - pad - step_w;
    let minus = r(step_x, time_y, 26.0, row_h);
    let plus = r(step_x + step_w - 26.0, time_y, 26.0, row_h);
    let time_value = r(minus.right(), time_y, step_w - 52.0, row_h);
    let clear = r(step_x - 28.0, time_y, 22.0, row_h);
    let sched_card = r(x, sched_y, w, (time_y + row_h + if compact { 6.0 } else { 10.0 }) - sched_y);

    let org_y = sched_card.bottom() + gap;
    let org_row_h = if compact { 22.0 } else { 26.0 };
    let list_y = org_y + if compact { 6.0 } else { 8.0 };
    let org_div_y = list_y + org_row_h + if compact { 3.0 } else { 4.0 };
    let repeat_y = org_div_y + if compact { 3.0 } else { 4.0 };
    let org_card = r(x, org_y, w, (repeat_y + org_row_h + if compact { 6.0 } else { 8.0 }) - org_y);

    let note_y = org_card.bottom() + gap;
    let note_lbl_y = note_y + if compact { 4.0 } else { 8.0 };
    let note_lbl_h = if compact { 12.0 } else { 14.0 };
    let note_field_y = note_lbl_y + note_lbl_h + if compact { 1.0 } else { 4.0 };
    let note_field_h = if compact { 24.0 } else { 28.0 };
    let note_card = r(
        x,
        note_y,
        w,
        (note_field_y + note_field_h + if compact { 4.0 } else { 8.0 }) - note_y,
    );

    let foot_h = if compact { 26.0 } else { 30.0 };
    let foot_y = if compact { body_h - 46.0 } else { body_h - 52.0 };
    let foot_gap = 8.0;
    let del_w = (w * 0.25).clamp(68.0, 86.0);
    let save_w = (w * 0.28).clamp(72.0, 96.0);
    let mid_x = x + del_w + foot_gap;
    let mid_w = (right - save_w - foot_gap - mid_x).max(80.0);

    EditorRects {
        back,
        title_card,
        title,
        sched_card,
        day_label: r(x + pad, day_y, label_w - 6.0, row_h),
        day_value,
        no_date,
        hint,
        sched_div_y,
        time_label: r(x + pad, time_y, label_w - 6.0, row_h),
        minus,
        time_value,
        plus,
        clear,
        org_card,
        list_label: r(x + pad, list_y, label_w - 6.0, org_row_h),
        list_value: r(val_x, list_y, val_w, org_row_h),
        org_div_y,
        repeat_label: r(x + pad, repeat_y, label_w - 6.0, org_row_h),
        repeat_value: r(val_x, repeat_y, val_w, org_row_h),
        note_card,
        note_label: r(x + pad, note_lbl_y, (w - pad * 2.0).max(40.0), note_lbl_h),
        note: r(x + pad, note_field_y, (w - pad * 2.0).max(40.0), note_field_h),
        delete: r(x, foot_y, del_w, foot_h),
        toggle_done: r(mid_x, foot_y, mid_w, foot_h),
        save: r(right - save_w, foot_y, save_w, foot_h),
    }
}

/// Trình chỉnh sửa công việc `id` được tổ chức thành các thẻ kính gọn gàng.
fn editor(ui: &mut Ui, st: &mut AppState, e: &EditorRects, body: Rect, today: Date, id: u64, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let p = &mut st.ui.planner;
    let Some(task) = st.store.todo.task(id) else {
        return;
    };
    if p.loaded != Some(id) {
        p.title_buf = task.title.clone();
        p.note_buf = task.note.clone();
        p.loaded = Some(id);
        if let Some(d) = task.date {
            p.select(d);
        }
    }
    let edit = |c: TodoCmd| Command::Todo(c);
    let label = TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM);
    let value = TextStyle::new(VALUE_SIZE);
    let color = st.store.todo.list(task.list).color.color();
    let task_done = task.done;
    let draw_card = |ui: &mut Ui, r: Rect, fill_a: f32, border_a: f32| {
        ui.c.fill_rrect(r, 12.0, Color::white(fill_a));
        ui.c.stroke_rrect(r.inset(0.5, 0.5), 11.5, Color::white(border_a), 1.0);
    };

    if ui
        .pill(
            wid("planner.edit.back"),
            at(e.back),
            &BACK,
            Some(Icon::ChevronLeft),
            PillStyle::Utility,
        )
        .clicked
    {
        p.close_editor();
        return;
    }

    // 1. Thẻ tiêu đề có thanh nhấn màu của danh sách.
    let tc = at(e.title_card);
    draw_card(ui, tc, 0.045, 0.10);
    ui.c.fill_rrect(Rect::new(tc.x + 8.0, tc.center().y - 9.0, 3.0, 18.0), 1.5, color);
    let title = ui.text_field(
        wid("planner.edit.title"),
        at(e.title),
        &mut p.title_buf,
        &TITLE_PLACEHOLDER,
        MAX_TITLE,
    );
    if title.changed {
        cmds.push(edit(TodoCmd::SetTitle(id, p.title_buf.clone())));
    }

    // 2. Thẻ lịch trình (Ngày và Giờ).
    let sc = at(e.sched_card);
    draw_card(ui, sc, 0.035, 0.08);
    ui.c.text(&DAY, at(e.day_label), &label);
    let day = task.date.map_or_else(|| NO_DATE.to_string(), |d| fmt_day(d, today));
    let dv = at(e.day_value);
    ui.c.fill_rrect(dv, 7.0, Color::white(0.07));
    ui.c.stroke_rrect(dv.inset(0.5, 0.5), 6.5, Color::white(0.10), 1.0);
    ui.c.text(&day, Rect::new(dv.x + 8.0, dv.y, (dv.w - 12.0).max(0.0), dv.h), &value);
    if task.date.is_some()
        && ui
            .pill(wid("planner.edit.nodate"), at(e.no_date), &NO_DATE, None, PillStyle::Utility)
            .clicked
    {
        cmds.push(edit(TodoCmd::SetDate(id, None)));
    }
    ui.c.text(&HINT, at(e.hint), &TextStyle::new(HINT_SIZE).color(palette::TEXT_FAINT));
    ui.c.line(
        Point::new(sc.x + 12.0, body.y + e.sched_div_y),
        Point::new(sc.right() - 12.0, body.y + e.sched_div_y),
        Color::white(0.07),
        1.0,
    );
    ui.c.text(&TIME, at(e.time_label), &label);
    let time_cap = Rect::new(body.x + e.minus.x, body.y + e.minus.y, e.plus.right() - e.minus.x, e.minus.h);
    ui.c.fill_rrect(time_cap, 8.0, Color::white(0.06));
    ui.c.stroke_rrect(time_cap.inset(0.5, 0.5), 7.5, Color::white(0.10), 1.0);
    let start = default_time(&st.local, task.date);
    let dim = palette::TEXT_DIM;
    if ui
        .icon_button(wid("planner.edit.minus"), at(e.minus), Icon::Minus, dim, ARROW_ICON)
        .clicked
    {
        cmds.push(edit(TodoCmd::SetTime(id, Some(step_time(task.time, -1, start)))));
    }
    let time = task.time.map_or_else(|| NO_TIME.to_string(), fmt_time);
    ui.c.text(&time, at(e.time_value), &value.tabular().center());
    if ui
        .icon_button(wid("planner.edit.plus"), at(e.plus), Icon::Plus, dim, ARROW_ICON)
        .clicked
    {
        cmds.push(edit(TodoCmd::SetTime(id, Some(step_time(task.time, 1, start)))));
    }
    if task.time.is_some()
        && ui
            .icon_button(wid("planner.edit.clear"), at(e.clear), Icon::Close, dim, 12.0)
            .clicked
    {
        cmds.push(edit(TodoCmd::SetTime(id, None)));
    }

    // 3. Thẻ sắp xếp (Danh sách và Lặp lại, bộ chọn rộng toàn phần).
    let oc = at(e.org_card);
    draw_card(ui, oc, 0.035, 0.08);
    ui.c.text(&LIST, at(e.list_label), &label);
    let list = st.store.todo.list(task.list);
    if chip(ui, wid("planner.edit.list"), at(e.list_value), Some(list.color.color()), &list.name) {
        p.menu = Some(Menu::List);
        p.list_edit = None;
    }
    ui.c.line(
        Point::new(oc.x + 12.0, body.y + e.org_div_y),
        Point::new(oc.right() - 12.0, body.y + e.org_div_y),
        Color::white(0.07),
        1.0,
    );
    ui.c.text(&REPEAT, at(e.repeat_label), &label);
    if chip(ui, wid("planner.edit.repeat"), at(e.repeat_value), None, task.repeat.label()) {
        p.menu = Some(Menu::Repeat);
        p.list_edit = None;
    }

    // 4. Thẻ ghi chú rộng toàn phần.
    draw_card(ui, at(e.note_card), 0.035, 0.08);
    ui.c.text(
        &NOTE,
        at(e.note_label),
        &TextStyle::new(10.5).weight(Weight::Semibold).color(palette::TEXT_DIM),
    );
    let note = ui.text_field(wid("planner.edit.note"), at(e.note), &mut p.note_buf, &NOTE_PLACEHOLDER, MAX_NOTE);
    if note.changed {
        cmds.push(edit(TodoCmd::SetNote(id, p.note_buf.clone())));
    }

    // 5. Chân trang hành động: Xóa | Hoàn thành (xanh lá) / Mở lại | Lưu.
    let delete = PillStyle::UtilityAccent(palette::RED);
    if ui.pill(wid("planner.edit.delete"), at(e.delete), &DELETE, None, delete).clicked {
        cmds.push(edit(TodoCmd::Delete(id)));
        p.close_editor();
        return;
    }
    let (toggle_label, toggle_icon, toggle_style) = if task_done {
        (REOPEN, Icon::Reset, PillStyle::Utility)
    } else {
        (COMPLETE, Icon::CheckCircle, PillStyle::Primary(palette::GREEN))
    };
    if ui
        .pill(
            wid("planner.edit.toggle_done"),
            at(e.toggle_done),
            &toggle_label,
            Some(toggle_icon),
            toggle_style,
        )
        .clicked
    {
        let c = if task_done {
            TodoCmd::Uncheck(id, today)
        } else {
            TodoCmd::Check(id)
        };
        cmds.push(edit(c));
        p.close_editor();
        return;
    }
    if ui
        .pill(
            wid("planner.edit.save"),
            at(e.save),
            &SAVE,
            None,
            PillStyle::Primary(palette::AURORA_CYAN),
        )
        .clicked
    {
        cmds.push(Command::SaveStore);
        p.close_editor();
    }
}

/// Một tùy chọn trong menu: văn bản, màu chấm nếu có và liệu
/// có thể chọn hay không.
type MenuItem<'a> = (&'a str, Option<Color>, bool);

/// Một bộ chọn của trình chỉnh sửa: nền trường, chấm màu nếu có và
/// văn bản của nó. Trả về việc có được nhấn hay không.
fn chip(ui: &mut Ui, id: WidgetId, r: Rect, dot: Option<Color>, text: &str) -> bool {
    let resp = ui.button(id, r);
    let bg = if resp.hovered { palette::SURFACE_HOVER } else { palette::SURFACE };
    ui.c.fill_rrect(r, CHIP_RADIUS, bg);
    ui.c.stroke_rrect(
        r.inset(0.5, 0.5),
        CHIP_RADIUS - 0.5,
        Color::white(if resp.hovered { 0.18 } else { 0.10 }),
        1.0,
    );
    let mut x = r.x + 10.0;
    if let Some(c) = dot {
        ui.c.fill_circle(Point::new(x + 4.0, r.center().y), 4.0, c);
        x += 14.0;
    }
    let tr = Rect::new(x, r.y, (r.right() - x - 22.0).max(0.0), r.h);
    ui.c.text(text, tr, &TextStyle::new(CHIP_SIZE));
    ui.c.icon(
        Icon::ChevronDown,
        Rect::from_center(Point::new(r.right() - 12.0, r.center().y), 11.0, 11.0),
        palette::TEXT_DIM,
    );
    resp.clicked
}

/// Thành phần nằm trên cùng khi trình chỉnh sửa đang mở (D72): menu danh sách hoặc
/// lặp lại, hoặc trình chỉnh sửa danh sách. Vẽ sau cùng để nằm lên
/// trên và đăng ký trước một nền chặn các cú nhấp bên dưới.
fn overlays(ui: &mut Ui, st: &mut AppState, e: &EditorRects, l: &PlannerLayout, body: Rect, id: u64, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let todo = &st.store.todo;
    let p = &mut st.ui.planner;
    let Some(task) = todo.task(id) else {
        return;
    };
    if let Some(menu) = p.menu {
        // Nhấp ra ngoài các tùy chọn sẽ đóng menu.
        if ui.interact(wid("planner.menu.backdrop"), body, CursorKind::Arrow).clicked {
            p.menu = None;
            return;
        }
        let (anchor, items): (Rect, Vec<MenuItem>) = match menu {
            Menu::List => {
                let mut items: Vec<MenuItem> = todo
                    .lists
                    .iter()
                    .map(|list| (list.name.as_str(), Some(list.color.color()), true))
                    .collect();
                items.push((&NEW_LIST_ITEM, None, todo.lists.len() < MAX_LISTS));
                items.push((&RENAME, None, true));
                items.push((&DELETE, None, todo.can_delete_list(task.list)));
                (e.list_value, items)
            }
            Menu::Repeat => (e.repeat_value, Repeat::ALL.iter().map(|r| (r.label(), None, true)).collect()),
        };
        let m = menu_rect(anchor, items.len(), body.h);
        let panel = at(m);
        ui.c.fill_rrect(
            panel.inset(-5.0, -5.0).offset(0.0, 4.0),
            MENU_RADIUS + 2.0,
            Color::rgba(0.0, 0.0, 0.0, 0.35),
        );
        ui.c.fill_rrect(panel.inset(-4.0, -4.0), MENU_RADIUS, MENU_BG);
        ui.c.stroke_rrect(panel.inset(-4.0, -4.0), MENU_RADIUS, Color::white(0.14), 1.0);
        let mut picked = None;
        for (i, (text, dot, enabled)) in items.iter().enumerate() {
            let r = at(menu_item(m, i));
            let resp = ui.button(wid_n("planner.menu.item", i as u64), r);
            if resp.hovered && *enabled {
                ui.c.fill_rrect(r, 6.0, Color::white(0.08));
            }
            let mut x = r.x + 10.0;
            if let Some(c) = dot {
                ui.c.fill_circle(Point::new(x + 4.0, r.center().y), 4.0, *c);
                x += 14.0;
            }
            let color = if *enabled { palette::TEXT } else { palette::DISABLED };
            let tr = Rect::new(x, r.y, (r.right() - x - 8.0).max(0.0), r.h);
            ui.c.text(text, tr, &TextStyle::new(CHIP_SIZE).color(color));
            if resp.clicked && *enabled {
                picked = Some(i);
            }
        }
        let Some(i) = picked else {
            return;
        };
        p.menu = None;
        match menu {
            Menu::Repeat => cmds.push(Command::Todo(TodoCmd::SetRepeat(id, Repeat::ALL[i]))),
            Menu::List => {
                let n = todo.lists.len();
                if i < n {
                    cmds.push(Command::Todo(TodoCmd::SetList(id, todo.lists[i].id)));
                } else if i == n {
                    cmds.push(Command::Todo(TodoCmd::AddList {
                        for_task: id,
                        name: NEW_LIST.to_string(),
                    }));
                } else if i == n + 1 {
                    p.list_edit = Some(task.list);
                    p.list_name_buf = todo.list(task.list).name.clone();
                } else {
                    cmds.push(Command::Todo(TodoCmd::DeleteList(task.list)));
                }
            }
        }
        return;
    }

    let Some(lid) = p.list_edit else {
        return;
    };
    let Some(list) = todo.lists.iter().find(|list| list.id == lid) else {
        p.list_edit = None;
        return;
    };
    let le = list_editor(e.list_value, l.w - 24.0, body.h);
    let panel = at(le.panel);
    // Bảng này chặn các cú nhấp để không truyền xuống phần ghi chú bên dưới.
    ui.interact(wid("planner.listedit.panel"), panel, CursorKind::Arrow);
    ui.c.fill_rrect(panel, MENU_RADIUS, MENU_BG);
    ui.c.stroke_rrect(panel, MENU_RADIUS, Color::white(0.12), 1.0);
    let name = ui.text_field(
        wid("planner.listedit.name"),
        at(le.name),
        &mut p.list_name_buf,
        &NEW_LIST,
        MAX_LIST_NAME,
    );
    if name.changed {
        cmds.push(Command::Todo(TodoCmd::RenameList(lid, p.list_name_buf.clone())));
    }
    let mut close = name.submitted;
    for (i, color) in ListColor::ALL.iter().enumerate() {
        let r = at(le.swatches[i]);
        if ui.button(wid_n("planner.listedit.color", i as u64), r).clicked {
            cmds.push(Command::Todo(TodoCmd::RecolorList(lid, *color)));
        }
        ui.c.fill_circle(r.center(), r.w / 2.0 - 1.0, color.color());
        if *color == list.color {
            ui.c.stroke_circle(r.center(), r.w / 2.0 + 2.0, Color::white(0.9), 1.5);
        }
    }
    if todo.can_delete_list(lid)
        && ui
            .pill(
                wid("planner.listedit.delete"),
                at(le.delete),
                &DELETE,
                None,
                PillStyle::UtilityAccent(palette::RED),
            )
            .clicked
    {
        cmds.push(Command::Todo(TodoCmd::DeleteList(lid)));
        close = true;
    }
    let done = PillStyle::Primary(list.color.color());
    if ui.pill(wid("planner.listedit.done"), at(le.done), &LIST_DONE, None, done).clicked {
        close = true;
    }
    if close {
        p.list_edit = None;
        ui.blur();
    }
}

/// "Next 7 days" (D73): cột bên phải là lịch trình từ hôm nay (kèm các việc
/// quá hạn) đến 6 ngày tới, có tiêu đề theo từng ngày và bỏ qua ngày
/// trống; con lăn cuộn từng mục một.
fn week(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let title_r = l.day_title.offset(body.x, body.y);
    let heading_style = TextStyle::new(TITLE_SIZE).weight(Weight::Bold);
    let title_text = NEXT_7_DAYS.to_string();
    ui.c.text(&title_text, title_r, &heading_style);
    let mut next_x = title_r.x + ui.c.measure(&title_text, &heading_style, title_r.w).0;

    let sep = " · ";
    let sep_style = TextStyle::new(13.0).weight(Weight::Semibold).color(palette::TEXT_DIM);
    let sep_w = ui.c.measure(sep, &sep_style, (title_r.right() - next_x).max(0.0)).0;
    ui.c.text(
        sep,
        Rect::new(next_x, title_r.y, sep_w.min((title_r.right() - next_x).max(0.0)), title_r.h),
        &sep_style,
    );
    next_x += sep_w;

    let end = today.add_days(6);
    let range_text = format!("{:02}/{:02} – {:02}/{:02}", today.day, today.month, end.day, end.month);
    let range_style = TextStyle::new(13.0).weight(Weight::Semibold).color(palette::AURORA_CYAN);
    let rem_w = (title_r.right() - next_x).max(0.0);
    ui.c.text(&range_text, Rect::new(next_x, title_r.y, rem_w, title_r.h), &range_style);

    let full = l.agenda.offset(body.x, body.y);
    let list_y = title_r.bottom() + 4.0;
    let r = Rect::new(full.x, list_y, full.w, (full.bottom() - list_y).max(0.0));
    let days = st.store.todo.agenda(today, 7);
    let (cal_rev, cal_events) = calendars::snapshot();
    let p = &mut st.ui.planner;
    let week_events = if cal_events.is_empty() {
        Vec::new()
    } else {
        p.ical_week
            .get((cal_rev, today, end), || calendars::occurrences_between(&cal_events, today, end))
            .clone()
    };

    enum WeekItem<'a> {
        Heading(Date),
        Event(&'a Occurrence),
        Task(Date, &'a DayEntry<'a>),
    }

    let mut all_dates: Vec<Date> = days.iter().map(|(d, _)| *d).collect();
    for ev in &week_events {
        if !all_dates.contains(&ev.day) {
            all_dates.push(ev.day);
        }
    }
    all_dates.sort();

    if all_dates.is_empty() {
        let empty = TextStyle::new(SECTION_SIZE).color(palette::TEXT_DIM).center();
        ui.c.text(&NOTHING_THIS_WEEK, r, &empty);
        return;
    }

    let mut items: Vec<WeekItem<'_>> = Vec::new();
    for d in all_dates {
        items.push(WeekItem::Heading(d));
        for ev in week_events.iter().filter(|ev| ev.day == d) {
            items.push(WeekItem::Event(ev));
        }
        if let Some((_, entries)) = days.iter().find(|(day, _)| *day == d) {
            for e in entries {
                items.push(WeekItem::Task(d, e));
            }
        }
    }
    let height = |item: &WeekItem<'_>| match item {
        WeekItem::Heading(_) => AGENDA_HEADER_H,
        WeekItem::Event(_) | WeekItem::Task(_, _) => ROW_H,
    };
    let mut max_scroll = items.len();
    let mut tail = 0.0;
    while max_scroll > 0 && tail + height(&items[max_scroll - 1]) <= r.h {
        max_scroll -= 1;
        tail += height(&items[max_scroll]);
    }
    if max_scroll > 0 {
        let w = ui.wheel_in(r);
        if w > 0.0 {
            p.agenda_scroll = p.agenda_scroll.saturating_sub(1);
        } else if w < 0.0 {
            p.agenda_scroll += 1;
        }
    }
    p.agenda_scroll = p.agenda_scroll.min(max_scroll);
    let heading = TextStyle::new(SECTION_SIZE).weight(Weight::Semibold).color(palette::TEXT_DIM);
    let mut y = r.y;
    for item in items.iter().skip(p.agenda_scroll) {
        let h = height(item);
        if y + h > r.bottom() + 0.5 {
            break;
        }
        let row = Rect::new(r.x, y, r.w, h);
        match item {
            WeekItem::Heading(d) => ui.c.text(&fmt_heading(*d), row, &heading),
            WeekItem::Event(ev) => draw_ical_row(ui, ev, row),
            WeekItem::Task(d, e) => {
                let resp = entry_row(ui, wid_n("planner.week", d.days() as u64), e, row, today, ROW_SIZE);
                let EntrySource::Task(id) = e.source;
                if resp.toggled {
                    cmds.extend(check_cmd(e, *d));
                }
                if p.drag.is_none() {
                    if resp.opened {
                        p.editing = Some(id);
                    }
                    p.drag = drag_start(e, &resp);
                }
            }
        }
        y += h;
    }
}

/// Những gì đã xảy ra trong một danh sách ở khung hình này: tiêu đề được nhấn và hàng
/// bắt đầu được kéo.
#[derive(Debug, Default)]
struct ListResp {
    opened: Option<u64>,
    drag: Option<Drag>,
}

/// Hàng của `e` bắt đầu được kéo nếu con trỏ đã di chuyển đủ xa
/// khi đang nhấn giữ trên tiêu đề của nó (D74). Chỉ áp dụng cho việc đang mở và
/// quá hạn: việc dự kiến sẽ làm dịch công việc thật, còn việc đã xong thì không thay đổi
/// gì hiển thị (D77).
fn drag_start(e: &DayEntry, resp: &RowResp) -> Option<Drag> {
    if !matches!(e.state, EntryState::Open | EntryState::Overdue(_)) {
        return None;
    }
    let (dx, dy) = resp.drag?;
    let EntrySource::Task(id) = e.source;
    is_drag(dx, dy).then(|| Drag {
        id,
        title: e.title.to_string(),
        color: e.color,
    })
}

/// Hàng đang được kéo (D74): làm nổi bật đích bên dưới con trỏ, vẽ
/// hàng bóng mờ và khi thả nút chuột sẽ chuyển công việc sang ngày đó hoặc sang "No
/// date". Thả ngoài đích chỉ kết thúc thao tác kéo.
fn drag_layer(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, cmds: &mut Vec<Command>) {
    let p = &mut st.ui.planner;
    let Some(drag) = p.drag.as_ref() else {
        return;
    };
    let nodate_visible = p.view == PlannerView::Month && p.editing.is_none();
    let rel = |pt: Point| Point::new(pt.x - body.x, pt.y - body.y);
    if let Some((_, pos)) = ui.input.released {
        if let Some(target) = l.drop_target(rel(pos), nodate_visible) {
            let date = match target {
                DropTarget::Day(i) => Some(month_grid(p.year, p.month)[i]),
                DropTarget::NoDate => None,
            };
            cmds.push(Command::Todo(TodoCmd::SetDate(drag.id, date)));
        }
        p.drag = None;
        return;
    }
    // Nút chuột được thả ra mà không báo trước (mất capture): hủy bỏ.
    let (true, Some(m)) = (ui.input.down, ui.input.mouse) else {
        p.drag = None;
        return;
    };
    let color = drag.color.color();
    match l.drop_target(rel(m), nodate_visible) {
        Some(DropTarget::Day(i)) => {
            let cell = l.cell_rect(i).offset(body.x, body.y).inset(2.0, 2.0);
            ui.c.fill_rrect(cell, CELL_RADIUS, color.with_alpha(DROP_ALPHA));
        }
        Some(DropTarget::NoDate) => {
            let zone = l.nodate_zone().offset(body.x, body.y).inset(-4.0, -2.0);
            ui.c.stroke_rrect(zone, CELL_RADIUS, color, 1.0);
        }
        None => {}
    }
    let ghost = Rect::new(m.x - 20.0, m.y - ROW_H / 2.0, GHOST_W, ROW_H);
    ui.c.fill_rrect(ghost, CELL_RADIUS, MENU_BG.mul_alpha(0.9));
    ui.c.icon(
        Icon::Circle,
        Rect::from_center(Point::new(ghost.x + 12.0, ghost.center().y), 14.0, 14.0),
        color,
    );
    let text = Rect::new(ghost.x + 24.0, ghost.y, ghost.w - 30.0, ghost.h);
    ui.c.text(&drag.title, text, &TextStyle::new(ROW_SIZE));
    ui.request_anim();
}

/// Tháng với ‹ ›, "Today", bộ chọn chế độ xem phân đoạn và nút đóng (⤡).
fn top_bar(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let p = &mut st.ui.planner;
    let title = TextStyle::new(16.0).weight(Weight::Bold);
    ui.c.text(&fmt_month(p.year, p.month), at(l.title), &title);
    let dim = palette::TEXT_DIM;
    let nav_btn = |ui: &mut Ui, id: &str, r: Rect, icon: Icon| -> bool {
        let resp = ui.interact(wid(id), r, CursorKind::Hand);
        ui.c.fill_circle(r.center(), r.h / 2.0, Color::white(if resp.hovered { 0.14 } else { 0.07 }));
        ui.c.icon(
            icon,
            Rect::from_center(r.center(), ARROW_ICON, ARROW_ICON),
            if resp.hovered { palette::TEXT } else { dim },
        );
        resp.clicked
    };
    let mut step = 0;
    if nav_btn(ui, "planner.prev", at(l.prev), Icon::ChevronLeft) {
        step = -1;
    }
    if nav_btn(ui, "planner.next", at(l.next), Icon::ChevronRight) {
        step = 1;
    }
    if step != 0 {
        (p.year, p.month) = add_months(p.year, p.month, step);
    }
    if ui
        .pill(
            wid("planner.today"),
            at(l.today),
            &TODAY,
            None,
            PillStyle::UtilityAccent(palette::AURORA_CYAN),
        )
        .clicked
    {
        p.select(today);
        if let Some(id) = p.editing {
            cmds.push(Command::Todo(TodoCmd::SetDate(id, Some(today))));
        }
    }
    // Bộ chọn chế độ xem phân đoạn dạng viên nang đồng bộ `.chip.active` của Music Hub.
    let seg_r = Rect::new(
        body.x + l.view_month.x - 3.0,
        body.y + l.view_month.y - 3.0,
        l.view_week.right() - l.view_month.x + 6.0,
        l.view_month.h + 6.0,
    );
    ui.c.fill_rrect(seg_r, seg_r.h / 2.0, Color::white(0.065));
    ui.c.stroke_rrect(seg_r.inset(0.5, 0.5), (seg_r.h - 1.0) / 2.0, Color::white(0.12), 1.0);
    let light = ui.c.look().light;
    let (chip_on_bg, chip_on_fg) = if light {
        (Color::hex(0x0F172A), Color::hex(0xFFFFFF))
    } else {
        (Color::hex(0xF8FAFC), Color::hex(0x080B12))
    };
    for (view, rect, text, key) in [
        (PlannerView::Month, l.view_month, MONTH, "planner.view.month"),
        (PlannerView::Week, l.view_week, NEXT_7_DAYS, "planner.view.week"),
    ] {
        let r = at(rect);
        let resp = ui.interact(wid(key), r, CursorKind::Hand);
        let active = p.view == view;
        if active {
            ui.c.unthemed(|c| c.fill_rrect(r, r.h / 2.0, chip_on_bg));
        } else if resp.hovered {
            ui.c.fill_rrect(r, r.h / 2.0, Color::white(0.10));
        }
        ui.c.unthemed(|c| {
            let fg = if active {
                chip_on_fg
            } else if light {
                Color::rgba(0.06, 0.09, 0.16, 0.62)
            } else {
                Color::white(0.66)
            };
            let w = if active { Weight::Bold } else { Weight::Medium };
            c.text(&text, r, &TextStyle::new(11.5).weight(w).color(fg).center());
        });
        if resp.clicked {
            p.view = view;
            p.agenda_scroll = 0;
        }
    }
    if nav_btn(ui, "planner.close", at(l.close), Icon::Collapse) {
        cmds.push(Command::ClosePlanner);
    }
}

/// Lưới tháng: hôm nay màu lục lam, ngày đang chọn dùng dải màu Aurora, các
/// ngày của tháng khác làm mờ và có chấm sáng ở những ngày có công việc.
/// Khi trình chỉnh sửa đang mở, nhấp vào một ngày sẽ gán ngày đó cho công việc.
fn calendar(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    for (c, name) in WEEKDAYS.iter().enumerate() {
        let r = Rect::new(l.grid.x + c as f32 * l.cell_w, l.weekdays.y, l.cell_w, l.weekdays.h);
        let col = if c >= 5 {
            palette::AURORA_SKY.with_alpha(0.70)
        } else {
            palette::TEXT_DIM
        };
        let weekday = TextStyle::new(10.0).weight(Weight::Semibold).color(col).center();
        ui.c.text(name, at(r), &weekday);
    }
    let active_date = match st.ui.planner.editing {
        Some(id) => st.store.todo.task(id).and_then(|t| t.date),
        None => Some(st.ui.planner.selected),
    };
    let p = &mut st.ui.planner;
    let days = month_grid(p.year, p.month);
    let todo = &st.store.todo;
    let marks = p
        .marks
        .get((st.store_rev, days[0], days.len(), today), || {
            todo.marks(days[0], days.len(), today)
        })
        .clone();
    let (cal_rev, cal_events) = calendars::snapshot();
    let month_ical = if cal_events.is_empty() {
        Vec::new()
    } else {
        p.ical_month
            .get((cal_rev, days[0], days[days.len() - 1]), || {
                calendars::occurrences_between(&cal_events, days[0], days[days.len() - 1])
            })
            .clone()
    };
    let mut picked = None;
    for (i, (&day, mark)) in days.iter().zip(&marks).enumerate() {
        let r = at(l.cell_rect(i));
        let resp = ui.button(wid_n("planner.cell", i as u64), r);
        let cell = r.inset(2.5, 2.5);
        let is_selected = active_date == Some(day);
        let is_today = day == today;
        if is_selected {
            ui.c.fill_rrect_gradient(
                cell,
                9.0,
                palette::AURORA_CYAN.with_alpha(0.26),
                palette::AURORA_VIOLET.with_alpha(0.26),
                true,
            );
            ui.c.stroke_rrect_gradient(
                cell,
                9.0,
                palette::AURORA_CYAN.with_alpha(0.75),
                palette::AURORA_VIOLET.with_alpha(0.75),
                1.2,
            );
        } else if is_today {
            ui.c.fill_rrect(cell, 9.0, palette::AURORA_CYAN.with_alpha(0.08));
            ui.c.stroke_rrect(cell, 9.0, palette::AURORA_CYAN.with_alpha(0.70), 1.2);
        } else if resp.hovered {
            ui.c.fill_rrect(cell, 9.0, Color::white(0.08));
            ui.c.stroke_rrect(cell.inset(0.5, 0.5), 8.5, Color::white(0.10), 1.0);
        }
        let color = if is_selected {
            palette::TEXT
        } else if is_today {
            palette::AURORA_CYAN
        } else if day.month == p.month {
            palette::TEXT
        } else {
            palette::TEXT_FAINT
        };
        let weight = if is_selected {
            Weight::Bold
        } else if is_today {
            Weight::Semibold
        } else {
            Weight::Regular
        };
        let show_lunar = st.settings.lunar_planner;
        if show_lunar {
            let lunar = notchneik_core::lunar::solar_to_lunar(day);
            let l_label = notchneik_core::lunar::format_cell(lunar);
            let l_color = if is_selected {
                palette::TEXT.with_alpha(0.85)
            } else if lunar.day == 1 || lunar.day == 15 {
                palette::AURORA_CYAN.with_alpha(0.90)
            } else {
                palette::TEXT_DIM.with_alpha(0.65)
            };
            let number = Rect::new(r.x, r.y + 3.0, r.w, (r.h * 0.44).max(14.0));
            ui.c.text(
                &day.day.to_string(),
                number,
                &TextStyle::new(DAY_SIZE).weight(weight).color(color).center(),
            );
            let lunar_r = Rect::new(r.x, r.y + (r.h * 0.44).max(14.0), r.w, 11.0);
            ui.c.text(&l_label, lunar_r, &TextStyle::new(8.5).color(l_color).center());
        } else {
            let number = Rect::new(r.x, r.y, r.w, r.h - DOT_FROM_BOTTOM);
            ui.c.text(
                &day.day.to_string(),
                number,
                &TextStyle::new(DAY_SIZE).weight(weight).color(color).center(),
            );
        }
        // Chấm của công việc đang mở; nếu không thì chấm mờ của một lần lặp
        // trong tương lai (D69); nếu không thì chấm tối của ngày có việc đã hoàn thành.
        let dot = match (mark.dot, mark.ghost) {
            (Some(c), _) => Some((c.color(), true)),
            (None, Some(g)) => Some((g.color().mul_alpha(GHOST_ALPHA), false)),
            (None, None) if mark.did && day <= today => Some((Color::white(0.35), false)),
            _ => None,
        };
        let has_ical = month_ical.iter().any(|o| o.day == day);
        let dot_y = r.bottom() - DOT_FROM_BOTTOM;
        match (dot, has_ical) {
            (Some((c, glow)), true) => {
                let p_task = Point::new(r.center().x - 4.0, dot_y);
                if glow {
                    ui.c.fill_circle_glow(p_task, 4.0, c.with_alpha(0.32));
                }
                ui.c.fill_circle(p_task, DOT / 2.0, c);
                let p_cal = Point::new(r.center().x + 4.0, dot_y);
                ui.c.fill_circle_glow(p_cal, 4.0, palette::AURORA_SKY.with_alpha(0.30));
                ui.c.fill_circle(p_cal, DOT / 2.0, palette::AURORA_SKY);
            }
            (Some((c, glow)), false) => {
                let pt = Point::new(r.center().x, dot_y);
                if glow {
                    ui.c.fill_circle_glow(pt, 4.5, c.with_alpha(0.32));
                }
                ui.c.fill_circle(pt, DOT / 2.0, c);
            }
            (None, true) => {
                let pt = Point::new(r.center().x, dot_y);
                ui.c.fill_circle_glow(pt, 4.5, palette::AURORA_SKY.with_alpha(0.32));
                ui.c.fill_circle(pt, DOT / 2.0, palette::AURORA_SKY);
            }
            (None, false) => {}
        }
        if resp.clicked {
            picked = Some(day);
        }
    }
    if let Some(day) = picked {
        p.select(day);
        p.day_scroll = 0;
        // Chọn một ngày sẽ quay lại chế độ xem Tháng cùng danh sách của nó (D73).
        p.view = PlannerView::Month;
        if let Some(id) = p.editing {
            cmds.push(Command::Todo(TodoCmd::SetDate(id, Some(day))));
        }
    }
}

/// Vẽ một dòng sự kiện iCal (`.ics`) chỉ đọc trên Lịch biểu.
fn draw_ical_row(ui: &mut Ui, ev: &Occurrence, r: Rect) {
    let cy = r.center().y;
    ui.c.fill_rrect(r.inset(0.0, 2.0), 7.0, palette::AURORA_SKY.with_alpha(0.09));
    ui.c.fill_rrect(
        Rect::new(r.x + 2.0, r.y + 5.0, 2.5, (r.h - 10.0).max(8.0)),
        1.2,
        palette::AURORA_SKY,
    );
    ui.c.icon(
        Icon::Calendar,
        Rect::from_center(Point::new(r.x + 15.0, cy), 12.0, 12.0),
        palette::AURORA_SKY,
    );
    let time_str = match ev.time {
        Some(m) => fmt_time(m),
        None => ALL_DAY.to_string(),
    };
    let time_w = 50.0;
    ui.c.text(
        &time_str,
        Rect::new(r.right() - time_w - 6.0, r.y, time_w, r.h),
        &TextStyle::new(11.0).tabular().right().color(palette::AURORA_SKY),
    );
    let title = if ev.place.is_empty() {
        ev.title.clone()
    } else {
        format!("{} · {}", ev.title, ev.place)
    };
    let title_w = (r.w - 28.0 - time_w - 10.0).max(20.0);
    ui.c.text(
        &title,
        Rect::new(r.x + 26.0, r.y, title_w, r.h),
        &TextStyle::new(ROW_SIZE - 0.5).weight(Weight::Medium).color(palette::TEXT),
    );
}

/// Danh sách kết hợp sự kiện iCal và công việc của ngày đã chọn, hỗ trợ cuộn chung.
#[allow(clippy::too_many_arguments)]
fn day_list(
    ui: &mut Ui,
    key: &str,
    events: &[Occurrence],
    entries: &[DayEntry],
    r: Rect,
    scroll: &mut usize,
    days: (Date, Date),
    cmds: &mut Vec<Command>,
) -> ListResp {
    let (today, day) = days;
    let total = events.len() + entries.len();
    let fit = (r.h / ROW_H).floor().max(0.0) as usize;
    let max_scroll = total.saturating_sub(fit);
    if max_scroll > 0 {
        let w = ui.wheel_in(r);
        if w > 0.0 {
            *scroll = scroll.saturating_sub(1);
        } else if w < 0.0 {
            *scroll += 1;
        }
    }
    *scroll = (*scroll).min(max_scroll);
    let mut out = ListResp::default();
    let mut prev_open = false;
    for vis_i in 0..fit {
        let idx = *scroll + vis_i;
        if idx >= total {
            break;
        }
        let row = Rect::new(r.x, r.y + vis_i as f32 * ROW_H, r.w, ROW_H);
        if idx < events.len() {
            draw_ical_row(ui, &events[idx], row);
            prev_open = false;
        } else {
            let e = &entries[idx - events.len()];
            if e.state == EntryState::Done && prev_open {
                ui.c.line(
                    Point::new(row.x + 2.0, row.y),
                    Point::new(row.right() - 2.0, row.y),
                    Color::white(0.08),
                    1.0,
                );
            }
            prev_open = matches!(e.state, EntryState::Open | EntryState::Overdue(_));
            let resp = entry_row(ui, wid(key), e, row, today, ROW_SIZE);
            let EntrySource::Task(id) = e.source;
            if resp.toggled {
                cmds.extend(check_cmd(e, day));
            }
            if resp.opened {
                out.opened = Some(id);
            }
            out.drag = out.drag.or(drag_start(e, &resp));
        }
    }
    out
}

/// Các hàng của một danh sách vừa trong `r`, dùng con lăn nếu không vừa hết.
/// `days` là (hôm nay, ngày của danh sách), dùng cho ngày tháng và hoàn tác việc
/// đã làm ngày đó. Trả về tiêu đề đã nhấn và hàng bắt đầu được kéo.
fn list(
    ui: &mut Ui,
    key: &str,
    entries: &[DayEntry],
    r: Rect,
    scroll: &mut usize,
    days: (Date, Date),
    cmds: &mut Vec<Command>,
) -> ListResp {
    let (today, day) = days;
    let fit = (r.h / ROW_H).floor().max(0.0) as usize;
    let max_scroll = entries.len().saturating_sub(fit);
    if max_scroll > 0 {
        let w = ui.wheel_in(r);
        if w > 0.0 {
            *scroll = scroll.saturating_sub(1);
        } else if w < 0.0 {
            *scroll += 1;
        }
    }
    *scroll = (*scroll).min(max_scroll);
    let mut out = ListResp::default();
    let mut prev_open = false;
    for (i, e) in entries.iter().skip(*scroll).take(fit).enumerate() {
        let row = Rect::new(r.x, r.y + i as f32 * ROW_H, r.w, ROW_H);
        if e.state == EntryState::Done && prev_open {
            ui.c.line(
                Point::new(row.x + 2.0, row.y),
                Point::new(row.right() - 2.0, row.y),
                Color::white(0.08),
                1.0,
            );
        }
        prev_open = matches!(e.state, EntryState::Open | EntryState::Overdue(_));
        let resp = entry_row(ui, wid(key), e, row, today, ROW_SIZE);
        let EntrySource::Task(id) = e.source;
        if resp.toggled {
            cmds.extend(check_cmd(e, day));
        }
        if resp.opened {
            out.opened = Some(id);
        }
        out.drag = out.drag.or(drag_start(e, &resp));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_open_and_overdue_rows_drag() {
        let resp = RowResp {
            toggled: false,
            opened: false,
            drag: Some((20.0, 0.0)),
        };
        let past = Date {
            year: 2026,
            month: 10,
            day: 27,
        };
        for (state, drags) in [
            (EntryState::Open, true),
            (EntryState::Overdue(past), true),
            (EntryState::Done, false),
            (EntryState::Projected, false),
        ] {
            let e = DayEntry {
                source: EntrySource::Task(1),
                title: "a",
                time: None,
                color: ListColor::Violet,
                state,
            };
            assert_eq!(drag_start(&e, &resp).is_some(), drags, "{state:?}");
        }
    }
}
