use super::*;
use crate::{State, tests::empty};

fn notebook() -> State {
    let mut s = empty();
    s.doc.import_text("- A\n  - A1\n    - a\n  - A2\n- B\n  - B1\n  - B2\n- C", None).unwrap();
    s.refresh(true);
    s
}

fn check(s: &mut State) {
    s.refresh(true);
    let mut fresh = Vec::new();
    let mut indices = Positions::default();
    NavItem::sync_order(&mut fresh, &mut indices, &s.doc.ws.tree, None);
    assert_eq!(fresh.len(), s.tree.len());
    assert_eq!(s.nav_by_id.0, indices.0);
    for (a, b) in s.tree.iter().zip(&fresh) {
        assert_eq!(a.node, b.node);
        assert_eq!(a.title.as_str(), b.title.as_str());
        assert_eq!((a.depth, a.end, a.parent()), (b.depth, b.end, b.parent()));
        assert_eq!((a.child_count, a.has_children), (b.child_count, b.has_children));
    }
    assert_eq!(s.rows, s.doc.page(s.root.as_deref()).unwrap());
}

#[test]
fn insert_remove_and_undo_reuse_titles_across_subtree_boundaries() {
    let mut s = notebook();
    let tail = s.tree.last().unwrap().clone();
    let same_label = |s: &State| std::ptr::eq(&**s.tree.last().unwrap(), &*tail);
    let first = s.tree[0].id.clone();
    for (parent, pos) in [(None, 0), (Some(&first[..]), 1), (Some(&first[..]), 99)] {
        s.doc.create(parent, pos, "**新**\nignored").unwrap();
        check(&mut s);
        assert!(same_label(&s));
        let added = s.tree.iter().find(|r| r.title == "新").unwrap().id.clone();
        s.doc.undo();
        check(&mut s);
        assert!(s.nav_by_id.get(&added).is_none());
        assert!(same_label(&s));
        s.doc.redo();
        check(&mut s);
        s.doc.delete(&added).unwrap();
        check(&mut s);
        s.doc.restore(&added).unwrap();
        check(&mut s);
        s.doc.undo();
        check(&mut s);
    }
}

#[test]
fn swapping_unequal_sibling_subtrees_preserves_absolute_parent_and_end_offsets() {
    let mut s = notebook();
    let ids: Vec<_> = s.tree.iter().map(|r| r.id.clone()).collect();
    // Nested branches followed by another root, then siblings at Home.
    for (moved, following) in [(1, 3), (0, 4), (4, 7)] {
        let start = s.nav_by_id[&ids[moved]];
        s.doc.move_down(&ids[moved], None).unwrap();
        check(&mut s);
        assert_eq!(s.nav_by_id[&ids[following]], start);
        s.doc.undo();
        check(&mut s);
        assert_eq!(s.nav_by_id[&ids[moved]], start);
        s.doc.redo();
        check(&mut s);
        s.doc.undo();
        check(&mut s);
    }
}

#[test]
fn moving_a_branch_across_its_former_ancestors_uses_post_removal_offsets() {
    let mut s = notebook();
    let ids: Vec<_> = s.tree.iter().map(|item| item.id.clone()).collect();
    let cached = s.tree[2].clone();
    // The new previous sibling of A1 is its former parent A.
    s.doc.outdent(&ids[1], None).unwrap();
    check(&mut s);
    assert_eq!(s.tree[s.nav_by_id[&ids[1]]].depth, 0);
    assert!(std::ptr::eq(&*s.tree[s.nav_by_id[&ids[2]]], &*cached));
    s.doc.indent(&ids[1]).unwrap();
    check(&mut s);
    for (row, parent) in [(1, 7), (1, 5), (5, 0), (1, 3), (7, 2)] {
        s.doc.move_to(&ids[row], Some(&ids[parent])).unwrap();
        check(&mut s);
        s.doc.undo();
        check(&mut s);
        s.doc.redo();
        check(&mut s);
    }
}

#[test]
fn split_picks_up_concurrent_label_changes_and_batched_changes_rebuild() {
    let mut s = notebook();
    let ids: Vec<_> = s.tree.iter().map(|item| item.id.clone()).collect();
    s.root = Some(ids[0].clone());
    s.doc.set_text(&ids[1], "更名\nline two").unwrap();
    s.doc.create_after(&ids[1], "插入").unwrap();
    check(&mut s);
    assert_eq!(s.tree[s.nav_by_id[&ids[1]]].title, "更名");
    s.doc.create_after(&ids[1], "another").unwrap();
    s.doc.create_after(&ids[3], "one more").unwrap();
    s.doc.move_to(&ids[4], Some(&ids[0])).unwrap();
    check(&mut s);
    s.doc.delete(&ids[4]).unwrap();
    check(&mut s);
    s.doc.undo();
    check(&mut s);
}
