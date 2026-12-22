use super::*;
use crate::{
    edit::field,
    tests::{click, command, commit, empty, key, window},
};
use rune::Key;
use std::rc::Rc;

#[test]
fn slash_completion_leaves_the_caret_inside_and_click_reopens_the_query() {
    for (width, slash) in [(1140., "/query"), (360., "、查询")] {
        let mut rt = window(empty(), (width, 780.));
        click(&mut rt, "add-item");
        let query = rt.state.rows[0].id.clone();
        commit(&mut rt, slash);
        key(&mut rt, Key::Enter);
        let k = field(&query, false);
        assert_eq!(rt.state.fields[&k].text, "{{query }}");
        assert_eq!(rt.state.fields[&k].focus, "{{query ".len());
        commit(&mut rt, "is:todo is:open");
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.rows.len(), 1);
        assert!(rt.state.editing.is_none());
        assert!(rt.find(&format!("query-results-{query}")).is_some());
        click(&mut rt, &format!("query-{query}"));
        commit(&mut rt, " #北岸");
        assert_eq!(rt.state.rows[0].text, "{{query is:todo is:open #北岸}}");
        key(&mut rt, Key::Escape);
        if rt.state.editing.is_some() {
            key(&mut rt, Key::Escape);
        }
        click(&mut rt, &format!("query-fold-{query}"));
        assert!(rt.state.rows[0].collapsed);
        assert!(rt.find(&format!("query-results-{query}")).is_none());
        command(&mut rt, 'z');
        assert!(!rt.state.rows[0].collapsed);
        assert!(rt.find(&format!("query-results-{query}")).is_some());
    }
}

fn dashboard(n: usize) -> (State, String, Vec<String>) {
    let mut s = empty();
    let tasks = (0..n).map(|i| format!("  - [ ] 任务 {i} #周末")).collect::<Vec<_>>().join("\n");
    s.doc.import_text(&format!("- 看板\n  - {{{{query is:todo is:open}}}}\n- 清单\n{tasks}"), None).unwrap();
    s.refresh(true);
    s.root = Some(s.rows[0].id.clone());
    let query = s.rows[1].id.clone();
    let ids = s.rows[3..].iter().map(|r| r.id.clone()).collect();
    s.refresh(true);
    (s, query, ids)
}

#[test]
fn relative_search_expires_without_requiring_a_document_edit() {
    let (mut s, owner, ids) = dashboard(1);
    assert!(!s.queries.timed(&s.doc.ws.tree));
    s.doc.set_text(&owner, "{{query is:todo changed:1m}}").unwrap();
    assert!(s.queries.timed(&s.doc.ws.tree));
    let q = owner.parse().unwrap();
    let now = now_millis();
    let mut cache = Cache::default();
    assert_eq!(&*cache.resolve(&s.doc, q, "is:todo changed:1m", now), &[ids[0].parse::<NodeId>().unwrap()]);
    assert!(cache.resolve(&s.doc, q, "is:todo changed:1m", now + 75_000).is_empty());
    s.doc.set_text(&owner, "{{query date:Tomorrow}}").unwrap();
    assert!(s.queries.timed(&s.doc.ws.tree));
    s.doc.set_text(&owner, "{{query is:open}}").unwrap();
    assert!(!s.queries.timed(&s.doc.ws.tree));
}

#[test]
fn clicking_remote_results_toggles_the_source_and_follows_its_parent() {
    let (s, owner, ids) = dashboard(3);
    let mut rt = window(s, (1080., 750.));
    let first = &ids[0];
    let check = format!("query-check-{owner}-{first}");
    click(&mut rt, &check);
    assert!(rt.state.doc.bullet(first).unwrap().completed);
    assert!(rt.find(&check).is_none());
    assert_eq!(rt.state.title(), "看板");
    command(&mut rt, 'z');
    assert!(!rt.state.doc.bullet(first).unwrap().completed);
    assert!(rt.find(&check).is_some());
    click(&mut rt, &format!("query-hit-{owner}-{first}"));
    assert_eq!(rt.state.title(), "清单");
    assert_eq!(rt.state.editing.as_ref(), Some(first));
    click(&mut rt, "back");
    assert_eq!(rt.state.title(), "看板");
}

#[test]
fn page_tracks_live_results_and_clamps_after_the_last_task() {
    let (s, owner, ids) = dashboard(PAGE_SIZE + 1);
    let mut rt = window(s, (1200., 970.));
    let last = ids.last().unwrap();
    let check = format!("query-check-{owner}-{last}");
    assert!(rt.find(&check).is_none());
    click(&mut rt, &format!("query-next-{owner}"));
    assert!(rt.find(&check).is_some());
    assert!(rt.find(&format!("query-hit-{owner}-{}", ids[0])).is_none());
    click(&mut rt, &format!("query-all-{owner}"));
    assert!(rt.find("palette-query").is_some());
    key(&mut rt, Key::Escape);
    click(&mut rt, &check);
    assert!(rt.find(&format!("query-next-{owner}")).is_none());
    assert!(rt.find(&format!("query-hit-{owner}-{}", ids[0])).is_some());
}

#[test]
fn queries_ignore_mirrors_their_own_subtree_and_other_queries_but_reuse_matches() {
    let mut s = empty();
    s.doc.import_text("- {{query #北岸}}\n  - 隐藏 #北岸\n- 原文 #北岸\n- {{query #北岸}}\n- 旁白", None).unwrap();
    s.refresh(true);
    let owner = s.rows[0].id.parse().unwrap();
    let task = s.rows[2].id.clone();
    let other = s.rows[4].id.clone();
    s.doc.mirror_to(std::slice::from_ref(&task), None).unwrap();
    let mut cache = Cache::default();
    let first = cache.resolve(&s.doc, owner, "#北岸", 0);
    assert_eq!(&*first, &[task.parse::<NodeId>().unwrap()]);
    s.doc.set_text(&other, "Another line").unwrap();
    assert!(Rc::ptr_eq(&first, &cache.resolve(&s.doc, owner, "#北岸", 10)));
    s.doc.set_note(&other, "#北岸").unwrap();
    assert_eq!(cache.resolve(&s.doc, owner, "#北岸", 15).len(), 2);
    s.doc.set_template(&other, true).unwrap();
    assert_eq!(&*cache.resolve(&s.doc, owner, "is:template", 16), &[other.parse::<NodeId>().unwrap()]);
    s.doc.set_template(&other, false).unwrap();
    assert!(cache.resolve(&s.doc, owner, "is:template", 17).is_empty());
}

#[test]
fn explicit_done_search_overrides_hidden_tasks_and_stale_presses_cannot_toggle_them() {
    let (mut s, query, ids) = dashboard(2);
    let q = query.parse().unwrap();
    let first = ids[0].parse().unwrap();
    let task = Task { document: s.doc.ws.tree.instance_id(), id: first, checked: false };
    let mut cache = Cache::default();
    s.doc.set_hide_completed(true);
    s.doc.set_completed(&ids[0], true).unwrap();
    task.toggle(&mut s, &mut Tx::default());
    assert!(s.doc.bullet(&ids[0]).unwrap().completed);
    assert_eq!(cache.resolve(&s.doc, q, "is:todo", 2).len(), 1);
    assert_eq!(&*cache.resolve(&s.doc, q, "is:todo is:done", 3), &[first]);
    Task { checked: true, ..task }.toggle(&mut s, &mut Tx::default());
    assert!(!s.doc.bullet(&ids[0]).unwrap().completed);
    s.doc.set_kind(&ids[0], "bullet").unwrap();
    task.toggle(&mut s, &mut Tx::default());
    assert!(!s.doc.bullet(&ids[0]).unwrap().completed);
}
