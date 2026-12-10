//! Standalone month calendar overlay: shows dated bullets (dot) and existing journal
//! days (ring). Clicking opens a day's journal; Alt-clicking searches `date:YYYY-MM-DD`.

use std::collections::HashMap;

use chrono::{Datelike, Local, NaiveDate};
use flowie_core::{journal, markup, search::today, ROOT};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, EventEmitter, FocusHandle, FontWeight, MouseButton, MouseDownEvent, Render,
    SharedString, Window,
};

use flowie_services::session::DocumentSession;
use flowie_ui::components::{IconButton, Popover};
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::ui::styled::{h_flex, v_flex};
use flowie_ui::ui::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub enum CalendarEvent {
    OpenDay(String),
    SearchDate(String),
    Close,
}

pub struct CalendarOverlay {
    session: Entity<DocumentSession>,
    pub year: i32,
    pub month: u32,
    pub counts: HashMap<String, usize>,
    menu_bar_h: f32,
    focus: FocusHandle,
}

impl EventEmitter<CalendarEvent> for CalendarOverlay {}

impl CalendarOverlay {
    pub fn new(session: Entity<DocumentSession>, menu_bar_h: f32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = Local::now();
        let mut counts: HashMap<String, usize> = HashMap::new();
        {
            let s = session.read(cx);
            for n in s.ws.tree.nodes() {
                if n.mirror != ROOT {
                    continue;
                }
                for field in [&n.text, &n.note] {
                    for d in markup::dates(field) {
                        *counts.entry(d.to_string()).or_default() += 1;
                    }
                }
            }
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { session, year: now.year(), month: now.month(), counts, menu_bar_h, focus }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    pub fn shift_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        let m = self.year * 12 + self.month as i32 - 1 + delta;
        self.year = m.div_euclid(12);
        self.month = (m.rem_euclid(12) + 1) as u32;
        cx.notify();
    }
}

impl Render for CalendarOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let first = NaiveDate::from_ymd_opt(self.year, self.month, 1);
        let next = if self.month == 12 {
            NaiveDate::from_ymd_opt(self.year + 1, 1, 1)
        } else {
            NaiveDate::from_ymd_opt(self.year, self.month + 1, 1)
        };
        let (Some(first), Some(next)) = (first, next) else {
            return div().into_any_element();
        };
        let days = (next - first).num_days() as u32;
        let lead = first.weekday().num_days_from_monday();
        let today = today();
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
        let title: SharedString = t!("calendar.title", month = months[self.month as usize - 1], year = self.year).into();

        let cell = (36. * theme.ui_scale).round();
        let gap = 2.0f32;
        let pad = (12. * theme.ui_scale).round();
        let s = self.session.read(cx);
        let mut cells: Vec<AnyElement> = Vec::new();
        for _ in 0..lead {
            cells.push(div().size(px(cell)).into_any_element());
        }
        for d in 1..=days {
            let date = format!("{:04}-{:02}-{:02}", self.year, self.month, d);
            let count = self.counts.get(&date).copied().unwrap_or(0);
            let is_today = date == today;
            let has_page = journal::find_day(&s.ws.tree, &date).is_some();
            let date_click = date.clone();
            let dot_color = if is_today { theme.colors.on_accent } else { theme.colors.accent };
            cells.push(
                v_flex()
                    .id(SharedString::from(format!("day-{date}")))
                    .size(px(cell))
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .rounded(theme.radius.md)
                    .cursor_pointer()
                    .when(is_today, |s| {
                        s.bg(theme.colors.accent)
                            .text_color(theme.colors.on_accent)
                            .font_weight(FontWeight::BOLD)
                            .hover(|h| h.bg(theme.colors.accent.opacity(0.9)))
                    })
                    .when(!is_today && has_page, |s| {
                        s.bg(theme.colors.date_bg)
                            .text_color(theme.colors.date)
                            .font_weight(FontWeight::MEDIUM)
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .hover(|h| h.border_color(theme.colors.date.opacity(0.5)))
                    })
                    .when(!is_today && !has_page, |s| s.text_color(theme.colors.text).hover(|h| h.bg(theme.colors.hover)))
                    .child(div().line_height(px((16. * theme.ui_scale).round())).child(d.to_string()))
                    .child(div().size(px(4.)).rounded_full().when(count > 0, |s| s.bg(dot_color)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if ev.modifiers.alt {
                                cx.emit(CalendarEvent::SearchDate(date_click.clone()));
                            } else {
                                cx.emit(CalendarEvent::OpenDay(date_click.clone()));
                            }
                        }),
                    )
                    .into_any_element(),
            );
        }

        let head = [
            t!("calendar.weekday.mon"),
            t!("calendar.weekday.tue"),
            t!("calendar.weekday.wed"),
            t!("calendar.weekday.thu"),
            t!("calendar.weekday.fri"),
            t!("calendar.weekday.sat"),
            t!("calendar.weekday.sun"),
        ]
        .into_iter()
        .map(|w| div().w(px(cell)).flex().justify_center().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(w));

        let nav = |icon: &'static str, delta: i32, cx: &mut Context<Self>| {
            div().w(px(cell)).flex().justify_center().child(IconButton::new(icon, icon).color(theme.colors.muted).on_left_mouse_down(
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.shift_month(delta, cx);
                }),
            ))
        };
        let top = 46.0 + self.menu_bar_h;
        let popover_w = cell * 7. + gap * 6. + pad * 2. + 2.;

        div()
            .id("calendar-overlay")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(CalendarEvent::Close)))
            .on_key_down(cx.listener(|_, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    cx.emit(CalendarEvent::Close);
                }
            }))
            .child(
                Popover::new("calendar")
                    .absolute()
                    .top(px(top))
                    .right(px(36.))
                    .w(px(popover_w))
                    .p(px(pad))
                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .justify_between()
                            .pb_2()
                            .child(nav("chevron-left", -1, cx))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(nav("chevron-right", 1, cx)),
                    )
                    .child(div().flex().gap(px(gap)).pb_1().children(head))
                    .child(div().flex().flex_wrap().gap(px(gap)).children(cells))
                    .child(
                        div()
                            .pt_2()
                            .text_size(theme.font_size.xs)
                            .text_color(theme.colors.muted)
                            .child(t!("calendar.hint", alt = platform::modifier_name("alt"))),
                    ),
            )
            .into_any_element()
    }
}
