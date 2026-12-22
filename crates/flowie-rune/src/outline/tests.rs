use super::*;
use crate::storage::Storage;
use flowie_doc::api::Outline;
use rune::{Env, Runtime};

pub(super) fn fixture(source: &str) -> State {
    let mut s = State::new(Storage::default(), Outline::in_memory(), false);
    s.prefs.sidebar = false;
    s.prefs.font_size = BASE;
    s.doc.import_text(source, None).unwrap();
    s.refresh(true);
    s
}

pub(super) fn frame(rt: &mut Runtime<State>) {
    rt.frame(1. / 60.);
    rt.settle_all();
    rt.frame(1. / 60.);
}

pub(super) fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}")).rect
}

#[test]
fn changing_tree_guides_keeps_the_same_editor_and_tools() {
    for extra in [0, 130] {
        let s = fixture(&format!("- Root\n  - Branch\n    - Child\n{}", "- More\n".repeat(extra)));
        let id = s.rows[1].id.clone();
        let key = field(&id, false);
        let mut rt = crate::tests::window(s, (1000., 640.));
        rt.enable_key_warnings();
        rt.update(|s, tx| s.focus(&id, false, Some((3, 3)), tx));
        frame(&mut rt);
        for folded in [true, false] {
            rt.update(|s, tx| s.collapse(&id, folded, tx));
            for _ in 0..3 {
                rt.frame(1. / 60.);
                for warning in rt.key_warnings().unwrap() {
                    assert!(!warning.contains("/lines/"), "{warning}");
                }
            }
            assert_eq!(rt.presented_focus_key(), Some(key.as_str()));
            assert_eq!(rt.state.fields[&key].range(), (3, 3));
            assert!(rt.find(&format!("row-more-{id}")).is_some());
        }
        crate::tests::commit(&mut rt, "字");
        assert_eq!(rt.state.rows[1].text, "Bra字nch");
    }
}

#[test]
fn controls_and_query_pill_leave_the_editor_clear_on_touch_and_desktop() {
    for (width, size, rail) in [(320., 22., false), (375., 14., false), (760., 22., true), (1150., 15., true)] {
        let mut s = fixture("- ## Section\n  - [x] One\n  - [ ] Two\n- {{query}}");
        s.prefs.font_size = size;
        s.prefs.sidebar = rail;
        let section = s.rows[0].id.clone();
        let query = s.rows[3].id.clone();
        let mut rt = Runtime::new(s, crate::view, (width, 680.), Env::new(true, 1.));
        frame(&mut rt);
        let [fx, _, fw, _] = rect(&rt, &format!("fold-{section}"));
        let [mx, _, mw, _] = rect(&rt, &format!("marker-{section}"));
        let [x, _, w, _] = rect(&rt, &field(&section, false));
        assert!(fx + fw <= mx && mx + mw <= x && w >= size * 6., "overlap on {width}pt");
        if width >= 375. {
            let [px, _, pw, _] = rect(&rt, &format!("progress-{section}"));
            assert!(x + w <= px + 0.5 && px + pw <= width, "progress collided on {width}pt");
        }
        let marker = rt.find(&format!("marker-{query}")).unwrap();
        let pill = rt.find(&format!("query-fold-{query}")).unwrap();
        assert!((marker.1 - pill.1).abs() <= 1., "query centre on {width}pt");
        rt.click(&format!("fold-{section}"));
        frame(&mut rt);
        let [x, _, w, _] = rect(&rt, &field(&section, false));
        let [px, _, pw, _] = rect(&rt, &format!("show-{section}"));
        assert!(x + w <= px + 0.5 && px + pw <= width, "fold badge collided on {width}pt");
    }
}

#[test]
fn drag_after_a_visually_clamped_branch_preserves_the_requested_level() {
    for delta in [0u16, 1] {
        let mut tree = String::from("- Move me\n");
        for depth in 0..=10 {
            tree.push_str(&format!("{}- Row {depth}\n", "  ".repeat(depth)));
        }
        let s = fixture(&tree);
        let from = s.rows[0].id.clone();
        let last = s.rows.last().unwrap().id.clone();
        let grid = Metrics::new(320., 940., true, true, false).outline_grid(s.prefs.font_size);
        assert!(grid.last < 10);
        let mut rt = Runtime::new(s, crate::view, (320., 940.), Env::new(true, 1.));
        frame(&mut rt);
        let (x, y) = rt.find(&format!("marker-{from}")).unwrap();
        let (mx, my) = rt.find(&format!("marker-{last}")).unwrap();
        let target = (mx + f32::from(delta) * grid.step, my + 10.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        frame(&mut rt);
        for step in 1..=8 {
            let t = step as f32 / 8.;
            rt.pointer_move(x + (target.0 - x) * t, y + (target.1 - y) * t);
            frame(&mut rt);
        }
        rt.pointer_up(target.0, target.1);
        frame(&mut rt);
        let moved = rt.state.rows.last().unwrap();
        assert_eq!(moved.id, from);
        assert_eq!(moved.depth, 10 + delta);
    }
}

#[test]
fn selected_outline_is_one_unbroken_wash_through_headings_notes_and_indents() {
    for (width, scale, compact) in [(1060., 1., false), (760., 1.25, true), (360., 1.5, false)] {
        let mut s = fixture("- First\n  - Nested\n- ## Section\n  - [ ] Task");
        let child = s.rows[1].id.clone();
        s.doc.set_note(&child, "A note\non two lines").unwrap();
        s.refresh(true);
        s.prefs.compact = compact;
        s.prefs.dark = compact;
        let mut rt = Runtime::new(s, crate::view, (width, 650.), Env::new(true, scale));
        frame(&mut rt);
        let before = rt.find(&field(&child, false)).unwrap();
        rt.update(State::select_all_rows);
        frame(&mut rt);
        assert_eq!(rt.find(&field(&child, false)), Some(before));
        let pixels = rt.capture_subtree_pixels("lines").unwrap();
        pixels
            .with_rgba(|w, h, rgba| {
                let alpha = |x, y| rgba[((y * w + x) * 4 + 3) as usize];
                let wash = alpha(2, 12);
                assert!(wash > 0);
                assert_eq!(alpha(0, 0), 0);
                assert_eq!(alpha(w - 1, h - 1), 0);
                for y in 9..h - 9 {
                    for x in [1, w - 2] {
                        assert!(alpha(x, y).abs_diff(wash) <= 1, "visible seam at {x}, {y} on {width}pt");
                    }
                }
            })
            .expect("headless RGBA pixels");
    }
}

#[test]
fn selection_runs_use_visible_neighbours_even_beyond_the_virtual_viewport() {
    let mut s = fixture(&"- Line\n".repeat(128));
    assert!(s.virtualized());
    let mut tx = Tx::default();
    s.select_all_rows(&mut tx);
    for i in [2, 4] {
        s.select(&s.rows[i].id.clone(), false, &mut tx);
    }
    assert_eq!(selection_corners(&s, 0), [5., 5., 0., 0.]);
    assert_eq!(selection_corners(&s, 1), [0., 0., 5., 5.]);
    assert_eq!(selection_corners(&s, 3), [5.; 4]);
    assert_eq!(selection_corners(&s, 5), [5., 5., 0., 0.]);
    assert_eq!(selection_corners(&s, 110), [0.; 4]);
    assert_eq!(selection_corners(&s, 127), [0., 0., 5., 5.]);
    let mut rt = Runtime::new(s, crate::view, (940., 520.), Env::new(true, 1.));
    frame(&mut rt);
    let nodes = rt.elements();
    let rows: Vec<_> = nodes.iter().filter(|e| e.role == "treeitem" && !e.exiting).collect();
    assert!(rows.len() >= 7 && rows.len() < 128);
    assert!(rows[1].item_selected && !rows[2].item_selected && rows[3].item_selected);
    let last = rows.last().unwrap();
    assert!(last.item_selected && last.radius == 0.);
}

#[test]
fn headings_have_independent_fold_and_zoom_targets_on_the_same_grid_as_leaves() {
    for (width, size) in [(1024., 15.), (320., 22.)] {
        let mut s = fixture("- ## Section\n  - Child\n- Leaf");
        s.prefs.font_size = size;
        let parent = s.rows[0].id.clone();
        let leaf = s.rows[2].id.clone();
        let mut rt = Runtime::new(s, crate::view, (width, 640.), Env::new(true, 1.));
        frame(&mut rt);
        let fold = format!("fold-{parent}");
        let marker = format!("marker-{parent}");
        let dot = rt.find(&marker).unwrap();
        assert!(rt.find(&fold).unwrap().0 < dot.0);
        assert_eq!(rt.find(&format!("marker-{leaf}")).unwrap().0, dot.0);
        rt.click(&fold);
        frame(&mut rt);
        assert!(rt.state.rows[0].collapsed && rt.state.rows.len() == 2);
        assert_eq!(rt.find(&marker), Some(dot));
        rt.click(&marker);
        frame(&mut rt);
        assert_eq!(rt.state.root.as_ref(), Some(&parent));
    }
}

#[test]
fn deep_drop_bands_match_their_guides_at_every_text_size() {
    for width in [320., 375., 580., 920.] {
        let narrow = width < 760.;
        let m = Metrics::new(width, 700., narrow, narrow, false);
        for size in 14..=22 {
            let grid = m.outline_grid(size as f32);
            assert!(grid.body_width(u16::MAX) >= 6. * size as f32);
            for above in [0, 1, grid.last, grid.last + 1, 55] {
                for depth in 0..=above + 1 {
                    assert_eq!(grid.drop_depth(above, grid.drop_axis(above, depth)), depth);
                }
            }
        }
    }
}
