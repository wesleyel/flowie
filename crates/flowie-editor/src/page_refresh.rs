//! How a page's rows follow an edit without reading the whole page again: the rows a
//! search shows after local edits, and the splices that bring an unfiltered page's rows in
//! line with a transaction. Both only plan; the view applies the result with its animations.

use std::ops::Range;

use flowie_core::search::{Query, SearchScratch};
use flowie_core::tree::{now_millis, Change, Edit as TreeEdit, Field, Tree, Value};
use flowie_core::{Node, NodeId, NodeIdMap, NodeIdSet, Row, SearchRole, ROOT};

use crate::display_pos::LAZY_DISPLAY_POS_THRESHOLD;
use crate::page_model::PageModel;
use crate::row_find::{
    ancestor_chain_below, build_row_index_map, child_at_depth, collect_filtered_subtree, collect_visible_children_capped,
    find_insert_pos_excluding, find_live_row_by_old_pos, find_live_row_in_search, visible_chain_under_zoom,
};

/// Most bullets under the edited ones a search refresh matches again before a full rescan
/// is cheaper.
const MAX_INCREMENTAL_SEARCH_SUBTREE: usize = 2048;
/// Most separate row splices one edit makes (each moves the rows after it) before reading the
/// page again is cheaper.
pub const MAX_SPLICES: usize = 32;
/// Rows one splice may always span to keep moved rows in place, however few of them moved.
const MAX_JOINED_SPAN: usize = 256;

/// The search results after an edit, from [`PageModel::search_rows_after`].
pub enum SearchRefresh {
    /// The edit can't change which rows match.
    Unchanged,
    /// The results with the edited bullets matched again.
    Rows { highlight_terms: Vec<String>, rows: Vec<Row> },
    /// Too much changed, or something the incremental pass can't follow: search again.
    Rescan,
}

/// How an unfiltered page's rows follow a transaction, from [`PageModel::plan_outline_splice`].
pub enum RowPlan {
    /// No row comes or goes.
    NoOp,
    /// Replace `rows[row_removed]` with `new_rows`.
    LocalSplice { row_removed: Range<usize>, new_rows: Vec<Row> },
    /// Remove each span (last first), then insert each subtree under the ancestors its chain names.
    MultiStage { remove_spans: Vec<Range<usize>>, insertions: Vec<(Vec<NodeId>, Vec<Row>)> },
}

impl PageModel {
    /// The rows a search shows after `changes` and edits to `texts` (rows whose content
    /// changed, or that a fold in the results opened or closed), matched again with what is
    /// below them. `keep_edited` keeps rows the user just created or edited showing even when
    /// they don't match; edits from elsewhere don't.
    pub fn search_rows_after(
        &self,
        tree: &Tree,
        query: &Query,
        hide_completed: bool,
        changes: &[Change],
        texts: &[NodeId],
        keep_edited: bool,
    ) -> SearchRefresh {
        let hide = hide_completed && !query.wants_completed();

        if self.zoom.is_virtual() || !tree.contains(self.zoom) || tree.node(self.zoom).mirror != ROOT {
            return SearchRefresh::Rescan;
        }
        if texts.is_empty() && changes.iter().all(|c| matches!(c.edit, TreeEdit::Fold { .. })) {
            return SearchRefresh::Unchanged;
        }
        let mut affected: Vec<NodeId> = Vec::new();
        for &id in texts {
            if id.is_virtual() || tree.record(id).is_some_and(|n| n.mirror != ROOT) {
                return SearchRefresh::Rescan;
            }
            if !affected.contains(&id) {
                affected.push(id);
            }
        }
        let mut created_in_tx: NodeIdSet = NodeIdSet::default();
        let mut sticky: NodeIdSet = self.search_sticky_nodes.clone();
        for c in changes {
            if c.id.is_virtual() {
                return SearchRefresh::Rescan;
            }
            match &c.edit {
                TreeEdit::Fold { .. } => continue,
                TreeEdit::Create { .. } => {
                    if tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                        return SearchRefresh::Rescan;
                    }
                    created_in_tx.insert(c.id);
                    if keep_edited && tree.contains(c.id) && tree.is_ancestor(self.zoom, c.id) {
                        sticky.insert(c.id);
                    }
                    if !affected.contains(&c.id) {
                        affected.push(c.id);
                    }
                }
                TreeEdit::Remove(old_node) => {
                    if old_node.mirror != ROOT {
                        return SearchRefresh::Rescan;
                    }
                    if !affected.contains(&c.id) {
                        affected.push(c.id);
                    }
                }
                TreeEdit::Set(patch) => {
                    if matches!(patch.after.field(), Field::Mirror) || tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                        return SearchRefresh::Rescan;
                    }
                    if keep_edited
                        && matches!(patch.after.field(), Field::Text | Field::Note | Field::Position | Field::Kind)
                        && tree.contains(c.id)
                        && tree.is_ancestor(self.zoom, c.id)
                    {
                        sticky.insert(c.id);
                    }
                    if !affected.contains(&c.id) {
                        affected.push(c.id);
                    }
                }
            }
        }

        let live_candidates: Vec<NodeId> =
            affected.iter().copied().filter(|&id| id != self.zoom && tree.contains(id) && tree.is_ancestor(self.zoom, id)).collect();
        let mut live_roots: Vec<(Vec<NodeId>, NodeId)> = Vec::new();
        for &id in &live_candidates {
            if live_candidates.iter().any(|&other| other != id && tree.is_ancestor(other, id)) {
                continue;
            }
            let Some(chain) = ancestor_chain_below(tree, self.zoom, id) else { return SearchRefresh::Rescan };
            live_roots.push((chain, id));
        }
        let mut total_nodes = 0usize;
        for &(_, root_id) in &live_roots {
            let mut stack = vec![root_id];
            while let Some(u) = stack.pop() {
                total_nodes += 1;
                if total_nodes > MAX_INCREMENTAL_SEARCH_SUBTREE {
                    return SearchRefresh::Rescan;
                }
                if tree.node(u).mirror == ROOT {
                    stack.extend_from_slice(tree.children(u));
                }
            }
        }

        // Phase 1: remove stale subtrees of modified/moved/deleted nodes from `new_rows`.
        let mut new_rows = self.rows.clone();
        let mut check_ancestors: Vec<(u16, NodeId)> = Vec::new();
        let mut phase1_map: Option<NodeIdMap<usize>> = None;
        let mut phase1_drained: usize = 0;
        for &id in &affected {
            if created_in_tx.contains(&id) {
                continue;
            }
            let old_ix = self
                .row_index(id)
                .and_then(|ix| {
                    if new_rows.get(ix).is_some_and(|r| r.id == id) {
                        Some(ix)
                    } else {
                        ix.checked_sub(phase1_drained).filter(|&adj| new_rows.get(adj).is_some_and(|r| r.id == id))
                    }
                })
                .or_else(|| find_live_row_in_search(&new_rows, tree, self.zoom, id))
                .or_else(|| {
                    if new_rows.len() <= 256 {
                        new_rows.iter().position(|r| r.id == id)
                    } else {
                        let map = phase1_map.get_or_insert_with(|| build_row_index_map(&new_rows));
                        map.get(&id).copied()
                    }
                });
            let Some(ix) = old_ix else { continue };
            let d = new_rows[ix].depth;
            if d > 0 {
                let mut want = d - 1;
                for prev in new_rows[..ix].iter().rev() {
                    if prev.depth == want {
                        if !check_ancestors.iter().any(|&(_, aid)| aid == prev.id) {
                            check_ancestors.push((prev.depth, prev.id));
                        }
                        if want == 0 {
                            break;
                        }
                        want -= 1;
                    }
                }
            }
            let end = ix + 1 + new_rows[ix + 1..].iter().take_while(|r| r.depth > d).count();
            phase1_drained += end - ix;
            new_rows.drain(ix..end);
            phase1_map = None;
        }

        // Phase 2: re-insert updated live subtrees in exact outline order.
        live_roots.sort_by(|(ca, _), (cb, _)| {
            for (&a, &b) in ca.iter().zip(cb.iter()) {
                if a != b {
                    return (tree.node(a).rank.as_str(), a).cmp(&(tree.node(b).rank.as_str(), b));
                }
            }
            ca.len().cmp(&cb.len())
        });
        let now = now_millis();
        let mut scratch = SearchScratch::default();
        for (chain, root_id) in live_roots {
            let k = chain.len() - 1;
            if hide && chain[..k].iter().any(|&anc| tree.content(anc).completed && !sticky.contains(&anc)) {
                continue;
            }
            let parent_expanded = k > 0 && {
                let pid = chain[k - 1];
                self.search_expanded.contains(&pid) || self.search_expanded.contains(&tree.source(pid))
            };
            let sub_rows = collect_filtered_subtree(
                tree,
                root_id,
                k as u16,
                query,
                hide_completed,
                &self.search_expanded,
                parent_expanded,
                now,
                &sticky,
                &mut scratch,
            );
            if sub_rows.is_empty() {
                continue;
            }
            let mut parent_range = 0..new_rows.len();
            for (lvl, &curr) in chain.iter().enumerate() {
                let curr_key = (tree.node(curr).rank.as_str(), curr);
                let pos = parent_range.start
                    + new_rows[parent_range.clone()].partition_point(|&r| {
                        let c = child_at_depth(tree, r, lvl);
                        (tree.node(c).rank.as_str(), c) < curr_key
                    });
                if lvl < k {
                    if pos < parent_range.end && new_rows[pos].id == curr {
                        let end = pos + 1 + new_rows[pos + 1..parent_range.end].partition_point(|&r| child_at_depth(tree, r, lvl) == curr);
                        parent_range = (pos + 1)..end;
                    } else {
                        let mut bundle = Vec::with_capacity((k - lvl) + sub_rows.len());
                        for (d, &anc) in chain[lvl..k].iter().enumerate() {
                            bundle.push(Row { id: anc, depth: (lvl + d) as u16, role: SearchRole::Ancestor });
                        }
                        bundle.extend(sub_rows);
                        new_rows.splice(pos..pos, bundle);
                        break;
                    }
                } else {
                    new_rows.splice(pos..pos, sub_rows);
                    break;
                }
            }
        }

        // Phase 3: prune old ancestors that lost their last visible descendant and don't match on their own.
        check_ancestors.sort_by_key(|a| std::cmp::Reverse(a.0));
        let mut phase3_map: Option<NodeIdMap<usize>> = None;
        for (_, anc) in check_ancestors {
            if !tree.contains(anc) || !tree.is_ancestor(self.zoom, anc) {
                let anc_ix = if new_rows.len() <= 256 {
                    new_rows.iter().position(|r| r.id == anc)
                } else {
                    let map = phase3_map.get_or_insert_with(|| build_row_index_map(&new_rows));
                    map.get(&anc).copied()
                };
                if let Some(ix) = anc_ix {
                    new_rows.remove(ix);
                    phase3_map = None;
                }
                continue;
            }
            let Some(anc_ix) = find_live_row_in_search(&new_rows, tree, self.zoom, anc) else { continue };
            let d = new_rows[anc_ix].depth;
            let has_visible_child = new_rows.get(anc_ix + 1).is_some_and(|next| next.depth > d);
            if !has_visible_child {
                let anc_content = tree.content(anc);
                let self_matches =
                    sticky.contains(&anc) || ((!hide || !anc_content.completed) && query.matches_with(anc_content, now, &mut scratch));
                if !self_matches {
                    new_rows.remove(anc_ix);
                    phase3_map = None;
                }
            }
        }

        SearchRefresh::Rows { highlight_terms: query.highlight_terms(), rows: new_rows }
    }

    /// Plans the row splices that follow `changes` on an unfiltered page showing no mirror
    /// rows, or `None` when the page has to read its rows again. With `collect_ghosts`, also
    /// returns the deleted bullets whose rows animate out.
    pub fn plan_outline_splice(
        &self,
        tree: &Tree,
        hide_completed: bool,
        changes: &[Change],
        collect_ghosts: bool,
    ) -> Option<(RowPlan, Vec<Node>)> {
        if !tree.contains(self.zoom) || tree.node(self.zoom).mirror != ROOT || changes.iter().any(|c| tree.has_mirror_within(c.id)) {
            return None;
        }

        let mut old_positions: NodeIdMap<(NodeId, String)> = NodeIdMap::default();
        let mut created_in_tx: NodeIdSet = NodeIdSet::default();
        let mut fold_ids: Vec<NodeId> = Vec::new();
        let mut fold_seen: NodeIdSet = NodeIdSet::default();
        let mut structural_ids: Vec<NodeId> = Vec::new();
        let mut structural_seen: NodeIdSet = NodeIdSet::default();
        let mut removed_ghosts: Vec<Node> = Vec::new();

        for c in changes {
            if c.id.is_virtual() || c.id == self.zoom {
                return None;
            }
            match &c.edit {
                TreeEdit::Fold { .. } => {
                    if tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                        return None;
                    }
                    if fold_seen.insert(c.id) {
                        fold_ids.push(c.id);
                    }
                }
                TreeEdit::Create { .. } => {
                    if tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                        return None;
                    }
                    created_in_tx.insert(c.id);
                    if structural_seen.insert(c.id) {
                        structural_ids.push(c.id);
                    }
                }
                TreeEdit::Remove(old_node) => {
                    if old_node.mirror != ROOT {
                        return None;
                    }
                    if !created_in_tx.contains(&c.id) {
                        old_positions.entry(c.id).or_insert_with(|| (old_node.parent, old_node.rank.clone()));
                    }
                    if collect_ghosts && !tree.contains(c.id) {
                        removed_ghosts.push((**old_node).clone());
                    }
                    if structural_seen.insert(c.id) {
                        structural_ids.push(c.id);
                    }
                }
                TreeEdit::Set(patch) => {
                    let field = patch.after.field();
                    if matches!(field, Field::Mirror) || tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                        return None;
                    }
                    match field {
                        Field::Position => {
                            if !created_in_tx.contains(&c.id) {
                                if let Value::Position { parent, rank } = &patch.before {
                                    old_positions.entry(c.id).or_insert_with(|| (*parent, rank.clone()));
                                } else {
                                    return None;
                                }
                            }
                            if structural_seen.insert(c.id) {
                                structural_ids.push(c.id);
                            }
                        }
                        Field::Deleted => {
                            if structural_seen.insert(c.id) {
                                structural_ids.push(c.id);
                            }
                        }
                        Field::Completed if hide_completed => {
                            if structural_seen.insert(c.id) {
                                structural_ids.push(c.id);
                            }
                        }
                        Field::Collapsed => {
                            if fold_seen.insert(c.id) {
                                fold_ids.push(c.id);
                            }
                        }
                        Field::Text | Field::Note | Field::Kind | Field::Image | Field::Modified | Field::Completed => {}
                        Field::Mirror => return None,
                    }
                }
            }
        }

        // Pure content-only transaction (kind/color/checkbox when !hide_completed): zero row topology changes.
        if structural_ids.is_empty() && fold_ids.is_empty() {
            Some((RowPlan::NoOp, removed_ghosts))
        } else if structural_ids.is_empty() && fold_ids.len() == 1 {
            // Single-branch fold / unfold fast path.
            let id = fold_ids[0];
            if let Some(row_ix) = self.resolve_row_index_in(id, tree) {
                if !tree.contains(id) {
                    return None;
                }
                let collapsed = tree.node(id).collapsed;
                let base_depth = self.rows[row_ix].depth;
                if collapsed {
                    let row_end = row_ix + 1 + self.rows[row_ix + 1..].iter().take_while(|r| r.depth > base_depth).count();
                    let count = row_end - (row_ix + 1);
                    if count == 0 {
                        Some((RowPlan::NoOp, removed_ghosts))
                    } else if count > LAZY_DISPLAY_POS_THRESHOLD {
                        None
                    } else {
                        Some((RowPlan::LocalSplice { row_removed: (row_ix + 1)..row_end, new_rows: Vec::new() }, removed_ghosts))
                    }
                } else {
                    if self.rows.get(row_ix + 1).is_some_and(|r| r.depth > base_depth) {
                        return None;
                    }
                    let next_d = base_depth.checked_add(1)?;
                    let sub_rows = collect_visible_children_capped(tree, id, next_d, hide_completed, LAZY_DISPLAY_POS_THRESHOLD)?;
                    if sub_rows.is_empty() {
                        Some((RowPlan::NoOp, removed_ghosts))
                    } else {
                        Some((RowPlan::LocalSplice { row_removed: (row_ix + 1)..(row_ix + 1), new_rows: sub_rows }, removed_ghosts))
                    }
                }
            } else {
                // Folded node is not visible in the current zoom/collapsed view.
                Some((RowPlan::NoOp, removed_ghosts))
            }
        } else {
            // General local structural edit (create, delete/trash, move_up/down, indent/outdent, drop, structural undo).
            let mut affected = structural_ids;
            for id in fold_ids {
                if structural_seen.insert(id) {
                    affected.push(id);
                }
            }

            // Phase 1: locate pre-transaction row spans to remove without mutating `self.rows`.
            let mut remove_spans: Vec<Range<usize>> = Vec::new();
            for &id in &affected {
                if created_in_tx.contains(&id) {
                    // A truly new node cannot already exist in `self.rows`; bail if the journal
                    // included pre-existing entries already reflected in `self.rows`.
                    if self.resolve_row_index_in(id, tree).is_some() {
                        return None;
                    }
                    continue;
                }
                let old_ix = if let Some(d_ix) = self.display_pos.fast_window_lookup(&self.display, id) {
                    Some(d_ix - self.leaving_indices.partition_point(|&l| l < d_ix))
                } else if self.display_pos.is_ready() {
                    None
                } else {
                    match find_live_row_by_old_pos(&self.rows, tree, self.zoom, id, &old_positions) {
                        Ok(ix) => ix,
                        Err(_) => return None,
                    }
                };
                let Some(ix) = old_ix else { continue };
                let base_depth = self.rows[ix].depth;
                let end = ix + 1 + self.rows[ix + 1..].iter().take_while(|r| r.depth > base_depth).count();
                if end - ix > LAZY_DISPLAY_POS_THRESHOLD {
                    return None;
                }
                remove_spans.push(ix..end);
            }
            remove_spans.sort_unstable_by_key(|r| (r.start, r.end));
            let mut merged_removes: Vec<Range<usize>> = Vec::with_capacity(remove_spans.len());
            let mut total_removed = 0usize;
            for r in remove_spans {
                if let Some(last) = merged_removes.last_mut() {
                    if r.start <= last.end {
                        if r.end > last.end {
                            total_removed += r.end - last.end;
                            last.end = r.end;
                        }
                        continue;
                    }
                }
                total_removed += r.len();
                merged_removes.push(r);
            }
            if total_removed > LAZY_DISPLAY_POS_THRESHOLD || merged_removes.len() > MAX_SPLICES {
                return None;
            }

            // Phase 2: collect post-transaction visible subtrees to insert.
            let mut live_candidates: Vec<(Vec<NodeId>, NodeId)> = Vec::new();
            for &id in &affected {
                if let Some(chain) = visible_chain_under_zoom(tree, self.zoom, id, hide_completed) {
                    live_candidates.push((chain, id));
                }
            }
            // Drop descendants whose strict ancestor is also in `live_candidates`.
            let live_set: NodeIdSet = live_candidates.iter().map(|(_, id)| *id).collect();
            live_candidates.retain(|(chain, _)| !chain[..chain.len() - 1].iter().any(|anc| live_set.contains(anc)));
            live_candidates.sort_by(|(ca, _), (cb, _)| {
                for (&a, &b) in ca.iter().zip(cb.iter()) {
                    if a != b {
                        return (tree.node(a).rank.as_str(), a).cmp(&(tree.node(b).rank.as_str(), b));
                    }
                }
                ca.len().cmp(&cb.len())
            });

            let mut insertions: Vec<(Vec<NodeId>, Vec<Row>)> = Vec::with_capacity(live_candidates.len());
            let mut total_inserted = 0usize;
            for (chain, root_id) in live_candidates {
                let Ok(depth) = u16::try_from(chain.len() - 1) else {
                    return None;
                };
                let mut sub_rows = vec![Row { id: root_id, depth, role: SearchRole::None }];
                if !tree.node(root_id).collapsed {
                    let next_d = depth.checked_add(1)?;
                    let budget = LAZY_DISPLAY_POS_THRESHOLD.saturating_sub(total_inserted + 1);
                    let kids = collect_visible_children_capped(tree, root_id, next_d, hide_completed, budget)?;
                    sub_rows.extend(kids);
                }
                total_inserted += sub_rows.len();
                if total_inserted > LAZY_DISPLAY_POS_THRESHOLD {
                    return None;
                }
                insertions.push((chain, sub_rows));
            }

            // Phase 3: build splice plan.
            if merged_removes.is_empty() && insertions.is_empty() {
                Some((RowPlan::NoOp, removed_ghosts))
            } else if merged_removes.len() == 1 && insertions.is_empty() {
                Some((RowPlan::LocalSplice { row_removed: merged_removes.pop().unwrap(), new_rows: Vec::new() }, removed_ghosts))
            } else if merged_removes.is_empty() && insertions.len() == 1 {
                let (chain, sub_rows) = insertions.pop().unwrap();
                let pos = find_insert_pos_excluding(&self.rows, &[], tree, &chain)?;
                Some((RowPlan::LocalSplice { row_removed: pos..pos, new_rows: sub_rows }, removed_ghosts))
            } else if let Some((row_removed, new_rows)) = self.join_moved_rows(tree, &merged_removes, &insertions) {
                Some((RowPlan::LocalSplice { row_removed, new_rows }, removed_ghosts))
            } else {
                Some((RowPlan::MultiStage { remove_spans: merged_removes, insertions }, removed_ghosts))
            }
        }
    }

    /// One splice for rows that leave some places and land in others, so a row that only moved
    /// or changed depth is never seen as gone and new. `None` when nothing moved or the span it
    /// takes is mostly rows the edit didn't touch.
    fn join_moved_rows(
        &self,
        tree: &Tree,
        removes: &[Range<usize>],
        insertions: &[(Vec<NodeId>, Vec<Row>)],
    ) -> Option<(Range<usize>, Vec<Row>)> {
        let (first, last) = (removes.first()?, removes.last()?);
        // Positions count the rows that stay.
        let positions: Vec<usize> =
            insertions.iter().map(|(chain, _)| find_insert_pos_excluding(&self.rows, removes, tree, chain)).collect::<Option<_>>()?;
        if !positions.is_sorted() {
            return None;
        }
        let place = |pos: usize| removes.iter().fold(pos, |at, r| if at <= r.start { at } else { at + r.len() });
        let lo = first.start.min(place(*positions.first()?));
        let hi = last.end.max(place(*positions.last()?));
        let touched = removes.iter().map(|r| r.len()).sum::<usize>() + insertions.iter().map(|(_, rows)| rows.len()).sum::<usize>();
        if hi - lo > (2 * touched).max(MAX_JOINED_SPAN) {
            return None;
        }
        let mut rows = Vec::with_capacity(hi - lo + touched);
        let mut pending = positions.iter().zip(insertions).peekable();
        let mut removes = removes.iter().peekable();
        let mut kept = lo;
        let mut ix = lo;
        while ix < hi {
            if let Some(r) = removes.next_if(|r| r.start == ix) {
                ix = r.end;
                continue;
            }
            while let Some((_, (_, moved))) = pending.next_if(|(&pos, _)| pos == kept) {
                rows.extend_from_slice(moved);
            }
            rows.push(self.rows[ix]);
            kept += 1;
            ix += 1;
        }
        for (_, (_, moved)) in pending {
            rows.extend_from_slice(moved);
        }
        Some((lo..hi, rows))
    }
}

#[cfg(test)]
mod tests {
    use flowie_core::{flatten_mapped, DisplayRow, ViewOptions};

    use super::*;

    fn model_for(tree: &Tree) -> PageModel {
        let mut model = PageModel::new(ROOT);
        let (rows, _) = flatten_mapped(tree, ROOT, &ViewOptions::default());
        let display = rows.iter().map(|&row| DisplayRow { row, leaving: false }).collect();
        model.rows = rows;
        model.splice_display(Vec::new(), 0..0, display);
        model
    }

    fn apply(model: &mut PageModel, plan: RowPlan) {
        match plan {
            RowPlan::NoOp => {}
            RowPlan::LocalSplice { row_removed, new_rows } => {
                model.rows.splice(row_removed, new_rows);
            }
            RowPlan::MultiStage { .. } => panic!("expected a single splice"),
        }
        let display = std::mem::take(&mut model.display);
        let all = 0..display.len();
        let fresh = model.rows.iter().map(|&row| DisplayRow { row, leaving: false }).collect();
        model.splice_display(display, all, fresh);
    }

    /// Several rows moving, folding, coming and going at once make one splice that ends where
    /// reading the page again would.
    #[test]
    fn one_splice_follows_several_moved_rows() {
        let mut tree = Tree::new();
        let mut ids: Vec<NodeId> = (0..8).map(|ix| tree.create_at(ROOT, ix, "top")).collect();
        for ix in 0..40 {
            ids.push(tree.create_at(ids[ix % ids.len()], 0, "child"));
        }
        tree.take_journal();
        let mut seed = 7usize;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut joined = 0;
        for _ in 0..400 {
            let mut model = model_for(&tree);
            for _ in 0..2 + pick(4) {
                let (id, to) = (ids[pick(ids.len())], ids[pick(ids.len())]);
                match pick(3) {
                    0 if tree.node(id).collapsed || pick(4) == 0 => tree.set_collapsed(id, !tree.node(id).collapsed),
                    _ if id != to && !tree.ancestors(to).contains(&id) => {
                        let _ = tree.move_to(id, to, pick(3));
                    }
                    _ => {}
                }
            }
            let changes = tree.take_journal();
            let Some((plan, _)) = model.plan_outline_splice(&tree, false, &changes, false) else { continue };
            if let RowPlan::MultiStage { remove_spans, insertions } = &plan {
                assert!(remove_spans.is_empty() || insertions.is_empty(), "moved rows were taken apart");
                continue;
            }
            joined += usize::from(matches!(plan, RowPlan::LocalSplice { .. }));
            apply(&mut model, plan);
            assert_eq!(model.rows, model_for(&tree).rows);
        }
        assert!(joined > 100, "only {joined} splices");
    }

    #[test]
    fn outline_splice_follows_create_fold_and_delete() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "a");
        let a1 = tree.create_at(a, 0, "a1");
        let b = tree.create_at(ROOT, 1, "b");
        tree.take_journal();
        let mut model = model_for(&tree);
        let ids = |m: &PageModel| m.rows.iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(&model), vec![a, a1, b]);

        let c = tree.create_at(ROOT, 1, "c");
        let changes = tree.take_journal();
        let (plan, _) = model.plan_outline_splice(&tree, false, &changes, false).expect("splice");
        apply(&mut model, plan);
        assert_eq!(ids(&model), vec![a, a1, c, b]);

        tree.set_collapsed(a, true);
        let changes = tree.take_journal();
        let (plan, _) = model.plan_outline_splice(&tree, false, &changes, false).expect("splice");
        apply(&mut model, plan);
        assert_eq!(ids(&model), vec![a, c, b]);

        tree.remove(c);
        let changes = tree.take_journal();
        let (plan, ghosts) = model.plan_outline_splice(&tree, false, &changes, true).expect("splice");
        assert_eq!(ghosts.iter().map(|n| n.id).collect::<Vec<_>>(), vec![c]);
        apply(&mut model, plan);
        assert_eq!(ids(&model), vec![a, b]);
    }

    #[test]
    fn outline_splice_bails_on_a_zoomed_out_bullet() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "a");
        tree.take_journal();
        let mut model = model_for(&tree);
        model.zoom = a;
        tree.create_at(a, 0, "child");
        let mut changes = tree.take_journal();
        changes.iter_mut().for_each(|c| c.id = a);
        assert!(model.plan_outline_splice(&tree, false, &changes, false).is_none());
    }
}
