//! The facade's behavior, as iOS and the browser rely on it.

use flowie_core::{journal, BlockKind, NodeId, ROOT};

use super::*;

/// Add a bullet; its id.
fn add(outline: &mut Outline, parent: Option<&String>, index: u32, text: &str) -> String {
    outline.create(parent.map(String::as_str), index, text).unwrap().focus.unwrap().id
}

fn texts(outline: &mut Outline) -> Vec<(String, u16)> {
    outline.page(None).unwrap().into_iter().map(|r| (r.text, r.depth)).collect()
}

#[test]
fn edits_show_on_the_page_and_undo() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "first");
    let b = add(&mut outline, Some(&a), 0, "child");
    outline.set_completed(&b, true).unwrap();
    let page = outline.page(None).unwrap();
    assert_eq!(page.iter().map(|r| (r.text.as_str(), r.depth, r.completed)).collect::<Vec<_>>(), [("first", 0, false), ("child", 1, true)]);
    assert!(page[0].has_children);
    assert_eq!(outline.page(Some(a.as_str())).unwrap().len(), 1);
    outline.delete(&b).unwrap();
    assert_eq!(outline.page(None).unwrap().len(), 1);
    assert!(outline.undo().structure_changed);
    assert_eq!(outline.page(None).unwrap().len(), 2);
    assert!(matches!(outline.set_text("nope", "x"), Err(Error::NoSuchBullet { .. })));

    let c = add(&mut outline, None, 1, "second");
    assert!(outline.indent(&c).unwrap().structure_changed);
    assert_eq!(
        outline.page(None).unwrap().iter().map(|r| (r.text.as_str(), r.depth)).collect::<Vec<_>>(),
        [("first", 0), ("child", 1), ("second", 1)]
    );
    assert!(outline.outdent(&c, Some(a.as_str())).unwrap().is_empty(), "not out of the page shown");
    assert!(outline.outdent(&c, None).unwrap().structure_changed);
    assert_eq!(outline.page(None).unwrap()[2].depth, 0);
    assert!(outline.outdent(&c, None).unwrap().is_empty());
    assert!(outline.undo().structure_changed);
    assert_eq!(outline.page(None).unwrap()[2].depth, 1);
}

#[test]
fn backlinks_list_the_bullets_linking_to_a_page_then_its_mirrors() {
    let mut outline = Outline::in_memory();
    let page = add(&mut outline, None, 0, "Page");
    let project = add(&mut outline, None, 1, "Project");
    let later = add(&mut outline, Some(&project), 0, &format!("see [it](flowie:{page}) **now**"));
    let first = add(&mut outline, None, 0, &format!("[Page](flowie:{page})"));
    assert!(outline.backlinks(&project).unwrap().is_empty());
    let mirror = {
        let (p, src) = (parse(&project).unwrap(), parse(&page).unwrap());
        outline.ws.tree.create_mirror(src, p, 1).unwrap().to_string()
    };
    let links = outline.backlinks(&page).unwrap();
    // In outline order, links before mirrors; the text as stored, to render.
    assert_eq!(
        links.iter().map(|b| (b.id.as_str(), b.mirror)).collect::<Vec<_>>(),
        [(first.as_str(), false), (later.as_str(), false), (mirror.as_str(), true)]
    );
    assert_eq!(links[1].text, format!("see [it](flowie:{page}) **now**"));
    assert_eq!(links[1].path, [Crumb { id: project.clone(), text: "Project".into() }]);
    assert!(links[0].path.is_empty());
    // A link opens its own bullet; a mirror, the page it is on.
    assert_eq!(links[1].target.as_deref(), Some(later.as_str()));
    assert_eq!(links[2].target.as_deref(), Some(project.as_str()));
    assert_eq!(links[2].text, "Page");
    // From the mirror's page, the same list; gone with the link.
    assert_eq!(outline.backlinks(&mirror).unwrap().len(), 3);
    outline.delete(&first).unwrap();
    assert_eq!(outline.backlinks(&page).unwrap().len(), 2);
    assert!(outline.backlinks("nope").is_err());
}

#[test]
fn format_commands_write_the_desktops_markup_in_utf16() {
    let f = |text: &str, start, end, format| {
        let out = toggle_format(text, start, end, format);
        (out.text, out.start, out.end)
    };
    // "加粗" is two UTF-16 units, as is the emoji before it.
    assert_eq!(f("😀加粗 x", 2, 4, TextFormat::Bold), ("😀**加粗** x".into(), 4, 6));
    assert_eq!(f("😀**加粗** x", 4, 6, TextFormat::Bold), ("😀加粗 x".into(), 2, 4));
    assert_eq!(f("a b", 2, 3, TextFormat::Italic).0, "a *b*");
    assert_eq!(f("a b", 2, 3, TextFormat::Strikethrough).0, "a ~~b~~");
    assert_eq!(f("a b", 2, 3, TextFormat::Code).0, "a `b`");
    assert_eq!(f("ab", 1, 1, TextFormat::Highlight), ("a====b".into(), 3, 3));
    assert_eq!(f("a x", 2, 3, TextFormat::Math), ("a $x$".into(), 3, 4));
    assert_eq!(f("a $x$", 3, 4, TextFormat::Math), ("a x".into(), 2, 3));
    assert_eq!(f("a x", 2, 3, TextFormat::DisplayMath), ("a $$x$$".into(), 4, 5));
    assert_eq!(f("a $$x$$", 4, 5, TextFormat::DisplayMath), ("a x".into(), 2, 3));
    assert_eq!(f("a b", 2, 3, TextFormat::Link), ("a [b](https://)".into(), 6, 14));
    assert_eq!(f("", 0, 0, TextFormat::Link), ("[link](https://)".into(), 7, 15));
}

#[test]
fn the_edited_row_shows_the_syntax_at_the_caret() {
    // "😀" is two UTF-16 units; the bold is at 3..9, the formula at 10..15, the link at 16..26.
    let text = "😀 **粗体** $x^2$ [a](u.org)";
    let at = |caret| {
        let e = edited_markup(text, caret);
        let list = |spans: &[TextSpan]| spans.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>();
        (list(&e.hidden), list(&e.shown), e.formulas[0].is_open)
    };
    let link = [(16, 17), (18, 26)];
    let rest = |more: &[(u32, u32)]| [more, &link[..]].concat();
    assert_eq!(at(None), (rest(&[(3, 5), (7, 9)]), vec![], false));
    assert_eq!(at(Some(0)), at(None));
    for inside in [3, 4, 6, 9] {
        assert_eq!(at(Some(inside)), (rest(&[]), vec![(3, 5), (7, 9)], false), "{inside}");
    }
    assert_eq!(at(Some(12)), (rest(&[(3, 5), (7, 9)]), vec![(10, 11), (14, 15)], true));
    assert_eq!(at(Some(17)).0, rest(&[(3, 5), (7, 9)]), "an address stays out of sight");
    let e = edited_markup("a $$ x $$", Some(9));
    assert_eq!((e.formulas[0].source, e.formulas[0].display), (TextSpan { start: 4, end: 7 }, true));
    assert!(edited_markup("$$ $$", Some(2)).formulas.is_empty(), "nothing to show yet");

    // In sight, Backspace takes the character before the caret; a color goes whole.
    let delete = |text: &str, start, end, caret| replace_text(text, start, end, "", false, Some(caret)).text;
    assert_eq!(delete("**粗**", 4, 5, 5), "**粗*");
    assert_eq!(delete("{red}粗{/}", 8, 9, 9), "粗");
    assert_eq!(copy_text("a $x+y$", 3, 5, false, Some(5)), "x+");
}

#[test]
fn keys_and_taps_in_the_edited_text() {
    let key = |text: &str, at, key| formula_key(text, at, at, key, false).map(|t| (t.text, t.start, t.end));
    assert_eq!(key("粗 $x+y$", 4, FormulaKey::Enter), Some(("粗 $x\n+y$".into(), 5, 5)));
    assert_eq!(key("粗 $", 3, FormulaKey::Dollar), Some(("粗 $$$$".into(), 4, 4)));
    assert_eq!(key("粗 $x$", 4, FormulaKey::Tab), Some(("粗 $x$".into(), 5, 5)));
    assert_eq!(key("粗", 1, FormulaKey::Enter), None);

    let text = "粗 [a](https://www.u.org/) #b @c 2026-12-30";
    let item = |at| inline_item_at(text, at).unwrap();
    let link = InlineItemKind::WebLink { url: "https://www.u.org/".into(), brief: "u.org".into(), bare: false };
    assert_eq!(item(3), InlineItem { span: TextSpan { start: 2, end: 25 }, kind: link });
    assert_eq!(item(26).kind, InlineItemKind::Tag { tag: "#b".into() });
    assert_eq!(item(29).kind, InlineItemKind::Mention { tag: "@c".into() });
    assert_eq!(item(33).kind, InlineItemKind::Date { day: "2026-12-30".into() });
    assert_eq!(inline_item_at(text, 0), None);
    assert_eq!(set_link_address("粗 [a](u.org) b", 3, "v.org").unwrap().text, "粗 [a](https://v.org) b");
    assert_eq!(set_link_address("粗 [a](u.org) b", 3, "no address"), None);
    assert_eq!(set_link_address("[a](u.org '说明')", 1, "v.org").unwrap().text, "[a](https://v.org '说明')");
    let kept = remove_link("粗 [a](u.org) b", 3).unwrap();
    assert_eq!((kept.text.as_str(), kept.start), ("粗 a b", 3));
    assert_eq!((renamed_tag("#b", "x").as_deref(), renamed_tag("@c", "@d").as_deref()), (Some("#x"), Some("@d")));
    assert_eq!(renamed_tag("#b", "x y"), None);

    let mut outline = Outline::in_memory();
    let (a, b) = (add(&mut outline, None, 0, "Old **name**"), add(&mut outline, None, 1, "New"));
    let moved = |label: &str| outline.retarget_link(&format!("[{label}](flowie:{a})"), 1, &b).map(|t| t.text);
    assert_eq!(moved("Old name"), Some(format!("[New](flowie:{b})")));
    assert_eq!(moved("mine"), Some(format!("[mine](flowie:{b})")));
    assert_eq!(outline.retarget_link("[a](u.org)", 1, &b), None);

    let mut outline = Outline::in_memory();
    add(&mut outline, None, 0, "one #b");
    add(&mut outline, None, 1, "two #b/c #b");
    assert_eq!(outline.tag_uses("#b"), 3);
    outline.rename_tag("#b", "#x");
    assert_eq!(texts(&mut outline).into_iter().map(|t| t.0).collect::<Vec<_>>(), ["one #x", "two #x/c #x"]);
    outline.undo();
    assert_eq!(outline.tag_uses("#b"), 3);
}

#[test]
fn return_and_backspace_split_and_merge_rows() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "hello world");
    let b = add(&mut outline, None, 1, "b");
    add(&mut outline, Some(&b), 0, "child");

    let out = outline.enter(&a, 5, 5, None).unwrap();
    assert!(out.structure_changed);
    let focus = out.focus.unwrap();
    assert_eq!((focus.start, focus.end), (0, 0));
    let rows = outline.page(None).unwrap();
    assert_eq!((rows[1].id.as_str(), rows[1].text.as_str()), (focus.id.as_str(), " world"));
    // Backspace at the start of the new row joins it back, the caret where they meet.
    let back = outline.backspace_at_start(&focus.id, None).unwrap().focus.unwrap();
    assert_eq!((back.id.as_str(), back.start, back.end), (a.as_str(), 5, 5));
    assert_eq!(texts(&mut outline)[0].0, "hello world");
    // A row with children joins a leaf above, children and all.
    outline.backspace_at_start(&b, None).unwrap().focus.unwrap();
    assert_eq!(texts(&mut outline), [("hello worldb".to_string(), 0), ("child".to_string(), 1)]);
    assert_eq!(outline.backspace_at_start(&a, None).unwrap(), EditOutcome::default(), "the first row");
    // Each key is one undo step.
    assert!(outline.undo().structure_changed);
    assert!(outline.undo().structure_changed);
    assert_eq!(texts(&mut outline)[..2], [("hello".to_string(), 0), (" world".to_string(), 0)]);
    // Undo puts the caret back where it was before Return.
    let undone = outline.undo();
    assert_eq!(undone.focus, Some(FocusView { id: a.clone(), start: 5, end: 5 }));
    assert_eq!(texts(&mut outline)[0].0, "hello world");
}

#[test]
fn editing_with_hidden_markers_keeps_formatting_whole() {
    // "中**粗体**x": the markers are at 1..3 and 5..7.
    let text = "中**粗体**x";
    let replace = |start, end, new: &str| {
        let out = replace_text(text, start, end, new, false, None);
        (out.text, out.start, out.end)
    };
    assert_eq!(replace(4, 5, ""), ("中**粗**x".into(), 6, 6));
    assert_eq!(replace(3, 5, ""), ("中x".into(), 1, 1), "nothing left to format");
    assert_eq!(replace(4, 8, "y"), ("中**粗**y".into(), 6, 7), "cut in half: closed");
    assert_eq!(copy_text(text, 4, 8, false, None), "**体**x");
    assert_eq!(replace_text(text, 1, 3, "", true, None).text, "中粗体**x", "a code block shows its text as stored");

    let mut outline = Outline::in_memory();
    let id = add(&mut outline, None, 0, text);
    let focus = outline.enter(&id, 4, 4, None).unwrap().focus.unwrap();
    let rows = outline.page(None).unwrap();
    assert_eq!((rows[0].text.as_str(), rows[1].text.as_str()), ("中**粗**", "**体**x"));
    assert_eq!((focus.id.as_str(), focus.start), (rows[1].id.as_str(), 2));
    outline.undo();
    assert_eq!(texts(&mut outline), [(text.to_string(), 0)], "one undo step");
}

#[test]
fn rows_move_up_and_down_within_the_page() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "a");
    let b = add(&mut outline, None, 1, "b");
    add(&mut outline, Some(&a), 0, "a1");
    let out = outline.move_up(&b, None).unwrap();
    assert!(out.structure_changed);
    assert_eq!(texts(&mut outline), [("b".into(), 0), ("a".into(), 0), ("a1".into(), 1)]);
    assert!(outline.move_up(&b, None).unwrap().is_empty(), "already first");
    assert!(outline.move_down(&b, None).unwrap().structure_changed);
    assert_eq!(texts(&mut outline), [("a".into(), 0), ("a1".into(), 1), ("b".into(), 0)]);
    // The first child goes into the bullet before its parent, except out of the page.
    let b1 = add(&mut outline, Some(&b), 0, "b1");
    assert!(outline.move_up(&b1, Some(b.as_str())).unwrap().is_empty(), "not out of the page shown");
    outline.move_up(&b1, None).unwrap();
    assert_eq!(texts(&mut outline), [("a".into(), 0), ("a1".into(), 1), ("b1".into(), 1), ("b".into(), 0)]);
    assert!(outline.move_down(&b1, None).unwrap().structure_changed);
    assert_eq!(texts(&mut outline)[2..], [("b".into(), 0), ("b1".into(), 1)]);
    // Each move is an undo step.
    outline.undo();
    assert_eq!(texts(&mut outline)[2], ("b1".into(), 1));
    assert!(matches!(outline.move_up("nope", None), Err(Error::NoSuchBullet { .. })));
}

#[test]
fn offsets_cross_in_utf16() {
    let mut outline = Outline::in_memory();
    // 日记: 3 bytes and 1 unit each; 😀: 4 bytes, 2 units.
    let a = add(&mut outline, None, 0, "日记😀x");
    let out = outline.create(None, 1, "日😀").unwrap();
    assert_eq!(out.focus.map(|f| (f.start, f.end)), Some((3, 3)), "the end of the text, in UTF-16");
    // Return after 记 (unit 2), and with 记😀 (units 1..4) selected.
    let focus = outline.enter(&a, 2, 2, None).unwrap().focus.unwrap();
    assert_eq!(texts(&mut outline)[..2], [("日记".to_string(), 0), ("😀x".to_string(), 0)]);
    let back = outline.backspace_at_start(&focus.id, None).unwrap().focus.unwrap();
    assert_eq!((back.start, back.end), (2, 2), "after 日记, in UTF-16");
    outline.enter(&a, 1, 4, None).unwrap();
    assert_eq!(texts(&mut outline)[..2], [("日".to_string(), 0), ("x".to_string(), 0)]);
    // A caret between the halves of 😀 moves past it.
    let b = add(&mut outline, None, 0, "😀😀");
    outline.enter(&b, 1, 1, None).unwrap();
    assert_eq!(texts(&mut outline)[..2], [("😀".to_string(), 0), ("😀".to_string(), 0)]);
}

#[test]
fn typing_changes_only_its_row() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "a");
    let b = add(&mut outline, Some(&a), 0, "b");
    let out = outline.set_text(&b, "b, typed 中文 ✓").unwrap();
    assert_eq!(out, EditOutcome { changed_ids: vec![b.clone()], structure_changed: false, focus: None });
    // The changed row reads the same as on the page.
    let page = outline.page(None).unwrap();
    assert_eq!(outline.rows(&out.changed_ids, None).unwrap(), [page[1].clone()]);
    assert_eq!(outline.rows(&[b.clone(), a.clone()], Some(a.as_str())).unwrap()[..], [RowView { depth: 0, ..page[1].clone() }]);
    assert!(outline.rows(&["nope".into()], None).unwrap().is_empty());
    let out = outline.set_completed(&b, true).unwrap();
    assert_eq!((out.changed_ids.as_slice(), out.structure_changed), (std::slice::from_ref(&b), false));
    let out = outline.set_note(&a, "note").unwrap();
    assert_eq!((out.changed_ids.as_slice(), out.structure_changed), (std::slice::from_ref(&a), false));
    // Undoing typing changes the row back.
    let out = outline.undo();
    assert_eq!((out.changed_ids, out.structure_changed), (vec![a.clone()], false));
    // A row hidden under a collapsed bullet isn't on the page.
    let id = a.parse().unwrap();
    outline.ws.tree.set_collapsed(id, true);
    assert!(outline.rows(std::slice::from_ref(&b), None).unwrap().is_empty());
    // Deleting is structural.
    let out = outline.delete(&b).unwrap();
    assert!(out.structure_changed);
    assert!(outline.redo().is_empty(), "nothing to redo after an edit");
}

#[test]
fn journal_days_are_found_and_opened_like_on_the_desktop() {
    let mut outline = Outline::in_memory();
    assert_eq!(outline.journal_day("2026-11-27").unwrap(), None, "nothing is made by looking");
    assert!(outline.page(None).unwrap().is_empty());
    let out = outline.open_day("2026-11-27").unwrap();
    assert!(out.structure_changed);
    let day = outline.journal_day("2026-11-27").unwrap().unwrap();
    assert_eq!(day, journal::day_id("2026-11-27").to_string(), "the same id on every device");
    let rows = outline.page(Some(day.as_str())).unwrap();
    assert_eq!(rows.len(), 1, "a blank first line");
    assert_eq!(out.focus, Some(FocusView { id: rows[0].id.clone(), start: 0, end: 0 }));
    assert_eq!(rows[0].id, journal::day_blank_id("2026-11-27").to_string());
    // Opening it again makes nothing, and the caret goes to the end of its first row.
    outline.set_text(&rows[0].id, "日记").unwrap();
    let again = outline.open_day("2026-11-27").unwrap();
    assert!(!again.structure_changed && again.changed_ids.is_empty());
    assert_eq!(again.focus.map(|f| f.start), Some(2));
    assert_eq!(outline.page(None).unwrap().iter().filter(|r| r.text == "2026-11-27").count(), 1, "one page for the day");
    // Days sort newest first under the journal.
    outline.open_day("2026-11-28").unwrap();
    let journal = journal::journal_root_id().to_string();
    let days: Vec<String> = outline.page(Some(journal.as_str())).unwrap().into_iter().filter(|r| r.depth == 0).map(|r| r.text).collect();
    assert_eq!(days, ["2026-11-28", "2026-11-27"]);
    assert_eq!(outline.journal_date(&day).as_deref(), Some("2026-11-27"), "a day opens as its day");
    assert_eq!(outline.journal_date(&rows[0].id), None);
    assert_eq!(outline.journal_date(&journal::journal_root_id().to_string()), None);
    assert!(matches!(outline.open_day("2026-11-27; drop"), Err(Error::NotADate { .. })));
    assert!(matches!(outline.journal_day("tomorrow"), Err(Error::NotADate { .. })));
}

#[test]
fn journal_capture_and_append_use_the_desktops_day() {
    let mut outline = Outline::in_memory();
    let date = "2026-11-27";
    let page = Some(journal::day_id(date).to_string());
    assert!(matches!(outline.journal_append("yesterday", "oops"), Err(Error::NotADate { .. })));
    assert!(matches!(outline.journal_capture("2026-13-01"), Err(Error::NotADate { .. })));

    // Capturing opens the day with the desktop's blank first line, again and again.
    let out = outline.journal_capture(date).unwrap();
    let blank = journal::day_blank_id(date).to_string();
    assert_eq!(out.focus, Some(FocusView { id: blank.clone(), start: 0, end: 0 }));
    assert!(out.structure_changed);
    assert_eq!(outline.journal_capture(date).unwrap().focus.map(|f| f.id), Some(blank.clone()));
    assert_eq!(outline.page(page.as_deref()).unwrap().len(), 1);

    // Appending replaces that blank line; the focus is in UTF-16.
    let raw = " **日😀** \nsecond";
    let out = outline.journal_append(date, raw).unwrap();
    let rows = outline.page(page.as_deref()).unwrap();
    assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["**日😀**", "second"]);
    assert_eq!(out.focus, Some(FocusView { id: rows[1].id.clone(), start: 6, end: 6 }));
    assert_eq!(outline.journal_day(date).unwrap(), page);
    let blank_out = outline.journal_append(date, " \n ").unwrap();
    assert!(blank_out.focus.is_none() && blank_out.changed_ids.is_empty());

    outline.undo();
    let rows = outline.page(page.as_deref()).unwrap();
    assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), [""], "one step");
    assert_eq!(rows[0].id, blank);
}

#[test]
fn folding_hides_children_and_undoes() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "a");
    let b = add(&mut outline, Some(&a), 0, "b");
    assert!(outline.set_collapsed(&b, true).unwrap().is_empty(), "nothing to fold");
    let out = outline.set_collapsed(&a, true).unwrap();
    assert!(out.structure_changed);
    let page = outline.page(None).unwrap();
    assert_eq!(page.len(), 1);
    assert!(page[0].collapsed && page[0].has_children);
    assert!(outline.set_collapsed(&a, true).unwrap().is_empty(), "already folded");
    // A folded bullet's page still shows its children.
    assert_eq!(outline.page(Some(a.as_str())).unwrap().len(), 1);
    outline.set_collapsed(&a, false).unwrap();
    assert_eq!(outline.page(None).unwrap().len(), 2);
    assert!(outline.undo().structure_changed);
    assert_eq!(outline.page(None).unwrap().len(), 1, "undo folds it again");
}

#[test]
fn expanding_to_a_level_folds_below_it_and_undoes() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "a");
    let b = add(&mut outline, Some(&a), 0, "b");
    add(&mut outline, Some(&b), 0, "c");
    add(&mut outline, None, 1, "d");
    let names = |o: &mut Outline| o.page(None).unwrap().into_iter().map(|r| r.text).collect::<Vec<_>>();
    let out = outline.expand_to_level(None, 1).unwrap();
    assert!(out.structure_changed);
    assert_eq!(names(&mut outline), ["a", "d"], "collapse all");
    outline.expand_to_level(None, 2).unwrap();
    assert_eq!(names(&mut outline), ["a", "b", "d"]);
    assert!(outline.page(None).unwrap()[1].collapsed);
    outline.expand_to_level(None, u32::MAX).unwrap();
    assert_eq!(names(&mut outline), ["a", "b", "c", "d"]);
    assert!(outline.expand_to_level(None, u32::MAX).unwrap().is_empty(), "already expanded");
    assert!(outline.undo().structure_changed);
    assert_eq!(names(&mut outline), ["a", "b", "d"], "one undo step");
    // On a bullet's page, levels count from it.
    outline.expand_to_level(Some(a.as_str()), 1).unwrap();
    assert_eq!(outline.page(Some(a.as_str())).unwrap().len(), 1);
    assert!(outline.expand_to_level(Some("nope"), 1).is_err());
}

#[test]
fn stars_list_and_name_their_bullets() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "**Projects**");
    let b = add(&mut outline, Some(&a), 0, "Flowie");
    assert!(outline.starred().is_empty());
    outline.set_starred(&b, true).unwrap();
    outline.set_starred(&a, true).unwrap();
    let stars = outline.starred();
    assert_eq!(stars.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["Flowie", "Projects"], "in starring order, plain");
    assert_eq!(stars[0].path, [Crumb { id: a.clone(), text: "Projects".into() }]);
    assert!(stars[0].starred && stars[1].has_children);
    outline.set_starred(&b, false).unwrap();
    assert_eq!(outline.starred().len(), 1);
    assert!(!outline.bullet(&b).unwrap().starred);
    // Stars aren't undo steps.
    assert!(outline.undo().structure_changed, "undo undoes the last edit, not the star");
    assert_eq!(outline.page(None).unwrap().len(), 1);
    assert!(outline.bullet(&a).unwrap().starred);
    assert!(matches!(outline.set_starred("nope", true), Err(Error::NoSuchBullet { .. })));
}

#[test]
fn index_pages_are_parents_stars_and_days() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "**Projects**");
    let b = add(&mut outline, Some(&a), 0, "Flowie");
    let c = add(&mut outline, Some(&b), 0, "ship it");
    add(&mut outline, None, 1, "lone");
    let star = add(&mut outline, None, 2, "starred leaf");
    outline.set_starred(&star, true).unwrap();
    outline.open_day("2026-11-27").unwrap();
    let pages = outline.index_pages();
    let names: Vec<&str> = pages.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(names, ["Projects", "Flowie", "starred leaf", "Journal", "2026-11-27"], "not leaves, in outline order");
    assert_eq!(pages[1].path, ["Projects"]);
    assert_eq!(pages[1].content, "ship it");
    assert!(pages[2].starred);
    assert_eq!(pages[4].day.as_deref(), Some("2026-11-27"));
    assert_eq!(pages[4].path, ["Journal"]);
    // The digest follows what is indexed: a child's text, the path, a star.
    let before = pages[1].digest;
    assert_eq!(outline.index_pages()[1].digest, before, "stable");
    outline.set_text(&c, "shipped").unwrap();
    let after = outline.index_pages();
    assert_ne!(after[1].digest, before);
    assert_eq!(after[0].digest, pages[0].digest, "the parent's own children didn't change");
    outline.set_text(&a, "Work").unwrap();
    assert_ne!(outline.index_pages()[1].digest, after[1].digest, "the path changed");
    // Deleted pages leave the list.
    outline.delete(&b).unwrap();
    assert_eq!(outline.index_pages().iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["starred leaf", "Journal", "2026-11-27"]);
}

#[test]
fn saved_searches_list_the_pref() {
    let mut outline = Outline::in_memory();
    assert!(outline.saved_searches().is_empty());
    outline.ws.set_pref("saved_searches", "is:todo\n\n#work");
    assert_eq!(outline.saved_searches(), ["is:todo", "#work"]);
}

#[test]
fn search_takes_the_desktop_filters() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "Errands");
    let milk = add(&mut outline, Some(&a), 0, "buy milk #shop");
    let bread = add(&mut outline, Some(&a), 1, "buy bread #shop");
    outline.set_completed(&bread, true).unwrap();
    outline.set_note(&milk, "oat").unwrap();
    let ids = |hits: Vec<BulletView>| hits.into_iter().map(|h| h.id).collect::<Vec<_>>();
    assert_eq!(ids(outline.search("#shop is:open", 10)), std::slice::from_ref(&milk));
    assert_eq!(ids(outline.search("oat", 10)), std::slice::from_ref(&milk), "notes are searched");
    assert_eq!(ids(outline.search("#shop -milk", 10)), std::slice::from_ref(&bread));
    assert_eq!(outline.search("#shop", 1).len(), 1, "at most the limit");
    assert!(outline.search("  ", 10).is_empty());
    let hit = &outline.search("has:note", 10)[0];
    assert_eq!((hit.text.as_str(), hit.path[0].text.as_str()), ("buy milk #shop", "Errands"));
}

#[test]
fn drop_place_and_drop_bullet_move_a_bullet_between_pages() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "a");
    let b = add(&mut outline, Some(&a), 0, "b");
    let c = add(&mut outline, None, 1, "c");
    // c dropped on a's page, below b, one level in: under b.
    let place = outline.drop_place(Some(a.as_str()), Some(c.as_str()), Some(b.as_str()), 0, None, 1).unwrap().unwrap();
    assert_eq!(place, DropPlace { parent: Some(b.clone()), index: 0, depth: 1 });
    assert!(outline.drop_bullet(&c, &place).unwrap().structure_changed);
    assert_eq!(
        outline.page(Some(a.as_str())).unwrap().iter().map(|r| (r.text.as_str(), r.depth)).collect::<Vec<_>>(),
        [("b", 0), ("c", 1)]
    );
    outline.undo();
    assert_eq!(outline.page(None).unwrap().iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
    // At the top of Home: Home's first child. Not under itself.
    let top = outline.drop_place(None, Some(c.as_str()), None, 0, Some(0), 3).unwrap().unwrap();
    assert_eq!(top, DropPlace { parent: None, index: 0, depth: 0 });
    assert_eq!(outline.drop_place(Some(a.as_str()), Some(a.as_str()), Some(b.as_str()), 0, None, 1).unwrap(), None);
}

#[test]
fn move_to_puts_a_bullet_last_under_another() {
    let mut outline = Outline::in_memory();
    let inbox = add(&mut outline, None, 0, "Inbox");
    let task = add(&mut outline, Some(&inbox), 0, "a task");
    let project = add(&mut outline, None, 1, "Project");
    add(&mut outline, Some(&project), 0, "first step");
    outline.set_collapsed(&project, true).unwrap();
    // The picker leaves out the bullet and what is under it.
    let found: Vec<String> = outline.quick_find("", std::slice::from_ref(&inbox), 10).into_iter().map(|b| b.text).collect();
    assert_eq!(found.len(), 2);
    assert!(!found.contains(&"Inbox".to_string()) && !found.contains(&"a task".to_string()));
    assert_eq!(outline.quick_find("proj", &[], 10)[0].id, project);
    let out = outline.move_to(&task, Some(project.as_str())).unwrap();
    assert!(out.structure_changed);
    assert_eq!(
        texts(&mut outline),
        [("Inbox".into(), 0), ("Project".into(), 0), ("first step".into(), 1), ("a task".into(), 1)],
        "last, unfolded"
    );
    assert!(outline.move_to(&project, Some(task.as_str())).unwrap().is_empty(), "not under itself");
    outline.move_to(&task, None).unwrap();
    assert_eq!(texts(&mut outline).last(), Some(&("a task".to_string(), 0)), "to the end of Home");
    outline.undo();
    outline.undo();
    assert_eq!(texts(&mut outline)[1], ("a task".into(), 1), "each move an undo step");
    assert!(matches!(outline.move_to(&task, Some("nope")), Err(Error::NoSuchBullet { .. })));
}

#[test]
fn completed_rows_hide_and_the_setting_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("outline.sqlite").to_string_lossy().into_owned();
    let mut outline = Outline::open(db.as_ref()).unwrap();
    let a = add(&mut outline, None, 0, "a");
    let b = add(&mut outline, Some(&a), 0, "b");
    let c = add(&mut outline, Some(&b), 0, "c");
    add(&mut outline, None, 1, "d");
    assert!(!outline.hide_completed());
    outline.set_hide_completed(true);
    let out = outline.set_completed(&b, true).unwrap();
    assert!(out.structure_changed, "the row goes from the page");
    assert_eq!(texts(&mut outline), [("a".into(), 0), ("d".into(), 0)], "with what is under it");
    assert!(outline.rows(&[b.clone(), c.clone()], None).unwrap().is_empty());
    // Typing never changes what shows.
    assert!(!outline.set_text(&a, "a!").unwrap().structure_changed);
    // Undoing the completion brings it back as rows coming.
    outline.undo();
    assert!(outline.undo().structure_changed);
    assert_eq!(outline.page(None).unwrap().len(), 4);
    // Return at the start of the row after a hidden one joins the row shown above.
    outline.set_completed(&b, true).unwrap();
    let d = outline.page(None).unwrap()[1].id.clone();
    let joined = outline.backspace_at_start(&d, None).unwrap().focus.unwrap();
    assert_eq!(joined.id, a);
    outline.flush().unwrap();
    drop(outline);
    let mut outline = Outline::open(db.as_ref()).unwrap();
    assert!(outline.hide_completed(), "kept for this device");
    outline.set_hide_completed(false);
    assert_eq!(outline.page(None).unwrap().len(), 3);
}

#[test]
fn deleted_bullets_list_and_restore() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "keep");
    let b = add(&mut outline, None, 1, "**gone** for now");
    add(&mut outline, Some(&b), 0, "child");
    outline.delete(&b).unwrap();
    let trash = outline.trashed();
    assert_eq!(trash.len(), 1);
    assert_eq!((trash[0].id.as_str(), trash[0].text.as_str(), trash[0].count), (b.as_str(), "gone for now", 2));
    assert!(trash[0].deleted_at > 0);
    assert!(matches!(outline.bullet(&b), Err(Error::NoSuchBullet { .. })));
    let out = outline.restore(&b).unwrap();
    assert!(out.structure_changed);
    assert_eq!(out.focus, Some(FocusView { id: b.clone(), start: 16, end: 16 }));
    assert_eq!(texts(&mut outline), [("keep".into(), 0), ("**gone** for now".into(), 0), ("child".into(), 1)]);
    assert!(outline.trashed().is_empty());
    assert!(matches!(outline.restore(&a), Err(Error::NoSuchBullet { .. })), "not in the Trash");
    assert!(outline.undo().structure_changed);
    assert_eq!(outline.trashed().len(), 1, "undo deletes it again");
}

#[test]
fn links_and_paths_name_bullets() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "Work [2026]");
    let b = add(&mut outline, Some(&a), 0, "");
    assert_eq!(outline.link(&a, "Untitled").unwrap(), format!("[Work 2026](flowie:{a})"));
    assert_eq!(outline.link(&b, "无标题").unwrap(), format!("[无标题](flowie:{b})"));
    let info = outline.bullet(&b).unwrap();
    assert_eq!(info.path, [Crumb { id: a.clone(), text: "Work [2026]".into() }]);
    assert!(outline.bullet(&a).unwrap().path.is_empty(), "Home isn't on the path");
}

#[test]
fn markup_runs_count_utf16() {
    let id = NodeId::random();
    // 日: 3 bytes, 1 unit; 😀: 4 bytes, 2 units.
    let text =
        format!("日😀 **粗** *斜* ~~删~~ [链接](flowie:{id}) #标签 2026-11-27 $x^2$ {{red}}红{{/}} ==亮== `c` https://example.com/a");
    let runs = markup(&text);
    let units: Vec<u16> = text.encode_utf16().collect();
    let shown = |r: &MarkupRun| String::from_utf16(&units[r.start as usize..r.end as usize]).unwrap();
    // The runs cover the text in order.
    assert_eq!(runs.first().map(|r| r.start), Some(0));
    assert_eq!(runs.last().map(|r| r.end as usize), Some(units.len()));
    assert!(runs.windows(2).all(|w| w[0].end == w[1].start));
    let find = |kind: fn(&RunKind) -> bool| runs.iter().find(|r| kind(&r.kind)).unwrap();
    let bold = runs.iter().find(|r| r.bold && r.kind == RunKind::Text).unwrap();
    assert_eq!((bold.start, shown(bold).as_str()), (6, "粗"), "after 日😀 and a space and **");
    let link = find(|k| matches!(k, RunKind::Link { bullet: Some(_), .. }));
    assert_eq!(shown(link), "链接");
    assert_eq!(link.kind, RunKind::Link { url: format!("flowie:{id}"), bullet: Some(id.to_string()) });
    assert_eq!(shown(find(|k| *k == RunKind::Tag)), "#标签");
    assert_eq!(shown(find(|k| *k == RunKind::Date)), "2026-11-27");
    assert_eq!(shown(find(|k| matches!(k, RunKind::Math { display: false }))), "$x^2$");
    assert_eq!(shown(find(|k| *k == RunKind::Code)), "c");
    let red = runs.iter().find(|r| r.color == Some(0)).unwrap();
    assert_eq!(shown(red), "红");
    assert!(runs.iter().any(|r| r.italic && shown(r) == "斜"));
    assert!(runs.iter().any(|r| r.strike && shown(r) == "删"));
    assert!(runs.iter().any(|r| r.highlight && shown(r) == "亮"));
    let web = runs.last().unwrap();
    assert_eq!(web.kind, RunKind::Link { url: "https://example.com/a".into(), bullet: None });
    assert!(markup("").is_empty());
    assert_eq!(markup("[x](flowie:nope)")[1].kind, RunKind::Link { url: "flowie:nope".into(), bullet: None });
}

#[test]
fn image_rows_say_where_their_file_is_and_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("outline.sqlite");
    let mut outline = Outline::open(&db).unwrap();
    // A 300×200 PNG header, stored as the desktop stores images.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(300u32.to_be_bytes());
    png.extend(200u32.to_be_bytes());
    png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    let (shown, missing, plain) = {
        let ws = &mut outline.ws;
        let info = ws.image_dir.as_ref().unwrap().put(&png).unwrap();
        let name = info.name.clone();
        ws.record_blob(info);
        let mut ids = Vec::new();
        for (image, caption) in [(name, "a caption"), (format!("{}.png", "ab".repeat(32)), "")] {
            let id = ws.tree.create_at(ROOT, ids.len(), caption);
            let mut node = ws.tree.node(id).clone();
            node.kind = BlockKind::Image;
            node.image = image;
            ws.tree.put(node);
            ids.push(id);
        }
        let plain = ws.tree.create_at(ROOT, 2, "no picture");
        ws.commit_with_imports(None, None, None);
        (ids[0].to_string(), ids[1].to_string(), plain.to_string())
    };
    let page = outline.page(None).unwrap();
    let image = page[0].image.clone().unwrap();
    assert_eq!((page[0].kind.as_str(), page[0].text.as_str()), ("image", "a caption"));
    assert_eq!((image.width, image.height), (300, 200), "from the blobs table");
    let path = std::path::PathBuf::from(image.path.unwrap());
    assert!(path.starts_with(dir.path().join("outline.sqlite.images")) && path.exists());
    // Synced without its file: where it would be, and no size.
    let missing_image = page[1].image.clone().unwrap();
    assert_eq!((missing_image.width, missing_image.height), (0, 0));
    assert!(!std::path::Path::new(&missing_image.path.unwrap()).exists());
    assert_eq!(page[2].image, None);
    assert_eq!(outline.rows(std::slice::from_ref(&shown), None).unwrap()[0].image, page[0].image, "rows() says the same");
    // Sizes are kept with the database.
    outline.flush().unwrap();
    drop(outline);
    let mut outline = Outline::open(&db).unwrap();
    let again = outline.rows(&[shown, missing, plain], None).unwrap();
    assert_eq!(again[0].image.as_ref().map(|i| (i.width, i.height)), Some((300, 200)));
    assert!(again[1].image.is_some() && again[2].image.is_none());
}

#[test]
fn a_packed_page_reads_back_as_the_page() {
    struct Reader<'a>(&'a [u8]);
    impl Reader<'_> {
        fn take(&mut self, n: usize) -> &[u8] {
            let (head, rest) = self.0.split_at(n);
            self.0 = rest;
            head
        }
        fn u32(&mut self) -> u32 {
            u32::from_le_bytes(self.take(4).try_into().unwrap())
        }
        fn string(&mut self) -> String {
            let len = self.u32() as usize;
            String::from_utf8(self.take(len).to_vec()).unwrap()
        }
    }
    fn unpack(bytes: &[u8]) -> Vec<RowView> {
        let mut r = Reader(bytes);
        let rows = (0..r.u32())
            .map(|_| {
                let depth = u16::from_le_bytes(r.take(2).try_into().unwrap());
                let flags = r.take(1)[0];
                let [id, text, note, kind] = std::array::from_fn(|_| r.string());
                let image =
                    (flags & 8 != 0).then(|| ImageView { width: r.u32(), height: r.u32(), path: (flags & 16 != 0).then(|| r.string()) });
                let number = if flags & 64 != 0 { r.u32() } else { 0 };
                let [child_count, todos_done, todos_total] = if flags & 128 != 0 { std::array::from_fn(|_| r.u32()) } else { [0; 3] };
                RowView {
                    id,
                    depth,
                    text,
                    note,
                    kind,
                    completed: flags & 1 != 0,
                    collapsed: flags & 2 != 0,
                    has_children: flags & 4 != 0,
                    is_mirror: flags & 32 != 0,
                    number,
                    image,
                    child_count,
                    todos_done,
                    todos_total,
                }
            })
            .collect();
        assert!(r.0.is_empty(), "nothing left over");
        rows
    }
    let mut outline = Outline::in_memory();
    let parent = add(&mut outline, None, 0, "parent, **bold** 中文 ✓");
    add(&mut outline, Some(&parent), 0, "child");
    outline.set_note(&parent, "a note").unwrap();
    let done = add(&mut outline, None, 1, "");
    outline.set_completed(&done, true).unwrap();
    let page = outline.page(None).unwrap();
    assert_eq!(unpack(&outline.page_packed(None).unwrap()), page);
    let image = |path: Option<&str>| ImageView { path: path.map(str::to_string), width: 300, height: 200 };
    let mut rows = page;
    rows[0].collapsed = true;
    rows[0].is_mirror = true;
    rows[0].child_count = 3;
    rows[1].todos_done = 1;
    rows[1].todos_total = 70_000;
    rows[1].image = Some(image(Some("/images/ab/cd.png")));
    rows[1].number = 3;
    rows[2].image = Some(image(None));
    assert_eq!(unpack(&pack_rows(&rows)), rows);
    assert_eq!(unpack(&pack_rows(&[])), vec![]);
}

#[test]
fn rows_inside_a_mirror_show_and_edit_their_source() {
    let mut outline = Outline::in_memory();
    let source = add(&mut outline, None, 0, "source");
    let child = add(&mut outline, Some(&source), 0, "child");
    let mirror = {
        let source = source.parse().unwrap();
        let mirror = outline.ws.tree.create_mirror(source, ROOT, 1).unwrap();
        outline.ws.commit_with_imports(None, None, None);
        mirror.to_string()
    };
    let virtual_child = flowie_core::tree::virtual_id(mirror.parse().unwrap(), child.parse().unwrap()).to_string();
    assert_eq!(outline.rows(std::slice::from_ref(&virtual_child), None).unwrap()[0].text, "child");
    let page = outline.page(None).unwrap();
    assert_eq!(page.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["source", "child", "source", "child"]);
    assert!(page[2].has_children && outline.bullet(&mirror).unwrap().has_children);
    assert_eq!(page[2].id, mirror);
    let inside = page[3].id.clone();
    assert_ne!(inside, child, "a virtual id");
    outline.set_text(&inside, "child, edited in the mirror").unwrap();
    outline.set_note(&mirror, "a note through the mirror").unwrap();
    let page = outline.page(None).unwrap();
    assert_eq!(page[1].text, "child, edited in the mirror", "the source changed");
    assert_eq!(page[0].note, "a note through the mirror");
    assert_eq!(outline.rows(std::slice::from_ref(&inside), None).unwrap()[0].text, "child, edited in the mirror");
}

#[test]
fn deleting_a_mirror_keeps_its_source() {
    let mut outline = Outline::in_memory();
    let source = add(&mut outline, None, 0, "source");
    let child = add(&mut outline, Some(&source), 0, "child");
    let mirror = {
        let mirror = outline.ws.tree.create_mirror(source.parse().unwrap(), ROOT, 1).unwrap();
        outline.ws.commit_with_imports(None, None, None);
        mirror.to_string()
    };
    let ids = |outline: &mut Outline| outline.page(None).unwrap().into_iter().map(|r| r.id).collect::<Vec<_>>();
    let before = ids(&mut outline);
    assert_eq!(before.len(), 4);

    assert!(outline.delete(&mirror).unwrap().structure_changed);
    assert_eq!(ids(&mut outline), [source.clone(), child.clone()], "only the mirror goes");
    assert!(outline.undo().structure_changed);
    assert_eq!(ids(&mut outline), before, "one undo brings the mirror back");

    // A row inside a mirror is its source's own child: it goes from both places.
    outline.delete(&before[3]).unwrap();
    assert_eq!(ids(&mut outline), [source.clone(), mirror]);
    outline.undo();
    assert_eq!(ids(&mut outline), before);

    outline.delete(&source).unwrap();
    assert!(!outline.ws.tree.contains(source.parse().unwrap()), "deleting the source itself still does");
    outline.undo();
    assert_eq!(ids(&mut outline), before);
}

/// How long reading a page takes on a big outline (20 000 rows), for deciding whether rows
/// should be read lazily. Run with `cargo test --release -p
/// flowie-ffi -- --ignored --nocapture page_timing`.
#[test]
#[ignore]
fn page_timing() {
    let mut outline = Outline::in_memory();
    {
        let tree = &mut outline.ws.tree;
        for i in 0..2000 {
            let top = tree.create_at(ROOT, i, &format!("Top-level bullet number {i} with some text"));
            for j in 0..9 {
                tree.create_at(top, j, &format!("A child bullet {j} under {i}, with **markup** and 中文"));
            }
        }
        outline.ws.commit_with_imports(None, None, None);
    }
    let started = std::time::Instant::now();
    let n = 20;
    let mut rows = 0;
    for _ in 0..n {
        rows = outline.page(None).unwrap().len();
    }
    let page = started.elapsed() / n;
    let id = outline.page(None).unwrap()[rows / 2].id.clone();
    let started = std::time::Instant::now();
    for i in 0..n {
        let out = outline.set_text(&id, &format!("typed {i}")).unwrap();
        outline.rows(&out.changed_ids, None).unwrap();
    }
    let typing = started.elapsed() / n;
    eprintln!("page(): {rows} rows in {page:?}; set_text + rows(): {typing:?}");
    let started = std::time::Instant::now();
    let pages = outline.index_pages().len();
    eprintln!("index_pages(): {pages} pages in {:?}", started.elapsed());
    assert_eq!(rows, 20_000);
}

#[test]
fn an_outline_on_disk_keeps_its_edits() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("outline.sqlite").to_string_lossy().into_owned();
    let mut outline = Outline::open(db.as_ref()).unwrap();
    let id = add(&mut outline, None, 0, "saved");
    outline.set_text(&id, "saved, edited").unwrap();
    outline.flush().unwrap();
    drop(outline);
    let mut outline = Outline::open(db.as_ref()).unwrap();
    assert_eq!(outline.page(None).unwrap()[0].text, "saved, edited");
}

#[test]
fn page_levels_counts_unfolded_visible_depth_up_to_three() {
    let mut outline = Outline::in_memory();
    assert_eq!(outline.page_levels(None).unwrap(), 0);
    let a = add(&mut outline, None, 0, "a");
    assert_eq!(outline.page_levels(None).unwrap(), 1);
    let b = add(&mut outline, Some(&a), 0, "b");
    assert_eq!(outline.page_levels(None).unwrap(), 2);
    // Collapsing `a` leaves only depth-0 rows on screen, yet the page still has 2 levels.
    outline.set_collapsed(&a, true).unwrap();
    assert_eq!(outline.page_levels(None).unwrap(), 2);
    let c = add(&mut outline, Some(&b), 0, "c");
    assert_eq!(outline.page_levels(None).unwrap(), 3);
    assert_eq!(outline.page_levels(Some(a.as_str())).unwrap(), 2);
    assert_eq!(outline.page_levels(Some(b.as_str())).unwrap(), 1);
    assert_eq!(outline.page_levels(Some(c.as_str())).unwrap(), 0);
    // Hiding completed rows drops levels whose only bullets are completed.
    outline.set_completed(&c, true).unwrap();
    outline.set_hide_completed(true);
    assert_eq!(outline.page_levels(None).unwrap(), 2);
}
#[test]
fn create_after_and_a_search_page() {
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "groceries");
    let out = outline.create_after(&a, "work\nlater").unwrap();
    let b = out.focus.clone().unwrap().id;
    assert_eq!(out.focus.map(|f| (f.start, f.end)), Some((10, 10)), "at the end of its text");
    add(&mut outline, Some(&a), 0, "buy #milk");
    assert_eq!(texts(&mut outline), [("groceries".into(), 0), ("buy #milk".into(), 1), ("work\nlater".into(), 0)]);
    let found = outline.page_matching(None, Some("#milk")).unwrap();
    assert_eq!(found.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["groceries", "buy #milk"], "the match and above it");
    assert_eq!(outline.page_matching(None, Some("  ")).unwrap().len(), 3, "a blank query is none");
    assert!(outline.undo().structure_changed);
    assert!(matches!(outline.create_after("nope", "x"), Err(Error::NoSuchBullet { .. })));
    assert!(outline.bullet(&b).is_ok());
}

#[test]
fn results_serialize_as_the_browser_reads_them() {
    let run = &markup("[a](https://x.org)")[1];
    assert_eq!(serde_json::to_value(&run.kind).unwrap(), serde_json::json!({ "type": "link", "url": "https://x.org", "bullet": null }));
    assert_eq!(serde_json::to_value(RunKind::Math { display: true }).unwrap(), serde_json::json!({ "type": "math", "display": true }));
    assert_eq!(serde_json::from_str::<TextFormat>("\"strikethrough\"").unwrap(), TextFormat::Strikethrough);
    assert_eq!(serde_json::to_value(TextFormat::DisplayMath).unwrap(), serde_json::json!("display_math"));
    assert_eq!(serde_json::from_str::<TextFormat>("\"display_math\"").unwrap(), TextFormat::DisplayMath);
    let place: DropPlace = serde_json::from_str(r#"{"parent":null,"index":2,"depth":0}"#).unwrap();
    assert_eq!(place, DropPlace { parent: None, index: 2, depth: 0 });
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "page");
    add(&mut outline, Some(&a), 0, "child");
    let page = serde_json::to_value(&outline.index_pages()[0]).unwrap();
    assert!(page["digest"].is_string(), "u64 as a decimal string");
}

#[test]
fn conflict_copies_are_restored_as_bullets_or_dismissed() {
    use flowie_sync::RecordStore;
    let mut outline = Outline::in_memory();
    let a = add(&mut outline, None, 0, "a");
    let gone = add(&mut outline, None, 1, "gone");
    let (a_id, gone_id) = (parse(&a).unwrap(), parse(&gone).unwrap());
    outline.ws.keep_lost(a_id, "text", "a, from the\nother device".into());
    outline.ws.keep_lost(a_id, "note", "a lost note".into());
    outline.ws.keep_lost(gone_id, "text", "in a deleted bullet".into());
    outline.delete(&gone).unwrap();
    let copies = outline.lost_copies();
    assert_eq!(
        copies.iter().map(|c| (c.index, c.field.as_str(), c.bullet.as_deref())).collect::<Vec<_>>(),
        [(0, "text", Some("a")), (1, "note", Some("a")), (2, "text", None)]
    );

    // Text goes after its bullet, keeping line breaks; the focus is at its end.
    let out = outline.restore_lost(0);
    assert_eq!(out.focus.as_ref().map(|f| f.start), Some("a, from the\nother device".len() as u32));
    assert_eq!(texts(&mut outline), [("a".into(), 0), ("a, from the\nother device".into(), 0)]);
    assert_eq!(outline.lost_copies().len(), 2);
    // A copy from a deleted bullet goes to the end of Home; a note becomes an empty bullet's.
    outline.restore_lost(1);
    assert_eq!(texts(&mut outline).last(), Some(&("in a deleted bullet".to_string(), 0)));
    let out = outline.restore_lost(0);
    let note = out.focus.unwrap().id;
    assert_eq!(outline.page(None).unwrap().iter().find(|r| r.id == note).map(|r| r.note.as_str()), Some("a lost note"));
    assert!(outline.lost_copies().is_empty());
    assert_eq!(outline.restore_lost(0), EditOutcome::default());

    // Undo takes a restored bullet away again; dismissing just forgets.
    assert!(outline.undo().structure_changed);
    outline.ws.keep_lost(a_id, "text", "x".into());
    assert!(outline.dismiss_lost(0));
    assert!(!outline.dismiss_lost(0));
    assert!(outline.lost_copies().is_empty());
}

#[test]
fn multiline_text_and_code_blocks_preserve_newlines_and_normalize_crlf() {
    let mut outline = Outline::in_memory();
    let out = outline.create(None, 0, "fn main() {\r\n    println!(\"hi\");\r}").unwrap();
    let id = out.focus.clone().unwrap().id;
    let expected = "fn main() {\n    println!(\"hi\");\n}";
    assert_eq!(out.focus.map(|f| f.start), Some(expected.encode_utf16().count() as u32));
    outline.set_kind(&id, "code").unwrap();
    assert_eq!(outline.page(None).unwrap()[0].text, expected);
    assert_eq!(outline.page(None).unwrap()[0].kind, "code");

    outline.set_text(&id, "first\r\nsecond\nthird").unwrap();
    assert_eq!(outline.rows(std::slice::from_ref(&id), None).unwrap()[0].text, "first\nsecond\nthird");
}

#[test]
fn numbered_rows_and_mirror_flags_respect_visibility() {
    let mut outline = Outline::in_memory();
    let n1 = add(&mut outline, None, 0, "step one");
    let n2 = add(&mut outline, None, 1, "step two");
    let n3 = add(&mut outline, None, 2, "step three");
    let brk = add(&mut outline, None, 3, "interlude");
    let n4 = add(&mut outline, None, 4, "restarts");
    add(&mut outline, Some(&n1), 0, "inside one");
    for id in [&n1, &n2, &n3, &n4] {
        outline.set_kind(id, "numbered").unwrap();
    }
    let mirror = outline.mirror_to(std::slice::from_ref(&n1), None).unwrap().focus.unwrap().id;

    let page = outline.page(None).unwrap();
    let nums: Vec<(&str, u32, bool)> = page.iter().map(|r| (r.text.as_str(), r.number, r.is_mirror)).collect();
    assert_eq!(
        nums,
        [
            ("step one", 1, false),
            ("inside one", 0, false),
            ("step two", 2, false),
            ("step three", 3, false),
            ("interlude", 0, false),
            ("restarts", 1, false),
            ("step one", 2, true),
            ("inside one", 0, false),
        ]
    );
    assert_eq!(outline.rows(std::slice::from_ref(&n3), None).unwrap()[0].number, 3);
    assert!(outline.rows(std::slice::from_ref(&mirror), None).unwrap()[0].is_mirror);

    // Hiding completed rows renumbers visible contiguous numbered siblings.
    outline.set_completed(&n2, true).unwrap();
    outline.set_completed(&brk, true).unwrap();
    outline.set_hide_completed(true);
    let visible_rows = outline.page(None).unwrap();
    let visible: Vec<(&str, u32)> = visible_rows.iter().map(|r| (r.text.as_str(), r.number)).collect();
    assert_eq!(visible, [("step one", 1), ("inside one", 0), ("step three", 2), ("restarts", 3), ("step one", 4), ("inside one", 0)]);
}

#[test]
fn recolor_text_and_active_text_color_handle_selections_and_carets_in_utf16() {
    // Emoji 😀 is 2 UTF-16 units; "彩色" is 2 UTF-16 units -> selection 2..4.
    let colored = recolor_text("😀彩色 ok", 2, 4, Some(0));
    assert_eq!(colored, FormattedText { text: "😀{red}彩色{/} ok".into(), start: 7, end: 9 });
    assert_eq!(active_text_color(&colored.text, 7, 9), Some(0));
    assert_eq!(active_text_color(&colored.text, 8, 8), Some(0), "caret inside colored span");
    assert_eq!(active_text_color(&colored.text, 14, 14), None, "caret outside colored span");
    assert_eq!(active_text_color(&colored.text, 7, 15), None, "mixed selection");

    // Caret in a single-color bullet recolors the whole bullet and maps the caret.
    let whole = recolor_text("hello", 2, 2, Some(4));
    assert_eq!(whole, FormattedText { text: "{blue}hello{/}".into(), start: 8, end: 8 });
    assert_eq!(active_text_color(&whole.text, 0, 0), Some(4));
    let cleared = recolor_text(&whole.text, 8, 8, None);
    assert_eq!(cleared, FormattedText { text: "hello".into(), start: 2, end: 2 });

    // Empty bullet gets `{color}{/}` with caret placed inside.
    let empty = recolor_text("", 0, 0, Some(3));
    assert_eq!(empty, FormattedText { text: "{green}{/}".into(), start: 7, end: 7 });
    assert_eq!(active_text_color(&empty.text, 7, 7), Some(3));
    assert_eq!(recolor_text(&empty.text, 7, 7, None), FormattedText { text: String::new(), start: 0, end: 0 });
}

#[test]
fn calendar_marks_aggregate_journal_days_and_dated_bullets_without_mirrors() {
    let mut outline = Outline::in_memory();
    outline.open_day("2026-12-08").unwrap();
    outline.open_day("2026-12-01").unwrap();
    let a = add(&mut outline, None, 0, "due 2026-12-08 and 2026-12-08");
    outline.set_note(&a, "review 2026-12-09 (ignore 2025-02-29)").unwrap();
    let b = add(&mut outline, None, 1, "kickoff 2026-12-01");
    outline.set_note(&b, "retro 2026-12-08").unwrap();
    outline.mirror_to(std::slice::from_ref(&a), None).unwrap();

    let marks = outline.calendar_marks();
    assert_eq!(marks.journal_days, ["2026-12-01", "2026-12-08"]);
    assert_eq!(
        marks.dated_counts,
        [
            DateCount { date: "2026-12-01".into(), count: 2 }, // journal day title + bullet `b`
            DateCount { date: "2026-12-08".into(), count: 4 }, // journal day title + 2 in `a` + 1 in `b` note (mirror excluded)
            DateCount { date: "2026-12-09".into(), count: 1 }, // `a` note (invalid 2025-02-29 excluded)
        ]
    );
}

#[test]
fn detect_inline_trigger_recognizes_links_slash_tags_and_mentions_in_utf16() {
    assert_eq!(detect_inline_trigger("", 0), None);
    assert_eq!(
        detect_inline_trigger("/h2", 3),
        Some(InlineTrigger { kind: InlineTriggerKind::Slash, start: 0, end: 3, query: "h2".into() })
    );
    assert_eq!(
        detect_inline_trigger("买 、todo", 7),
        Some(InlineTrigger { kind: InlineTriggerKind::Slash, start: 2, end: 7, query: "todo".into() })
    );
    assert_eq!(detect_inline_trigger("苹果、", 3), None);
    assert_eq!(detect_inline_trigger("https://example.com/path#frag", 29), None);
    assert_eq!(detect_inline_trigger("mail@example.com", 16), None);
    assert_eq!(detect_inline_trigger("看#项", 3), None);
    for (text, start) in [("完成。#项", 3), ("（@项", 1), ("a (#项", 3)] {
        let at = text.encode_utf16().count() as u32;
        let found = detect_inline_trigger(text, at).unwrap();
        assert_eq!((found.start, found.end, found.query.as_str()), (start, at, "项"), "{text}");
    }
    assert_eq!(
        detect_inline_trigger("😀 #work", 8),
        Some(InlineTrigger { kind: InlineTriggerKind::Tag, start: 3, end: 8, query: "work".into() })
    );
    assert_eq!(
        detect_inline_trigger("ping @alice", 11),
        Some(InlineTrigger { kind: InlineTriggerKind::Mention, start: 5, end: 11, query: "alice".into() })
    );
    assert_eq!(
        detect_inline_trigger("see [[Project Plan", 18),
        Some(InlineTrigger { kind: InlineTriggerKind::Link, start: 4, end: 18, query: "Project Plan".into() })
    );
    assert_eq!(
        detect_inline_trigger("见 【【资本】】", 6),
        Some(InlineTrigger { kind: InlineTriggerKind::Link, start: 2, end: 8, query: "资本".into() })
    );
    assert_eq!(
        detect_inline_trigger("见 【【】", 5),
        Some(InlineTrigger { kind: InlineTriggerKind::Link, start: 2, end: 5, query: "".into() })
    );
    assert_eq!(detect_inline_trigger("see [[done]] after", 18), None);
    assert_eq!(detect_inline_trigger("见 【【done】 after", 16), None);
    assert_eq!(detect_inline_trigger("see [[\nnext line", 16), None);
}

#[test]
fn completions_and_create_page_and_link_commit_as_one_step() {
    let mut outline = Outline::in_memory();
    let p1 = add(&mut outline, None, 0, "Project Alpha");
    add(&mut outline, Some(&p1), 0, "ship #work #work-q4 @alice");
    let editing = add(&mut outline, None, 1, "see [[Project Alpha #work @alice");

    let tags = outline.complete_tags("#", "wo", 10);
    assert_eq!(tags, [TagCompletion { tag: "#work".into(), count: 2 }, TagCompletion { tag: "#work-q4".into(), count: 1 }]);
    let mentions = outline.complete_tags("@", "al", 10);
    assert_eq!(mentions, [TagCompletion { tag: "@alice".into(), count: 2 }]);
    assert!(outline.complete_tags("!", "x", 10).is_empty());

    let existing = outline.complete_links("Project Alpha", Some(editing.as_str()), 8);
    assert_eq!(existing.bullets.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), [p1.as_str()]);
    assert!(!existing.can_create, "exact page label already exists");

    let fresh = outline.complete_links("Project Beta", Some(editing.as_str()), 8);
    assert!(fresh.can_create);

    // Replace `[[Project Alpha` (UTF-16 4..19) with a newly created page link in one undo step.
    let out = outline.create_page_and_link(&editing, 4, 19, "Project Beta").unwrap();
    assert!(out.structure_changed && out.focus.is_some());
    let rows = outline.page(None).unwrap();
    assert_eq!(rows.last().map(|r| r.text.as_str()), Some("Project Beta"));
    let beta_id = rows.last().unwrap().id.clone();
    assert_eq!(
        outline.rows(std::slice::from_ref(&editing), None).unwrap()[0].text,
        format!("see [Project Beta](flowie:{beta_id}) #work @alice")
    );
    // One undo reverts both the new page and the link text.
    outline.undo();
    assert_eq!(outline.rows(std::slice::from_ref(&editing), None).unwrap()[0].text, "see [[Project Alpha #work @alice");
    assert!(outline.bullet(&beta_id).is_err());
}

#[test]
fn templates_save_list_and_expand_in_one_undo_step() {
    let mut outline = Outline::in_memory();
    let tpl = add(&mut outline, None, 0, "Daily Standup");
    add(&mut outline, Some(&tpl), 0, "Log for {{date}} ({{weekday}})");
    let empty_slot = add(&mut outline, Some(&tpl), 1, "");
    outline.set_kind(&empty_slot, "todo").unwrap();

    assert!(!outline.is_template(&tpl));
    outline.set_template(&tpl, true).unwrap();
    assert!(outline.is_template(&tpl));
    assert_eq!(
        outline.templates().iter().map(|t| (t.bullet.id.as_str(), t.name.as_str(), t.abbr.as_str())).collect::<Vec<_>>(),
        [(tpl.as_str(), "", "")]
    );

    // Synced custom display name and `/` abbreviation surface in `templates()` and survive `set_template(true)`.
    outline.ws.set_pref("templates", &format!("{tpl}\tMorning Standup\tstandup"));
    outline.set_template(&tpl, true).unwrap();
    assert_eq!(
        outline.templates().iter().map(|t| (t.bullet.id.as_str(), t.name.as_str(), t.abbr.as_str())).collect::<Vec<_>>(),
        [(tpl.as_str(), "Morning Standup", "standup")]
    );
    assert_eq!(outline.search("is:template", 10).iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), [tpl.as_str()]);

    let target = add(&mut outline, None, 1, "/daily");
    let out = outline.insert_template(&target, 0, 6, &tpl, None, Some("星期一")).unwrap();
    assert!(out.structure_changed);
    let focus = out.focus.expect("focuses the empty todo inside the inserted template");
    assert_eq!((focus.start, focus.end), (0, 0));
    let target_row = &outline.rows(std::slice::from_ref(&target), None).unwrap()[0];
    assert!(target_row.text.contains("(星期一)"), "got: {}", target_row.text);

    // Single undo step restores `/daily` and removes expanded children.
    outline.undo();
    assert_eq!(outline.rows(std::slice::from_ref(&target), None).unwrap()[0].text, "/daily");

    outline.set_template(&tpl, false).unwrap();
    assert!(outline.templates().is_empty());
}

#[test]
fn mirror_to_and_insert_mirror_replace_empty_or_append_and_reject_cycles() {
    let mut outline = Outline::in_memory();
    let src = add(&mut outline, None, 0, "Shared Goal");
    let child = add(&mut outline, Some(&src), 0, "sub-goal");
    let empty = add(&mut outline, None, 1, "/mirror");
    let filled = add(&mut outline, None, 2, "Existing /mirror");

    // Empty bullet `/mirror` is replaced in-place by the mirror.
    let out = outline.insert_mirror(&empty, 0, 7, &src).unwrap();
    let m1 = out.focus.unwrap().id;
    assert_ne!(m1, empty);
    assert!(outline.bullet(&empty).is_err());
    assert!(outline.rows(std::slice::from_ref(&m1), None).unwrap()[0].is_mirror);

    // Single undo brings `/mirror` back and removes the mirror.
    outline.undo();
    assert_eq!(outline.rows(std::slice::from_ref(&empty), None).unwrap()[0].text, "/mirror");

    // Non-empty bullet strips `/mirror` and places the mirror right after it.
    let out = outline.insert_mirror(&filled, 9, 16, &src).unwrap();
    let m2 = out.focus.unwrap().id;
    assert_eq!(outline.rows(std::slice::from_ref(&filled), None).unwrap()[0].text, "Existing ");
    assert!(outline.rows(std::slice::from_ref(&m2), None).unwrap()[0].is_mirror);

    // Mirroring an ancestor inside its own child rolls back cleanly without stripping text.
    let self_attempt = outline.insert_mirror(&child, 0, 3, &src).unwrap();
    assert!(self_attempt.is_empty());
    assert_eq!(outline.rows(std::slice::from_ref(&child), None).unwrap()[0].text, "sub-goal");
}

#[test]
fn insert_images_validates_reuses_caption_and_stores_files() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("outline.sqlite");
    let mut outline = Outline::open(&db).unwrap();

    let mut png1 = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png1.extend(40u32.to_be_bytes());
    png1.extend(30u32.to_be_bytes());
    png1.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    let p1 = dir.path().join("one.png");
    std::fs::write(&p1, &png1).unwrap();

    let gif2 = b"GIF89a\x10\x00\x08\x00";
    let p2 = dir.path().join("two.gif");
    std::fs::write(&p2, gif2).unwrap();

    let bad = dir.path().join("bad.txt");
    std::fs::write(&bad, b"not an image").unwrap();

    let caption = add(&mut outline, None, 0, "Diagram caption");
    assert!(outline.insert_images(&[bad.to_string_lossy().into_owned()], Some(&caption), None).is_err());
    assert_eq!(outline.page(None).unwrap()[0].kind, "bullet", "invalid image leaves bullet untouched");

    let out = outline.insert_images(&[p1.to_string_lossy().into_owned(), p2.to_string_lossy().into_owned()], Some(&caption), None).unwrap();
    assert!(out.structure_changed);
    let page = outline.page(None).unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!((page[0].id.as_str(), page[0].kind.as_str(), page[0].text.as_str()), (caption.as_str(), "image", "Diagram caption"));
    assert_eq!(page[0].image.as_ref().map(|i| (i.width, i.height)), Some((40, 30)));
    assert_eq!(page[1].image.as_ref().map(|i| (i.width, i.height)), Some((16, 8)));
    assert_eq!(out.focus.map(|f| f.id), Some(page[1].id.clone()));

    outline.undo();
    let reverted = outline.page(None).unwrap();
    assert_eq!(reverted.len(), 1);
    assert_eq!((reverted[0].kind.as_str(), reverted[0].text.as_str()), ("bullet", "Diagram caption"));
}

#[test]
fn batch_operations_deduplicate_roots_preserve_order_and_undo_once() {
    let mut outline = Outline::in_memory();
    let p = add(&mut outline, None, 0, "parent");
    let a = add(&mut outline, None, 1, "a");
    let a1 = add(&mut outline, Some(&a), 0, "a1");
    let b = add(&mut outline, None, 2, "b");
    let dest = add(&mut outline, None, 3, "dest");

    // `block_roots` excludes `root`, keeps input order for off-page ids,orders top-down on the page, and drops descendants.
    assert_eq!(outline.block_roots(&[b.clone(), a1.clone(), a.clone(), p.clone()], Some(&p)).unwrap(), vec![b.clone(), a.clone()]);
    assert_eq!(outline.block_roots(&[b.clone(), a1.clone(), a.clone()], None).unwrap(), vec![a.clone(), b.clone()]);

    // `indent_many` puts `[a, b]` under `p` in order; one undo reverts both.
    outline.indent_many(&[a.clone(), a1.clone(), b.clone()], None).unwrap();
    assert_eq!(texts(&mut outline), [("parent".into(), 0), ("a".into(), 1), ("a1".into(), 2), ("b".into(), 1), ("dest".into(), 0)]);
    outline.outdent_many(&[a.clone(), b.clone()], None).unwrap();
    assert_eq!(texts(&mut outline), [("parent".into(), 0), ("a".into(), 0), ("a1".into(), 1), ("b".into(), 0), ("dest".into(), 0)]);

    // `move_up_many` and `move_down_many` preserve block order and stay put at edges.
    outline.move_up_many(&[a.clone(), b.clone()], None).unwrap();
    assert_eq!(texts(&mut outline), [("a".into(), 0), ("a1".into(), 1), ("b".into(), 0), ("parent".into(), 0), ("dest".into(), 0)]);
    assert!(outline.move_up_many(&[a.clone(), b.clone()], None).unwrap().is_empty(), "pinned at top");
    outline.move_down_many(&[a.clone(), b.clone()], None).unwrap();
    assert_eq!(texts(&mut outline)[0], ("parent".into(), 0));

    // `set_completed_many`, `set_kind_many`, `set_color_many`.
    outline.set_completed_many(&[a.clone(), b.clone()], None).unwrap();
    assert!(outline.rows(&[a.clone(), b.clone()], None).unwrap().iter().all(|r| r.completed));
    outline.set_completed_many(&[a.clone(), b.clone()], None).unwrap();
    assert!(outline.rows(&[a.clone(), b.clone()], None).unwrap().iter().all(|r| !r.completed));

    outline.set_kind_many(&[a.clone(), b.clone()], "todo").unwrap();
    assert!(outline.rows(&[a.clone(), b.clone()], None).unwrap().iter().all(|r| r.kind == "todo"));

    outline.set_color_many(&[a.clone(), b.clone()], Some(0)).unwrap();
    assert_eq!(outline.rows(&[a.clone(), b.clone()], None).unwrap()[0].text, "{red}a{/}");
    outline.set_color_many(&[a.clone(), b.clone()], Some(0)).unwrap();
    assert_eq!(outline.rows(&[a.clone(), b.clone()], None).unwrap()[0].text, "a", "toggles off when all match");

    // `duplicate_many` and `move_many_to` and `delete_many`.
    let dup = outline.duplicate_many(&[a.clone(), b.clone()]).unwrap();
    assert_eq!(dup.ids.len(), 2);
    outline.undo();
    outline.move_many_to(&[a.clone(), a1.clone(), b.clone()], Some(&dest)).unwrap();
    assert_eq!(
        outline.page(Some(&dest)).unwrap().iter().map(|r| (r.text.as_str(), r.depth)).collect::<Vec<_>>(),
        [("a", 0), ("a1", 1), ("b", 0)]
    );
    outline.delete_many(&[a.clone(), b.clone()]).unwrap();
    assert!(outline.page(Some(&dest)).unwrap().is_empty());
    outline.undo();
    assert_eq!(outline.page(Some(&dest)).unwrap().len(), 3, "delete_many undoes in one step");
}

#[test]
fn text_and_package_import_export_and_three_way_update() {
    let dir = tempfile::tempdir().unwrap();
    let sender_db = dir.path().join("sender.sqlite");
    let receiver_db = dir.path().join("receiver.sqlite");
    let mut sender = Outline::open(&sender_db).unwrap();
    let mut receiver = Outline::open(&receiver_db).unwrap();

    let imp = sender.import_text("- Shared\n  - [x] Done item\n  - Open item\n", None).unwrap();
    assert_eq!(imp.count, 3);
    let shared = sender.page(None).unwrap()[0].id.clone();
    let open_item = sender.page(Some(&shared)).unwrap()[1].id.clone();
    sender.set_note(&open_item, "internal note").unwrap();

    assert!(sender.export_text(ExportFormat::Markdown, Some(&shared)).unwrap().contains("Open item"));
    assert!(sender.export_text(ExportFormat::PlainText, Some(&shared)).unwrap().contains("Open item"));
    assert!(sender.export_text(ExportFormat::Opml, Some(&shared)).unwrap().contains("<title>Shared</title>"));

    // Export without notes or completed descendants, then export full v1 for collaborative merge.
    let stripped_pkg = dir.path().join("stripped.flowie").to_string_lossy().into_owned();
    sender.export_package_to_path(Some(&shared), &stripped_pkg, false, false, false, "Alice").unwrap();
    let stripped_info = receiver.inspect_package_at_path(&stripped_pkg).unwrap();
    assert_eq!((stripped_info.title.as_str(), stripped_info.author.as_str(), stripped_info.node_count), ("Shared", "Alice", 2));

    let v1_path = dir.path().join("v1.flowie").to_string_lossy().into_owned();
    sender.export_package_to_path(Some(&shared), &v1_path, true, true, true, "Alice").unwrap();
    let imported = receiver.import_package_at_path(&v1_path, None, true).unwrap();
    assert_eq!(imported.count, 3);
    let again_info = receiver.inspect_package_at_path(&v1_path).unwrap();
    assert!(again_info.already_imported && again_info.update.is_none());

    // Edit on both sides to produce a conflict, plus add a new bullet on sender.
    sender.set_text(&open_item, "Open item (sender)").unwrap();
    add(&mut sender, Some(&shared), 2, "Added by sender");
    receiver.set_text(&open_item, "Open item (receiver)").unwrap();

    let v2_path = dir.path().join("v2.flowie").to_string_lossy().into_owned();
    sender.export_package_to_path(Some(&shared), &v2_path, true, true, true, "Alice").unwrap();
    let v2_info = receiver.inspect_package_at_path(&v2_path).unwrap();
    let upd = v2_info.update.expect("has update plan");
    assert_eq!((upd.added, upd.conflicts.len()), (1, 1));
    assert_eq!(
        upd.conflicts[0],
        PackageConflictView { id: open_item.clone(), mine: "Open item (receiver)".into(), theirs: "Open item (sender)".into() }
    );

    let applied = receiver.update_package_at_path(&v2_path, std::slice::from_ref(&open_item)).unwrap();
    assert!(applied.structure_changed);
    let updated_texts: Vec<String> = receiver.page(Some(&shared)).unwrap().into_iter().map(|r| r.text).collect();
    assert_eq!(updated_texts, ["Done item", "Open item (sender)", "Added by sender"]);

    // Updating is one undo step.
    receiver.undo();
    let reverted_texts: Vec<String> = receiver.page(Some(&shared)).unwrap().into_iter().map(|r| r.text).collect();
    assert_eq!(reverted_texts, ["Done item", "Open item (receiver)"]);
}

#[test]
fn mirror_kind_stays_synced_with_source_in_rows_numbered_lists_and_batch_set_kind() {
    let mut outline = Outline::in_memory();
    let src = add(&mut outline, None, 0, "Shared item");
    let mirror = outline.mirror_to(std::slice::from_ref(&src), None).unwrap().focus.unwrap().id;
    let next = add(&mut outline, None, 2, "After mirror");

    // Changing source kind to numbered updates the mirror row AND subsequent numbered ordinals.
    outline.set_kind(&src, "numbered").unwrap();
    outline.set_kind(&next, "numbered").unwrap();
    let page = outline.page(None).unwrap();
    assert_eq!(
        page.iter().map(|r| (r.kind.as_str(), r.number, r.is_mirror)).collect::<Vec<_>>(),
        [("numbered", 1, false), ("numbered", 2, true), ("numbered", 3, false)]
    );

    // Updating kind via `set_kind_many` targeting the mirror updates the source and mirror together.
    outline.set_kind_many(std::slice::from_ref(&mirror), "todo").unwrap();
    let page = outline.page(None).unwrap();
    assert_eq!(page.iter().map(|r| (r.kind.as_str(), r.number)).collect::<Vec<_>>(), [("todo", 0), ("todo", 0), ("numbered", 1)]);

    // Updating back via `set_kind` on the mirror also writes through to the source.
    outline.set_kind(&mirror, "bullet").unwrap();
    let rows = outline.rows(&[src, mirror], None).unwrap();
    assert_eq!(rows.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["bullet", "bullet"]);
}

#[test]
fn set_text_syncs_unaliased_backlink_labels_preserves_custom_aliases_and_undoes_together() {
    let mut outline = Outline::in_memory();
    let target = add(&mut outline, None, 0, "Alpha: original definition");
    let stem_ref = add(&mut outline, None, 1, &format!("See [Alpha](flowie:{target}) here"));
    let full_ref = add(&mut outline, None, 2, &format!("Full [Alpha: original definition](flowie:{target})"));
    let custom_ref = add(&mut outline, None, 3, &format!("Custom [my alias](flowie:{target})"));
    outline.set_note(&custom_ref, &format!("Note [Alpha](flowie:{target}) and [keep me](flowie:{target})")).unwrap();

    // Typing incremental edits in `target` updates unaliased stem/full links in text and note,
    // keeps custom aliases untouched, and reports updated referrers in `changed_ids`.
    outline.set_text(&target, "Bet: updated definition").unwrap();
    let out = outline.set_text(&target, "Beta: updated definition").unwrap();
    assert!(out.changed_ids.contains(&stem_ref));
    assert!(out.changed_ids.contains(&full_ref));
    assert!(out.changed_ids.contains(&custom_ref));

    assert_eq!(outline.rows(std::slice::from_ref(&stem_ref), None).unwrap()[0].text, format!("See [Beta](flowie:{target}) here"));
    assert_eq!(
        outline.rows(std::slice::from_ref(&full_ref), None).unwrap()[0].text,
        format!("Full [Beta: updated definition](flowie:{target})")
    );
    let custom_row = &outline.rows(std::slice::from_ref(&custom_ref), None).unwrap()[0];
    assert_eq!(custom_row.text, format!("Custom [my alias](flowie:{target})"));
    assert_eq!(custom_row.note, format!("Note [Beta](flowie:{target}) and [keep me](flowie:{target})"));

    // One undo reverts both the renamed target and all synced backlinks together.
    outline.undo();
    assert_eq!(outline.rows(std::slice::from_ref(&target), None).unwrap()[0].text, "Alpha: original definition");
    assert_eq!(outline.rows(std::slice::from_ref(&stem_ref), None).unwrap()[0].text, format!("See [Alpha](flowie:{target}) here"));
    assert_eq!(
        outline.rows(std::slice::from_ref(&full_ref), None).unwrap()[0].text,
        format!("Full [Alpha: original definition](flowie:{target})")
    );
    let custom_after_undo = &outline.rows(std::slice::from_ref(&custom_ref), None).unwrap()[0];
    assert_eq!(custom_after_undo.text, format!("Custom [my alias](flowie:{target})"));
    assert_eq!(custom_after_undo.note, format!("Note [Alpha](flowie:{target}) and [keep me](flowie:{target})"));
}

#[test]
fn tutorial_seeding_runs_once_and_never_reseeds_after_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("outline.sqlite");
    let mut outline = Outline::open(&db).unwrap();
    assert!(outline.should_seed_tutorial());

    let md = "- Welcome  [id:root, star]\n  - Tap a bullet\n";
    let root = outline.insert_tutorial(md, None, true);
    assert!(!outline.should_seed_tutorial());
    assert!(!outline.can_undo(), "seeding is not an undo step");
    assert_eq!(outline.untouched_tutorial().as_deref(), Some(root.as_str()));

    // Even after deleting the tutorial and reopening the database, it never reseeds automatically.
    outline.delete(&root).unwrap();
    outline.flush().unwrap();
    drop(outline);

    let reopened = Outline::open(&db).unwrap();
    assert!(!reopened.should_seed_tutorial());
}
