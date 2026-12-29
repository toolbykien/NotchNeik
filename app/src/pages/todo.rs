//! Trang To-do (đặc tả trình lập kế hoạch, 6.1): bộ đếm hôm nay,
//! ô nhập nhanh và các công việc hôm nay cùng việc quá hạn, có
//! dấu kiểm. Hàng công việc (`entry_row`) được dùng chung với trình lập kế hoạch.

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, wid_in, PillStyle, Ui, WidgetId};
use notchneik_core::datetime::Date;
use notchneik_core::geom::{palette, Color, Point, Rect};
use notchneik_core::i18n::Text;
use notchneik_core::memo::Memo;
use notchneik_core::todo::{fmt_due, fmt_time, parse_quick_add, DayEntry, EntrySource, EntryState, MAX_OPEN, MAX_TITLE};

// Chuỗi văn bản giao diện (tiếng Tây Ban Nha, D111).
const TODAY: Text = Text::new("today", "hôm nay");
const ADD_PLACEHOLDER: Text = Text::new("Add a task…", "Thêm công việc…");
const NOTHING: Text = Text::new("Nothing for today", "Không có việc hôm nay");
const FULL: Text = Text::new("Full", "Đầy");
const PLANNER: Text = Text::new("Calendar", "Lịch");
const DONE_TAG: Text = Text::new("Done", "Xong");

/// Bộ đếm, ô nhập và các hàng (dp, tương đối theo phần thân 460×156).
const COUNTER: (f32, f32, f32, f32) = (40.0, 42.0, 64.0, 22.0);
const COUNTER_SIZE: f32 = 11.5;
const FIELD: (f32, f32, f32, f32) = (108.0, 42.0, 204.0, 22.0);
const PLANNER_PILL: (f32, f32, f32, f32) = (318.0, 42.0, 102.0, 22.0);
const ROWS: (f32, f32, f32, f32) = (40.0, 70.0, 380.0, 68.0);
const ROW_H: f32 = 22.0;
const VISIBLE_ROWS: usize = 3;
const ROW_SIZE: f32 = 12.5;
const EMPTY_SIZE: f32 = 12.0;

/// Hàng công việc: vùng dấu kiểm bên trái, chiều rộng nhãn bên
/// phải (giờ hoặc ngày của việc quá hạn) và kích thước của nó.
const CHECK_W: f32 = 20.0;
const CHECK_ICON: f32 = 14.0;
const LABEL_W: f32 = 64.0;
const LABEL_SIZE: f32 = 11.0;
/// Độ mờ của một lần lặp trong tương lai của công việc lặp lại.
const PROJECTED_ALPHA: f32 = 0.45;

/// Trạng thái tạm thời của trang.
#[derive(Debug, Default)]
pub struct TodoUi {
    /// Nội dung đang gõ trong ô nhập.
    pub add_buf: String,
    /// Hàng đầu tiên đang hiển thị.
    pub scroll: usize,
    /// Bộ đếm (đã xong, tổng số) theo (phiên bản kho lưu trữ, hôm nay) (O25).
    pub counter: Memo<(u64, Date), (usize, usize)>,
}

/// Những gì đã diễn ra với một hàng trong khung hình này.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowResp {
    /// Nhấp vào dấu kiểm.
    pub toggled: bool,
    /// Nhấp vào tiêu đề.
    pub opened: bool,
    /// Khi nhấn giữ chuột trên tiêu đề: khoảng di chuyển của con trỏ
    /// (để kéo hàng, D74).
    pub drag: Option<(f32, f32)>,
}

/// Một hàng công việc: dấu kiểm theo màu danh sách, tiêu đề (gạch ngang nếu
/// đã xong) và bên phải là giờ, hoặc ngày màu đỏ nếu quá hạn.
/// `key` tách biệt id widget của từng danh sách.
pub fn entry_row(ui: &mut Ui, key: WidgetId, e: &DayEntry, r: Rect, today: Date, size: f32) -> RowResp {
    let EntrySource::Task(id) = e.source;
    let check_r = Rect::new(r.x, r.y, CHECK_W, r.h);
    let title_r = Rect::new(r.x + CHECK_W, r.y, (r.w - CHECK_W - LABEL_W).max(0.0), r.h);
    let label_r = Rect::new(r.right() - LABEL_W, r.y, LABEL_W, r.h);
    let done = e.state == EntryState::Done;
    // Một lần lặp tương lai của công việc lặp lại: làm mờ và không có dấu kiểm (D69).
    let projected = e.state == EntryState::Projected;
    let fade = if projected { PROJECTED_ALPHA } else { 1.0 };

    let title = ui.button(wid_in(key, ".title", id), title_r);
    if title.hovered {
        ui.c.fill_rrect(r, 9.0, Color::white(0.09));
        ui.c.stroke_rrect(r.inset(0.5, 0.5), 8.5, Color::white(0.12), 1.0);
    }
    let check = if projected {
        Default::default()
    } else {
        ui.button(wid_in(key, ".check", id), check_r)
    };
    let color = e.color.color();
    if done {
        let fill = if check.hovered {
            palette::GREEN
        } else {
            palette::GREEN.with_alpha(0.85)
        };
        ui.c.fill_circle(check_r.center(), 6.5, fill);
        ui.c.icon(Icon::Check, Rect::from_center(check_r.center(), 9.0, 9.0), palette::ON_ACCENT_DARK);
    } else {
        let icon_color = if check.hovered { color } else { color.mul_alpha(0.92 * fade) };
        ui.c.icon(
            Icon::Circle,
            Rect::from_center(check_r.center(), CHECK_ICON, CHECK_ICON),
            icon_color,
        );
    }

    let st = if done {
        TextStyle::new(size).color(palette::TEXT_FAINT.with_alpha(0.75))
    } else {
        TextStyle::new(size).weight(Weight::Medium).color(palette::TEXT.mul_alpha(fade))
    };
    let text_r = Rect::new(title_r.x + 2.0, title_r.y, (title_r.w - 4.0).max(0.0), title_r.h);
    ui.c.text(e.title, text_r, &st);
    if done {
        let (w, _) = ui.c.measure(e.title, &st, text_r.w);
        let y = text_r.center().y;
        ui.c.line(
            Point::new(text_r.x, y),
            Point::new(text_r.x + w.min(text_r.w), y),
            palette::TEXT_FAINT.with_alpha(0.85),
            1.2,
        );
    }

    let (label, label_color) = match e.state {
        EntryState::Overdue(d) => (fmt_due(d, today), palette::RED),
        EntryState::Done => match e.time {
            Some(t) => (fmt_time(t), palette::TEXT_FAINT.with_alpha(0.65)),
            None => (DONE_TAG.to_string(), palette::GREEN.with_alpha(0.72)),
        },
        _ => (e.time.map(fmt_time).unwrap_or_default(), palette::TEXT_DIM.mul_alpha(fade)),
    };
    if !label.is_empty() {
        ui.c.text(&label, label_r, &TextStyle::new(LABEL_SIZE).color(label_color).right());
    }
    RowResp {
        toggled: check.clicked,
        opened: title.clicked,
        drag: title.drag,
    }
}

/// Hành động của dấu kiểm trên một hàng của ngày `day`: việc đã xong được mở lại (trên
/// công việc lặp lại thì bỏ dấu của ngày đó); việc đang mở hoặc quá hạn được
/// đánh dấu xong; lần lặp tương lai không làm gì (D68, D69).
pub fn check_cmd(e: &DayEntry, day: Date) -> Option<Command> {
    let EntrySource::Task(id) = e.source;
    match e.state {
        EntryState::Done => Some(Command::Todo(TodoCmd::Uncheck(id, day))),
        EntryState::Projected => None,
        EntryState::Open | EntryState::Overdue(_) => Some(Command::Todo(TodoCmd::Check(id))),
    }
}

/// Vẽ trang lên `body` và xử lý đầu vào của nó.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let today = Date::of(&st.local);
    let mut cmds = Vec::new();

    // Khi đủ 200 việc đang mở thì không thêm được nữa: bộ đếm báo đầy và ô nhập giữ nguyên
    // nội dung đã gõ (D72).
    let full = st.store.todo.open_count() >= MAX_OPEN;
    let counter_r = at(COUNTER);
    if full {
        ui.c.fill_rrect(counter_r, counter_r.h / 2.0, palette::RED.with_alpha(0.14));
        ui.c.stroke_rrect(
            counter_r.inset(0.5, 0.5),
            (counter_r.h - 1.0) / 2.0,
            palette::RED.with_alpha(0.32),
            1.0,
        );
        let st = TextStyle::new(COUNTER_SIZE - 0.5)
            .weight(Weight::Semibold)
            .color(palette::RED)
            .center();
        ui.c.text(&format!("{FULL} ({MAX_OPEN})"), counter_r, &st);
    } else {
        let todo = &st.store.todo;
        let (done, total) = *st.ui.todo.counter.get((st.store_rev, today), || todo.counter(today));
        ui.c.fill_rrect(counter_r, counter_r.h / 2.0, Color::white(0.07));
        ui.c.stroke_rrect(counter_r.inset(0.5, 0.5), (counter_r.h - 1.0) / 2.0, Color::white(0.11), 1.0);
        let counter = TextStyle::new(COUNTER_SIZE - 1.0)
            .weight(Weight::Medium)
            .color(palette::TEXT_DIM)
            .center();
        ui.c.text(&format!("{done}/{total} {TODAY}"), counter_r, &counter);
    }

    // Ghi nhanh: vào hôm nay, hoặc vào "No date" nếu bắt đầu bằng `-`; ô nhập
    // giữ sẵn sàng cho lần tiếp theo.
    let field = ui.text_field(wid("todo.add"), at(FIELD), &mut st.ui.todo.add_buf, &ADD_PLACEHOLDER, MAX_TITLE);
    if field.submitted && !full {
        if let Some((title, no_date)) = parse_quick_add(&st.ui.todo.add_buf) {
            let date = (!no_date).then_some(today);
            cmds.push(Command::Todo(TodoCmd::Add { title, date }));
        }
        st.ui.todo.add_buf.clear();
    }

    let planner = ui.pill(
        wid("todo.planner"),
        at(PLANNER_PILL),
        &PLANNER,
        Some(Icon::Expand),
        PillStyle::UtilityAccent(palette::AURORA_SKY),
    );
    if planner.clicked {
        cmds.push(Command::OpenPlanner(None));
    }

    let rows = at(ROWS);
    let entries = st.store.todo.today_view(today);
    let scroll = &mut st.ui.todo.scroll;
    let max_scroll = entries.len().saturating_sub(VISIBLE_ROWS);
    // Con lăn trên danh sách chỉ cuộn khi không chứa hết; nếu vừa hết thì chuyển
    // trang như phần còn lại của notch.
    if max_scroll > 0 {
        let w = ui.wheel_in(rows);
        if w > 0.0 {
            *scroll = scroll.saturating_sub(1);
        } else if w < 0.0 {
            *scroll += 1;
        }
    }
    *scroll = (*scroll).min(max_scroll);
    if entries.is_empty() {
        let st = TextStyle::new(EMPTY_SIZE).color(palette::TEXT_DIM).center();
        ui.c.text(&NOTHING, rows, &st);
    }
    for (i, e) in entries.iter().skip(*scroll).take(VISIBLE_ROWS).enumerate() {
        let r = Rect::new(rows.x, rows.y + i as f32 * ROW_H, rows.w, ROW_H);
        let resp = entry_row(ui, wid("todo"), e, r, today, ROW_SIZE);
        let EntrySource::Task(id) = e.source;
        if resp.toggled {
            cmds.extend(check_cmd(e, today));
        }
        // Nhấn tiêu đề sẽ mở trình lập kế hoạch với công việc trong trình chỉnh sửa.
        if resp.opened {
            cmds.push(Command::OpenPlanner(Some(id)));
        }
    }
    st.cmds.extend(cmds);
}
