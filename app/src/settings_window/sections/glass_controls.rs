//! Các cài đặt hiệu ứng kính trong Giao diện (D133): khi chọn Kính mờ hoặc
//! Kính lỏng, hiển thị bên dưới các kiểu dáng. Mỗi loại kính có bộ riêng; các
//! thanh trượt cập nhật notch trực tiếp trong lúc kéo.

use super::{switch_row, Panel, SEGMENTED_W, SLIDER_W};
use crate::settings_window::controls::{link_button, row, segmented, slider_live, Ctl};
use crate::ui::{wid, Ui};
use notchneik_core::glass_prefs::{
    shown_percent, BlurQuality, Fluency, GlassMode, GlassPrefs, Range, BLUR, DISPERSION, LENS, RIM, SATURATION, SEE_THROUGH, SHADOW,
};
use notchneik_core::i18n::Text;
use notchneik_core::settings::{Settings, Style};
use notchneik_core::settings_layout::RowKind;
use notchneik_core::t;

/// Một thanh trượt của hiệu ứng kính: tiêu đề, khoảng giá trị và trường được chỉnh.
struct Knob {
    key: &'static str,
    title: Text,
    range: Range,
    field: fn(&mut GlassPrefs) -> &mut f32,
}

const KNOBS: [Knob; 7] = [
    Knob {
        key: "set.glass.blur",
        title: Text::new("Blur", "Độ mờ"),
        range: BLUR,
        field: |p| &mut p.blur,
    },
    Knob {
        key: "set.glass.see_through",
        title: Text::new("Transparency", "Độ trong suốt"),
        range: SEE_THROUGH,
        field: |p| &mut p.see_through,
    },
    Knob {
        key: "set.glass.lens",
        title: Text::new("Edge lens", "Khúc xạ viền"),
        range: LENS,
        field: |p| &mut p.lens,
    },
    Knob {
        key: "set.glass.rim",
        title: Text::new("Edge highlight", "Ánh sáng viền"),
        range: RIM,
        field: |p| &mut p.rim,
    },
    Knob {
        key: "set.glass.dispersion",
        title: Text::new("Edge rainbow", "Tán sắc viền"),
        range: DISPERSION,
        field: |p| &mut p.dispersion,
    },
    Knob {
        key: "set.glass.saturation",
        title: Text::new("Color", "Màu sắc"),
        range: SATURATION,
        field: |p| &mut p.saturation,
    },
    Knob {
        key: "set.glass.shadow",
        title: Text::new("Shadow", "Đổ bóng"),
        range: SHADOW,
        field: |p| &mut p.shadow,
    },
];

const MODES: [GlassMode; 3] = [GlassMode::Auto, GlassMode::Dark, GlassMode::Light];
const FLUENCIES: [Fluency; 4] = [Fluency::Saver, Fluency::Normal, Fluency::High, Fluency::Max];
const QUALITIES: [BlurQuality; 3] = [BlurQuality::Fast, BlurQuality::Balanced, BlurQuality::Best];

/// Các thẻ của hiệu ứng kính đang chọn; không hiện với kiểu khác.
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let style = s.style;
    if !style.is_glass() {
        return;
    }
    let serie = GlassPrefs::defaults(style);
    let Some(mut prefs) = s.glass_prefs(style).copied() else { return };
    let mut preview = None;

    p.header(
        ui,
        ctl,
        if style == Style::Frost {
            t!("Frosted glass", "Kính mờ")
        } else {
            t!("Liquid glass", "Kính lỏng")
        },
    );
    let mut kinds = vec![RowKind::Plain];
    kinds.extend([RowKind::TwoLine; KNOBS.len()]);
    let rows = p.card(ui, ctl, &kinds);
    let slot = row(ui, rows[0], None, t!("Mode", "Chế độ"), None, SEGMENTED_W, ctl.c());
    let at = MODES.iter().position(|m| *m == prefs.mode).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.mode"),
        slot,
        &[t!("Automatic", "Tự động"), t!("Dark", "Tối"), t!("Light", "Sáng")],
        at,
    ) {
        prefs.mode = MODES[i];
    }
    for (k, r) in KNOBS.iter().zip(&rows[1..]) {
        let value = *(k.field)(&mut prefs);
        let base = *(k.field)(&mut serie.clone());
        let pct = notchneik_core::i18n::percent(shown_percent(value, base, k.range));
        let slot = row(ui, *r, None, &k.title, Some(&pct), SLIDER_W, ctl.c());
        let out = slider_live(ui, ctl, wid(k.key), slot, value, (k.range.min, k.range.max, k.range.step));
        if let Some(v) = out.done {
            *(k.field)(&mut prefs) = v;
        }
        if let Some(v) = out.held {
            let mut live = prefs;
            *(k.field)(&mut live) = v;
            preview = Some(live);
        }
    }

    p.header(ui, ctl, t!("Glass performance", "Hiệu năng kính"));
    let rows = p.card(ui, ctl, &[RowKind::Plain, RowKind::Plain, RowKind::TwoLine]);
    let slot = row(ui, rows[0], None, t!("Smoothness", "Độ mượt"), None, SEGMENTED_W, ctl.c());
    let at = FLUENCIES.iter().position(|f| *f == prefs.fluency).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.fluency"),
        slot,
        &[
            t!("Saver", "Tiết kiệm"),
            t!("Normal", "Thường"),
            t!("High", "Cao"),
            t!("Maximum", "Tối đa"),
        ],
        at,
    ) {
        prefs.fluency = FLUENCIES[i];
    }
    let slot = row(
        ui,
        rows[1],
        None,
        t!("Blur quality", "Chất lượng làm mờ"),
        None,
        SEGMENTED_W,
        ctl.c(),
    );
    let at = QUALITIES.iter().position(|q| *q == prefs.blur_quality).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.quality"),
        slot,
        &[t!("Fast", "Nhanh"), t!("Balanced", "Cân bằng"), t!("Best", "Tốt nhất")],
        at,
    ) {
        prefs.blur_quality = QUALITIES[i];
    }
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.glass.freeze",
        None,
        t!("Freeze when idle", "Đóng băng khi rảnh"),
        Some(t!(
            "While the mascot sleeps, the glass stays still and uses almost nothing",
            "Khi linh vật ngủ, hiệu ứng kính đứng yên và gần như không tốn tài nguyên"
        )),
        &mut prefs.freeze_in_rest,
    );
    let rows = p.card(ui, ctl, &[RowKind::Plain]);
    let slot = row(ui, rows[0], None, t!("Default values", "Giá trị mặc định"), None, SLIDER_W, ctl.c());
    if link_button(ui, ctl, wid("set.glass.reset"), slot, t!("Reset", "Đặt lại")) {
        prefs = serie;
    }

    if let Some(target) = s.glass_prefs_mut(style) {
        *target = prefs;
    }
    if let Some(live) = preview {
        let mut shown = s.clone();
        if let Some(target) = shown.glass_prefs_mut(style) {
            *target = live;
        }
        ctl.preview = Some(shown);
    }
}
