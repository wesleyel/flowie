//! Floating capsule editor popover and inline month date grid (`flowie-ui`).
//!
//! Owns [`PanelFit`] placement, field/validation/hint/reset chrome, the inline
//! month calendar grid, and the secondary action strip. Callers project domain
//! values into [`CapsulePanelProps`] and handle [`CapsulePanelIntent`].

use std::rc::Rc;

use gpui::{
    anchored, deferred, div, point, prelude::*, px, Anchor, AnyElement, App, Entity, FocusHandle, FontWeight, MouseButton, MouseDownEvent,
    Pixels, Point, ScrollHandle, SharedString, Size, Window,
};

use crate::command_schema::DispatchTarget;
pub use crate::components::calendar::{days_in_month, first_weekday_monday0, shift_month};
use crate::components::calendar::{iso_date, month_title, month_week_rows, month_weekday_header, weekday_labels, MonthGridMetrics};
use crate::components::{Button, IconButton, Popover, ScrollArea, TextField};
use crate::i18n::t;
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, ControlSize};

/// One bounded track for the fields, the calendar and the secondary actions.
/// Keep the invoking line clear where possible. In a very short window, give
/// the field and its validation message priority over that gap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelFit {
    pub position: Point<Pixels>,
    pub anchor: Anchor,
    pub above: bool,
    pub width: Pixels,
    pub pad: Pixels,
    pub inner: Pixels,
    pub body_limit: Pixels,
}

impl PanelFit {
    pub fn new(view: Size<Pixels>, chrome: Pixels, at: Point<Pixels>, above_y: Pixels, scale: f32) -> Self {
        Self::for_popover(view, chrome, at, above_y, scale, 320., 136.)
    }

    /// Place a capsule popover directly below the capsule (`at.y`), flipping above (`above_y`)
    /// only when below lacks `desired_height` and above has more space, never covering the
    /// capsule's own line when either side can fit the minimum height.
    pub fn for_popover(
        view: Size<Pixels>,
        chrome: Pixels,
        at: Point<Pixels>,
        above_y: Pixels,
        scale: f32,
        preferred_width: f32,
        desired_height: f32,
    ) -> Self {
        let margin = px(8.);
        let width = px((preferred_width * scale).round()).min((view.width - margin * 2.).max(px(0.)));
        let top = chrome + margin;
        let bottom = (view.height - margin).max(top);
        let below = (bottom - at.y.max(top)).max(px(0.));
        let above = (above_y.min(bottom) - top).max(px(0.));
        let min_h = px((136. * scale).round());
        let desired = px((desired_height * scale).round()).max(min_h);
        let flip_above = below < desired && above > below;
        let side_avail = if flip_above { above } else { below };
        let height = if side_avail >= min_h { side_avail.min(bottom - top) } else { above.max(below).max(min_h).min(bottom - top) };
        let pad = px((10. * scale).round()).min((width * 0.04).floor()).min((height * 0.07).floor());
        let frame = (pad + px(1.)) * 2.; // Overlay has a 1px border.
        let inner = (width - frame).max(px(0.));
        let body_limit = (height - frame).max(px(0.));
        // The saved anchor is six pixels left of the capsule. Align the
        // editable text with its source, then slide toward the safe edge.
        let x = (at.x + px(6.) - pad - px(1.)).max(margin).min((view.width - margin - width).max(margin));
        let (anchor, y) = if flip_above {
            (Anchor::BottomLeft, above_y.max(top + height).min(bottom))
        } else {
            (Anchor::TopLeft, at.y.min(bottom - height).max(top))
        };
        Self { position: point(x, y), anchor, above: flip_above, width, pad, inner, body_limit }
    }
}

pub fn day_column(width: Pixels) -> Pixels {
    (width / 7.).floor()
}

/// Helper/status message rendered below a capsule editor field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleFieldHint {
    None,
    Error(SharedString),
    TargetTitle(SharedString),
    TargetDeleted(SharedString),
    Info(SharedString),
}

/// One labeled field row inside the capsule editor popover.
pub struct CapsuleFieldRow {
    pub label: SharedString,
    pub read_only_value: SharedString,
    pub input: Option<Entity<TextField>>,
    pub has_error: bool,
    pub mono: bool,
    pub multiline: bool,
    pub reset_label: Option<SharedString>,
    pub hint: CapsuleFieldHint,
}

/// A selectable match row inside the capsule popover (page search or `@mention` pick).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleSuggestion {
    pub icon: &'static str,
    pub label: SharedString,
    pub detail: SharedString,
    pub selected: bool,
}

/// Props for the inline month date picker grid inside the capsule editor popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleDateGridProps {
    pub year: i32,
    pub month: u32,
    pub selected_date: SharedString,
    pub today: SharedString,
}

/// Secondary action button shown along the capsule popover footer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleActionButton {
    pub icon: &'static str,
    pub label: SharedString,
}

/// Typed user intents emitted by [`capsule_panel`] and [`render_capsule_date_grid`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsulePanelIntent {
    Commit,
    ResetField(usize),
    PickSuggestion(usize),
    PickDate(SharedString),
    PickToday,
    ShiftMonth(i32),
    Action(usize),
    DismissOutside,
}

/// Optional host action guard attached to each editable field wrapper so mutating
/// outline commands do not leak out of a focused capsule text input.
pub type CapsuleFieldActionGuard = Rc<dyn Fn(&FocusHandle, &DispatchTarget, &mut Window, &mut App)>;

/// Complete view model for the floating capsule editor popover.
pub struct CapsulePanelProps {
    pub fit: PanelFit,
    pub read_only: bool,
    pub fields: Vec<CapsuleFieldRow>,
    pub suggestions: Vec<CapsuleSuggestion>,
    pub date_grid: Option<CapsuleDateGridProps>,
    pub actions: Vec<CapsuleActionButton>,
    pub on_field_action: Option<CapsuleFieldActionGuard>,
}

/// Render the capsule editor's inline month calendar grid (`width` wide) with month
/// navigation chevrons and a `Today` shortcut beside the header.
pub fn render_capsule_date_grid(
    props: &CapsuleDateGridProps,
    width: Pixels,
    cx: &App,
    on_intent: impl Fn(CapsulePanelIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let emit = Rc::new(on_intent);
    render_capsule_date_grid_rc(props, width, cx, emit)
}

fn render_capsule_date_grid_rc(
    props: &CapsuleDateGridProps,
    width: Pixels,
    cx: &App,
    emit: Rc<dyn Fn(CapsulePanelIntent, &mut Window, &mut App)>,
) -> AnyElement {
    let theme = cx.theme();
    let (year, month) = (props.year, props.month);
    let (Some(days), Some(lead)) = (days_in_month(year, month), first_weekday_monday0(year, month)) else {
        return div().into_any_element();
    };
    let title = month_title(year, month);
    let col = f32::from(day_column(width));
    let row_h = (28. * theme.ui_scale).round();
    let dot = row_h.min(col);
    let grid_metrics = MonthGridMetrics { column: px(col), row: px(row_h), gap: px(0.), medium_weekdays: false };
    let selected = props.selected_date.trim();
    let today = props.today.as_ref();
    let mut day_cells: Vec<AnyElement> = Vec::with_capacity(days as usize);
    for d in 1..=days {
        let date = iso_date(year, month, d);
        let is_selected = date.as_ref() == selected;
        let is_today = date.as_ref() == today;
        let pick = date.clone();
        let on_pick = emit.clone();
        day_cells.push(
            div()
                .flex_none()
                .w(px(col))
                .h(px(row_h))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id(SharedString::from(format!("capsule-day-{date}")))
                        .size(px(dot))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .text_size(theme.font_size.caption)
                        .cursor_pointer()
                        .when(is_selected, |s| {
                            s.bg(theme.colors.accent).text_color(theme.colors.on_accent).font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!is_selected && is_today, |s| s.text_color(theme.colors.accent).font_weight(FontWeight::SEMIBOLD))
                        .when(!is_selected, |s| s.hover(|h| h.bg(theme.colors.hover)))
                        .child(d.to_string())
                        .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            on_pick(CapsulePanelIntent::PickDate(pick.clone()), window, cx);
                        }),
                )
                .into_any_element(),
        );
    }
    let head = month_weekday_header(weekday_labels(), grid_metrics, &theme);
    let weeks = month_week_rows(lead as usize, day_cells, grid_metrics);
    let nav = |icon_name: &'static str, delta: i32| {
        let on_shift = emit.clone();
        IconButton::new(icon_name, icon_name).color(theme.colors.muted).on_left_mouse_down(move |_, window, cx| {
            cx.stop_propagation();
            on_shift(CapsulePanelIntent::ShiftMonth(delta), window, cx);
        })
    };
    let on_today = emit.clone();
    let today_btn = Button::plain("capsule-today", t!("capsule.action.today"))
        .control_size(ControlSize::Small)
        .on_click(move |_, window, cx| on_today(CapsulePanelIntent::PickToday, window, cx));
    v_flex()
        .flex_none()
        .w(px(col * 7.))
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .justify_between()
                .child(div().flex_none().max_w_full().text_size(theme.font_size.sub).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(h_flex().flex_none().child(today_btn).child(nav("chevron-left", -1)).child(nav("chevron-right", 1))),
        )
        .child(head)
        .child(v_flex().w_full().children(weeks))
        .into_any_element()
}

/// Render the floating capsule editor popover anchored around [`PanelFit`].
pub fn capsule_panel(
    props: CapsulePanelProps,
    scroll: &ScrollHandle,
    window: &Window,
    cx: &App,
    on_intent: impl Fn(CapsulePanelIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    capsule_panel_with_motion(props, scroll, MotionFrame::SETTLED, window, cx, on_intent)
}

/// Like [`capsule_panel`], applying sampled Paper entrance [`MotionFrame`].
pub fn capsule_panel_with_motion(
    props: CapsulePanelProps,
    scroll: &ScrollHandle,
    motion: MotionFrame,
    window: &Window,
    cx: &App,
    on_intent: impl Fn(CapsulePanelIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let fit = props.fit;
    let caption = theme.font_size.caption;
    let (muted, danger) = (theme.colors.muted, theme.colors.danger);
    let note = |text: SharedString, color| div().text_size(caption).text_color(color).child(text);
    let emit = Rc::new(on_intent);

    let mut body = v_flex()
        .id("capsule-scroll")
        .w(fit.inner)
        .max_h(fit.body_limit)
        .overflow_y_scroll()
        .track_scroll(scroll)
        .gap(px((7. * theme.ui_scale).round()));

    for (field_ix, field) in props.fields.into_iter().enumerate() {
        let mut label_row = h_flex().flex_wrap().justify_between().min_h(px(18.)).child(note(field.label, muted));
        if let Some(reset_label) = field.reset_label {
            let on_reset = emit.clone();
            label_row = label_row.child(
                Button::link("capsule-reset-title", reset_label)
                    .control_size(ControlSize::Small)
                    .on_click(move |_, window, cx| on_reset(CapsulePanelIntent::ResetField(field_ix), window, cx)),
            );
        }
        let mut group = v_flex().flex_none().w_full().min_w_0().gap(px(3.)).child(label_row);
        if props.read_only {
            group = group.child(
                div()
                    .w_full()
                    .min_w_0()
                    .when(field.mono, |d| d.font_family(theme.fonts.mono))
                    .text_size(theme.font_size.sub)
                    .child(field.read_only_value),
            );
        } else if let Some(input) = field.input {
            let focus = input.read(cx).focus_handle().clone();
            let active = focus.is_focused(window);
            let border = if field.has_error {
                danger
            } else if active {
                theme.colors.accent
            } else {
                theme.colors.border
            };
            let click_focus = focus.clone();
            let mut field_box = h_flex()
                .relative()
                .flex_1()
                .min_w_0()
                .when(field.multiline, |d| {
                    d.items_start()
                        .h_auto()
                        .min_h(theme.control.row())
                        .max_h(px((108. * theme.ui_scale).round()))
                        .overflow_hidden()
                        .py(px((5. * theme.ui_scale).round()))
                })
                .when(!field.multiline, |d| d.h(theme.control.row()))
                .px(px((8. * theme.ui_scale).round()))
                .when(field.mono, |d| d.font_family(theme.fonts.mono))
                .rounded(theme.radius.md)
                .bg(theme.colors.input_bg)
                .border_1()
                .border_color(border)
                .cursor_text();
            if let Some(guard) = props.on_field_action.clone() {
                let guard_focus = focus.clone();
                field_box = field_box.on_action(move |action: &DispatchTarget, window, cx| guard(&guard_focus, action, window, cx));
            }
            let input_box = field_box
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if !click_focus.is_focused(window) {
                        window.focus(&click_focus, cx);
                    }
                })
                .child(input);
            if field_ix == 0 {
                let on_commit = emit.clone();
                let apply_btn = div().id("capsule-apply-wrap").flex_none().aria_label(t!("capsule.action.apply")).child(
                    IconButton::new("capsule-apply", "check")
                        .control_size(ControlSize::Medium)
                        .color(theme.colors.accent)
                        .on_click(move |_, window, cx| on_commit(CapsulePanelIntent::Commit, window, cx)),
                );
                group = group.child(
                    h_flex().w_full().min_w_0().gap_1().when(field.multiline, |d| d.items_start()).child(input_box).child(apply_btn),
                );
            } else {
                group = group.child(input_box);
            }
        }
        match field.hint {
            CapsuleFieldHint::None => {}
            CapsuleFieldHint::Error(msg) => {
                group = group.child(
                    h_flex()
                        .gap_1()
                        .pt(px(2.))
                        .child(icon("triangle-alert", 13. * theme.ui_scale, danger))
                        .child(note(msg, danger).flex_1().min_w_0()),
                );
            }
            CapsuleFieldHint::TargetTitle(title) => {
                group = group.child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .text_size(caption)
                        .text_color(muted)
                        .child(icon("corner-down-right", 12., muted))
                        .child(div().flex_1().min_w_0().truncate().child(title)),
                );
            }
            CapsuleFieldHint::TargetDeleted(msg) => {
                group = group.child(note(msg, danger));
            }
            CapsuleFieldHint::Info(msg) => {
                group = group.child(note(msg, muted));
            }
        }
        body = body.child(group);
    }

    if !props.suggestions.is_empty() && !props.read_only {
        let max_h = px((156. * theme.ui_scale).round());
        let mut list = v_flex().id("capsule-suggestions").flex_none().w_full().max_h(max_h).overflow_y_scroll().gap(px(2.));
        for (ix, item) in props.suggestions.into_iter().enumerate() {
            let on_pick = emit.clone();
            let ink = if item.selected { theme.colors.accent } else { muted };
            list = list.child(
                h_flex()
                    .id(("capsule-suggestion", ix))
                    .w_full()
                    .min_w_0()
                    .gap(px((6. * theme.ui_scale).round()))
                    .px(px((6. * theme.ui_scale).round()))
                    .py(px((4. * theme.ui_scale).round()))
                    .rounded(theme.radius.sm)
                    .cursor_pointer()
                    .when(item.selected, |d| d.bg(theme.colors.row_selected))
                    .when(!item.selected, |d| d.hover(|h| h.bg(theme.colors.hover)))
                    .child(icon(item.icon, 13. * theme.ui_scale, ink))
                    .child(div().flex_1().min_w_0().truncate().text_size(theme.font_size.sub).child(item.label))
                    .when(!item.detail.is_empty(), |d| d.child(div().flex_none().text_size(caption).text_color(muted).child(item.detail)))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_pick(CapsulePanelIntent::PickSuggestion(ix), window, cx);
                    }),
            );
        }
        body = body.child(list);
    }

    if let (Some(grid), false) = (&props.date_grid, props.read_only) {
        body = body.child(render_capsule_date_grid_rc(grid, fit.inner, cx, emit.clone()));
    }

    let mut actions = h_flex().flex_none().w_full().gap_1().flex_wrap().pt_1().border_t_1().border_color(theme.colors.divider);
    for (i, action) in props.actions.into_iter().enumerate() {
        let on_action = emit.clone();
        actions = actions.child(
            Button::plain(("capsule-action", i), action.label)
                .control_size(ControlSize::Medium)
                .px(px(4.))
                .icon(action.icon)
                .on_click(move |_, window, cx| on_action(CapsulePanelIntent::Action(i), window, cx)),
        );
    }

    let on_dismiss = emit;
    let axis = if fit.above || matches!(fit.anchor, Anchor::BottomLeft) { MotionAxis::YUp } else { MotionAxis::YDown };
    let popover = Popover::new("capsule-panel")
        .motion(motion, axis)
        .w(fit.width)
        .p(fit.pad)
        .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(move |_: &MouseDownEvent, window, cx| on_dismiss(CapsulePanelIntent::DismissOutside, window, cx))
        .child(ScrollArea::new("capsule-bar", scroll, body.child(actions)));
    deferred(anchored().anchor(fit.anchor).position(fit.position).snap_to_window_with_margin(px(8.)).child(popover))
        .with_priority(3)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_fits_the_safe_area_and_keeps_seven_equal_columns() {
        for scale in [1., 18. / 13.] {
            for (width, height) in [(320., 320.), (320., 640.), (390., 844.), (1280., 800.)] {
                for y in [44., height / 2., height - 1.] {
                    let fit = PanelFit::new(size_px(width, height), px(28.), point(px(width - 1.), px(y)), px(y - 32.), scale);
                    let day = day_column(fit.inner);
                    assert!(day >= px(38.));
                    assert!(day * 7. <= fit.inner && fit.inner - day * 7. < px(7.));
                    assert_eq!(fit.inner + (fit.pad + px(1.)) * 2., fit.width);
                    assert!(fit.position.x >= px(8.) && fit.position.x + fit.width <= px(width - 8.));
                    let full = fit.body_limit + (fit.pad + px(1.)) * 2.;
                    let top = match fit.anchor {
                        Anchor::BottomLeft => fit.position.y - full,
                        Anchor::TopLeft => fit.position.y,
                        _ => unreachable!(),
                    };
                    assert!(top >= px(36.) && top + full <= px(height - 8.));
                    assert!(fit.body_limit > px(100.));
                    if y == 44. {
                        assert!(matches!(fit.anchor, Anchor::TopLeft));
                    } else if y == height - 1. {
                        assert!(matches!(fit.anchor, Anchor::BottomLeft));
                    }
                }
            }
        }
    }

    #[test]
    fn a_six_week_month_in_a_short_window_has_a_finite_scrollport() {
        let fit = PanelFit::new(size_px(320., 320.), px(28.), point(px(12.), px(168.)), px(138.), 18. / 13.);
        assert_eq!(fit.width, px(304.));
        assert!(fit.body_limit < px(6. * 39.));
        assert!(fit.body_limit >= px(4. * 39.));
    }

    #[test]
    fn gregorian_calendar_math_matches_known_dates_and_leap_years() {
        assert_eq!(days_in_month(2000, 2), Some(29));
        assert_eq!(days_in_month(1900, 2), Some(28));
        assert_eq!(days_in_month(2024, 2), Some(29));
        assert_eq!(days_in_month(2026, 2), Some(28));
        assert_eq!(days_in_month(2026, 12), Some(31));
        assert_eq!(days_in_month(2026, 0), None);
        assert_eq!(days_in_month(2026, 13), None);

        // 1970-01-01 = Thursday (3), 2000-02-01 = Tuesday (1), 2024-02-01 = Thursday (3), 2026-12-01 = Tuesday (1).
        assert_eq!(first_weekday_monday0(1970, 1), Some(3));
        assert_eq!(first_weekday_monday0(2000, 2), Some(1));
        assert_eq!(first_weekday_monday0(2024, 2), Some(3));
        assert_eq!(first_weekday_monday0(2026, 12), Some(1));
        assert_eq!(first_weekday_monday0(2026, 1), Some(3));
        assert_eq!(first_weekday_monday0(2026, 13), None);

        assert_eq!(shift_month((2026, 1), -1), (2025, 12));
        assert_eq!(shift_month((2026, 12), 1), (2027, 1));
    }

    #[test]
    fn popover_prefers_below_and_only_flips_above_when_no_room() {
        // Capsule slightly below the middle of a 800px window still opens BELOW
        // when there is enough room for the popover, never covering the capsule's line.
        let line_top = px(430.);
        let line_bottom = px(460.);
        let fit =
            PanelFit::for_popover(size_px(1200., 800.), px(44.), point(px(200.), line_bottom + px(3.)), line_top - px(3.), 1., 244., 130.);
        assert!(!fit.above);
        assert_eq!(fit.anchor, Anchor::TopLeft);
        assert!(fit.position.y >= line_bottom + px(3.));

        // Near the bottom of the window (below < desired), flips above without overlapping.
        let near_bottom_top = px(700.);
        let near_bottom_end = px(730.);
        let fit_above = PanelFit::for_popover(
            size_px(1200., 800.),
            px(44.),
            point(px(200.), near_bottom_end + px(3.)),
            near_bottom_top - px(3.),
            1.,
            304.,
            320.,
        );
        assert!(fit_above.above);
        assert_eq!(fit_above.anchor, Anchor::BottomLeft);
        assert!(fit_above.position.y <= near_bottom_top - px(3.));
    }

    #[test]
    fn narrow_window_math_panel_stays_within_safe_bounds() {
        for scale in [1., 18. / 13.] {
            for (width, height) in [(320., 320.), (320., 640.), (390., 844.)] {
                let fit =
                    PanelFit::for_popover(size_px(width, height), px(28.), point(px(width - 12.), px(140.)), px(108.), scale, 340., 240.);
                assert!(fit.width <= px(width - 16.));
                assert!(fit.position.x >= px(8.));
                assert!(fit.position.x + fit.width <= px(width - 8.));
                assert!(fit.body_limit > px(80.));
            }
        }
    }

    fn size_px(width: f32, height: f32) -> Size<Pixels> {
        gpui::size(px(width), px(height))
    }
}
