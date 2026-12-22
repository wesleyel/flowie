use super::*;
use crate::tests::{command, commit, empty, key, window};
use flowie_core::ROOT;
use rune::Key;

fn filter(index: &mut RowIndex, doc: &mut Outline, raw: &str) -> Vec<RowView> {
    index.page(doc, None, Some(raw), None, Arc::default()).unwrap()
}

#[test]
fn widening_narrowing_and_edits_rebuild_the_right_keys() {
    let mut doc = Outline::in_memory();
    doc.import_text("- Plans\n  - beach\n  - bear\n  - bean\n- Heard\n  - beachside", None).unwrap();
    let mut index = RowIndex::default();
    let all = filter(&mut index, &mut doc, "");
    assert_eq!(all, doc.page(None).unwrap());
    assert_eq!(index.len(), all.len());
    for (i, r) in all.iter().enumerate() {
        assert_eq!(index.get(&r.id), Some(&i));
    }
    for term in ["bea", "beac", "beach", "beachside", "be", "bear"] {
        let rows = filter(&mut index, &mut doc, term);
        let full = filter(&mut RowIndex::default(), &mut doc, term);
        assert_eq!(rows, full, "{term}");
        assert_eq!(index.len(), rows.len());
        let hits: Vec<_> = rows.iter().enumerate().filter_map(|(i, r)| r.text.contains(term).then_some(i)).collect();
        assert_eq!(index.matches(&doc, None, &doc.parse_query(term)), Some(hits.as_slice()));
        assert!(index.matches(&doc, Some(&all[0].id), &doc.parse_query(term)).is_none());
    }
    assert!(!index.contains_key(&all[1].id));
    doc.set_text(&all[1].id, "bears").unwrap();
    assert!(index.matches(&doc, None, &doc.parse_query("bear")).is_none());
    assert_eq!(filter(&mut index, &mut doc, "bears")[1].id, all[1].id);
    assert!(index.page(&mut doc, Some("invalid"), None, None, Arc::default()).is_err());
    assert_eq!(index.len(), 0);
}

#[test]
fn dynamic_queries_and_transient_context_cannot_leak_into_refinement() {
    let mut doc = Outline::in_memory();
    doc.import_text("- topic\n  - extra\n  - topical\n- topical two", None).unwrap();
    let mut index = RowIndex::default();
    let all = filter(&mut index, &mut doc, "");
    let topic = all[0].id.parse::<NodeId>().unwrap();
    let expanded = Arc::new(HashSet::from([topic]));
    let open = index.page(&mut doc, None, Some("topic"), None, expanded).unwrap();
    assert_eq!(open.len(), 4);
    assert!(!open[0].collapsed);
    assert_eq!(index.matches(&doc, None, &doc.parse_query("topic")).unwrap(), [0, 2, 3]);
    assert!(index.search.as_ref().unwrap().seed.is_none());
    let kept = index.page(&mut doc, None, Some("topical"), Some(&all[1].id), Arc::default()).unwrap();
    assert_eq!(kept.len(), 4);
    assert_eq!(index.matches(&doc, None, &doc.parse_query("topical")).unwrap(), [2, 3]);
    let narrowed = filter(&mut index, &mut doc, "topical");
    assert_eq!(narrowed.len(), 3);
    assert!(narrowed[0].collapsed);
    assert_eq!(index.matches(&doc, None, &doc.parse_query("topical")).unwrap(), [1, 2]);

    let revision = doc.ws.tree.revision();
    assert!(filter(&mut index, &mut doc, "is:template").is_empty());
    doc.ws.set_pref("templates", &all[0].id);
    assert_eq!(doc.ws.tree.revision(), revision);
    assert!(index.matches(&doc, None, &doc.parse_query("is:template")).is_none());
    assert_eq!(filter(&mut index, &mut doc, "is:template topic")[0].id, all[0].id);
    filter(&mut index, &mut doc, "-changed:1m");
    assert!(index.matches(&doc, None, &doc.parse_query("-changed:1m")).is_none());
}

#[test]
fn virtual_row_keys_stay_distinct_from_the_same_source_on_the_page() {
    let mut doc = Outline::in_memory();
    doc.import_text("- branch\n  - child", None).unwrap();
    let branch = doc.ws.tree.children(ROOT)[0];
    let mirror = doc.ws.tree.create_mirror(branch, ROOT, 1).unwrap();
    doc.ws.tree.set_collapsed(mirror, false);
    let mut index = RowIndex::default();
    let all = filter(&mut index, &mut doc, "");
    assert_eq!(all.len(), 4);
    assert_eq!(all[1].text, all[3].text);
    assert_ne!(all[1].id, all[3].id);
    assert_eq!(index.get(&all[1].id), Some(&1));
    assert_eq!(index.get(&all[3].id), Some(&3));
    let root = mirror.to_string();
    let zoom = index.page(&mut doc, Some(&root), Some("child"), None, Arc::default()).unwrap();
    assert_eq!(zoom[0].id, all[3].id);
    assert_eq!(index.get(&all[3].id), Some(&0));
    assert!(!index.contains_key(&all[1].id));
}

#[test]
fn find_shortcuts_use_narrowed_hits_and_escape_restores_the_original_index() {
    let mut state = empty();
    state.doc.import_text("- 计划\n  - 周一\n  - 周五早晨\n- 其他\n  - 周五傍晚", None).unwrap();
    state.refresh(true);
    let mut rt = window(state, (1024., 660.));
    command(&mut rt, 'f');
    commit(&mut rt, "周");
    assert_eq!(rt.state.rows.len(), 5);
    commit(&mut rt, "五");
    assert_eq!(rt.state.rows.len(), 4);
    command(&mut rt, 'g');
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[1].id));
    command(&mut rt, 'f');
    command(&mut rt, 'a');
    commit(&mut rt, "周五傍");
    assert_eq!(rt.state.rows.len(), 2);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.filter, "周五");
    assert_eq!(rt.state.rows.len(), 4);
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[1].id));
    command(&mut rt, 'g');
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[3].id));
}

#[test]
fn filtering_and_zoom_move_unchanged_text_and_restore_saved_folds() {
    let mut s = empty();
    s.doc.import_text("- folder\n  - exact hit\n  - extra\n- second", None).unwrap();
    s.refresh(true);
    let folder = s.rows[0].id.clone();
    let hit = s.rows[1].id.clone();
    let buffer = s.rows[1].text.as_ptr();
    for term in ["ex", "exact", "", "exact"] {
        s.filter = term.into();
        s.refresh(false);
        assert_eq!(s.rows[1].id, hit);
        assert_eq!(s.rows[1].text.as_ptr(), buffer);
        assert_eq!(s.rows[0].collapsed, !term.is_empty());
    }
    s.filter.clear();
    s.root = Some(folder.clone());
    s.refresh(false);
    assert_eq!(s.rows[0].text.as_ptr(), buffer);
    assert_eq!(s.rows, s.doc.page(Some(&folder)).unwrap());
    s.root = None;
    s.refresh(false);
    assert_eq!(s.rows, s.doc.page(None).unwrap());
    assert_eq!(s.rows[1].text.as_ptr(), buffer);
    s.doc.set_collapsed(&folder, true).unwrap();
    s.refresh(true);
    assert_eq!(s.rows, s.doc.page(None).unwrap());
    assert!(!s.row_by_id.contains_key(&hit));
    s.doc.set_collapsed(&folder, false).unwrap();
    s.refresh(true);
    assert_eq!(s.rows, s.doc.page(None).unwrap());
    assert_eq!(s.row_by_id.get(&hit), Some(&1));
}

#[test]
fn changing_text_numbering_or_document_cannot_transfer_stale_buffers() {
    let mut s = empty();
    s.doc.import_text("- initial\n- second\n- third", None).unwrap();
    s.refresh(true);
    let ids: Vec<_> = s.rows.iter().map(|r| r.id.clone()).collect();
    for id in &ids {
        s.doc.set_kind(id, "numbered").unwrap();
    }
    s.doc.set_note(&ids[1], "长备注\n新的内容").unwrap();
    s.doc.set_completed(&ids[0], true).unwrap();
    s.refresh(true);
    assert_eq!(s.rows, s.doc.page(None).unwrap());
    assert_eq!(s.rows[1].number, 2);
    s.doc.set_hide_completed(true);
    s.refresh(false);
    assert_eq!(s.rows[0].number, 1);
    assert_eq!(s.rows, s.doc.page(None).unwrap());
    s.doc.set_text(&ids[1], "modified").unwrap();
    s.refresh(true);
    assert_eq!(s.tree[s.nav_by_id[&ids[1]]].title, "modified");
    assert_eq!(s.rows[0].text, "modified");
    s.doc = Outline::in_memory();
    s.doc.import_text("- replacement", None).unwrap();
    s.refresh(true);
    assert_eq!(s.rows, s.doc.page(None).unwrap());
    assert_eq!(s.tree.len(), 1);
    for id in &ids {
        assert!(s.nav_by_id.get(id).is_none() && !s.row_by_id.contains_key(id));
    }
}

#[test]
fn navigation_slots_track_gaps_trailing_folds_and_zoom_without_stale_rows() {
    let mut s = empty();
    s.doc.import_text("- prefix\n- book\n  - one\n    - first\n  - two\n  - three\n    - last\n- suffix\n  - tail", None).unwrap();
    s.refresh(true);
    let ids: Vec<_> = s.rows.iter().map(|r| r.id.clone()).collect();
    let check = |s: &mut crate::State| {
        s.refresh(true);
        let expected = s.doc.page(s.root.as_deref()).unwrap();
        assert_eq!(s.rows, expected);
        assert_eq!(s.rows.len(), s.row_by_id.len());
        for id in &ids {
            assert_eq!(s.row_by_id.get(id).copied(), expected.iter().position(|r| r.id == *id));
        }
    };
    check(&mut s);
    for i in [7, 5, 2] {
        s.doc.set_collapsed(&ids[i], true).unwrap();
        check(&mut s);
    }
    s.root = Some(ids[1].clone());
    check(&mut s);
    s.doc.set_hide_completed(true);
    s.doc.set_completed(&ids[2], true).unwrap();
    check(&mut s);
    s.root = Some(ids[7].clone());
    check(&mut s);
    s.root = Some(ids[8].clone());
    check(&mut s);
    s.root = None;
    s.doc.set_hide_completed(false);
    for i in [2, 5, 7] {
        s.doc.set_collapsed(&ids[i], false).unwrap();
        check(&mut s);
    }
}

#[test]
fn dense_and_sparse_search_indices_drop_filtered_items_and_virtual_keys() {
    let mut s = empty();
    s.doc.import_text("- topic\n  - rare\n  - label a\n  - label b\n  - label c\n  - label d\n  - label e\n  - label f\n  - label g\n  - label h\n  - label i", None).unwrap();
    s.refresh(true);
    let all = s.rows.clone();
    for term in ["label", "label c", "missing", "", "rare", "label"] {
        s.filter = term.into();
        s.refresh(false);
        for r in &all {
            assert_eq!(s.row_by_id.get(&r.id).copied(), s.rows.iter().position(|candidate| r.id == candidate.id));
        }
    }
    s.filter.clear();
    let parent = all[0].id.parse().unwrap();
    let mirror = s.doc.ws.tree.create_mirror(parent, ROOT, 1).unwrap();
    s.doc.ws.tree.set_collapsed(mirror, false);
    s.refresh(true);
    assert_eq!(s.rows, s.doc.page(None).unwrap());
    let virtual_id = s.rows.last().unwrap().id.clone();
    assert_ne!(virtual_id, all.last().unwrap().id);
    for (i, r) in s.rows.iter().enumerate() {
        assert_eq!(s.row_by_id.get(&r.id), Some(&i));
    }
    s.doc.ws.tree.trash(mirror);
    s.refresh(true);
    assert_eq!(s.rows, all);
    assert!(!s.row_by_id.contains_key(&virtual_id));
}

/// Compare with the document's independent projection, including match roles,
/// unshortened text, numbering, images and the search-local fold controls.
fn check_projection(s: &mut crate::State, term: &str) {
    s.filter = term.into();
    s.refresh(false);
    let root = s.root.as_deref();
    let query = s.doc.parse_query(term);
    let records = s.doc.page_projection(root, Some(query.clone()), s.editing.as_deref(), s.search_expanded.clone()).unwrap();
    let mut expected = Vec::new();
    let mut hits = Vec::new();
    for (row, mut view) in s.doc.describe_rows(&records) {
        if row.role == SearchRole::Match {
            hits.push(expected.len());
        }
        if view.has_children || s.doc.ws.tree.is_inline_query(row.id) {
            view.collapsed = !s.search_expanded.contains(&row.id) && !s.search_expanded.contains(&s.doc.ws.tree.source(row.id));
        }
        assert_eq!(s.row_by_id.get(&view.id), Some(&expected.len()), "{term}");
        expected.push(view);
    }
    assert_eq!(s.rows, expected, "query: {term}");
    assert_eq!(s.row_by_id.len(), expected.len());
    if !query.has_changed_filter() && !query.is_empty() && !s.doc.ws.tree.has_mirrors() {
        assert_eq!(s.row_by_id.matches(&s.doc, root, &query), Some(hits.as_slice()), "{term}");
    }
}

#[test]
fn physical_search_and_refinement_match_document_with_raw_sources_and_scoped_parent_paths() {
    use flowie_core::BlockKind;
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    tree.create_at(ROOT, 0, "alpha 早");
    let book = tree.create_at(ROOT, 1, "book");
    let parent = tree.create_at(book, 0, "Alpha");
    tree.set_collapsed(parent, true);
    let heading = tree.create_at(parent, 0, "序章");
    tree.set_kind(heading, BlockKind::H2);
    for (i, text) in ["**alpha**\n北极", "alphabet #work/api", "alphabet 早晨"].iter().enumerate() {
        let n = tree.create_at(heading, i, text);
        tree.set_kind(n, BlockKind::Numbered);
    }
    let hidden = tree.create_at(book, 1, "alpha 早晨");
    tree.set_completed(hidden, true);
    tree.create_at(hidden, 0, "alphabet 早晨");
    let sibling = tree.create_at(book, 2, "alpha and #work");
    let note = tree.create_at(sibling, 0, "");
    tree.set_note(note, "alphabet 早晨 2024-02-29");
    let image = tree.create_at(sibling, 1, "alpha");
    let mut picture = tree.node(image).clone();
    picture.kind = BlockKind::Image;
    picture.image = format!("{}.png", "ab".repeat(32));
    tree.put(picture);
    tree.create_at(book, 3, "{{query is:todo}}");
    tree.create_at(ROOT, 2, "alphabet 早晨");
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    for hide in [false, true] {
        s.doc.set_hide_completed(hide);
        for scope in [None, Some(book), Some(parent), Some(heading), Some(note)] {
            s.root = scope.map(|id| id.to_string());
            for term in [
                "a",
                "ALPHA",
                "alphabet",
                "alphabet 早",
                "alphabet 早晨",
                "alphabet 早晨 missing",
                "alphabet 早晨 missing more",
                "北极",
                "**alpha**",
                "早",
                "早晨",
                "#work",
                "#work/api",
                "has:note",
                "has:image",
                "is:heading",
                "is:done",
                "is:done alpha",
                "-is:open",
                "alpha -alphabet",
                "date:2024",
                "date:2024-02-29",
                "query",
                "is:todo",
                "changed:1h",
            ] {
                check_projection(&mut s, term);
                let seed = s.row_by_id.search.as_ref().and_then(|search| search.seed.as_ref());
                if term == "changed:1h" {
                    assert!(seed.is_none());
                } else {
                    let Some(Seed::Slots(slots)) = seed else { panic!("missing physical seed for {term}") };
                    assert_eq!(slots.len(), s.row_by_id.hits.len());
                    for (&slot, &position) in slots.iter().zip(&s.row_by_id.hits) {
                        assert_eq!(s.tree[slot as usize].node, s.rows[position].node);
                    }
                }
            }
        }
    }
}

#[test]
fn edits_stale_navigation_templates_expansion_and_mirrors_do_not_reuse_invalid_hits() {
    let mut s = empty();
    s.doc.import_text("- section\n  - alpha\n  - unrelated\n- other\n  - more", None).unwrap();
    s.refresh(true);
    let section = s.rows[0].node;
    let extra = s.rows[2].node;
    check_projection(&mut s, "alpha");
    s.doc.ws.tree.set_note(extra, "alphabet");
    check_projection(&mut s, "alphabet");
    check_projection(&mut s, "is:template");
    s.doc.ws.set_pref("templates", &extra.to_string());
    check_projection(&mut s, "is:template alphabet");
    s.search_expanded = Arc::new(HashSet::from([section]));
    check_projection(&mut s, "section");
    assert!(s.row_by_id.search.as_ref().unwrap().seed.is_none());
    s.search_expanded = Arc::default();
    let new = s.doc.ws.tree.create_at(section, 0, "alphabet soup");
    check_projection(&mut s, "alphabet");
    assert!(matches!(s.row_by_id.search.as_ref().unwrap().seed, Some(Seed::Rows(_))));
    s.refresh(true);
    check_projection(&mut s, "alphabet soup");
    let mirror = s.doc.ws.tree.create_mirror(section, ROOT, 1).unwrap();
    s.refresh(true);
    check_projection(&mut s, "alphabet");
    s.root = Some(mirror.to_string());
    check_projection(&mut s, "alphabet");
    assert!(s.rows.iter().any(|row| row.node.is_virtual() && s.doc.ws.tree.resolve(row.node) == new));
    check_projection(&mut s, "alphabet soup");
}
