use super::*;
use crate::tests::{Window, click, command, commit, empty, frame, key, stroke, window};
use flowie_doc::api::Outline;
use rune::{Ime, PhysicalInput, TouchPhase};

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

#[test]
fn month_grid_is_monday_first_and_marks_only_the_current_journal_selected() {
    let mut doc = Outline::in_memory();
    doc.open_day("2024-02-29").unwrap();
    doc.open_day("2024-02-01").unwrap();
    let id = doc.journal_day("2024-02-29").unwrap().map(|id| id.parse().unwrap());
    let cal = Calendar::month(&doc, id, date("2024-02-29"));
    let days = cal.days(&doc, id);
    assert_eq!(days[0].date, date("2024-01-29"));
    assert_eq!(days[41].date, date("2024-03-10"));
    assert_eq!(days.iter().filter(|d| d.exists).count(), 2);
    assert_eq!(days.iter().filter(|d| d.selected).count(), 1);
    assert!(days[31].selected);
    let other = Calendar::month(&doc, None, date("2024-03-15"));
    assert!(other.days(&doc, None).iter().all(|d| !d.selected));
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

fn day(cal: &Calendar, doc: &Outline, iso: &str) -> Day {
    *cal.days(doc, None).iter().find(|d| d.date == date(iso)).unwrap()
}

#[test]
fn marks_follow_reachable_body_and_note_occurrences_without_double_counting_mirrors() {
    let mut doc = Outline::in_memory();
    let row = doc.create(None, 0, "2024-02-29 and 2024-02-29").unwrap().focus.unwrap().id;
    doc.set_note(&row, "Review 2024-03-04").unwrap();
    doc.mirror_to(std::slice::from_ref(&row), None).unwrap();
    let trashed = doc.create(None, 0, "2024-02-29").unwrap().focus.unwrap().id;
    doc.delete(&trashed).unwrap();
    let rev = doc.ws.tree.revision();
    let mut cal = Calendar::month(&doc, None, date("2024-02-29"));
    let leap = day(&cal, &doc, "2024-02-29");
    assert_eq!(leap.mentions, 2);
    assert!(!leap.exists);
    cal.cursor = date("2024-03-29");
    assert_eq!(day(&cal, &doc, "2024-03-04").mentions, 1);
    assert_eq!(doc.ws.tree.revision(), rev);
    assert!(doc.journal_day("2024-02-29").unwrap().is_none());

    // A changed notebook while the picker is open refreshes its marks.
    doc.set_note(&row, "Review 2024-03-10").unwrap();
    assert_eq!(day(&cal, &doc, "2024-03-04").mentions, 0);
    assert_eq!(day(&cal, &doc, "2024-03-10").mentions, 1);
    let mut other = Outline::in_memory();
    other.open_day("2024-03-08").unwrap();
    let id = other.journal_day("2024-03-08").unwrap().unwrap();
    other.set_text(&id, "Renamed").unwrap();
    let renamed = day(&cal, &other, "2024-03-08");
    assert!(renamed.exists);
    assert_eq!(renamed.mentions, 0);
    assert_eq!(day(&cal, &other, "2024-03-10").mentions, 0);
}

#[test]
fn nearest_journal_is_selected_even_after_moving_and_renaming_it() {
    let mut doc = Outline::in_memory();
    doc.open_day("2024-02-01").unwrap();
    let row = doc.open_day("2024-02-29").unwrap().focus.unwrap().id;
    let active = Some(row.parse().unwrap());
    let outer = flowie_core::journal::day_id("2024-02-01");
    let inner = flowie_core::journal::day_id("2024-02-29");
    doc.ws.tree.move_to(inner, outer, 0);
    assert_eq!(month::active_date(&doc, active), Some(date("2024-02-29")));
    doc.set_text(&inner.to_string(), "Trip").unwrap();
    let cal = Calendar::month(&doc, active, date("2024-02-29"));
    let days = cal.days(&doc, active);
    assert_eq!(days.iter().filter(|d| d.selected).count(), 1);
    assert!(days[31].selected);
}

fn fixture(width: f32) -> (Window, String) {
    let mut s = empty();
    let row = s.doc.open_day("2024-02-01").unwrap().focus.unwrap().id;
    let root = s.doc.journal_day("2024-02-01").unwrap().unwrap();
    s.doc.set_text(&row, "手记").unwrap();
    s.doc.set_note(&row, "甲🌲乙 2024-02-12").unwrap();
    s.doc.create(Some(&root), 1, "其他").unwrap();
    s.doc.create(None, 0, "另一个页面的 2024-02-12").unwrap();
    s.refresh(true);
    s.go(Some(root), &mut Tx::default());
    (window(s, (width, 710.)), row)
}

fn alt_click(rt: &mut Window, key: &str) {
    rt.physical_input(PhysicalInput::Modifiers(Mods { alt: true, ..Mods::default() }));
    click(rt, key);
    rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
}

#[test]
fn alt_click_filters_only_the_current_page_and_escape_restores_note_selection_and_undo() {
    let (mut rt, row) = fixture(1080.);
    rt.update(|s, tx| s.focus(&row, true, Some((3, 3)), tx));
    frame(&mut rt);
    commit(&mut rt, "写");
    rt.update(|s, tx| s.focus(&row, true, Some((3, 4)), tx));
    frame(&mut rt);
    let history = rt.state.back.clone();
    let root = rt.state.root.clone();
    let rev = rt.state.doc.ws.tree.revision();
    click(&mut rt, TRIGGER);
    assert!(rt.find("calendar-mention-2024-02-12").is_some());
    assert!(rt.find("calendar-mention-2024-02-13").is_none());
    alt_click(&mut rt, "calendar-day-2024-02-12");
    assert!(rt.state.sidebar.calendar.is_none());
    assert_eq!(rt.state.filter, "date:2024-02-12");
    assert!(rt.state.find.as_ref().unwrap().input.focused);
    assert_eq!(rt.state.root, root);
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].id, row);
    assert_eq!(rt.state.doc.ws.tree.revision(), rev);
    assert!(rt.state.doc.journal_day("2024-02-12").unwrap().is_none());
    key(&mut rt, Key::Escape);
    assert!(rt.state.find.is_none());
    assert!(rt.state.filter.is_empty());
    assert_eq!(rt.state.back, history);
    assert!(rt.state.note_mode);
    let at = rt.state.current_focus().unwrap();
    assert_eq!((at.id.as_str(), at.start, at.end), (row.as_str(), 3, 4));
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&row, true), Some("甲🌲乙 2024-02-12"));
    assert!(rt.state.note_mode);
    assert_eq!(rt.state.current_focus().unwrap().start, 3);
}

#[test]
fn touch_hold_filters_an_unmarked_day_without_creating_a_page_on_release() {
    let (mut rt, _) = fixture(340.);
    let rev = rt.state.doc.ws.tree.revision();
    click(&mut rt, "show-navigation");
    click(&mut rt, TRIGGER);
    let (x, y) = rt.find("calendar-day-2024-02-15").unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 0.1);
    rt.frame(0.6);
    rt.touch(1, TouchPhase::Ended, x, y, 0.75);
    frame(&mut rt);
    assert_eq!(rt.state.filter, "date:2024-02-15");
    assert!(rt.state.rows.is_empty());
    assert_eq!(rt.state.doc.ws.tree.revision(), rev);
    assert!(rt.state.doc.journal_day("2024-02-15").unwrap().is_none());
    assert!(rt.state.find.as_ref().unwrap().input.focused);
}

#[test]
fn wide_touchscreen_keeps_large_targets_and_shows_the_hold_hint() {
    let (mut rt, _) = fixture(1080.);
    let (x, y) = rt.find(TRIGGER).unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 0.1);
    rt.frame(0.016);
    rt.touch(1, TouchPhase::Ended, x, y, 0.15);
    frame(&mut rt);
    assert_eq!(filter_hint(&rt.state), "长按日期筛选");
    let nodes = rt.elements();
    let day = nodes.iter().find(|n| n.key.as_deref() == Some("calendar-day-2024-02-12")).unwrap();
    assert!(day.rect[2] >= 44. && day.rect[3] >= 44.);
}

#[test]
fn releasing_alt_early_or_filtering_by_keyboard_never_revives_a_trashed_journal() {
    let (mut rt, _) = fixture(1000.);
    rt.update(|s, tx| {
        s.doc.open_day("2024-02-02").unwrap();
        let trashed = s.doc.journal_day("2024-02-02").unwrap().unwrap();
        s.doc.delete(&trashed).unwrap();
        s.refresh(true);
        s.apply_filter("手记".into(), tx);
    });
    frame(&mut rt);
    let rev = rt.state.doc.ws.tree.revision();
    for pointer in [true, false] {
        click(&mut rt, TRIGGER);
        if pointer {
            let (x, y) = rt.find("calendar-day-2024-02-02").unwrap();
            rt.physical_input(PhysicalInput::Modifiers(Mods::ALT));
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            frame(&mut rt);
            rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
            rt.pointer_up(x, y);
            frame(&mut rt);
        } else {
            key(&mut rt, Key::Right);
            stroke(&mut rt, Key::Enter, Mods::ALT);
        }
        assert_eq!(rt.state.filter, "date:2024-02-02");
        assert!(rt.state.doc.journal_day("2024-02-02").unwrap().is_none());
        assert_eq!(rt.state.doc.ws.tree.revision(), rev);
        key(&mut rt, Key::Escape);
        assert_eq!(rt.state.filter, "手记");
    }
}

#[test]
fn ordinary_click_still_opens_the_journal_and_today_uses_the_local_calendar() {
    let (mut rt, _) = fixture(960.);
    click(&mut rt, TRIGGER);
    let before = Local::now().date_naive();
    click(&mut rt, "calendar-today");
    let cursor = rt.state.sidebar.calendar.as_ref().unwrap().cursor;
    assert!(cursor == before || cursor == Local::now().date_naive());
    assert!(rt.state.sidebar.calendar.as_ref().unwrap().days(&rt.state.doc, None).iter().any(|d| d.date == cursor));
    key(&mut rt, Key::Escape);
    click(&mut rt, TRIGGER);
    click(&mut rt, "calendar-day-2024-02-12");
    let journal = rt.state.doc.journal_day("2024-02-12").unwrap().unwrap();
    assert_eq!(rt.state.root.as_ref(), Some(&journal));
    assert!(rt.state.sidebar.calendar.is_none());
    assert!(rt.state.find.is_none());
    assert!(rt.state.filter.is_empty());
}

#[test]
fn composing_search_and_unwritten_edits_survive_calendar_requests() {
    let (mut rt, row) = fixture(960.);
    rt.update(|s, tx| s.focus(&row, false, None, tx));
    frame(&mut rt);
    let field = rt.state.field_key.clone().unwrap();
    rt.state.fields.get_mut(&field).unwrap().insert("待写入");
    rt.update(open);
    assert!(rt.state.sidebar.calendar.is_none());
    assert_eq!(rt.state.fields[&field].text, "手记待写入");
    let (mut rt, _) = fixture(960.);
    rt.update(State::find_here);
    frame(&mut rt);
    rt.ime(Ime::Preedit("ri".into(), None, vec![]));
    frame(&mut rt);
    rt.update(open);
    assert!(rt.state.sidebar.calendar.is_none());
    assert!(rt.state.find.as_ref().unwrap().input.is_composing());
}
