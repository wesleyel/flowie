use super::*;
use crate::tests::{click, commit, empty, frame, window};
use flowie_core::tree::virtual_id;
use rune::Ime;

struct Outline {
    s: State,
    page: NodeId,
    child: NodeId,
    grandchild: NodeId,
    leaf: NodeId,
    mirror: NodeId,
    trash: NodeId,
    removed: NodeId,
}

fn outline() -> Outline {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let parent = tree.create_at(ROOT, 0, "父项");
    let page = tree.create_at(parent, 0, "页面");
    let child = tree.create_at(page, 0, "子项");
    let grandchild = tree.create_at(child, 0, "孙项");
    let leaf = tree.create_at(grandchild, 0, "末项");
    let done = tree.create_at(page, 1, "已完成");
    tree.set_completed(done, true);
    tree.set_collapsed(parent, true);
    tree.set_collapsed(grandchild, true);
    let mirror = tree.create_mirror(page, ROOT, 1).unwrap();
    let trash = tree.create_at(ROOT, 2, "已删除");
    let removed = tree.create_at(trash, 0, "原子项");
    tree.trash(trash);
    tree.take_journal();
    s.prefs.hide_completed = true;
    s.doc.set_hide_completed(true);
    s.refresh(true);
    Outline { s, page, child, grandchild, leaf, mirror, trash, removed }
}

fn open(s: &mut State, id: NodeId, suffix: &str, expected: &[NodeId]) {
    let url = format!("flowie://node/{id}{suffix}");
    incoming(s, &url, &mut Tx::default());
    assert_eq!(s.root, Some(id.to_string()));
    assert!(s.filter.is_empty());
    assert_eq!(s.page_scroll, 0.);
    assert_eq!(s.rows.len(), expected.len(), "{url}");
    for (i, row) in s.rows.iter().enumerate() {
        assert_eq!(row.id, expected[i].to_string());
        assert_eq!(s.row_by_id.get(&row.id), Some(&i));
    }
}

#[test]
fn native_links_project_exact_stored_and_mirror_pages_without_touching_folds_or_history() {
    let Outline { mut s, page, child, grandchild, leaf, mirror, trash, removed } = outline();
    let revision = s.doc.ws.tree.revision();
    open(&mut s, page, "", &[child, grandchild]);
    s.filter = "无匹配内容".into();
    s.page_scroll = 500.;
    open(&mut s, page, "?expand=all", &[child, grandchild, leaf]);
    assert!(!s.rows[1].collapsed);
    s.refresh(true);
    assert_eq!(s.rows.len(), 3);
    open(&mut s, page, "?expand=none", &[child]);
    assert!(s.rows[0].collapsed);
    open(&mut s, page, "?expand=keep", &[child, grandchild]);
    assert!(s.rows[1].collapsed);
    let a = virtual_id(mirror, child);
    let b = virtual_id(a, grandchild);
    let c = virtual_id(b, leaf);
    open(&mut s, mirror, "?expand=all", &[a, b, c]);
    let back = s.back.clone();
    for bad in [ROOT, NodeId::random(), trash, removed, a] {
        incoming(&mut s, &format!("flowie://node/{bad}?expand=none"), &mut Tx::default());
        assert_eq!(s.root, Some(mirror.to_string()));
        assert_eq!(s.rows.len(), 3);
        assert_eq!(s.back, back);
    }
    open(&mut s, mirror, "?expand=none", &[a]);
    open(&mut s, leaf, "", &[]);
    assert_eq!(s.doc.ws.tree.revision(), revision);
    assert!(s.doc.ws.tree.journal().is_empty());
    assert!(!s.doc.can_undo());
    assert!(s.doc.ws.tree.node(grandchild).collapsed);
    assert!(!s.doc.ws.tree.node(child).collapsed);
}

#[test]
fn manual_folds_undo_to_saved_rows_instead_of_the_previous_link_preview() {
    let Outline { mut s, page, child, grandchild, leaf, .. } = outline();
    let mut tx = Tx::default();
    open(&mut s, page, "?expand=all", &[child, grandchild, leaf]);
    s.collapse(&grandchild.to_string(), true, &mut tx);
    assert!(s.link_preview.is_none());
    assert_eq!(s.rows.len(), 2);
    assert!(!s.doc.can_undo());
    open(&mut s, page, "?expand=all", &[child, grandchild, leaf]);
    s.collapse(&child.to_string(), true, &mut tx);
    assert_eq!(s.rows.len(), 1);
    assert!(s.doc.ws.tree.node(child).collapsed);
    s.undo(&mut tx);
    assert_eq!(s.rows.len(), 2);
    assert!(!s.doc.can_undo());
    open(&mut s, page, "?expand=none", &[child]);
    s.show_levels(u32::MAX, &mut tx);
    assert_eq!(s.rows.len(), 3);
    assert!(s.link_preview.is_none());
    s.undo(&mut tx);
    assert_eq!(s.rows.len(), 2);
    open(&mut s, page, "?expand=none", &[child]);
    s.select(&child.to_string(), false, &mut tx);
    s.fold_selected(false, &mut tx);
    assert_eq!(s.rows.len(), 2);
    assert!(!s.doc.can_undo());
}

#[test]
fn a_markdown_link_from_mcp_opens_the_target_and_back_returns_to_the_document() {
    let Outline { mut s, page, grandchild, .. } = outline();
    let raw = format!("🌲 [查看项目](flowie://node/{page}?expand=all)");
    let id = s.doc.create(None, 0, &raw).unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (1090., 690.));
    click(&mut rt, &format!("{}-link-0", crate::edit::field(&id, false)));
    assert_eq!(rt.state.root, Some(page.to_string()));
    assert_eq!(rt.state.rows.len(), 3);
    assert!(rt.state.doc.ws.tree.node(grandchild).collapsed);
    rt.update(|s, tx| s.move_history(true, tx));
    frame(&mut rt);
    assert!(rt.state.root.is_none());
    assert_eq!(rt.state.raw(&id, false), Some(raw.as_str()));
    assert!(rt.state.link_preview.is_none());
    rt.update(|s, tx| s.move_history(false, tx));
    frame(&mut rt);
    assert_eq!(rt.state.root, Some(page.to_string()));
    assert_eq!(rt.state.rows.len(), 2);
}

#[test]
fn inline_query_cards_and_branch_arrows_use_the_same_temporary_fold_state() {
    let Outline { mut s, page, .. } = outline();
    let query = s.doc.create(Some(&page.to_string()), 0, "{{query is:todo}}").unwrap().focus.unwrap().id;
    s.refresh(true);
    let id = query.parse().unwrap();
    assert!(s.doc.ws.tree.is_inline_query(id));
    let revision = s.doc.ws.tree.revision();
    for (suffix, collapsed) in [("none", true), ("all", false), ("keep", false)] {
        incoming(&mut s, &format!("flowie://node/{page}?expand={suffix}"), &mut Tx::default());
        assert_eq!(s.rows[0].id, query);
        assert_eq!(s.rows[0].collapsed, collapsed);
        assert_eq!(s.rows[1].collapsed, collapsed);
    }
    assert_eq!(s.doc.ws.tree.revision(), revision);
}

#[test]
fn an_external_link_never_discards_an_ime_commit_or_a_dirty_formula_draft() {
    let Outline { mut s, page, .. } = outline();
    let id = s.doc.create(None, 0, "前 $x$ 后").unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (940., 690.));
    let url = format!("flowie://node/{page}?expand=all");
    rt.update(|s, tx| s.focus(&id, false, None, tx));
    frame(&mut rt);
    rt.ime(Ime::Preedit("zhong".into(), None, vec![]));
    frame(&mut rt);
    rt.update(|s, tx| incoming(s, &url, tx));
    frame(&mut rt);
    assert!(rt.state.root.is_none());
    assert!(rt.state.fields[&crate::edit::field(&id, false)].is_composing());
    commit(&mut rt, "中");
    assert_eq!(rt.state.raw(&id, false), Some("前 $x$ 后中"));
    rt.update(|s, tx| {
        s.settle();
        tx.blur();
    });
    frame(&mut rt);
    let formula = format!("{}-formula-{}", crate::edit::field(&id, false), "前 ".len());
    click(&mut rt, &formula);
    commit(&mut rt, "x+2");
    rt.update(|s, tx| incoming(s, &url, tx));
    frame(&mut rt);
    assert!(rt.state.math.is_some());
    assert!(rt.state.root.is_none());
    click(&mut rt, "math-apply");
    assert_eq!(rt.state.raw(&id, false), Some("前 $x+2$ 后中"));
    rt.update(|s, tx| incoming(s, &url, tx));
    frame(&mut rt);
    assert_eq!(rt.state.root, Some(page.to_string()));
}

#[test]
fn invalid_urls_blocked_notebooks_and_modal_input_do_not_replace_the_current_view() {
    let Outline { mut s, page, .. } = outline();
    let mut tx = Tx::default();
    let link = format!("flowie://node/{page}?expand=all");
    let id = s.rows[0].id.clone();
    s.focus(&id, false, None, &mut tx);
    let before = s.current_focus();
    for bad in [format!("{link}&action=delete"), format!("flowie://node/../{page}"), format!("file:///{page}")] {
        incoming(&mut s, &bad, &mut tx);
        assert_eq!(s.current_focus(), before);
    }
    s.blocked = true;
    incoming(&mut s, &link, &mut tx);
    assert!(s.root.is_none());
    s.blocked = false;
    s.open(crate::overlays::Panel::Search, &mut tx);
    incoming(&mut s, &link, &mut tx);
    assert!(s.overlay.visible());
    assert!(s.root.is_none());
    s.close_panel(&mut tx);
    s.bind_field(&id, false).unwrap().replace_text("尚未写回");
    incoming(&mut s, &link, &mut tx);
    assert!(s.root.is_none());
    assert_eq!(s.fields[&crate::edit::field(&id, false)].text, "尚未写回");
    assert!(s.back.is_empty());
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
#[test]
fn compact_launch_argument_is_supported_without_double_dispatching_native_url_arguments() {
    let Outline { mut s, page, .. } = outline();
    for arg in ["mcp".to_owned(), "--scene".into(), format!("flowie://node/{page}"), format!("flowie:{page}?expand=all")] {
        compact_argument(&mut s, std::ffi::OsStr::new(&arg));
        assert!(s.root.is_none());
    }
    compact_argument(&mut s, std::ffi::OsStr::new(&format!("flowie:{page}")));
    assert_eq!(s.root, Some(page.to_string()));
    assert_eq!(s.rows.len(), 2);
}
