//! Journal month picker. Browsing dates never creates or restores a journal.

use chrono::{Datelike, Duration, Local, Months, NaiveDate};
use flowie_doc::api::Outline;
use rune::{Align, Color, Current, Cursor, El, Key, KeyEvent, ScrollSpec, Side, Tx, col, el, row, spacer, text};

use crate::{
    State,
    styles::{Palette, font, icon},
};

pub(crate) const TRIGGER: &str = "nav-calendar";
const SCROLL: &str = "calendar-scroll";

#[derive(Clone, Copy, Debug)]
struct Day {
    date: NaiveDate,
    exists: bool,
    selected: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Calendar {
    cursor: NaiveDate,
    // Query only the visible six weeks, once per month. The journal ID is
    // authoritative even if its title changes or another note mentions the date.
    days: [Day; 42],
}

impl Calendar {
    fn month(doc: &Outline, selected: Option<&str>, cursor: NaiveDate) -> Self {
        let first = cursor.with_day(1).unwrap();
        let monday = first - Duration::days(first.weekday().num_days_from_monday().into());
        let days = std::array::from_fn(|i| {
            let date = monday + Duration::days(i as i64);
            let id = doc.journal_day(&date.to_string()).ok().flatten();
            let exists = id.is_some();
            Day { date, exists, selected: exists && id.as_deref() == selected }
        });
        Self { cursor, days }
    }
}

fn supported(date: NaiveDate) -> bool {
    // Flowie requires a four-digit YYYY-MM-DD.
    (1..=9999).contains(&date.year())
}

fn heading(date: NaiveDate, zh: bool, short: bool) -> String {
    if zh { format!("{}年{}月", date.year(), date.month()) } else { date.format(if short { "%b %Y" } else { "%B %Y" }).to_string() }
}

fn step(date: NaiveDate, key: &Key, shift: bool) -> Option<NaiveDate> {
    let offset = i64::from(date.weekday().num_days_from_monday());
    let months = Months::new(if shift { 12 } else { 1 });
    let days = match key {
        Key::Left => -1,
        Key::Right => 1,
        Key::Up => -7,
        Key::Down => 7,
        Key::Home => -offset,
        Key::End => 6 - offset,
        Key::PageUp => return date.checked_sub_months(months).filter(|d| supported(*d)),
        Key::PageDown => return date.checked_add_months(months).filter(|d| supported(*d)),
        _ => return None,
    };
    date.checked_add_signed(Duration::days(days)).filter(|d| supported(*d))
}

fn focus(tx: &mut Tx, date: NaiveDate, ring: bool) {
    let key = format!("calendar-day-{date}");
    tx.scroll_into_view_in(SCROLL, &key);
    tx.focus(key, ring);
}

pub(crate) fn open(s: &mut State, tx: &mut Tx) {
    let date = s
        .root
        .as_deref()
        .and_then(|id| s.doc.journal_date(id))
        .and_then(|d| d.parse().ok())
        .filter(|d| supported(*d))
        .unwrap_or_else(|| Local::now().date_naive());
    s.drawer = false;
    s.overlay.close();
    s.slash = None;
    s.sidebar.calendar = Some(Calendar::month(&s.doc, s.root.as_deref(), date));
    focus(tx, date, false);
}

fn dismiss(s: &mut State, tx: &mut Tx) {
    s.sidebar.calendar = None;
    if s.narrow.get() || !s.prefs.sidebar {
        tx.focus("show-navigation", false);
    } else {
        tx.focus(TRIGGER, false);
    }
}

fn move_to(s: &mut State, date: NaiveDate, ring: bool, tx: &mut Tx) {
    let Some(calendar) = &mut s.sidebar.calendar else { return };
    if date.with_day(1) == calendar.cursor.with_day(1) {
        calendar.cursor = date;
    } else {
        *calendar = Calendar::month(&s.doc, s.root.as_deref(), date);
    }
    focus(tx, date, ring);
}

fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods.alt || event.mods.cmd {
        return false;
    }
    let Some(calendar) = &s.sidebar.calendar else { return false };
    let Some(next) = step(calendar.cursor, &event.key, event.mods.shift) else { return false };
    move_to(s, next, true, tx);
    true
}

fn button(base: El, p: Palette) -> El {
    base.focusable(true)
        .tab_always(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .radius(9.)
        .hover_fill(p.hover)
        .press_fill(p.selected)
        .focus_ring(1.5, -1.5, p.muted)
}

fn header(s: &State, cal: &Calendar, p: Palette, size: f32, title: String) -> El {
    let action = |id: &'static str, label: &'static str, glyph: &str| {
        button(el().key(id).size(size, size).center().label(label).help(label), p).child(icon(glyph, 16., p.muted))
    };
    let mut bar = row()
        .w_full()
        .h(size)
        .center_y()
        .child(text(title).role("heading").level(2).grow(1.).min_w(0.).pl(5.).truncate().font(font(16., 600.)).color(p.text));
    for (id, hint, glyph, delta) in [
        ("calendar-prev", s.tr("Previous month", "上个月"), "chevron-left", Key::PageUp),
        ("calendar-next", s.tr("Next month", "下个月"), "chevron-right", Key::PageDown),
    ] {
        let control = action(id, hint, glyph);
        bar = bar.child(match step(cal.cursor, &delta, false) {
            Some(next) => control.on_press(move |s: &mut State, tx: &mut Tx| move_to(s, next, false, tx)),
            None => control.disabled(true),
        });
    }
    bar.child(action("calendar-close", s.tr("Close calendar", "关闭日历"), "x").on_press(dismiss))
}

fn dot(color: Color) -> El {
    el().size(4., 4.).radius(2.).fill(color)
}

fn date_cell(s: &State, p: Palette, day: Day, today: NaiveDate, cursor: NaiveDate, width: f32, height: f32) -> El {
    let date = day.date;
    let cell = col().w(width).h(height).center();
    if !supported(date) {
        return cell;
    }
    let now = today == date;
    let color = if day.selected {
        p.paper
    } else if now {
        p.accent
    } else if date.month() == cursor.month() {
        p.text
    } else {
        p.faint
    };
    let fill = if day.selected {
        p.accent
    } else if now {
        p.tint
    } else {
        Color::TRANSPARENT
    };
    let title = if day.exists { s.tr("Open journal", "打开日记") } else { s.tr("Create journal", "新建日记") };
    let mut cell = button(cell, p)
        .key(format!("calendar-day-{date}"))
        .role("gridcell")
        .label(format!("{date} · {title}"))
        .focus_selected(day.selected)
        .tab_index(if cursor == date { 0 } else { -1 });
    if now {
        cell = cell.current(Current::Date);
    }
    let diameter = (height - 6.).min(width - 1.).clamp(0., 32.);
    cell.child(
        el().size(diameter, diameter)
            .radius(diameter / 2.)
            .center()
            .fill(fill)
            .child(text(date.day().to_string()).font(font(14., if day.exists || now { 600. } else { 420. })).color(color)),
    )
    .child(dot(if day.exists { p.muted } else { Color::TRANSPARENT }))
    .on_press(move |s: &mut State, tx: &mut Tx| {
        s.sidebar.calendar = None;
        s.open_journal(&date.to_string(), tx);
    })
}

fn footer(s: &State, p: Palette, size: f32) -> El {
    let today = s.tr("Today", "回到今天");
    row()
        .w_full()
        .h(size)
        .center_y()
        .pl(7.)
        .gap(7.)
        .child(dot(p.muted))
        .child(text(s.tr("Journal entry", "已有日记")).font(font(12.5, 450.)).color(p.muted))
        .child(spacer())
        .child(
            button(row().key("calendar-today").label(today).center().h(size).px(10.), p)
                .child(text(today).font(font(13.5, 550.)).color(p.accent))
                .on_press(|s: &mut State, tx: &mut Tx| move_to(s, Local::now().date_naive(), true, tx)),
        )
}

pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32, narrow: bool) -> Option<El> {
    let cal = s.sidebar.calendar.as_ref()?;
    if s.overlay.visible() || s.drawer {
        return None;
    }
    let today = Local::now().date_naive();
    let title = s.tr("Journal calendar", "日记日历");
    let weekdays = if s.prefs.zh { ["一", "二", "三", "四", "五", "六", "日"] } else { ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] };
    let panel_w = (width - 16.).max(0.).min(if narrow { 350. } else { 316. });
    let panel_h = (height - 16.).max(0.);
    let pad = if panel_w < 308. { 8. } else { 12. };
    let action = if narrow { 44. } else { 34. };
    let cell_w = ((panel_w - 2. * (pad + 1.)) / 7.).max(0.);
    let fixed = 2. * action + 26. + 18. + 1.;
    let cell_h = ((panel_h - fixed) / 6.).floor().clamp(34., if narrow { 44. } else { 38. });
    let month = heading(cal.cursor, s.prefs.zh, cell_w * 7. - action * 3. < 142.);
    let mut names = row().role("row").w_full().h(26.);
    for weekday in weekdays {
        names =
            names.child(el().role("columnheader").w(cell_w).h_full().center().child(text(weekday).font(font(12.5, 510.)).color(p.muted)));
    }
    let mut grid = col().w_full().role("grid").label(month.clone()).child(names);
    for week in cal.days.as_chunks::<7>().0 {
        let mut line = row().w_full().h(cell_h).role("row");
        for &day in week {
            line = line.child(date_cell(s, p, day, today, cal.cursor, cell_w, cell_h));
        }
        grid = grid.child(line);
    }
    let panel = col()
        .key("journal-calendar")
        .role("dialog")
        .label(title)
        .w(panel_w)
        .h(panel_h.min(fixed + 6. * cell_h))
        .px(pad)
        .py(8.)
        .radius(17.)
        .fill(p.paper)
        .border(1., p.line)
        .shadow(7., 26., Color::BLACK.alpha(if p.dark { 0.32 } else { 0.11 }))
        .modal_tx(true, dismiss)
        .on_escape(dismiss)
        .on_key_preview(key)
        .child(header(s, cal, p, action, month))
        .child(col().key(SCROLL).w_full().grow(1.).min_h(0.).scroll(ScrollSpec::default()).child(grid))
        .child(el().w_full().h(1.).fill(p.line))
        .child(footer(s, p, action));
    let backdrop = col().key("calendar-backdrop").pin(Some(0.), Some(0.), Some(0.), Some(0.));
    Some(if narrow || !s.prefs.sidebar {
        backdrop.center().fill(Color::BLACK.alpha(if p.dark { 0.38 } else { 0.15 })).child(panel)
    } else {
        backdrop.child(panel.anchored_fit(TRIGGER, Side::Bottom, Align::Start, 6.).anchored_margin(8.))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn month_grid_is_monday_first_and_marks_only_the_current_journal_selected() {
        let mut doc = Outline::in_memory();
        doc.open_day("2024-02-29").unwrap();
        doc.open_day("2024-02-01").unwrap();
        let id = doc.journal_day("2024-02-29").unwrap();
        let cal = Calendar::month(&doc, id.as_deref(), date("2024-02-29"));
        assert_eq!(cal.days[0].date, date("2024-01-29"));
        assert_eq!(cal.days[41].date, date("2024-03-10"));
        assert_eq!(cal.days.iter().filter(|d| d.exists).count(), 2);
        assert_eq!(cal.days.iter().filter(|d| d.selected).count(), 1);
        assert!(cal.days[31].selected);
        let other = Calendar::month(&doc, None, date("2024-03-15"));
        assert!(other.days.iter().all(|d| !d.selected));
        assert_eq!(doc.journal_day("2024-03-15").unwrap(), None);
    }

    #[test]
    fn keyboard_navigation_clamps_invalid_days_and_crosses_year_boundaries() {
        let leap = date("2024-02-29");
        assert_eq!(step(date("2024-01-31"), &Key::PageDown, false), Some(leap));
        assert_eq!(step(leap, &Key::PageUp, true), Some(date("2023-02-28")));
        assert_eq!(step(date("2024-12-31"), &Key::Right, false), Some(date("2025-01-01")));
        assert_eq!(step(leap, &Key::Home, false), Some(date("2024-02-26")));
        assert_eq!(step(leap, &Key::End, false), Some(date("2024-03-03")));
        assert_eq!(step(date("9999-12-31"), &Key::Right, false), None);
        assert_eq!(step(date("0001-01-01"), &Key::PageUp, false), None);
    }
}
