//! Journal month picker. Browsing dates never creates or restores a journal.

use chrono::{Datelike, Duration, Local, Months, NaiveDate};
use flowie_core::NodeId;
use rune::{Align, Color, Current, Cursor, El, Key, KeyEvent, KeyPlatform, Mods, ScrollSpec, Side, Tx, col, el, row, text};

use crate::{
    State,
    styles::{Palette, font, icon},
};

pub(crate) const TRIGGER: &str = "nav-calendar";
const SCROLL: &str = "calendar-scroll";

mod month;
pub(crate) use month::Calendar;
use month::Day;

fn active(s: &State) -> Option<NodeId> {
    s.editing.as_deref().or(s.root.as_deref()).and_then(|id| id.parse().ok())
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

fn resume(s: &mut State, tx: &mut Tx) {
    if s.find.is_some() {
        s.find_here(tx);
    } else if s.field_key.is_some() || s.math.is_some() {
        s.restore_focus(tx);
    } else if s.narrow.get() || !s.prefs.sidebar {
        tx.focus("show-navigation", false);
    } else {
        tx.focus(TRIGGER, false);
    }
}

fn unfinished(s: &State) -> bool {
    s.math.is_some()
        || s.fields.values().any(rune::TextEdit::is_composing)
        || s.find.as_ref().is_some_and(|f| f.input.is_composing())
        || s.editing.as_deref().is_some_and(|id| {
            s.field_key.as_ref().and_then(|key| s.fields.get(key)).is_some_and(|edit| s.raw(id, s.note_mode) != Some(edit.text.as_str()))
        })
}

pub(crate) fn open(s: &mut State, tx: &mut Tx) {
    if s.blocked || s.overlay.visible() || s.sync.visible() {
        return;
    }
    if unfinished(s) {
        s.hint(s.tr("Finish editing before opening the calendar.", "请先完成编辑，再打开日历。"));
        resume(s, tx);
        return;
    }
    let active = active(s);
    let date = month::active_date(&s.doc, active).unwrap_or_else(|| Local::now().date_naive());
    s.drawer = false;
    s.slash = None;
    let mut calendar = Calendar::month(&s.doc, active, date);
    calendar.opened_by_touch = tx.touch_tap();
    s.sidebar.calendar = Some(calendar);
    focus(tx, date, false);
}

fn dismiss(s: &mut State, tx: &mut Tx) {
    if s.sidebar.calendar.take().is_some() {
        resume(s, tx);
    }
}

fn pick(s: &mut State, date: NaiveDate, filter: bool, tx: &mut Tx) {
    // A pointer release after a long press must never open an empty journal.
    if !supported(date) || s.sidebar.calendar.take().is_none() {
        return;
    }
    if s.blocked || unfinished(s) {
        resume(s, tx);
        return;
    }
    if !filter {
        s.open_journal(&date.to_string(), tx);
        return;
    }
    if s.trash {
        s.go(None, tx);
    }
    // Use the live find session so Escape restores the prior filter, folded
    // results and document caret. The journal isn't opened even for a miss.
    s.find_here(tx);
    if let Some(find) = &mut s.find {
        find.input.set_selection(0, find.input.text.len());
        find.input.insert(&format!("date:{date}"));
        s.update_find(tx);
    }
}

fn move_to(s: &mut State, date: NaiveDate, ring: bool, tx: &mut Tx) {
    let Some(calendar) = &mut s.sidebar.calendar else { return };
    calendar.cursor = date;
    focus(tx, date, ring);
}

fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == Key::Enter
        && event.mods == Mods::ALT
        && let Some(date) = tx.focused().and_then(|key| key.strip_prefix("calendar-day-")).and_then(|iso| iso.parse().ok())
    {
        pick(s, date, true, tx);
        return true;
    }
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
        .radius(crate::styles::CONTROL_RADIUS)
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

fn touch(s: &State) -> bool {
    s.narrow.get() || s.sidebar.calendar.as_ref().is_some_and(|cal| cal.opened_by_touch)
}

fn filter_hint(s: &State) -> &'static str {
    if touch(s) {
        s.tr("Hold to filter", "长按日期筛选")
    } else if KeyPlatform::current().mac() {
        s.tr("Option-click to filter", "按住 Option 点击筛选")
    } else {
        s.tr("Alt-click to filter", "按住 Alt 点击筛选")
    }
}

fn date_cell(s: &State, p: Palette, day: Day, today: NaiveDate, cursor: NaiveDate, width: f32, height: f32) -> El {
    let date = day.date;
    let cell = col().w(width).h(height).center();
    if !supported(date) {
        return cell;
    }
    let now = today == date;
    let color = if now {
        p.paper
    } else if day.selected {
        p.accent
    } else if day.exists || date.month() == cursor.month() {
        p.text
    } else {
        p.faint
    };
    let fill = if now {
        p.accent
    } else if day.exists {
        p.tint
    } else {
        Color::TRANSPARENT
    };
    let title = if day.exists { s.tr("Open journal", "打开日记") } else { s.tr("Create journal", "新建日记") };
    let label = match (day.mentions, s.prefs.zh) {
        (0, _) => format!("{date} · {title}"),
        (n, true) => format!("{date} · {title} · {n} 次提及"),
        (1, _) => format!("{date} · {title} · 1 mention"),
        (n, _) => format!("{date} · {title} · {n} mentions"),
    };
    let mut cell = button(cell, p)
        .key(format!("calendar-day-{date}"))
        .role("gridcell")
        .label(label)
        .help(filter_hint(s))
        .focus_selected(day.selected)
        .tab_index(if cursor == date { 0 } else { -1 });
    if now {
        cell = cell.current(Current::Date);
    }
    let diameter = (height - 6.).min(width - 1.).clamp(0., 32.);
    let mut circle = el().size(diameter, diameter).radius(diameter / 2.).center().fill(fill);
    if day.selected {
        circle = circle.border(1.5, if now { p.text } else { p.accent });
    }
    let mark =
        if day.mentions > 0 { dot(p.accent).key(format!("calendar-mention-{date}")) } else { dot(Color::TRANSPARENT).key("no-mention") };
    cell.child(circle.child(text(date.day().to_string()).font(font(14., if day.exists || now { 600. } else { 420. })).color(color)))
        .child(mark)
        .on_long_press(move |s: &mut State, _, tx: &mut Tx| pick(s, date, true, tx))
        // Match pointer-down even when Alt is released before the mouse.
        .on_press_with(Mods::ALT, move |s: &mut State, tx: &mut Tx| pick(s, date, true, tx))
        .on_press(move |s: &mut State, tx: &mut Tx| pick(s, date, tx.mods().alt, tx))
}

fn footer(s: &State, p: Palette, size: f32) -> El {
    let today = s.tr("Today", "回到今天");
    row()
        .w_full()
        .h(size)
        .center_y()
        .pl(7.)
        .gap(7.)
        .child(dot(p.accent))
        .child(
            text(format!("{} · {}", s.tr("Mentions", "日期提及"), filter_hint(s)))
                .font(font(12.5, 450.))
                .color(p.muted)
                .min_w(0.)
                .grow(1.)
                .truncate(),
        )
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
    let touch = touch(s);
    let panel_w = (width - 16.).max(0.).min(if touch { 350. } else { 316. });
    let panel_h = (height - 16.).max(0.);
    let pad = if panel_w < 308. { 8. } else { 12. };
    let action = if touch { 44. } else { 34. };
    let cell_w = ((panel_w - 2. * (pad + 1.)) / 7.).max(0.);
    let fixed = 2. * action + 26. + 18. + 1.;
    let cell_h = ((panel_h - fixed) / 6.).floor().clamp(34., if touch { 44. } else { 38. });
    let month = heading(cal.cursor, s.prefs.zh, cell_w * 7. - action * 3. < 142.);
    let mut names = row().role("row").w_full().h(26.);
    for weekday in weekdays {
        names =
            names.child(el().role("columnheader").w(cell_w).h_full().center().child(text(weekday).font(font(12.5, 510.)).color(p.muted)));
    }
    let mut grid = col().w_full().role("grid").label(month.clone()).child(names);
    let days = cal.days(&s.doc, active(s));
    for week in days.as_chunks::<7>().0 {
        let mut line = row().w_full().h(cell_h).role("row");
        for &day in week {
            line = line.child(date_cell(s, p, day, today, cal.cursor, cell_w, cell_h));
        }
        grid = grid.child(line);
    }
    let panel = p
        .floating(col(), false)
        .key("journal-calendar")
        .role("dialog")
        .label(title)
        .w(panel_w)
        .h(panel_h.min(fixed + 6. * cell_h))
        .px(pad)
        .py(8.)
        .modal_tx(true, dismiss)
        .on_escape(dismiss)
        .on_key_preview(key)
        .child(header(s, cal, p, action, month))
        .child(col().key(SCROLL).w_full().grow(1.).min_h(0.).scroll(ScrollSpec::default()).child(grid))
        .child(el().w_full().h(1.).fill(p.line))
        .child(footer(s, p, action));
    let backdrop = col().key("calendar-backdrop").pin(Some(0.), Some(0.), Some(0.), Some(0.));
    Some(if narrow || !s.prefs.sidebar {
        backdrop.center().fill(p.scrim()).child(panel)
    } else {
        backdrop.child(panel.anchored_fit(TRIGGER, Side::Bottom, Align::Start, 6.).anchored_in("calendar-backdrop").anchored_margin(8.))
    })
}

#[cfg(test)]
mod tests;
