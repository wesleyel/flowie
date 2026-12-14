//! The month view marks today, existing journals, the journal being edited and
//! dated bullets (dot). Click opens a journal; Alt-click searches `date:YYYY-MM-DD`.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use chrono::{Datelike, Local};
use flowie_core::{journal, markup, search::today, NodeId, Tree, ROOT};
use gpui::{div, prelude::*, Bounds, Context, Entity, EventEmitter, FocusHandle, Pixels, Render, Size, Window};

use crate::services::session::DocumentSession;
use flowie_ui::components::calendar::{days_in_month, first_weekday_monday0, month_title, shift_month, weekday_labels};
use flowie_ui::components::{CalendarDay, CalendarIntent, CalendarProps};
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::ui::anim::EnterAnim;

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
    anchor_bounds: Option<Rc<Cell<Option<(Bounds<Pixels>, Size<Pixels>)>>>>,
    last_sync_viewport: Option<Size<Pixels>>,
    pub(crate) popover_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    focus: FocusHandle,
    pub(crate) entrance: EnterAnim,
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
        Self {
            session,
            year: now.year(),
            month: now.month(),
            counts,
            menu_bar_h,
            anchor_bounds: None,
            last_sync_viewport: None,
            popover_bounds: Rc::new(Cell::new(None)),
            focus,
            entrance: EnterAnim::start(cx),
        }
    }

    pub fn with_anchor_bounds(mut self, anchor_bounds: Option<Rc<Cell<Option<(Bounds<Pixels>, Size<Pixels>)>>>>) -> Self {
        self.anchor_bounds = anchor_bounds;
        self
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    pub fn shift_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        let (year, month) = shift_month((self.year, self.month), delta);
        self.year = year;
        self.month = month;
        cx.notify();
    }

    fn on_intent(&mut self, intent: &CalendarIntent, _: &mut Window, cx: &mut Context<Self>) {
        match intent {
            CalendarIntent::OpenDay(date) => cx.emit(CalendarEvent::OpenDay(date.to_string())),
            CalendarIntent::SearchDate(date) => cx.emit(CalendarEvent::SearchDate(date.to_string())),
            CalendarIntent::ShiftMonth(delta) => self.shift_month(*delta, cx),
            CalendarIntent::Close => cx.emit(CalendarEvent::Close),
        }
    }
}

/// A journal is identified by its stable page id, never by the editable title.
/// No cursor means there is no selected journal. A moved day may be nested
/// inside another one; only the nearest matching page gets the edit mark.
fn edited_day(tree: &Tree, editing: Option<NodeId>, days: &[(String, Option<NodeId>)]) -> Option<NodeId> {
    let node = editing.filter(|&id| tree.contains(id))?;
    let mut path = tree.ancestors(node);
    path.push(node);
    path.into_iter().rev().find(|id| days.iter().any(|(_, page)| page.as_ref() == Some(id)))
}

impl Render for CalendarOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Some(day_count), Some(lead)) = (days_in_month(self.year, self.month), first_weekday_monday0(self.year, self.month)) else {
            return div().into_any_element();
        };
        let lead = lead as usize;
        let today = today();
        let title = month_title(self.year, self.month);
        let weekdays = weekday_labels();

        let s = self.session.read(cx);
        let dates: Vec<_> = (1..=day_count)
            .map(|d| {
                let date = format!("{:04}-{:02}-{:02}", self.year, self.month, d);
                let page = journal::find_day(&s.ws.tree, &date);
                (date, page)
            })
            .collect();
        let edited = edited_day(&s.ws.tree, s.editing_node(), &dates);
        let days = dates
            .into_iter()
            .enumerate()
            .map(|(index, (date, page))| {
                let has_mentions = self.counts.get(&date).copied().unwrap_or(0) > 0;
                let is_today = date == today;
                let selected = page.is_some() && page == edited;
                CalendarDay { date: date.into(), day: (index + 1) as u32, is_today, has_page: page.is_some(), selected, has_mentions }
            })
            .collect();

        let viewport = window.viewport_size();
        let anchor_bounds = match self.anchor_bounds.as_ref().and_then(|cell| cell.get()) {
            Some((bounds, painted_view)) if painted_view == viewport => {
                self.last_sync_viewport = Some(viewport);
                Some(bounds)
            }
            Some(_) => {
                if self.last_sync_viewport != Some(viewport) {
                    self.last_sync_viewport = Some(viewport);
                    window.request_animation_frame();
                }
                None
            }
            None => {
                if self.anchor_bounds.is_some() && self.last_sync_viewport != Some(viewport) {
                    self.last_sync_viewport = Some(viewport);
                    window.request_animation_frame();
                }
                None
            }
        };
        let motion = self.entrance.sample(window, cx);
        CalendarProps {
            year: self.year,
            month: self.month,
            menu_bar_h: self.menu_bar_h,
            title,
            weekdays,
            hint: t!("calendar.hint", alt = platform::modifier_name("alt")).into(),
            lead,
            days,
            anchor_bounds,
            bounds_out: Some(self.popover_bounds.clone()),
        }
        .paint_with_motion(&self.focus, motion, window, cx, cx.listener(Self::on_intent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_days_are_not_all_marked_as_selected() {
        let mut tree = Tree::new();
        let first = journal::ensure_day(&mut tree, "2026-12-01", true);
        let second = journal::ensure_day(&mut tree, "2026-12-02", true);
        let pages = [("2026-12-01".into(), Some(first)), ("2026-12-02".into(), Some(second))];
        assert_eq!(edited_day(&tree, None, &pages), None);
        assert_eq!(edited_day(&tree, Some(journal::journal_root_id()), &pages), None);
        assert_eq!(edited_day(&tree, Some(first), &pages), Some(first));
        let cursor = Some(journal::day_blank_id("2026-12-02"));
        assert_eq!(edited_day(&tree, cursor, &pages), Some(second));
        assert_eq!(edited_day(&tree, cursor, &pages[..1]), None);
    }
}
