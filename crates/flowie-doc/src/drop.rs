//! Where a dragged bullet lands, shared by the desktop and the native apps: the gap between
//! two rows of a page, and a depth picked by how far right the pointer is. The caller draws
//! the insertion line at that depth and, on drop, moves the bullet (`Workspace::drop_bullet`).

use flowie_core::{NodeId, NodeIdSet, Row, Tree, ROOT};

use crate::Workspace;

/// Where a dropped bullet goes: `index` among `parent`'s children, shown `depth` levels into
/// the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub parent: NodeId,
    pub index: usize,
    pub depth: u16,
}

/// Where `dragged` lands in the gap below the row `above` (its id and depth; none: the top of
/// the page at `zoom`), over a row at depth `below` (none: the end of the page), with the
/// pointer `want` levels in. The depth goes no deeper than a child of the row above and no
/// shallower than the row below, as on the desktop. None when that would put the bullet
/// under itself. `dragged` is none for something new (text dropped from another app).
pub fn place(
    tree: &Tree,
    zoom: NodeId,
    above: Option<(NodeId, u16)>,
    below: Option<u16>,
    want: u16,
    dragged: Option<NodeId>,
) -> Option<Place> {
    let max_d = above.map_or(0, |(_, d)| d + 1);
    let min_d = below.unwrap_or(0).min(max_d);
    let depth = want.clamp(min_d, max_d);
    let (parent, index) = match above {
        None => (zoom, 0),
        Some((a, d)) if depth == d + 1 => (a, 0),
        Some((a, d)) => {
            let mut x = tree.resolve(a);
            if x == ROOT {
                return None;
            }
            for _ in 0..(d - depth) {
                x = tree.parent(x);
                if x == ROOT {
                    return None;
                }
            }
            (tree.parent(x), tree.index_in_parent(x) + 1)
        }
    };
    let invalid = dragged.is_some_and(|d| !tree.can_move_to(d, parent));
    (!invalid).then_some(Place { parent, index, depth })
}

/// Display-row-aware drop placement for `dragged` at `gap` (`0..=rows.len()`) on a page
/// zoomed at `zoom`, with pointer indentation `want`. Resolves shallower levels along
/// `rows[..gap]` so virtual rows inside mirrors never jump across branches.
pub fn place_in_rows(tree: &Tree, zoom: NodeId, rows: &[Row], gap: usize, want: u16, dragged: &[NodeId]) -> Option<Place> {
    let gap = gap.min(rows.len());
    let above = gap.checked_sub(1).and_then(|i| rows.get(i)).copied();
    let below = rows.get(gap).copied();
    let max_d = above.map_or(0, |a| a.depth + 1);
    let min_d = below.map_or(0, |b| b.depth).min(max_d);
    let depth = want.clamp(min_d, max_d);
    let (parent, index) = match above {
        None => (tree.resolve(zoom), 0),
        Some(a) if depth == a.depth + 1 => (tree.resolve(a.id), 0),
        Some(a) => {
            if !a.id.is_virtual() {
                let mut x = a.id;
                for _ in 0..(a.depth - depth) {
                    x = tree.parent(x);
                    if x == ROOT {
                        return None;
                    }
                }
                (tree.parent(x), tree.index_in_parent(x) + 1)
            } else {
                let sib = rows[..gap].iter().rev().find(|r| r.depth <= depth)?;
                let sib_real = tree.resolve(sib.id);
                if sib_real == ROOT {
                    return None;
                }
                (tree.parent(sib_real), tree.index_in_parent(sib_real) + 1)
            }
        }
    };
    if dragged.iter().any(|&d| !tree.can_move_to(d, parent)) {
        return None;
    }
    Some(Place { parent, index, depth })
}

/// Atomically move `dragged` (deduplicated in order) to `place`, unfolding `place.parent` and
/// its mirror source when present. Returns `false` with no journal changes if invalid or no-op.
pub fn apply_drop(tree: &mut Tree, dragged: &[NodeId], place: Place) -> bool {
    let mut seen = NodeIdSet::default();
    let mut dragged_real = Vec::with_capacity(dragged.len());
    for &d in dragged {
        let real = tree.resolve(d);
        if seen.insert(real) {
            dragged_real.push(real);
        }
    }
    if dragged_real.is_empty() || dragged_real.iter().any(|&d| !tree.can_move_to(d, place.parent)) {
        return false;
    }
    let display_parent = tree.resolve(place.parent);
    let src_parent = tree.source(display_parent);
    let all_same_parent = dragged_real.iter().all(|&d| tree.parent(d) == src_parent);
    let before_children = all_same_parent.then(|| tree.children(src_parent).to_vec());
    let mark = tree.journal_mark();
    for (i, &d) in dragged_real.iter().enumerate() {
        let at = if i == 0 { place.index } else { tree.index_in_parent(dragged_real[i - 1]) + 1 };
        if !tree.move_to(d, src_parent, at) {
            tree.rollback_to(mark);
            return false;
        }
    }
    if let Some(before) = before_children {
        if tree.children(src_parent) == before.as_slice() {
            tree.rollback_to(mark);
            return false;
        }
    }
    if tree.journal_mark() == mark {
        return false;
    }
    if display_parent != ROOT {
        tree.set_collapsed(display_parent, false);
    }
    if src_parent != ROOT && src_parent != display_parent {
        tree.set_collapsed(src_parent, false);
    }
    true
}

impl Workspace {
    /// Move `dragged`, with what is under it, to `place`, unfolding its new parent so it shows
    /// there (the bullet itself keeps its folding). One undo step; false when nothing moved.
    pub fn drop_bullet(&mut self, dragged: NodeId, place: Place) -> bool {
        if !apply_drop(&mut self.tree, &[dragged], place) {
            return false;
        }
        self.commit_with_imports(None, None, None);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_core::{flatten, ROOT};

    fn page(tree: &Tree) -> String {
        flatten(tree, ROOT, &Default::default())
            .iter()
            .map(|row| format!("{}{}", "  ".repeat(row.depth as usize), tree.node(row.id).text))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_depth_picks_sibling_child_or_a_shallower_level() {
        let mut ws = Workspace::new(Tree::new());
        let a = ws.tree.create_at(ROOT, 0, "a");
        let b = ws.tree.create_at(a, 0, "b");
        let c = ws.tree.create_at(ROOT, 1, "c");
        let d = ws.tree.create_at(ROOT, 2, "d");
        ws.commit_with_imports(None, None, None);
        let t = &ws.tree;
        // Below b (depth 1), above c (depth 0): child of b, sibling of b, or after a.
        assert_eq!(place(t, ROOT, Some((b, 1)), Some(0), 5, Some(d)), Some(Place { parent: b, index: 0, depth: 2 }));
        assert_eq!(place(t, ROOT, Some((b, 1)), Some(0), 1, Some(d)), Some(Place { parent: a, index: 1, depth: 1 }));
        assert_eq!(place(t, ROOT, Some((b, 1)), Some(0), 0, Some(d)), Some(Place { parent: ROOT, index: 1, depth: 0 }));
        // At the top, whatever the pointer.
        assert_eq!(place(t, ROOT, None, Some(0), 3, Some(d)), Some(Place { parent: ROOT, index: 0, depth: 0 }));
        // Not under itself.
        assert_eq!(place(t, ROOT, Some((b, 1)), Some(0), 5, Some(a)), None);
        assert_eq!(place(t, ROOT, Some((a, 0)), Some(1), 1, Some(a)), None);
        let to = place(&ws.tree, ROOT, Some((b, 1)), Some(0), 1, Some(d)).unwrap();
        assert!(ws.drop_bullet(d, to));
        assert_eq!(page(&ws.tree), "a\n  b\n  d\nc");
        ws.undo();
        assert_eq!(page(&ws.tree), "a\n  b\nc\nd");
        assert_eq!(ws.tree.index_in_parent(c), 1);
    }

    #[test]
    fn a_folded_bullet_stays_folded_and_its_new_parent_unfolds() {
        let mut ws = Workspace::new(Tree::new());
        let a = ws.tree.create_at(ROOT, 0, "a");
        let x = ws.tree.create_at(a, 0, "x");
        ws.tree.set_collapsed(a, true);
        let b = ws.tree.create_at(ROOT, 1, "b");
        ws.tree.create_at(b, 0, "y");
        ws.tree.set_collapsed(b, true);
        ws.commit_with_imports(None, None, None);
        let to = place(&ws.tree, ROOT, Some((a, 0)), None, 1, Some(b)).unwrap();
        assert!(ws.drop_bullet(b, to));
        assert!(!ws.tree.node(a).collapsed);
        assert!(ws.tree.node(b).collapsed);
        assert_eq!(page(&ws.tree), "a\n  b\n  x");
        assert_eq!(ws.tree.parent(x), a);
    }

    #[test]
    fn dropping_into_a_mirror_lands_in_source_and_unfolds_both() {
        let mut ws = Workspace::new(Tree::new());
        let src = ws.tree.create_at(ROOT, 0, "src");
        let s_child = ws.tree.create_at(src, 0, "s_child");
        let mir = ws.tree.create_mirror(src, ROOT, 1).unwrap();
        let item = ws.tree.create_at(ROOT, 2, "item");
        ws.tree.set_collapsed(src, true);
        ws.tree.set_collapsed(mir, true);
        ws.commit_with_imports(None, None, None);

        let (rows, map) = flowie_core::flatten_mapped(&ws.tree, ROOT, &Default::default());
        ws.tree.add_virtuals(map);
        let mir_gap = rows.iter().position(|r| r.id == mir).unwrap() + 1;
        let to = place_in_rows(&ws.tree, ROOT, &rows, mir_gap, 1, &[item]).unwrap();
        assert_eq!(to.parent, mir);
        assert!(ws.drop_bullet(item, to));
        assert_eq!(ws.tree.parent(item), src);
        assert_eq!(ws.tree.children(src), &[item, s_child]);
        assert!(!ws.tree.node(mir).collapsed);
        assert!(!ws.tree.node(src).collapsed);
    }

    #[test]
    fn zoomed_mirror_drop_at_top_places_first_in_source_and_unfolds_both() {
        let mut t = Tree::new();
        let src = t.create_at(ROOT, 0, "src");
        let s1 = t.create_at(src, 0, "s1");
        let mir = t.create_mirror(src, ROOT, 1).unwrap();
        let item = t.create_at(ROOT, 2, "item");
        t.set_collapsed(src, true);
        t.set_collapsed(mir, true);
        t.take_journal();

        let (rows, map) = flowie_core::flatten_mapped(&t, mir, &Default::default());
        t.add_virtuals(map);
        let to = place_in_rows(&t, mir, &rows, 0, 0, &[item]).unwrap();
        assert_eq!(to, Place { parent: mir, index: 0, depth: 0 });
        assert!(apply_drop(&mut t, &[item], to));
        assert_eq!(t.children(src), &[item, s1]);
        assert!(!t.node(mir).collapsed);
        assert!(!t.node(src).collapsed);
    }

    #[test]
    fn place_in_rows_outdenting_below_mirror_virtual_child_stays_on_outer_branch() {
        let mut t = Tree::new();
        let p = t.create_at(ROOT, 0, "p");
        let src = t.create_at(ROOT, 1, "src");
        let s1 = t.create_at(src, 0, "s1");
        let s2 = t.create_at(s1, 0, "s2");
        let _mir = t.create_mirror(src, p, 0).unwrap();
        let _after = t.create_at(ROOT, 2, "after");
        let dragged = t.create_at(ROOT, 3, "dragged");

        let (rows, map) = flowie_core::flatten_mapped(&t, ROOT, &Default::default());
        t.add_virtuals(map);
        // Find the virtual s2 row under `mir` (first occurrence in `rows`, right before `src`).
        let src_pos = rows.iter().position(|r| r.id == src).unwrap();
        let v_s2_pos = (0..src_pos).rev().find(|&i| t.resolve(rows[i].id) == s2).unwrap();
        assert!(rows[v_s2_pos].id.is_virtual());
        assert_eq!(rows[v_s2_pos].depth, 3);
        let gap = v_s2_pos + 1;
        assert_eq!(rows[gap].id, src);

        // Sibling of v_s2 under s1 (depth 3).
        assert_eq!(place_in_rows(&t, ROOT, &rows, gap, 3, &[dragged]), Some(Place { parent: s1, index: 1, depth: 3 }));
        // Sibling of v_s1 under src (depth 2).
        assert_eq!(place_in_rows(&t, ROOT, &rows, gap, 2, &[dragged]), Some(Place { parent: src, index: 1, depth: 2 }));
        // Outdent to sibling of `mir` under `p` (depth 1): must land after `mir`, NOT after `src`!
        assert_eq!(place_in_rows(&t, ROOT, &rows, gap, 1, &[dragged]), Some(Place { parent: p, index: 1, depth: 1 }));
        // Outdent to sibling of `p` at ROOT (depth 0): must land after `p` (index 1), NOT after `src`!
        assert_eq!(place_in_rows(&t, ROOT, &rows, gap, 0, &[dragged]), Some(Place { parent: ROOT, index: 1, depth: 0 }));

        // Legacy `place` guards against walking past ROOT when virtual row's real depth < d - depth.
        assert_eq!(place(&t, ROOT, Some((rows[v_s2_pos].id, 4)), Some(0), 0, Some(dragged)), None);
    }

    #[test]
    fn place_in_rows_rejects_mirror_cycles_and_dead_or_trashed_nodes() {
        let mut t = Tree::new();
        let a1 = t.create_at(ROOT, 0, "a1");
        let a2 = t.create_at(ROOT, 1, "a2");
        let a3 = t.create_at(ROOT, 2, "a3");
        let a3_child = t.create_at(a3, 0, "a3_child");
        let _m2 = t.create_mirror(a2, a1, 0).unwrap();
        let m3 = t.create_mirror(a3, a2, 0).unwrap();
        let gone = t.create_at(ROOT, 3, "gone");
        t.trash(gone);

        let (rows, map) = flowie_core::flatten_mapped(&t, ROOT, &Default::default());
        t.add_virtuals(map);
        let a3_child_gap = rows.iter().rposition(|r| t.resolve(r.id) == a3_child).unwrap() + 1;
        let m3_gap = rows.iter().position(|r| r.id == m3).unwrap() + 1;

        assert_eq!(place_in_rows(&t, ROOT, &rows, a3_child_gap, 1, &[a1]), None);
        assert_eq!(place_in_rows(&t, ROOT, &rows, m3_gap, rows[m3_gap - 1].depth + 1, &[a1]), None);
        assert_eq!(place_in_rows(&t, ROOT, &rows, a3_child_gap, 0, &[gone]), None);
        assert_eq!(place_in_rows(&t, ROOT, &rows, a3_child_gap, 0, &[NodeId::random()]), None);
        assert!(!apply_drop(&mut t, &[gone], Place { parent: ROOT, index: 0, depth: 0 }));
        assert!(!apply_drop(&mut t, &[NodeId::random()], Place { parent: ROOT, index: 0, depth: 0 }));
        assert!(!apply_drop(&mut t, &[a1], Place { parent: a3, index: 0, depth: 1 }));
    }

    #[test]
    fn apply_drop_multi_bullet_up_down_cross_parent_and_contiguous_noop() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "a");
        let b = t.create_at(ROOT, 1, "b");
        let c = t.create_at(ROOT, 2, "c");
        let d = t.create_at(ROOT, 3, "d");
        let p = t.create_at(ROOT, 4, "p");
        t.set_collapsed(p, true);
        t.take_journal();

        // Contiguous no-op: dropping [b, c] before b, between b & c, or right after c
        // returns false with zero journal entries and untouched ranks.
        let ranks_before = (t.node(b).rank.clone(), t.node(c).rank.clone());
        for idx in [1, 2, 3] {
            assert!(!apply_drop(&mut t, &[b, c], Place { parent: ROOT, index: idx, depth: 0 }), "idx {idx}");
            assert!(t.journal_is_empty(), "idx {idx} left journal entries");
            assert_eq!(t.children(ROOT), &[a, b, c, d, p]);
            assert_eq!((t.node(b).rank.clone(), t.node(c).rank.clone()), ranks_before);
        }

        // Upward move (non-contiguous selection [b, d] moved to top, preserving order).
        assert!(apply_drop(&mut t, &[b, d], Place { parent: ROOT, index: 0, depth: 0 }));
        assert_eq!(t.children(ROOT), &[b, d, a, c, p]);
        assert!(!t.take_journal().is_empty());

        // Downward move ([b, d] moved after c, before p).
        assert!(apply_drop(&mut t, &[b, d], Place { parent: ROOT, index: 4, depth: 0 }));
        assert_eq!(t.children(ROOT), &[a, c, b, d, p]);
        t.take_journal();

        // Cross-parent move (with duplicate ID) unfolds collapsed target `p`.
        assert!(apply_drop(&mut t, &[c, c, b], Place { parent: p, index: 0, depth: 1 }));
        assert_eq!(t.children(p), &[c, b]);
        assert_eq!(t.children(ROOT), &[a, d, p]);
        assert!(!t.node(p).collapsed);
    }
}
