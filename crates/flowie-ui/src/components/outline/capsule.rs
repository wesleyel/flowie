//! The one-line card of a link, a tag or a mention, and the calendar of a date.
//!
//! They look like the completion list and repeat nothing the text already shows. Callers project
//! domain values into the props and handle [`CapsuleIntent`].

use std::rc::Rc;

use gpui::{
    anchored, deferred, div, point, prelude::*, px, Anchor, AnyElement, App, Div, Entity, FocusHandle, FontWeight, MouseButton,
    MouseDownEvent, Pixels, SharedString, Stateful, Window,
};

use crate::command_schema::DispatchTarget;
pub use crate::components::calendar::{days_in_month, first_weekday_monday0, shift_month};
use crate::components::calendar::{iso_date, month_title, month_week_rows, month_weekday_header, weekday_labels, MonthGridMetrics};
use crate::components::outline::header::HistoryTip;
use crate::components::outline::inline::{inline_completion_row, InlineCompletionItem};
use crate::components::outline::math_preview::{LineAnchor, LINE_GAP};
use crate::components::{Button, IconButton, Popover, TextField};
use crate::i18n::t;
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, ControlSize, Theme};

/// Height of the one-line card, its border included.
const ROW_H: f32 = 34.;
/// From the card's edge to its text, the border included.
const INSET: f32 = 11.;
/// Rows of the page list under a card.
const MAX_MATCHES: usize = 6;

/// What a card reports back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleIntent {
    /// The text of a resting card was clicked: edit it.
    Edit,
    Commit,
    Button(usize),
    PickMatch(usize),
    PickDate(SharedString),
    ShiftMonth(i32),
    DismissOutside,
}

/// Keeps commands that change the outline from leaking out of a focused card.
pub type CapsuleFieldGuard = Rc<dyn Fn(&FocusHandle, &DispatchTarget, &mut Window, &mut App)>;

/// An icon button or a text button of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleButton {
    pub icon: &'static str,
    pub label: SharedString,
}

/// Where a card goes: by `anchor`, above its line or below it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapsulePlace {
    pub anchor: LineAnchor,
    pub above: bool,
}

impl CapsulePlace {
    /// Keep a card `height` tall in the pane, over its line when neither side has the room.
    fn position(&self, width: Pixels, height: Pixels, scale: f32) -> (Anchor, gpui::Point<Pixels>) {
        let gap = px((LINE_GAP * scale).round());
        let edge = px(4.);
        let pane = self.anchor.pane;
        let at = self.anchor.place(width, height, px((INSET * scale).round()), gap, self.above);
        let top = at.y.min(pane.bottom() - edge - height).max(pane.top() + edge);
        if self.above {
            (Anchor::BottomLeft, point(at.x, top + height))
        } else {
            (Anchor::TopLeft, point(at.x, top))
        }
    }
}

/// The main part of the one-line card.
pub enum CapsuleLead {
    /// What the text hides, such as a link's address. A click edits it.
    Shown {
        text: SharedString,
        faint: bool,
    },
    Input(Entity<TextField>),
}

/// The right end of the one-line card.
pub enum CapsuleTrail {
    Buttons(Vec<CapsuleButton>),
    /// What Enter does.
    Enter(SharedString),
}

pub struct CapsuleRowProps {
    pub place: CapsulePlace,
    pub width: Pixels,
    pub lead: CapsuleLead,
    pub trail: CapsuleTrail,
    pub fault: Option<SharedString>,
    pub matches: Vec<InlineCompletionItem>,
    pub selected: Option<usize>,
    pub guard: Option<CapsuleFieldGuard>,
}

/// The width of a card around `text`, which it keeps when its text turns into a field. `wide` is
/// for addresses and titles; a rename needs room for its count instead.
pub fn capsule_row_width(text: Pixels, pane: Pixels, wide: bool, scale: f32) -> Pixels {
    let (min, max, chrome) = if wide { (260., 400., 116.) } else { (240., 340., 156.) };
    let chrome = px(chrome * scale);
    (text + chrome).max(px(min * scale)).min(px(max * scale)).min(pane - px(16.)).round()
}

/// The height of a card with `matches` rows under it, for choosing its side.
pub fn capsule_row_height(matches: usize, scale: f32) -> Pixels {
    let list = if matches == 0 { 0. } else { (31. * scale).round() * matches.min(MAX_MATCHES) as f32 + (6. * scale).round() };
    px((ROW_H * scale).round() + list)
}

/// The width and height of [`capsule_calendar`] for a month of six weeks.
pub fn capsule_calendar_size(pane: Pixels, scale: f32) -> gpui::Size<Pixels> {
    let day = calendar_day(pane, scale);
    gpui::size(day.column * 7. + calendar_pad(scale) * 2. + px(2.), day.row * 7. + px((74. * scale).round()) + calendar_pad(scale) * 2.)
}

fn calendar_pad(scale: f32) -> Pixels {
    px((10. * scale).round())
}

fn calendar_day(pane: Pixels, scale: f32) -> MonthGridMetrics {
    let room = ((pane - px(18.) - calendar_pad(scale) * 2.) / 7.).floor();
    MonthGridMetrics { column: px((32. * scale).round()).min(room), row: px((26. * scale).round()), gap: px(0.), medium_weekdays: false }
}

/// A named button with a tip. It leaves the caret where it is.
fn icon_button(id: (&'static str, usize), button: CapsuleButton, theme: &Theme) -> Stateful<Div> {
    let tip = button.label.clone();
    div()
        .id(id)
        .flex_none()
        .role(gpui::Role::Button)
        .aria_label(button.label)
        .tooltip(move |_, cx| {
            let text = tip.clone();
            cx.new(|_| HistoryTip(text)).into()
        })
        .child(IconButton::new((id.0, id.1 + 100), button.icon).control_size(ControlSize::Medium).color(theme.colors.muted))
}

/// The one-line card.
pub fn capsule_row(
    props: CapsuleRowProps,
    motion: MotionFrame,
    cx: &App,
    on_intent: impl Fn(CapsuleIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let scale = theme.ui_scale;
    let emit = Rc::new(on_intent);
    let unit = |v: f32| px((v * scale).round());
    let editing = matches!(props.lead, CapsuleLead::Input(_));

    let lead = match props.lead {
        CapsuleLead::Shown { text, faint } => {
            let edit = emit.clone();
            div()
                .id("capsule-shown")
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .cursor_text()
                .role(gpui::Role::Button)
                .aria_label(text.clone())
                .text_color(if faint { theme.colors.faint } else { theme.colors.muted })
                .hover(|d| d.text_color(theme.colors.text))
                .on_click(move |_, window, cx| edit(CapsuleIntent::Edit, window, cx))
                .child(div().w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text))
        }
        CapsuleLead::Input(input) => {
            let focus = input.read(cx).focus_handle().clone();
            let click_focus = focus.clone();
            div()
                .id("capsule-input")
                .flex_1()
                .min_w_0()
                .cursor_text()
                .when_some(props.guard, |d, guard| {
                    d.on_action(move |action: &DispatchTarget, window, cx| guard(&focus, action, window, cx))
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if !click_focus.is_focused(window) {
                        window.focus(&click_focus, cx);
                    }
                })
                .child(input)
        }
    };
    let trail = match props.trail {
        CapsuleTrail::Buttons(buttons) => h_flex().flex_none().gap(px(2.)).children(buttons.into_iter().enumerate().map(|(i, button)| {
            let emit = emit.clone();
            icon_button(("capsule-button", i), button, &theme).on_click(move |_, window, cx| emit(CapsuleIntent::Button(i), window, cx))
        })),
        CapsuleTrail::Enter(label) => {
            let commit = emit.clone();
            h_flex().flex_none().child(
                h_flex()
                    .id("capsule-enter")
                    .gap(unit(4.))
                    .px(unit(5.))
                    .h(unit(24.))
                    .rounded(theme.radius.sm)
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .text_size(theme.font_size.caption)
                    .text_color(theme.colors.muted)
                    .hover(|d| d.bg(theme.colors.hover))
                    .on_click(move |_, window, cx| commit(CapsuleIntent::Commit, window, cx))
                    .child(icon("corner-down-left", 12. * scale, theme.colors.muted))
                    .child(div().whitespace_nowrap().child(label)),
            )
        }
    };
    let row = h_flex()
        .w_full()
        .flex_none()
        .h(unit(ROW_H) - px(2.))
        .pl(unit(INSET) - px(1.))
        .pr(unit(5.))
        .gap(unit(6.))
        .text_size(theme.font_size.sub)
        .child(lead)
        .child(div().flex_none().w(px(1.)).h(unit(16.)).bg(theme.colors.divider))
        .child(trail);

    let fault_h = unit(26.);
    let has_fault = props.fault.is_some();
    let fault = props.fault.map(|text| {
        h_flex()
            .flex_none()
            .h(fault_h)
            .px(unit(INSET) - px(1.))
            .pb(unit(6.))
            .gap(unit(5.))
            .text_size(theme.font_size.caption)
            .text_color(theme.colors.danger)
            .child(icon("triangle-alert", 12. * scale, theme.colors.danger))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text))
    });
    let shown = props.matches.len().min(MAX_MATCHES);
    let matches = (shown > 0).then(|| {
        let pad = unit(3.);
        let from = props.selected.map_or(0, |ix| ix.saturating_sub(MAX_MATCHES - 1));
        v_flex().w_full().flex_none().p(pad).children(props.matches.iter().enumerate().skip(from).take(MAX_MATCHES).map(|(ix, item)| {
            let pick = emit.clone();
            inline_completion_row(ix, item, Some(ix) == props.selected, unit(31.), props.width * 0.36, cx, move |window, cx| {
                pick(CapsuleIntent::PickMatch(ix), window, cx);
            })
        }))
    });

    let height = capsule_row_height(shown, scale) + if has_fault { fault_h } else { px(0.) };
    let (corner, at) = props.place.position(props.width, height, scale);
    let axis = if props.place.above { MotionAxis::YDown } else { MotionAxis::YUp };
    let dismiss = emit;
    let card = Popover::new("capsule-card")
        .debug_selector(|| "capsule-card".into())
        .motion(motion, axis)
        .w(props.width)
        .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
        // A resting card belongs to the caret, which decides on its own when it goes.
        .when(editing, |d| d.on_mouse_down_out(move |_: &MouseDownEvent, window, cx| dismiss(CapsuleIntent::DismissOutside, window, cx)))
        .child(
            v_flex()
                .w_full()
                // Matches grow away from the line, so the field stays put.
                .when(props.place.above, |d| d.flex_col_reverse())
                .child(v_flex().w_full().flex_none().child(row).children(fault))
                .children(matches),
        );
    deferred(anchored().anchor(corner).position(at).snap_to_window_with_margin(px(8.)).child(card)).with_priority(3).into_any_element()
}

pub struct CapsuleCalendarProps {
    pub place: CapsulePlace,
    pub year: i32,
    pub month: u32,
    /// The marked day, `YYYY-MM-DD`.
    pub day: SharedString,
    pub today: SharedString,
    pub buttons: Vec<CapsuleButton>,
}

/// The month around a date in the text.
pub fn capsule_calendar(
    props: CapsuleCalendarProps,
    motion: MotionFrame,
    cx: &App,
    on_intent: impl Fn(CapsuleIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let scale = theme.ui_scale;
    let emit = Rc::new(on_intent);
    let pane = props.place.anchor.pane.size.width;
    let grid = calendar_day(pane, scale);
    let (year, month) = (props.year, props.month);
    let (Some(days), Some(lead)) = (days_in_month(year, month), first_weekday_monday0(year, month)) else {
        return div().into_any_element();
    };
    let cells: Vec<AnyElement> = (1..=days)
        .map(|d| {
            let date = iso_date(year, month, d);
            let marked = date == props.day;
            let is_today = date == props.today;
            let pick = emit.clone();
            let picked = date.clone();
            h_flex()
                .flex_none()
                .w(grid.column)
                .h(grid.row)
                .justify_center()
                .child(
                    h_flex()
                        .id(SharedString::from(format!("capsule-day-{date}")))
                        .debug_selector(|| format!("capsule-day-{date}"))
                        .size(grid.row)
                        .justify_center()
                        .rounded_full()
                        .role(gpui::Role::Button)
                        .aria_label(date.clone())
                        .text_size(theme.font_size.caption)
                        .cursor_pointer()
                        .when(marked, |s| s.bg(theme.colors.accent).text_color(theme.colors.on_accent).font_weight(FontWeight::SEMIBOLD))
                        .when(!marked && is_today, |s| s.text_color(theme.colors.accent).font_weight(FontWeight::SEMIBOLD))
                        .when(!marked, |s| s.hover(|h| h.bg(theme.colors.hover)))
                        .child(d.to_string())
                        .on_click(move |_, window, cx| pick(CapsuleIntent::PickDate(picked.clone()), window, cx)),
                )
                .into_any_element()
        })
        .collect();
    let shift = |id: usize, glyph: &'static str, label: SharedString, delta: i32| {
        let emit = emit.clone();
        icon_button(("capsule-month", id), CapsuleButton { icon: glyph, label }, &theme)
            .on_click(move |_, window, cx| emit(CapsuleIntent::ShiftMonth(delta), window, cx))
    };
    let on_today = emit.clone();
    let today = props.today.clone();
    let head = h_flex()
        .w_full()
        .flex_none()
        .justify_between()
        .pl(px((8. * scale).round()))
        .child(div().text_size(theme.font_size.sub).font_weight(FontWeight::SEMIBOLD).child(month_title(year, month)))
        .child(
            h_flex()
                .flex_none()
                .child(
                    Button::plain("capsule-today", t!("capsule.action.today"))
                        .control_size(ControlSize::Small)
                        .on_click(move |_, window, cx| on_today(CapsuleIntent::PickDate(today.clone()), window, cx)),
                )
                .child(shift(0, "chevron-left", t!("capsule.prev_month").into(), -1))
                .child(shift(1, "chevron-right", t!("capsule.next_month").into(), 1)),
        );
    let foot = (!props.buttons.is_empty()).then(|| {
        h_flex().w_full().flex_none().pt(px((6. * scale).round())).border_t_1().border_color(theme.colors.divider).children(
            props.buttons.into_iter().enumerate().map(|(i, button)| {
                let emit = emit.clone();
                Button::plain(("capsule-calendar-button", i), button.label)
                    .control_size(ControlSize::Small)
                    .on_click(move |_, window, cx| emit(CapsuleIntent::Button(i), window, cx))
            }),
        )
    });

    let size = capsule_calendar_size(pane, scale);
    let (corner, at) = props.place.position(size.width, size.height, scale);
    let axis = if props.place.above { MotionAxis::YDown } else { MotionAxis::YUp };
    let card = Popover::new("capsule-calendar")
        .debug_selector(|| "capsule-calendar".into())
        .motion(motion, axis)
        .w(size.width)
        .p(calendar_pad(scale))
        .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .id("capsule-calendar-body")
                .w_full()
                .max_h((props.place.anchor.pane.size.height - px(32.)).max(px(120.)))
                .overflow_y_scroll()
                .gap(px((5. * scale).round()))
                .child(head)
                .child(month_weekday_header(weekday_labels(), grid, &theme))
                .child(v_flex().flex_none().w_full().children(month_week_rows(lead as usize, cells, grid)))
                .children(foot),
        );
    deferred(anchored().anchor(corner).position(at).snap_to_window_with_margin(px(8.)).child(card)).with_priority(3).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{size, Bounds};

    #[test]
    fn a_card_starts_under_its_text_and_stays_in_the_pane() {
        let pane = Bounds::new(point(px(200.), px(50.)), size(px(600.), px(500.)));
        let place = |left: f32, top: f32, above| CapsulePlace {
            anchor: LineAnchor { left: px(left), top: px(top), bottom: px(top + 24.), pane },
            above,
        };
        let (w, h) = (px(260.), px(34.));
        assert_eq!(place(300., 100., false).position(w, h, 1.), (Anchor::TopLeft, point(px(289.), px(131.))));
        assert_eq!(place(300., 500., true).position(w, h, 1.), (Anchor::BottomLeft, point(px(289.), px(493.))));
        // The line scrolled away: a card being typed in waits at the edge.
        assert_eq!(place(300., -400., false).position(w, h, 1.).1.y, px(54.));
        assert_eq!(place(300., 900., false).position(w, h, 1.).1.y, px(512.));
        assert_eq!(place(790., 100., false).position(w, h, 1.).1.x, px(532.));
    }

    #[test]
    fn a_card_is_as_wide_as_its_text_within_reason() {
        assert_eq!(capsule_row_width(px(10.), px(600.), true, 1.), px(260.));
        assert_eq!(capsule_row_width(px(200.), px(600.), true, 1.), px(316.));
        assert_eq!(capsule_row_width(px(900.), px(600.), true, 1.), px(400.));
        assert_eq!(capsule_row_width(px(900.), px(300.), true, 1.), px(284.));
        assert_eq!(capsule_row_height(0, 1.), px(34.));
        assert_eq!(capsule_row_height(40, 1.), capsule_row_height(6, 1.));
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
}
