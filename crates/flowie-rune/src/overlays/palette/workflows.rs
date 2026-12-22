use super::*;
use crate::tests::{click, command, commit, empty, frame, key, stroke, window};
use rune::{Ime, Mods};

fn add(s: &mut State, parent: Option<&str>, title: &str) -> String {
    s.doc.create(parent, u32::MAX, title).unwrap().focus.unwrap().id
}

fn type_query(s: &mut State, query: &str, tx: &mut Tx) {
    s.overlay.query.replace_text(query);
    changed(s, tx);
}

#[test]
fn composing_in_search_fields_cannot_replace_text_or_record_a_draft() {
    let mut rt = window(empty(), (930., 670.));
    for open in ['k', 'f'] {
        command(&mut rt, open);
        commit(&mut rt, "林");
        rt.ime(Ime::Preedit("jian".into(), None, vec![]));
        frame(&mut rt);
        stroke(&mut rt, Key::Up, Mods::CMD | Mods::SHIFT);
        commit(&mut rt, "间");
        if open == 'k' {
            assert_eq!(rt.state.overlay.query.text, "林间");
        } else {
            assert_eq!(rt.state.filter, "林间");
        }
        key(&mut rt, Key::Escape);
        assert!(rt.state.prefs.recent_searches.is_empty());
    }
}

#[test]
fn a_filtered_template_insertion_exposes_only_temporary_context_and_undo_keeps_the_filter() {
    let mut s = empty();
    let template = add(&mut s, None, "日报");
    add(&mut s, Some(&template), "计划");
    add(&mut s, Some(&template), "小结");
    s.doc.set_template(&template, true).unwrap();
    let at = add(&mut s, None, "周一 #工作");
    s.refresh(true);
    s.search_outline("#工作".into(), &mut Tx::default());
    let mut rt = window(s, (940., 720.));
    rt.update(|s, tx| s.focus(&at, false, None, tx));
    frame(&mut rt);
    commit(&mut rt, " /日报");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["周一 #工作 ", "计划", "小结"]);
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[1].id));
    command(&mut rt, 'z');
    assert_eq!(rt.state.filter, "#工作");
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.raw(&at, false), Some("周一 #工作 /日报"));
}

#[test]
fn source_picker_rejects_self_ancestors_and_indirect_mirror_cycles() {
    let mut s = empty();
    let project = add(&mut s, None, "Parent");
    let at = add(&mut s, Some(&project), "Target");
    let shared = add(&mut s, None, "Contains parent");
    s.doc.mirror_to(std::slice::from_ref(&project), Some(&shared)).unwrap();
    let direct = add(&mut s, None, "Allowed");
    s.refresh(true);
    let mut tx = Tx::default();
    s.focus(&at, false, Some((0, 6)), &mut tx);
    Action::InsertMirror.run(&mut s, &mut tx);
    for query in ["Target", "Parent", "Contains parent"] {
        type_query(&mut s, query, &mut tx);
        assert!(result_items(&s).is_empty(), "{query}");
    }
    type_query(&mut s, "Allowed", &mut tx);
    submit(&mut s, &mut tx);
    assert_eq!(s.raw(&at, false), Some("Target"));
    let id = s.editing.as_deref().unwrap().parse().unwrap();
    assert_eq!(s.doc.ws.tree.source(id).to_string(), direct);
    assert_eq!(s.doc.ws.tree.parent(id).to_string(), project);
    s.undo(&mut tx);
    assert_eq!(s.raw(&at, false), Some("Target"));
    assert!(!s.doc.ws.tree.contains(id));
}

#[test]
fn legacy_preferences_and_local_history_do_not_change_synced_searches() {
    let prefs: crate::Prefs = serde_json::from_str(r#"{"recent":["existing"],"font_size":18.0}"#).unwrap();
    assert!(prefs.recent_searches.is_empty());
    assert_eq!(prefs.recent, ["existing"]);
    let mut s = empty();
    s.doc.ws.set_pref("saved_searches", "is:todo\n#项目");
    s.toggle_saved_search("  is:template  ");
    s.toggle_saved_search("a\nb");
    assert_eq!(s.doc.saved_searches(), ["is:todo", "#项目", "is:template"]);
    for n in 0..16 {
        s.remember_search(&format!("项目 {n}"));
    }
    assert_eq!(s.prefs.recent_searches.len(), 12);
    s.remember_search("  项目 7  ");
    assert_eq!(&s.prefs.recent_searches[..2], ["项目 7", "项目 15"]);
    assert_eq!(s.prefs.recent_searches.len(), 12);
    let restored: crate::Prefs = serde_json::from_str(&serde_json::to_string(&s.prefs).unwrap()).unwrap();
    assert_eq!(restored.recent_searches, s.prefs.recent_searches);
    s.clear_search_history();
    assert!(s.prefs.recent_searches.is_empty());
    assert_eq!(s.doc.saved_searches(), ["is:todo", "#项目", "is:template"]);
    s.toggle_saved_search("#项目");
    assert_eq!(s.doc.saved_searches(), ["is:todo", "is:template"]);
}

#[test]
fn draft_queries_cancel_cleanly_and_stars_preserve_the_highlighted_page() {
    let mut s = empty();
    let id = add(&mut s, None, "雨林🌲");
    s.refresh(true);
    let mut rt = window(s, (980., 700.));
    command(&mut rt, 'f');
    commit(&mut rt, "雨");
    key(&mut rt, Key::Escape);
    command(&mut rt, 'k');
    commit(&mut rt, "草稿");
    key(&mut rt, Key::Escape);
    assert!(rt.state.prefs.recent_searches.is_empty());
    command(&mut rt, 'k');
    commit(&mut rt, "雨林");
    click(&mut rt, "palette-save");
    assert_eq!(rt.state.doc.saved_searches(), ["雨林"]);
    assert_eq!(result_items(&rt.state)[rt.state.overlay.cursor].key, format!("palette-bullet-{id}"));
    assert!(rt.state.prefs.recent_searches.is_empty());
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.root.as_deref(), Some(id.as_str()));
    assert_eq!(rt.state.prefs.recent_searches, ["雨林"]);
    command(&mut rt, 'k');
    assert_eq!(result_items(&rt.state).iter().filter(|r| r.title == "雨林").count(), 1);
    click(&mut rt, "palette-star-0");
    assert!(rt.state.overlay.visible());
    assert!(rt.state.doc.saved_searches().is_empty());
    click(&mut rt, "palette-clear-history");
    assert!(rt.state.prefs.recent_searches.is_empty());
    assert_eq!(rt.state.root.as_deref(), Some(id.as_str()));
}

#[test]
fn confirmed_find_and_saved_global_search_preserve_back_navigation() {
    let mut s = empty();
    let page = add(&mut s, None, "项目");
    add(&mut s, Some(&page), "雨林 #自然");
    add(&mut s, None, "山地 #自然");
    s.refresh(true);
    s.go(Some(page.clone()), &mut Tx::default());
    let mut rt = window(s, (980., 700.));
    command(&mut rt, 'f');
    commit(&mut rt, "#自然");
    click(&mut rt, "find-save");
    assert_eq!(rt.state.doc.saved_searches(), ["#自然"]);
    assert!(rt.state.prefs.recent_searches.is_empty());
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.prefs.recent_searches, ["#自然"]);
    assert_eq!(rt.state.rows.len(), 1);
    command(&mut rt, 'k');
    key(&mut rt, Key::Enter);
    assert!(rt.state.root.is_none());
    assert_eq!(rt.state.filter, "#自然");
    assert_eq!(rt.state.rows.len(), 3);
    rt.update(|s, tx| s.move_history(true, tx));
    frame(&mut rt);
    assert_eq!(rt.state.root, Some(page));
    assert_eq!(rt.state.filter, "#自然");
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.prefs.recent_searches, ["#自然"]);
}

#[test]
fn template_abbreviations_win_over_commands_expand_dates_and_undo_as_one_edit() {
    let mut s = empty();
    let template = add(&mut s, None, "源条目");
    let first = add(&mut s, Some(&template), "{{date}} {{weekday}}");
    s.doc.set_note(&first, "{{query is:template}}").unwrap();
    let slot = add(&mut s, Some(&template), "");
    s.doc.set_kind(&slot, "todo").unwrap();
    let at = add(&mut s, None, "");
    s.doc.ws.set_pref("templates", &format!("{template}\t自定义\tTOdo"));
    s.refresh(true);
    let mut rt = window(s, (980., 700.));
    rt.update(|s, tx| s.focus(&at, false, None, tx));
    frame(&mut rt);
    commit(&mut rt, "、todo");
    key(&mut rt, Key::Enter);
    let raw = rt.state.raw(&at, false).unwrap();
    assert!(raw.contains("星期") && !raw.contains("{{date}}"), "{raw}");
    assert_eq!(rt.state.raw(&at, true), Some("{{query is:template}}"));
    let focused = rt.state.editing.as_deref().unwrap();
    assert_ne!(focused, slot);
    assert_eq!(rt.state.raw(focused, false), Some(""));
    assert_eq!(rt.state.rows.len(), 5);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&at, false), Some("、todo"));
    assert_eq!(rt.state.rows.len(), 4);
    command(&mut rt, 'y');
    assert_eq!(rt.state.rows.len(), 5);
    assert_eq!(rt.state.doc.ws.pref("templates"), Some(format!("{template}\t自定义\tTOdo").as_str()));
}

#[test]
fn template_manager_edits_legacy_metadata_and_filter_membership_without_undo_steps() {
    let mut s = empty();
    let template = add(&mut s, None, "条目原名");
    let at = add(&mut s, None, "前🌲后");
    s.refresh(true);
    let mut tx = Tx::default();
    s.open(Panel::Row(template.clone()), &mut tx);
    Action::ToggleTemplate.run(&mut s, &mut tx);
    assert_eq!(s.doc.ws.pref("templates"), Some(template.as_str()));
    Action::Templates.run(&mut s, &mut tx);
    submit(&mut s, &mut tx);
    assert!(matches!(s.overlay.panel, Some(Panel::EditTemplate(..))));
    s.overlay.query.replace_text(" 日 录 ");
    s.overlay.template_abbr.replace_text("、日 记");
    let mut rt = window(s, (960., 680.));
    click(&mut rt, "template-save");
    assert_eq!(rt.state.doc.ws.pref("templates"), Some(format!("{template}\t日 录\t日记").as_str()));
    key(&mut rt, Key::Escape);
    rt.update(|s, tx| {
        s.focus(&at, false, Some((1, 3)), tx);
        Action::InsertTemplate.run(s, tx);
        type_query(s, "/日记", tx);
    });
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.raw(&at, false), Some("前条目原名后"));
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&at, false), Some("前🌲后"));
    rt.update(|s, tx| {
        s.search_outline("is:template".into(), tx);
        assert_eq!(s.rows.len(), 1);
        assert_eq!(s.rows[0].id, template);
        s.open(Panel::Row(template.clone()), tx);
        Action::ToggleTemplate.run(s, tx);
        assert!(s.rows.is_empty());
        s.redo(tx);
        assert_eq!(s.doc.bullet(&at).unwrap().text, "前条目原名后");
    });
}

#[test]
fn mirror_picker_escapes_without_erasing_the_slash_and_rejects_stale_sources() {
    let mut s = empty();
    let source = add(&mut s, None, "共享目标");
    let at = add(&mut s, None, "");
    s.refresh(true);
    let mut rt = window(s, (1050., 690.));
    rt.update(|s, tx| s.focus(&at, false, None, tx));
    frame(&mut rt);
    commit(&mut rt, "/mirror");
    key(&mut rt, Key::Enter);
    assert!(rt.find("source-palette").is_some());
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.raw(&at, false), Some("/mirror"));
    key(&mut rt, Key::Backspace);
    commit(&mut rt, "r");
    key(&mut rt, Key::Enter);
    commit(&mut rt, "共享");
    key(&mut rt, Key::Enter);
    let mirror = rt.state.editing.clone().unwrap();
    assert_ne!(mirror, at);
    assert_eq!(rt.state.doc.ws.tree.source(mirror.parse().unwrap()).to_string(), source);
    assert_eq!(rt.state.rows.len(), 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&at, false), Some("/mirror"));
    rt.update(|s, tx| {
        s.insert_from_slash((0, 7), None, tx);
        type_query(s, "共享", tx);
        assert_eq!(result_items(s).len(), 1);
        s.overlay.query.ime(&Ime::Preedit("x".into(), None, vec![]));
        submit(s, tx);
        assert!(s.overlay.visible());
        s.overlay.query.cancel_composition();
        s.doc.delete(&source).unwrap();
        submit(s, tx);
        assert!(s.toast.is_some());
        assert_eq!(s.doc.bullet(&at).unwrap().text, "/mirror");
    });
}
