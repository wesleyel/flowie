//! Month-grid calendar popover component.
//!
//! Callers project month metadata and per-day journal/mention flags into
//! [`CalendarProps`] and handle [`CalendarIntent`] callbacks.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    anchored, div, point, prelude::*, px, Anchor, AnyElement, App, AvailableSpace, Bounds, Div, Edges, Element, ElementId, FocusHandle,
    FontWeight, GlobalElementId, InspectorElementId, KeyDownEvent, LayoutId, Length, MouseButton, MouseDownEvent, Pixels, Position,
    SharedString, Size, Style, Window,
};

use super::{IconButton, Popover};
use crate::i18n::t;
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, Theme};

pub const CALENDAR_GAP: f32 = 2.;

/// Number of days in Gregorian `(year, month)` (`1..=12`).
pub fn days_in_month(year: i32, month: u32) -> Option<u32> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            Some(if leap { 29 } else { 28 })
        }
        _ => None,
    }
}

/// Monday-based weekday (`0 = Mon ..= 6 = Sun`) of the 1st of Gregorian `(year, month)`.
pub fn first_weekday_monday0(year: i32, month: u32) -> Option<u32> {
    if !(1..=12).contains(&month) {
        return None;
    }
    // Howard Hinnant's proleptic Gregorian civil-to-days formula (1970-01-01 = 0, Thursday).
    let y = year - i32::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u32;
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = i64::from(era) * 146_097 + i64::from(doe) - 719_468;
    Some((days + 3).rem_euclid(7) as u32)
}

/// Shift `(year, month)` by `delta` months.
pub fn shift_month((year, month): (i32, u32), delta: i32) -> (i32, u32) {
    let ix = year * 12 + month as i32 - 1 + delta;
    (ix.div_euclid(12), (ix.rem_euclid(12) + 1) as u32)
}

/// Format an ISO `YYYY-MM-DD` date string.
pub fn iso_date(year: i32, month: u32, day: u32) -> SharedString {
    format!("{year:04}-{month:02}-{day:02}").into()
}

/// Localized month heading (e.g. `December 2026` / `2026年12月`) for `month` in `1..=12`.
pub fn month_title(year: i32, month: u32) -> SharedString {
    let months = [
        t!("calendar.month.jan"),
        t!("calendar.month.feb"),
        t!("calendar.month.mar"),
        t!("calendar.month.apr"),
        t!("calendar.month.may"),
        t!("calendar.month.jun"),
        t!("calendar.month.jul"),
        t!("calendar.month.aug"),
        t!("calendar.month.sep"),
        t!("calendar.month.oct"),
        t!("calendar.month.nov"),
        t!("calendar.month.dec"),
    ];
    let ix = month.saturating_sub(1).min(11) as usize;
    t!("calendar.title", month = months[ix], year = year).into()
}

/// Localized Monday-first weekday labels.
pub fn weekday_labels() -> [SharedString; 7] {
    [
        t!("calendar.weekday.mon").into(),
        t!("calendar.weekday.tue").into(),
        t!("calendar.weekday.wed").into(),
        t!("calendar.weekday.thu").into(),
        t!("calendar.weekday.fri").into(),
        t!("calendar.weekday.sat").into(),
        t!("calendar.weekday.sun").into(),
    ]
}

/// Shared 7-column Monday-first month grid geometry used by both [`CalendarProps`]
/// and the capsule editor's inline date picker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonthGridMetrics {
    pub column: Pixels,
    pub row: Pixels,
    pub gap: Pixels,
    pub medium_weekdays: bool,
}

/// Renders the 7-column weekday heading row matching [`MonthGridMetrics`].
pub fn month_weekday_header(weekdays: [SharedString; 7], metrics: MonthGridMetrics, theme: &Theme) -> Div {
    h_flex().flex_none().when(metrics.gap > px(0.), |d| d.gap(metrics.gap)).children(weekdays.into_iter().map(|w| {
        h_flex()
            .w(metrics.column)
            .flex_none()
            .justify_center()
            .text_size(theme.font_size.xs)
            .when(metrics.medium_weekdays, |d| d.font_weight(FontWeight::MEDIUM))
            .text_color(theme.colors.muted)
            .child(w)
    }))
}

/// Prepends `lead` leading spacer cells and groups `day_cells` into explicit
/// 7-column week rows so rounding differences never wrap Sunday into the next week.
pub fn month_week_rows(lead: usize, day_cells: Vec<AnyElement>, metrics: MonthGridMetrics) -> Vec<Div> {
    let mut cells: Vec<AnyElement> = Vec::with_capacity(lead + day_cells.len());
    for _ in 0..lead {
        cells.push(div().flex_none().w(metrics.column).h(metrics.row).into_any_element());
    }
    cells.extend(day_cells);
    let mut cells = cells.into_iter();
    let mut weeks = Vec::with_capacity(6);
    while !cells.as_slice().is_empty() {
        weeks.push(h_flex().flex_none().when(metrics.gap > px(0.), |d| d.gap(metrics.gap)).children(cells.by_ref().take(7)));
    }
    weeks
}

/// Seven equal, whole-pixel columns shared by the header and every week.
/// Reduce padding before shrinking the click targets. Popover draws a 1px stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalendarLayout {
    pub width: Pixels,
    pub right: Pixels,
    pub top: Pixels,
    pub max_height: Pixels,
    pub padding: Pixels,
    pub column: Pixels,
    pub row: Pixels,
}

impl CalendarLayout {
    fn grid_geometry(w: f32, scale: f32) -> (f32, f32, f32, f32) {
        let available = (w - 16.).max(0.);
        let ideal = (36. * scale).round().max(if w < 420. { 40. } else { 36. });
        let grid = available - 2. - 6. * CALENDAR_GAP;
        let padding = (12. * scale).round().min(((grid - 7. * ideal) / 2.).floor().max(8.));
        let column = ((grid - padding * 2.) / 7.).floor().clamp(0., ideal);
        let width = (7. * column + 6. * CALENDAR_GAP + 2. * padding + 2.).min(available);
        (width, padding, column, column.max(36.))
    }

    pub fn measure(view: Size<Pixels>, scale: f32, menu_bar_h: f32) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let (width, padding, column, row) = Self::grid_geometry(w, scale);
        let top = menu_bar_h + if h - menu_bar_h < 400. * scale { 8. } else { 46. };
        Self {
            width: px(width),
            right: px(((w - width) / 2.).floor().clamp(0., 36.)),
            top: px(top),
            max_height: px((h - top - 8.).max(0.)),
            padding: px(padding),
            column: px(column),
            row: px(row),
        }
    }

    /// Position the calendar popover directly below `anchor` (right-aligned with the trigger
    /// button when room permits) while keeping an 8px viewport gutter on narrow windows.
    pub fn measure_anchored(view: Size<Pixels>, scale: f32, menu_bar_h: f32, anchor: Option<Bounds<Pixels>>) -> Self {
        let Some(anchor) = anchor else {
            return Self::measure(view, scale, menu_bar_h);
        };
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let (width, padding, column, row) = Self::grid_geometry(w, scale);
        let edge = 8.0_f32;
        let gap = 8.0_f32;
        let max_right = (w - edge - width).max(edge);
        let right = (w - f32::from(anchor.right())).clamp(edge, max_right);
        let min_top = menu_bar_h + edge;
        let max_top = (h - edge).max(min_top);
        let top = (f32::from(anchor.bottom()) + gap).clamp(min_top, max_top);
        Self {
            width: px(width),
            right: px(right),
            top: px(top),
            max_height: px((h - top - edge).max(0.)),
            padding: px(padding),
            column: px(column),
            row: px(row),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarDay {
    pub date: SharedString,
    pub day: u32,
    pub is_today: bool,
    pub has_page: bool,
    pub selected: bool,
    pub has_mentions: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarIntent {
    OpenDay(SharedString),
    SearchDate(SharedString),
    ShiftMonth(i32),
    Close,
}

#[derive(Clone, Debug, Default)]
pub enum CalendarAnchor {
    #[default]
    None,
    Fixed(Bounds<Pixels>),
    /// Live anchor bounds populated by an earlier `prepaint` pass in the same frame.
    Live(Rc<Cell<Option<Bounds<Pixels>>>>),
}

impl CalendarAnchor {
    fn resolve(&self) -> Option<Bounds<Pixels>> {
        match self {
            Self::None => None,
            Self::Fixed(bounds) => Some(*bounds),
            Self::Live(cell) => cell.get(),
        }
    }
}

impl From<Option<Bounds<Pixels>>> for CalendarAnchor {
    fn from(bounds: Option<Bounds<Pixels>>) -> Self {
        match bounds {
            Some(b) => Self::Fixed(b),
            None => Self::None,
        }
    }
}

impl From<Option<Rc<Cell<Option<Bounds<Pixels>>>>>> for CalendarAnchor {
    fn from(cell: Option<Rc<Cell<Option<Bounds<Pixels>>>>>) -> Self {
        match cell {
            Some(c) => Self::Live(c),
            None => Self::None,
        }
    }
}

pub struct CalendarProps {
    pub year: i32,
    pub month: u32,
    pub menu_bar_h: f32,
    pub title: SharedString,
    pub weekdays: [SharedString; 7],
    pub hint: SharedString,
    /// Number of leading empty weekday cells before day 1 (`0..=6`, Monday-based).
    pub lead: usize,
    pub days: Vec<CalendarDay>,
    pub anchor_bounds: CalendarAnchor,
}

impl CalendarProps {
    pub fn paint(
        self,
        focus: &FocusHandle,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&CalendarIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.paint_with_motion(focus, MotionFrame::SETTLED, window, cx, on_intent)
    }

    pub fn paint_with_motion(
        self,
        focus: &FocusHandle,
        motion: MotionFrame,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&CalendarIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = cx.theme();
        let viewport = window.viewport_size();
        // Grid cell geometry only depends on viewport width and UI scale; anchor resolution
        // happens in `CalendarPopoverSlot::prepaint` so the overlay sees the current frame's
        // live top-bar button bounds on the very first draw, during resize, and across
        // same-width header layout changes.
        let grid_layout = CalendarLayout::measure(viewport, theme.ui_scale, self.menu_bar_h);
        let emit = Rc::new(on_intent);

        let grid_metrics =
            MonthGridMetrics { column: grid_layout.column, row: grid_layout.row, gap: px(CALENDAR_GAP), medium_weekdays: true };
        let mut day_cells: Vec<AnyElement> = Vec::with_capacity(self.days.len());
        for CalendarDay { date, day, is_today, has_page, selected, has_mentions } in self.days {
            let ink = if is_today { theme.colors.on_accent } else { theme.colors.accent };
            let pick_date = date.clone();
            let on_pick = emit.clone();
            day_cells.push(
                v_flex()
                    .id(SharedString::from(format!("day-{date}")))
                    .relative()
                    .flex_none()
                    .w(grid_layout.column)
                    .h(grid_layout.row)
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .rounded(theme.radius.md)
                    .cursor_pointer()
                    .when(is_today, |s| {
                        s.rounded_full()
                            .bg(theme.colors.accent)
                            .text_color(theme.colors.on_accent)
                            .font_weight(FontWeight::BOLD)
                            .hover(|h| h.bg(theme.colors.accent.opacity(0.9)))
                    })
                    .when(!is_today && selected, |s| {
                        s.bg(theme.colors.row_selected)
                            .text_color(ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .hover(|h| h.bg(theme.colors.row_selected.blend(theme.colors.hover)))
                    })
                    .when(!is_today && !selected && has_page, |s| {
                        s.bg(theme.colors.date_bg)
                            .text_color(theme.colors.date)
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|h| h.bg(theme.colors.date_bg.blend(theme.colors.hover)))
                    })
                    .when(!is_today && !selected && !has_page, |s| s.text_color(theme.colors.text).hover(|h| h.bg(theme.colors.hover)))
                    .when(selected, |s| {
                        s.child(
                            div()
                                .absolute()
                                .left(px(4.))
                                .top(grid_layout.row * 0.35)
                                .w(px(2.))
                                .h(grid_layout.row * 0.3)
                                .rounded_full()
                                .bg(ink),
                        )
                    })
                    .child(div().line_height(px((16. * theme.ui_scale).round())).child(day.to_string()))
                    .child(div().size(px(4.)).rounded_full().when(has_mentions, |s| s.bg(ink)))
                    .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if ev.modifiers.alt {
                            on_pick(&CalendarIntent::SearchDate(pick_date.clone()), window, cx);
                        } else {
                            on_pick(&CalendarIntent::OpenDay(pick_date.clone()), window, cx);
                        }
                    })
                    .into_any_element(),
            );
        }

        let weeks = month_week_rows(self.lead, day_cells, grid_metrics);
        let head_row =
            month_weekday_header(self.weekdays, grid_metrics, &theme).pb_1().mb_1().border_b_1().border_color(theme.colors.divider);

        let nav = |icon: &'static str, delta: i32| {
            let on_shift = emit.clone();
            IconButton::tool(icon, icon).size(grid_layout.row).on_left_mouse_down(move |_, window, cx| {
                cx.stop_propagation();
                on_shift(&CalendarIntent::ShiftMonth(delta), window, cx);
            })
        };

        let header = h_flex()
            .justify_between()
            .flex_none()
            .pb_1()
            .child(nav("chevron-left", -1))
            .child(div().text_size(theme.font_size.heading).font_weight(FontWeight::SEMIBOLD).child(self.title))
            .child(nav("chevron-right", 1))
            .into_any_element();
        let grid = v_flex()
            .id(SharedString::from(format!("calendar-grid-{}-{}", self.year, self.month)))
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(CALENDAR_GAP))
            .children(weeks)
            .child(
                div()
                    .flex_none()
                    .pt_2()
                    .text_size(theme.font_size.xs)
                    .line_height(px((16. * theme.ui_scale).round()))
                    .text_color(theme.colors.muted)
                    .child(self.hint),
            )
            .into_any_element();

        let on_outside = emit.clone();
        let on_key = emit.clone();
        div()
            .id("calendar-overlay")
            .track_focus(focus)
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| on_outside(&CalendarIntent::Close, window, cx))
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    on_key(&CalendarIntent::Close, window, cx);
                }
            })
            .child(CalendarPopoverSlot {
                anchor_bounds: self.anchor_bounds,
                menu_bar_h: self.menu_bar_h,
                motion,
                children: vec![header, head_row.into_any_element(), grid],
            })
            .into_any_element()
    }
}

/// Resolves [`CalendarAnchor`] during `prepaint` so the calendar popover sees the
/// top bar button's current-frame bounds on the very first draw, during continuous
/// resize, and across same-width header layout changes.
struct CalendarPopoverSlot {
    anchor_bounds: CalendarAnchor,
    menu_bar_h: f32,
    motion: MotionFrame,
    children: Vec<AnyElement>,
}

impl Element for CalendarPopoverSlot {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style { position: Position::Absolute, inset: Edges::all(Length::Definite(px(0.).into())), ..Style::default() };
        let layout_id = window.request_layout(style, None, cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let theme = cx.theme();
        let viewport = window.viewport_size();
        let anchor = self.anchor_bounds.resolve();
        let layout = CalendarLayout::measure_anchored(viewport, theme.ui_scale, self.menu_bar_h, anchor);
        let mut motion = self.motion;
        if !motion.is_settled() {
            let mut clearance = (f32::from(layout.top) - self.menu_bar_h).max(0.);
            if let Some(anchor) = anchor {
                clearance = clearance.min((f32::from(layout.top) - f32::from(anchor.bottom())).max(0.));
            }
            motion.offset_px = motion.offset_px.min(clearance);
        }

        // Anchor positioning lives outside `Popover` because `apply_enter_motion` sets
        // `.relative().top(-offset_px)` on the popover itself; placing `.absolute()` on
        // `Popover` would get overwritten during the entrance animation.
        let mut element = anchored()
            .anchor(Anchor::TopRight)
            .position(point(viewport.width - layout.right, layout.top))
            .snap_to_window_with_margin(px(8.))
            .child(
                Popover::new("calendar")
                    .debug_selector(|| "calendar-popover".into())
                    .motion(motion, MotionAxis::YDown)
                    .relative()
                    .w(layout.width)
                    .max_h(layout.max_height)
                    .p(layout.padding)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                    .children(self.children.drain(..)),
            )
            .into_any_element();
        element.layout_as_root(Size::<AvailableSpace>::from(bounds.size), window, cx);
        element.prepaint_at(bounds.origin, window, cx);
        Some(element)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(mut element) = prepaint.take() {
            element.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, size, Context, Modifiers, Render, TestAppContext};

    use super::*;
    use crate::ui::theme::{set_active_theme, Theme, DEFAULT_UI_SIZE, UI_SIZES};

    #[test]
    fn gregorian_calendar_math_and_week_row_chunking_match_known_months() {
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
        assert_eq!(iso_date(2026, 3, 7).as_ref(), "2026-03-07");

        let metrics = MonthGridMetrics { column: px(36.), row: px(36.), gap: px(2.), medium_weekdays: true };
        let cells: Vec<AnyElement> = (0..31).map(|_| div().into_any_element()).collect();
        // lead=1 + 31 days = 32 cells -> 5 weeks.
        assert_eq!(month_week_rows(1, cells, metrics).len(), 5);
        // lead=6 + 31 days = 37 cells -> 6 weeks.
        let six_week_cells: Vec<AnyElement> = (0..31).map(|_| div().into_any_element()).collect();
        assert_eq!(month_week_rows(6, six_week_cells, metrics).len(), 6);
    }

    #[test]
    fn both_month_arrows_and_all_seven_weekdays_fit_at_each_ui_size() {
        for width in [320., 390., 1280.] {
            for size_px in UI_SIZES {
                let scale = f32::from(size_px) / DEFAULT_UI_SIZE;
                let layout = CalendarLayout::measure(size(px(width), px(600.)), scale, 28.);
                assert!(layout.right >= px(8.));
                assert!(layout.width + layout.right <= px(width - 8.));
                assert!(layout.column >= px(36.));
                assert_eq!(layout.row, layout.column);
                let week = layout.column * 7. + px(6. * CALENDAR_GAP);
                assert_eq!(week + layout.padding * 2. + px(2.), layout.width);
            }
        }
    }

    #[test]
    fn short_window_keeps_navigation_above_the_scrolling_weeks() {
        let scale = f32::from(*UI_SIZES.end()) / DEFAULT_UI_SIZE;
        let layout = CalendarLayout::measure(size(px(320.), px(300.)), scale, 28.);
        assert_eq!(layout.top, px(36.));
        assert_eq!(layout.top + layout.max_height, px(292.));
        assert!(layout.max_height >= layout.row * 2. + layout.padding * 2.);
        assert!(layout.max_height < layout.row * 7.);
    }

    struct StandaloneCalendarHost {
        year: i32,
        month: u32,
        focus: FocusHandle,
        motion: MotionFrame,
        anchor_bounds: CalendarAnchor,
        intents: Vec<CalendarIntent>,
    }

    impl StandaloneCalendarHost {
        fn on_intent(&mut self, intent: &CalendarIntent, _: &mut Window, cx: &mut Context<Self>) {
            self.intents.push(intent.clone());
            if let CalendarIntent::ShiftMonth(delta) = *intent {
                let m = self.year * 12 + self.month as i32 - 1 + delta;
                self.year = m.div_euclid(12);
                self.month = (m.rem_euclid(12) + 1) as u32;
            }
            cx.notify();
        }
    }

    impl Render for StandaloneCalendarHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let days = (1..=31)
                .map(|day| CalendarDay {
                    date: format!("{:04}-{:02}-{:02}", self.year, self.month, day).into(),
                    day,
                    is_today: day == 14,
                    has_page: day == 1 || day == 2,
                    selected: day == 2,
                    has_mentions: day == 1 || day == 14,
                })
                .collect();
            let title = SharedString::from(format!("{}-{}", self.year, self.month));
            div().relative().size_full().child(
                CalendarProps {
                    year: self.year,
                    month: self.month,
                    menu_bar_h: 28.,
                    title,
                    weekdays: ["Mo".into(), "Tu".into(), "We".into(), "Th".into(), "Fr".into(), "Sa".into(), "Su".into()],
                    hint: "Alt".into(),
                    lead: 1,
                    days,
                    anchor_bounds: self.anchor_bounds.clone(),
                }
                .paint_with_motion(&self.focus, self.motion, window, cx, cx.listener(Self::on_intent)),
            )
        }
    }

    #[gpui::test]
    fn standalone_calendar_emits_month_nav_day_open_alt_search_and_dismiss(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            StandaloneCalendarHost {
                year: 2026,
                month: 12,
                focus,
                motion: MotionFrame::SETTLED,
                anchor_bounds: CalendarAnchor::None,
                intents: Vec::new(),
            }
        });
        let win = size(px(800.), px(600.));
        cx.simulate_resize(win);
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let layout = CalendarLayout::measure(win, 1., 28.);
        let pop_left = win.width - layout.right - layout.width;
        let pop_right = win.width - layout.right;
        let x0 = pop_left + layout.padding + px(1.);
        let y0 = layout.top + layout.padding + px(1.);

        // Previous & next month buttons.
        let prev_pt = point(x0 + layout.row * 0.5, y0 + layout.row * 0.5);
        let next_pt = point(pop_right - layout.padding - px(1.) - layout.row * 0.5, y0 + layout.row * 0.5);
        cx.simulate_mouse_down(prev_pt, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(prev_pt, MouseButton::Left, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_mouse_down(next_pt, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(next_pt, MouseButton::Left, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Day 1 sits at column index `lead` = 1 (Tuesday) in the first week row.
        let week0_y = y0 + layout.row + px(4. + 18. + 5.) + layout.row * 0.5;
        let day1_pt = point(x0 + (layout.column + px(CALENDAR_GAP)) * 1.5, week0_y);
        cx.simulate_mouse_down(day1_pt, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(day1_pt, MouseButton::Left, Default::default());
        cx.run_until_parked();

        // Alt-click day 2 (column index 2, Wednesday) -> SearchDate.
        let day2_pt = point(x0 + (layout.column + px(CALENDAR_GAP)) * 2.5, week0_y);
        let alt = Modifiers { alt: true, ..Default::default() };
        cx.simulate_mouse_down(day2_pt, MouseButton::Left, alt);
        cx.simulate_mouse_up(day2_pt, MouseButton::Left, alt);
        cx.run_until_parked();

        // Outside click + Escape -> Close.
        cx.simulate_mouse_down(point(px(16.), px(16.)), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(px(16.), px(16.)), MouseButton::Left, Default::default());
        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        view.read_with(cx, |v, _| {
            assert_eq!(v.year, 2026);
            assert_eq!(v.month, 12);
            assert_eq!(
                v.intents,
                vec![
                    CalendarIntent::ShiftMonth(-1),
                    CalendarIntent::ShiftMonth(1),
                    CalendarIntent::OpenDay("2026-12-01".into()),
                    CalendarIntent::SearchDate("2026-12-02".into()),
                    CalendarIntent::Close,
                    CalendarIntent::Close,
                ]
            );
        });
    }

    #[test]
    fn anchored_calendar_stays_aligned_with_button_and_in_viewport_on_narrow_and_wide_windows() {
        for (win_w, win_h, btn_right, btn_bottom) in [
            (1280., 800., 1259., 33.), // Wide desktop, sidebar closed
            (1280., 800., 1015., 33.), // Wide desktop, in-page Find open
            (800., 600., 786., 33.),   // Desktop with sidebar open
            (390., 844., 378., 33.),   // Narrow window
            (320., 568., 308., 33.),   // Very narrow window
            (320., 300., 308., 33.),   // Short & narrow window
        ] {
            for size_px in UI_SIZES {
                let scale = f32::from(size_px) / DEFAULT_UI_SIZE;
                let anchor = Bounds::new(point(px(btn_right - 28.), px(btn_bottom - 28.)), size(px(28.), px(28.)));
                let layout = CalendarLayout::measure_anchored(size(px(win_w), px(win_h)), scale, 0., Some(anchor));
                let pop_right = px(win_w) - layout.right;
                let pop_left = pop_right - layout.width;
                assert!(pop_left >= px(8.), "left margin violated for ({win_w}, {win_h}) scale={scale}: {layout:?}");
                assert!(layout.right >= px(8.), "right margin violated for ({win_w}, {win_h}) scale={scale}: {layout:?}");
                assert_eq!(layout.top, px(btn_bottom + 8.));
                assert!(layout.top + layout.max_height <= px(win_h - 8.));
                if px(btn_right) - layout.width >= px(8.) {
                    assert_eq!(pop_right, px(btn_right), "calendar must right-align to button when width fits");
                }
            }
        }
    }

    #[gpui::test]
    fn first_frame_with_active_motion_stays_anchored_not_top_left_and_fades_in(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let anchor = Bounds::new(point(px(1231.), px(5.)), size(px(28.), px(28.)));
        let frame0 = MotionFrame { progress: 0.0, opacity: 0.32, offset_px: 8.0, scale: 0.98 };
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            StandaloneCalendarHost {
                year: 2026,
                month: 12,
                focus,
                motion: frame0,
                anchor_bounds: CalendarAnchor::Fixed(anchor),
                intents: Vec::new(),
            }
        });
        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let b0 = cx.debug_bounds("calendar-popover").expect("frame 0 calendar bounds painted");
        assert_eq!(b0.right(), anchor.right(), "frame 0 must anchor to button right edge, not top-left: {b0:?}");
        assert_eq!(b0.top(), anchor.bottom(), "frame 0 must start right below button, not clipped at y=-8: {b0:?}");
        assert!(b0.left() > px(900.), "frame 0 must not render in top-left corner: {b0:?}");

        view.update(cx, |v, cx| {
            v.motion = MotionFrame::SETTLED;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let b1 = cx.debug_bounds("calendar-popover").expect("settled calendar bounds painted");
        assert_eq!(b1.right(), b0.right(), "settled frame must not jump horizontally");
        assert_eq!(b1.top(), anchor.bottom() + px(8.), "settled frame must finish 8px downward settle");
    }
}
