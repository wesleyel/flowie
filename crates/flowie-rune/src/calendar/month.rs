//! A document-wide date index belongs to an open picker. Moving the cursor or
//! paging through months only needs journal IDs for the visible six weeks.
use super::supported;
use chrono::{Datelike, Duration, NaiveDate};
use flowie_core::{NodeId, Tree, journal};
use flowie_doc::api::{DateCount, Outline};
use std::cell::{Ref, RefCell};

#[derive(Clone, Copy, Debug)]
pub(super) struct Day {
    pub date: NaiveDate,
    pub exists: bool,
    pub selected: bool,
    pub mentions: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Calendar {
    pub(super) cursor: NaiveDate,
    pub(super) opened_by_touch: bool,
    marks: RefCell<Marks>,
}

#[derive(Clone, Debug)]
struct Marks {
    version: (u64, u64),
    counts: Vec<DateCount>,
    first: NaiveDate,
    active: Option<NodeId>,
    days: Box<[Day; 42]>,
}

/// The nearest day containing the editor wins, including when a user has
/// moved one day below another. A date in an ordinary title isn't a journal.
fn path(tree: &Tree, active: Option<NodeId>) -> impl Iterator<Item = NodeId> {
    let node = active.filter(|&id| tree.contains(id));
    let parents = node.map(|id| tree.ancestors(id)).unwrap_or_default();
    node.into_iter().chain(parents.into_iter().rev())
}

pub(super) fn active_date(doc: &Outline, active: Option<NodeId>) -> Option<NaiveDate> {
    let tree = &doc.ws.tree;
    path(tree, active).find_map(|id| {
        let title = &tree.node(id).text;
        if !journal::is_date(title) || journal::day_id(title) != id {
            return None;
        }
        title.parse().ok().filter(|d| supported(*d))
    })
}

impl Marks {
    fn grid(tree: &Tree, counts: &[DateCount], first: NaiveDate, active: Option<NodeId>) -> Box<[Day; 42]> {
        let monday = first - Duration::days(first.weekday().num_days_from_monday().into());
        let mut pages = [None; 42];
        let mut days = Box::new(std::array::from_fn(|i| {
            let date = monday + Duration::days(i as i64);
            let iso = date.to_string();
            // IDs remain authoritative after renames. Counting mentions is
            // independent of whether anyone has created a journal that day.
            if supported(date) {
                pages[i] = journal::find_day(tree, &iso);
            }
            let mentions = counts.binary_search_by(|entry| entry.date.cmp(&iso)).map_or(0, |at| counts[at].count);
            Day { date, exists: pages[i].is_some(), selected: false, mentions }
        }));
        if let Some(index) = path(tree, active).find_map(|node| pages.iter().position(|&page| page == Some(node))) {
            days[index].selected = true;
        }
        days
    }

    fn new(doc: &Outline, first: NaiveDate, active: Option<NodeId>) -> Self {
        let tree = &doc.ws.tree;
        let version = (tree.instance_id(), tree.content_rev());
        let counts = doc.calendar_marks().dated_counts;
        let days = Self::grid(tree, &counts, first, active);
        Self { version, counts, first, active, days }
    }
}

impl Calendar {
    pub(super) fn month(doc: &Outline, active: Option<NodeId>, cursor: NaiveDate) -> Self {
        let marks = Marks::new(doc, cursor.with_day(1).unwrap(), active);
        Self { cursor, opened_by_touch: false, marks: RefCell::new(marks) }
    }

    pub(super) fn days(&self, doc: &Outline, active: Option<NodeId>) -> Ref<'_, [Day; 42]> {
        let tree = &doc.ws.tree;
        let first = self.cursor.with_day(1).unwrap();
        {
            let mut marks = self.marks.borrow_mut();
            if marks.version != (tree.instance_id(), tree.content_rev()) {
                // Sync may update the document while the modal is still open.
                *marks = Marks::new(doc, first, active);
            } else if marks.first != first || marks.active != active {
                marks.days = Marks::grid(tree, &marks.counts, first, active);
                marks.first = first;
                marks.active = active;
            }
        }
        Ref::map(self.marks.borrow(), |marks| marks.days.as_ref())
    }
}

#[cfg(test)]
#[test]
fn paging_reuses_the_date_index_and_repaints_reuse_the_same_grid() {
    let mut doc = Outline::in_memory();
    doc.create(None, 0, "2024-03-20").unwrap();
    let mut cal = Calendar::month(&doc, None, "2024-02-01".parse().unwrap());
    let counts = cal.marks.borrow().counts.as_ptr();
    let grid = cal.days(&doc, None).as_ptr();
    cal.cursor = "2024-02-29".parse().unwrap();
    assert_eq!(grid, cal.days(&doc, None).as_ptr());
    cal.cursor = "2024-03-01".parse().unwrap();
    assert_eq!(cal.days(&doc, None).iter().map(|d| d.mentions).sum::<u32>(), 1);
    assert_eq!(counts, cal.marks.borrow().counts.as_ptr());
}
