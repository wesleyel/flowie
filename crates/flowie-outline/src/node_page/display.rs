//! Flattened display rows, list diffing/splicing, row animations, and reveal/follow.

use std::cell::OnceCell;
use std::ops::Range;

use flowie_core::search::SearchScratch;
use flowie_core::tree::{now_millis, Change, Edit as TreeEdit, Field, Value};
use flowie_core::{merge_leaving, DisplayRow, NodeId, NodeIdMap, NodeIdSet, Row, SearchRole, ROOT};
use gpui::{px, App};

use crate::{row_metrics_with, INDENT, PAD_X};
use flowie_ui::ui::anim::{self, Channel};
use flowie_ui::ui::theme::ActiveTheme;

pub(crate) use flowie_editor::display_pos::DisplayPos;
use flowie_editor::display_pos::LAZY_DISPLAY_POS_THRESHOLD;
use flowie_editor::row_find::{
    ancestor_chain_below, build_row_index_map, changed_ranges, child_at_depth, collect_filtered_subtree, collect_visible_children_capped,
    find_insert_pos_excluding, find_live_row_by_old_pos, find_live_row_in_search, sample_indices, visible_chain_under_zoom,
};

use super::{NodePage, HEAD};

const MAX_ANIMATED_ROWS: usize = 150;
const BULK_ROWS: usize = 200;
const HINT_SAMPLE: usize = 64;
const MAX_INCREMENTAL_SEARCH_SUBTREE: usize = 2048;
/// Most changes one edit can list and still splice the page's rows rather than read them again.
pub(super) const MAX_SPLICED_CHANGES: usize = 4096;
/// Most separate row splices one edit makes (each moves the rows after it) before reading the
/// page again is cheaper.
const MAX_SPLICES: usize = 32;

impl NodePage {
    pub fn refresh(&mut self, animate: bool, cx: &mut App) {
        self.refresh_with(animate, false, cx);
    }

    pub fn refresh_reset(&mut self, cx: &mut App) {
        self.refresh_with(false, true, cx);
    }

    fn refresh_with(&mut self, animate: bool, mut reset_list: bool, cx: &mut App) {
        #[cfg(test)]
        {
            self.full_refreshes += 1;
        }
        self.search_task = None;
        let zoom_missing = {
            let s = self.session.read(cx);
            self.zoom != ROOT && !s.ws.tree.contains(self.zoom)
        };
        if zoom_missing {
            self.zoom = ROOT;
            self.search_expanded.clear();
            self.search_sticky_nodes.clear();
            reset_list = true;
        }
        let opts = self.view_options(cx);
        self.highlight_terms = opts.query.as_ref().map(|q| q.highlight_terms()).unwrap_or_default();
        let sticky: std::sync::Arc<std::collections::HashSet<NodeId>> = if opts.query.is_some() && !self.search_sticky_nodes.is_empty() {
            std::sync::Arc::new(self.search_sticky_nodes.iter().copied().collect())
        } else {
            std::sync::Arc::default()
        };
        let new_rows = self.session.update(cx, |s, _| {
            let (rows, virtuals) = match &opts.query {
                Some(q) if !q.is_empty() => {
                    let mut scan = flowie_core::flatten::FilterRows::new(&s.ws.tree, self.zoom, q.clone(), opts.hide_completed)
                        .with_expansion(opts.search_expanded.clone(), opts.keep_visible)
                        .with_sticky(sticky);
                    scan.advance(&s.ws.tree, usize::MAX);
                    scan.finish()
                }
                _ => flowie_core::flatten_mapped(&s.ws.tree, self.zoom, &opts),
            };
            s.ws.tree.add_virtuals(virtuals);
            rows
        });

        self.apply_rows(new_rows, animate, reset_list, cx);
    }

    /// Update `self.rows` incrementally for local structural edits when a search filter is active,
    /// avoiding a synchronous full-outline rescan on the UI thread while keeping newly created or
    /// edited bullets visible.
    /// `texts` are rows whose content changed (or that a fold in the results opened or
    /// closed), matched again with what is below them. `keep_edited` keeps rows the user just
    /// created or edited showing even when they don't match; edits from elsewhere don't.
    pub(super) fn try_incremental_search_refresh(&mut self, changes: &[Change], texts: &[NodeId], keep_edited: bool, cx: &mut App) -> bool {
        if changes.len() + texts.len() > 256 {
            return false;
        }
        let opts = self.view_options(cx);
        let Some(query) = opts.query else { return false };
        let hide_completed = opts.hide_completed;
        let hide = hide_completed && !query.wants_completed();
        let new_rows_opt = {
            let s = self.session.read(cx);
            let tree = &s.ws.tree;
            if self.zoom.is_virtual() || !tree.contains(self.zoom) || tree.node(self.zoom).mirror != ROOT {
                return false;
            }
            if texts.is_empty() && changes.iter().all(|c| matches!(c.edit, TreeEdit::Fold { .. })) {
                return true;
            }
            let mut affected: Vec<NodeId> = Vec::new();
            for &id in texts {
                if id.is_virtual() || tree.record(id).is_some_and(|n| n.mirror != ROOT) {
                    return false;
                }
                if !affected.contains(&id) {
                    affected.push(id);
                }
            }
            let mut created_in_tx: NodeIdSet = NodeIdSet::default();
            let mut sticky: NodeIdSet = self.search_sticky_nodes.clone();
            for c in changes {
                if c.id.is_virtual() {
                    return false;
                }
                match &c.edit {
                    TreeEdit::Fold { .. } => continue,
                    TreeEdit::Create { .. } => {
                        if tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                            return false;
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
                            return false;
                        }
                        if !affected.contains(&c.id) {
                            affected.push(c.id);
                        }
                    }
                    TreeEdit::Set(patch) => {
                        if matches!(patch.after.field(), Field::Mirror) || tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                            return false;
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
                let Some(chain) = ancestor_chain_below(tree, self.zoom, id) else { return false };
                live_roots.push((chain, id));
            }
            let mut total_nodes = 0usize;
            for &(_, root_id) in &live_roots {
                let mut stack = vec![root_id];
                while let Some(u) = stack.pop() {
                    total_nodes += 1;
                    if total_nodes > MAX_INCREMENTAL_SEARCH_SUBTREE {
                        return false;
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
                    &query,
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
                            let end =
                                pos + 1 + new_rows[pos + 1..parent_range.end].partition_point(|&r| child_at_depth(tree, r, lvl) == curr);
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

            Some((query.highlight_terms(), new_rows))
        };

        let Some((highlights, new_rows)) = new_rows_opt else { return false };
        self.highlight_terms = highlights;
        self.apply_rows(new_rows, true, false, cx);
        true
    }

    /// Match `ids` (rows whose content changed, or that a fold in the results opened or
    /// closed) against the search again with what is below them, or read the results again.
    pub(super) fn refresh_search_rows(&mut self, ids: &[NodeId], animate: bool, cx: &mut gpui::Context<Self>) {
        if self.search_task.is_some() || !self.try_incremental_search_refresh(&[], ids, false, cx) {
            self.refilter(animate, cx);
        }
    }

    /// Read the page again: search results across idle slices on a large outline, keeping
    /// the list where it is, instead of one synchronous scan.
    pub(super) fn refilter(&mut self, animate: bool, cx: &mut gpui::Context<Self>) {
        if !self.query.is_empty() && self.session.read(cx).ws.tree.len() >= crate::search_work::LARGE_OUTLINE {
            self.filter_rows_keeping(false, cx);
        } else {
            self.refresh(animate, cx);
        }
    }

    /// Incrementally splice `self.rows` and `self.display` for local structural or fold edits in
    /// unfiltered pages showing no mirror rows, avoiding O(N) `flatten_mapped` + `changed_ranges`.
    /// A mirror elsewhere in the outline (the tutorial has one) doesn't matter: only one that
    /// rows the edit brings in could show.
    pub(super) fn try_incremental_outline_refresh(&mut self, changes: &[Change], animate: bool, cx: &mut App) -> bool {
        if !self.query.is_empty()
            || self.search_task.is_some()
            || !self.virtual_rows.is_empty()
            || self.zoom.is_virtual()
            || self.rows_had_uncommitted_journal
        {
            return false;
        }
        if changes.is_empty() {
            return true;
        }
        if changes.len() > MAX_SPLICED_CHANGES {
            return false;
        }

        enum Plan {
            NoOp,
            LocalSplice { row_removed: Range<usize>, new_rows: Vec<Row> },
            MultiStage { remove_spans: Vec<Range<usize>>, insertions: Vec<(Vec<NodeId>, Vec<Row>)> },
        }

        let plan_opt: Option<(Plan, Vec<flowie_core::Node>)> = {
            let s = self.session.read(cx);
            let tree = &s.ws.tree;
            let hide_completed = s.hide_completed;
            if !tree.contains(self.zoom) || tree.node(self.zoom).mirror != ROOT || changes.iter().any(|c| tree.has_mirror_within(c.id)) {
                return false;
            }

            let mut old_positions: NodeIdMap<(NodeId, String)> = NodeIdMap::default();
            let mut created_in_tx: NodeIdSet = NodeIdSet::default();
            let mut fold_ids: Vec<NodeId> = Vec::new();
            let mut fold_seen: NodeIdSet = NodeIdSet::default();
            let mut structural_ids: Vec<NodeId> = Vec::new();
            let mut structural_seen: NodeIdSet = NodeIdSet::default();
            let mut removed_ghosts: Vec<flowie_core::Node> = Vec::new();

            for c in changes {
                if c.id.is_virtual() || c.id == self.zoom {
                    return false;
                }
                match &c.edit {
                    TreeEdit::Fold { .. } => {
                        if tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                            return false;
                        }
                        if fold_seen.insert(c.id) {
                            fold_ids.push(c.id);
                        }
                    }
                    TreeEdit::Create { .. } => {
                        if tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                            return false;
                        }
                        created_in_tx.insert(c.id);
                        if structural_seen.insert(c.id) {
                            structural_ids.push(c.id);
                        }
                    }
                    TreeEdit::Remove(old_node) => {
                        if old_node.mirror != ROOT {
                            return false;
                        }
                        if !created_in_tx.contains(&c.id) {
                            old_positions.entry(c.id).or_insert_with(|| (old_node.parent, old_node.rank.clone()));
                        }
                        if animate && !tree.contains(c.id) {
                            removed_ghosts.push((**old_node).clone());
                        }
                        if structural_seen.insert(c.id) {
                            structural_ids.push(c.id);
                        }
                    }
                    TreeEdit::Set(patch) => {
                        let field = patch.after.field();
                        if matches!(field, Field::Mirror) || tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                            return false;
                        }
                        match field {
                            Field::Position => {
                                if !created_in_tx.contains(&c.id) {
                                    if let Value::Position { parent, rank } = &patch.before {
                                        old_positions.entry(c.id).or_insert_with(|| (*parent, rank.clone()));
                                    } else {
                                        return false;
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
                            Field::Mirror => return false,
                        }
                    }
                }
            }

            // Pure content-only transaction (kind/color/checkbox when !hide_completed): zero row topology changes.
            if structural_ids.is_empty() && fold_ids.is_empty() {
                Some((Plan::NoOp, removed_ghosts))
            } else if structural_ids.is_empty() && fold_ids.len() == 1 {
                // Single-branch fold / unfold fast path.
                let id = fold_ids[0];
                if let Some(row_ix) = self.resolve_row_index_in(id, tree) {
                    if !tree.contains(id) {
                        return false;
                    }
                    let collapsed = tree.node(id).collapsed;
                    let base_depth = self.rows[row_ix].depth;
                    if collapsed {
                        let row_end = row_ix + 1 + self.rows[row_ix + 1..].iter().take_while(|r| r.depth > base_depth).count();
                        let count = row_end - (row_ix + 1);
                        if count == 0 {
                            Some((Plan::NoOp, removed_ghosts))
                        } else if count > LAZY_DISPLAY_POS_THRESHOLD {
                            None
                        } else {
                            Some((Plan::LocalSplice { row_removed: (row_ix + 1)..row_end, new_rows: Vec::new() }, removed_ghosts))
                        }
                    } else {
                        if self.rows.get(row_ix + 1).is_some_and(|r| r.depth > base_depth) {
                            return false;
                        }
                        let Some(next_d) = base_depth.checked_add(1) else {
                            return false;
                        };
                        let Some(sub_rows) = collect_visible_children_capped(tree, id, next_d, hide_completed, LAZY_DISPLAY_POS_THRESHOLD)
                        else {
                            return false;
                        };
                        if sub_rows.is_empty() {
                            Some((Plan::NoOp, removed_ghosts))
                        } else {
                            Some((Plan::LocalSplice { row_removed: (row_ix + 1)..(row_ix + 1), new_rows: sub_rows }, removed_ghosts))
                        }
                    }
                } else {
                    // Folded node is not visible in the current zoom/collapsed view.
                    Some((Plan::NoOp, removed_ghosts))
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
                            return false;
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
                            Err(_) => return false,
                        }
                    };
                    let Some(ix) = old_ix else { continue };
                    let base_depth = self.rows[ix].depth;
                    let end = ix + 1 + self.rows[ix + 1..].iter().take_while(|r| r.depth > base_depth).count();
                    if end - ix > LAZY_DISPLAY_POS_THRESHOLD {
                        return false;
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
                    return false;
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
                        return false;
                    };
                    let mut sub_rows = vec![Row { id: root_id, depth, role: SearchRole::None }];
                    if !tree.node(root_id).collapsed {
                        let Some(next_d) = depth.checked_add(1) else {
                            return false;
                        };
                        let budget = LAZY_DISPLAY_POS_THRESHOLD.saturating_sub(total_inserted + 1);
                        let Some(kids) = collect_visible_children_capped(tree, root_id, next_d, hide_completed, budget) else {
                            return false;
                        };
                        sub_rows.extend(kids);
                    }
                    total_inserted += sub_rows.len();
                    if total_inserted > LAZY_DISPLAY_POS_THRESHOLD {
                        return false;
                    }
                    insertions.push((chain, sub_rows));
                }

                // Phase 3: build splice plan.
                if merged_removes.is_empty() && insertions.is_empty() {
                    Some((Plan::NoOp, removed_ghosts))
                } else if merged_removes.len() == 1 && insertions.is_empty() {
                    Some((Plan::LocalSplice { row_removed: merged_removes.pop().unwrap(), new_rows: Vec::new() }, removed_ghosts))
                } else if merged_removes.is_empty() && insertions.len() == 1 {
                    let (chain, sub_rows) = insertions.pop().unwrap();
                    let Some(pos) = find_insert_pos_excluding(&self.rows, &(0..0), tree, &chain) else {
                        return false;
                    };
                    Some((Plan::LocalSplice { row_removed: pos..pos, new_rows: sub_rows }, removed_ghosts))
                } else if merged_removes.len() == 1 && insertions.len() == 1 {
                    let rem_r = merged_removes.pop().unwrap();
                    let (chain, sub_rows) = insertions.pop().unwrap();
                    let Some(ins_v) = find_insert_pos_excluding(&self.rows, &rem_r, tree, &chain) else {
                        return false;
                    };
                    let orig_ins = if ins_v <= rem_r.start { ins_v } else { ins_v + rem_r.len() };
                    let env_lo = rem_r.start.min(orig_ins);
                    let env_hi = rem_r.end.max(orig_ins);
                    if env_hi - env_lo <= 256 {
                        let kept_len = (env_hi - env_lo) - rem_r.len();
                        let mut env_rows = Vec::with_capacity(kept_len + sub_rows.len());
                        let split_v = ins_v - env_lo;
                        let mut emitted = 0usize;
                        for (ix, &row) in self.rows[env_lo..env_hi].iter().enumerate() {
                            let phys_ix = env_lo + ix;
                            if phys_ix >= rem_r.start && phys_ix < rem_r.end {
                                continue;
                            }
                            if emitted == split_v {
                                env_rows.extend_from_slice(&sub_rows);
                            }
                            env_rows.push(row);
                            emitted += 1;
                        }
                        if emitted == split_v {
                            env_rows.extend_from_slice(&sub_rows);
                        }
                        Some((Plan::LocalSplice { row_removed: env_lo..env_hi, new_rows: env_rows }, removed_ghosts))
                    } else {
                        Some((Plan::MultiStage { remove_spans: vec![rem_r], insertions: vec![(chain, sub_rows)] }, removed_ghosts))
                    }
                } else {
                    Some((Plan::MultiStage { remove_spans: merged_removes, insertions }, removed_ghosts))
                }
            }
        };

        let Some((plan, removed_ghosts)) = plan_opt else {
            return false;
        };
        for ghost in removed_ghosts {
            self.ghosts.insert(ghost.id, ghost);
        }

        match plan {
            Plan::NoOp => {
                let display = std::mem::take(&mut self.display);
                self.splice_height_estimates(&display, 0..0, 0..0, cx);
                self.display = display;
            }
            Plan::LocalSplice { row_removed, new_rows } => {
                self.apply_local_row_splice(row_removed, new_rows, animate, cx);
            }
            Plan::MultiStage { remove_spans, insertions } => {
                let rem_animate = animate && insertions.is_empty();
                for span in remove_spans.into_iter().rev() {
                    self.apply_local_row_splice(span, Vec::new(), rem_animate, cx);
                }
                // Subtrees that land before the same row (pasted or moved siblings) go in as
                // one splice, last first so the earlier positions stay put.
                let positions: Option<Vec<usize>> = {
                    let tree = &self.session.read(cx).ws.tree;
                    insertions.iter().map(|(chain, _)| find_insert_pos_excluding(&self.rows, &(0..0), tree, chain)).collect()
                };
                let Some(positions) = positions.filter(|p| p.is_sorted()) else {
                    self.refresh(animate, cx);
                    return true;
                };
                let mut groups: Vec<(usize, Vec<Row>)> = Vec::new();
                for ((_, sub_rows), pos) in insertions.into_iter().zip(positions) {
                    match groups.last_mut() {
                        Some((at, rows)) if *at == pos => rows.extend(sub_rows),
                        _ => groups.push((pos, sub_rows)),
                    }
                }
                if groups.len() > MAX_SPLICES {
                    self.refresh(animate, cx);
                    return true;
                }
                for (pos, rows) in groups.into_iter().rev() {
                    self.apply_local_row_splice(pos..pos, rows, animate, cx);
                }
            }
        }
        true
    }

    fn apply_local_row_splice(&mut self, row_removed: Range<usize>, new_rows: Vec<Row>, animate: bool, cx: &App) {
        let old_display = std::mem::take(&mut self.display);
        let d_start = if row_removed.start == 0 { 0 } else { self.row_to_display_index(row_removed.start - 1) + 1 };
        let d_end = if row_removed.end < self.rows.len() { self.row_to_display_index(row_removed.end) } else { old_display.len() };
        let removed = d_start..d_end;
        let replacement = if animate && removed.len().max(new_rows.len()) <= MAX_ANIMATED_ROWS {
            self.animate_splice(&old_display[removed.clone()], &new_rows, cx)
        } else {
            new_rows.iter().map(|&row| DisplayRow { row, leaving: false }).collect()
        };
        self.rows.splice(row_removed, new_rows);
        self.rows_gen = self.rows_gen.wrapping_add(1);
        self.install_splice(old_display, removed, replacement, false, cx);
        if let Some(b) = self.block {
            let tree = &self.session.read(cx).ws.tree;
            if self.resolve_row_index_in(b.anchor, tree).is_none() || self.resolve_row_index_in(b.head, tree).is_none() {
                self.block = None;
            }
        }
    }

    pub(super) fn apply_rows(&mut self, new_rows: Vec<Row>, animate: bool, reset_list: bool, cx: &App) {
        // Unchanged rows on either side need no animation or hash table updates.
        let old_display = std::mem::take(&mut self.display);
        let (removed, inserted) = changed_ranges(&old_display, &new_rows, |a, b| !a.leaving && a.row == *b);
        let middle = &new_rows[inserted.clone()];
        let replacement = if animate && removed.len().max(inserted.len()) <= MAX_ANIMATED_ROWS {
            self.animate_splice(&old_display[removed.clone()], middle, cx)
        } else {
            middle.iter().map(|&row| DisplayRow { row, leaving: false }).collect()
        };
        self.rows = new_rows;
        self.rows_gen = self.rows_gen.wrapping_add(1);
        self.rows_had_uncommitted_journal = !self.session.read(cx).ws.tree.journal().is_empty();
        self.install_splice(old_display, removed, replacement, reset_list, cx);
        if let Some(b) = self.block {
            let tree = &self.session.read(cx).ws.tree;
            if self.resolve_row_index_in(b.anchor, tree).is_none() || self.resolve_row_index_in(b.head, tree).is_none() {
                self.block = None;
            }
        }
    }

    fn animate_splice(&mut self, old: &[DisplayRow], new: &[Row], cx: &App) -> Vec<DisplayRow> {
        let tree = &self.session.read(cx).ws.tree;
        let can_render = |id| tree.contains(id) || self.ghosts.contains_key(&tree.resolve(id));
        let previous: Vec<Row> =
            old.iter().filter(|d| (!d.leaving || !self.anims.is_leaving_done(d.row.id)) && can_render(d.row.id)).map(|d| d.row).collect();
        let old_ids: NodeIdSet = old.iter().filter(|d| !d.leaving).map(|d| d.row.id).collect();
        let merged = merge_leaving(&previous, new);
        for d in &merged {
            if d.leaving {
                if self.anims.t(d.row.id, Channel::Leave).is_none() {
                    self.anims.start(d.row.id, Channel::Leave, anim::ROW_OUT);
                }
            } else {
                self.anims.clear_leave(d.row.id);
                if !old_ids.contains(&d.row.id) {
                    self.anims.start(d.row.id, Channel::Enter, anim::ROW_IN);
                }
            }
        }
        merged
    }

    fn install_splice(
        &mut self,
        mut display: Vec<DisplayRow>,
        removed: Range<usize>,
        replacement: Vec<DisplayRow>,
        reset_list: bool,
        cx: &App,
    ) {
        let inserted = removed.start..removed.start + replacement.len();
        let new_len = display.len() - removed.len() + replacement.len();
        self.display_pos.update_splice(&display, &removed, &replacement, new_len);
        // A live row never shares its display ID with another row. Real mirrors have their own
        // ID and each projected child is keyed by its occurrence. Only track exceptional rows.
        // Drop leave tweens for rows a reset or a bulk edit removes before their animation ends.
        let has_leaving_in_replacement = replacement.iter().any(|d| d.leaving);
        let delta = replacement.len() as isize - removed.len() as isize;
        let mut next_leaving =
            Vec::with_capacity(self.leaving_indices.len() + if has_leaving_in_replacement { replacement.len() } else { 0 });
        let mut repl_inserted = false;
        let push_repl = |out: &mut Vec<usize>| {
            if has_leaving_in_replacement {
                for (d, i) in replacement.iter().zip(inserted.clone()) {
                    if d.leaving {
                        out.push(i);
                    }
                }
            }
        };
        for &ix in &self.leaving_indices {
            if ix < removed.start {
                next_leaving.push(ix);
            } else if ix < removed.end {
                let id = display[ix].row.id;
                if !has_leaving_in_replacement || !replacement.iter().any(|d| d.leaving && d.row.id == id) {
                    self.anims.clear_leave(id);
                }
            } else {
                if !repl_inserted {
                    push_repl(&mut next_leaving);
                    repl_inserted = true;
                }
                next_leaving.push(ix.checked_add_signed(delta).expect("leaving index underflow"));
            }
        }
        if !repl_inserted {
            push_repl(&mut next_leaving);
        }
        if !self.virtual_rows.is_empty() {
            if removed.len() == display.len() {
                self.virtual_rows.clear();
            } else if !removed.is_empty() {
                let dropped: NodeIdSet = display[removed.clone()].iter().filter(|d| d.row.id.is_virtual()).map(|d| d.row.id).collect();
                if !dropped.is_empty() {
                    self.virtual_rows.retain(|id| !dropped.contains(id));
                }
            }
        }
        self.virtual_rows.extend(replacement.iter().filter(|d| !d.leaving && d.row.id.is_virtual()).map(|d| d.row.id));
        self.leaving_indices = next_leaving;
        let changed = !removed.is_empty() || !inserted.is_empty();
        let anchor = if changed && !reset_list { self.splice_anchor(&display, &removed, &replacement, new_len) } else { None };
        let old_len = display.len();
        if removed == (0..old_len) {
            display = replacement;
        } else if changed {
            display.splice(removed.clone(), replacement);
        }
        let skip_reset = reset_list && !changed && self.list.item_count() == old_len + HEAD + 1;
        if skip_reset {
            self.list.scroll_to(gpui::ListOffset::default());
        } else if reset_list || self.list.item_count() != old_len + HEAD + 1 || inserted.len() > BULK_ROWS {
            self.list.reset_with_uniform_height(new_len + HEAD + 1, self.row_height_hint(&display, cx));
        } else if changed {
            self.list.splice(removed.start + HEAD..removed.end + HEAD, inserted.len());
        }
        if let Some(anchor) = anchor {
            self.list.scroll_to(anchor);
        }
        if reset_list && !skip_reset {
            self.heights.invalidate();
        } else {
            self.splice_height_estimates(&display, removed, inserted, cx);
        }
        self.display = display;
        self.display_gen = self.display_gen.wrapping_add(1);
        self.sync_scroll_top_row();
    }

    fn splice_anchor(
        &self,
        old: &[DisplayRow],
        removed: &Range<usize>,
        replacement: &[DisplayRow],
        new_len: usize,
    ) -> Option<gpui::ListOffset> {
        let scroll_top = self.list.logical_scroll_top();
        let top = scroll_top.item_ix.checked_sub(HEAD)?;
        let repl_map: OnceCell<NodeIdMap<usize>> = OnceCell::new();
        let new_pos = |old_ix: usize, id: NodeId| -> Option<usize> {
            if old_ix < removed.start {
                return Some(old_ix);
            }
            if old_ix >= removed.end {
                return Some(old_ix - removed.len() + replacement.len());
            }
            if replacement.len() <= 256 {
                replacement.iter().position(|d| d.row.id == id).map(|rel| removed.start + rel)
            } else {
                let map = repl_map.get_or_init(|| {
                    let mut m = NodeIdMap::with_capacity_and_hasher(replacement.len(), Default::default());
                    for (rel, d) in replacement.iter().enumerate() {
                        m.insert(d.row.id, removed.start + rel);
                    }
                    m
                });
                map.get(&id).copied()
            }
        };
        if let Some(ix) = old.get(top).and_then(|d| new_pos(top, d.row.id)) {
            return Some(gpui::ListOffset { item_ix: ix + HEAD, offset_in_item: scroll_top.offset_in_item });
        }
        if top == old.len() {
            return Some(gpui::ListOffset { item_ix: new_len + HEAD, offset_in_item: scroll_top.offset_in_item });
        }
        let mut depth = old.get(top)?.row.depth;
        let ancestor = old[..top].iter().enumerate().rev().find_map(|(old_ix, d)| {
            if d.row.depth >= depth {
                return None;
            }
            depth = d.row.depth;
            new_pos(old_ix, d.row.id)
        });
        let neighbor = || (top..old.len()).chain((0..top).rev()).find_map(|old_ix| new_pos(old_ix, old[old_ix].row.id));
        let item_ix = ancestor.or_else(neighbor).map_or(0, |ix| ix + HEAD);
        Some(gpui::ListOffset { item_ix, offset_in_item: px(0.) })
    }

    pub fn row_height_hint(&self, rows: &[DisplayRow], cx: &App) -> gpui::Pixels {
        let cfg = self.config.read(cx).config();
        let theme = cx.theme();
        let spacing = cfg.line_spacing;
        let base_row = spacing.line_h() + 6.0 + 2.0 * spacing.extra_row_pad();
        if rows.is_empty() {
            return px(base_row);
        }
        let has_cached = self.has_cached_heights();
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        let list_w = f32::from(self.list.viewport_bounds().size.width);
        let list_w = if list_w > 0. { list_w } else { 900. };
        let column = cfg.content_width.max_px().map_or(list_w, |max| list_w.min(max));
        let bottom_pad = 3.0 + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);
        let (mut total, mut count) = (0.0f32, 0usize);
        for ix in sample_indices(rows.len(), HINT_SAMPLE) {
            let d = rows[ix];
            if d.leaving {
                continue;
            }
            if has_cached {
                if let Some(h) = self.heights.cached_height(d.row.id, d.row.depth) {
                    total += h;
                    count += 1;
                    continue;
                }
            }
            if !tree.contains(d.row.id) {
                continue;
            }
            let src = tree.content(d.row.id);
            let (font_size, line_h, top_pad) = row_metrics_with(src.kind, spacing, &theme.content);
            let text_w = column - 2. * PAD_X - d.row.depth as f32 * INDENT - 24.;
            let per_line = (text_w / (font_size * 0.5)).max(20.);
            let lines = (src.text.chars().count() as f32 / per_line).ceil().max(1.);
            let note = if src.note.is_empty() { 0.0 } else { note_line_h };
            let image = self.row_image(d.row.id, cx).map_or(0.0, |(_, info)| flowie_ui::image::image_box(info).1 + 6.0);
            total += line_h * lines + top_pad + bottom_pad + note + image;
            count += 1;
        }
        px(if count == 0 { base_row } else { total / count as f32 })
    }

    pub fn tick(&mut self, cx: &App) {
        if self.leaving_indices.iter().any(|&ix| self.anims.is_leaving_done(self.display[ix].row.id)) {
            let first = self.leaving_indices[0];
            let last = self.leaving_indices.last().copied().unwrap();
            if last - first <= 256 {
                let display = std::mem::take(&mut self.display);
                let range = first..last + 1;
                let tree = &self.session.read(cx).ws.tree;
                let new = display[range.clone()]
                    .iter()
                    .copied()
                    .filter(|d| {
                        if !d.leaving || !self.anims.is_leaving_done(d.row.id) {
                            return true;
                        }
                        self.anims.clear_leave(d.row.id);
                        let real = tree.resolve(d.row.id);
                        if !tree.contains(real) {
                            self.ghosts.remove(&real);
                        }
                        false
                    })
                    .collect();
                self.install_splice(display, range, new, false, cx);
            } else {
                // Distant leaving rows (e.g. consecutive deletes in different regions): remove
                // finished runs from right to left so each splice stays O(1) without spanning the gap.
                let mut finished_runs: Vec<Range<usize>> = Vec::new();
                for &ix in &self.leaving_indices {
                    if self.anims.is_leaving_done(self.display[ix].row.id) {
                        if let Some(last_run) = finished_runs.last_mut() {
                            if ix == last_run.end {
                                last_run.end = ix + 1;
                                continue;
                            }
                        }
                        finished_runs.push(ix..ix + 1);
                    }
                }
                for run in finished_runs.into_iter().rev() {
                    let display = std::mem::take(&mut self.display);
                    {
                        let tree = &self.session.read(cx).ws.tree;
                        for d in &display[run.clone()] {
                            self.anims.clear_leave(d.row.id);
                            let real = tree.resolve(d.row.id);
                            if !tree.contains(real) {
                                self.ghosts.remove(&real);
                            }
                        }
                    }
                    self.install_splice(display, run, Vec::new(), false, cx);
                }
            }
        }
        self.anims.gc();
        if !self.ghosts.is_empty() && self.leaving_indices.is_empty() {
            self.ghosts.clear();
        }
        if self.zoom_tween.is_some_and(|t| t.done()) {
            self.zoom_tween = None;
        }
        if self.search_tween.is_some_and(|(t, _)| t.done()) {
            self.search_tween = None;
        }
    }

    pub fn is_animating(&self) -> bool {
        self.anims.any_running()
            || self.zoom_tween.is_some()
            || self.search_tween.is_some()
            || !self.leaving_indices.is_empty()
            || self.wheel.running()
            || self.follow_edit > 0
            || self.follow_row.is_some()
    }

    pub fn row_index(&self, id: NodeId) -> Option<usize> {
        let ix = self.display_index(id)?;
        Some(ix - self.leaving_indices.partition_point(|&leaving| leaving < ix))
    }

    pub(super) fn sync_scroll_top_row(&self) {
        self.display_pos.set_scroll_top_row(self.list.logical_scroll_top().item_ix.saturating_sub(HEAD));
    }

    pub fn display_index(&self, id: NodeId) -> Option<usize> {
        self.display_pos.lookup(&self.display, id)
    }

    pub(super) fn list_item(&self, id: NodeId) -> Option<usize> {
        if id == self.zoom && id != ROOT {
            return Some(0);
        }
        self.display_index(id).map(|ix| ix + HEAD)
    }

    pub fn row_on_screen(&self, id: NodeId) -> bool {
        let Some(ix) = self.list_item(id) else { return false };
        let view = self.list.viewport_bounds();
        self.list.bounds_for_item(ix).is_some_and(|b| b.top() < view.bottom() && b.bottom() > view.top())
    }

    fn reveal_list_item(&self, ix: usize) {
        let before = self.list.logical_scroll_top();
        self.list.scroll_to_reveal_item(ix);
        if ix > before.item_ix {
            let after = self.list.logical_scroll_top();
            if after.item_ix < before.item_ix || (after.item_ix == before.item_ix && after.offset_in_item < before.offset_in_item) {
                self.list.scroll_to(before);
            }
        }
        self.sync_scroll_top_row();
    }

    pub(crate) fn reveal(&self, id: NodeId) {
        if let Some(ix) = self.list_item(id) {
            self.reveal_list_item(ix);
        }
    }

    pub(crate) fn reveal_in(&self, id: NodeId, cx: &App) {
        let ix = {
            let tree = &self.session.read(cx).ws.tree;
            self.list_item_in(id, tree)
        };
        if let Some(ix) = ix {
            self.reveal_list_item(ix);
        }
    }

    /// Brings a row the page didn't put there itself (an agent's edit) into view. The list
    /// counts rows it hasn't drawn as next to no height, so revealing one far below the drawn
    /// rows lands short of it; the height map knows every row, but only after the next frame
    /// has synced it with the rows. So the reveal is retried by the map for a few frames.
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub fn reveal_followed(&mut self, id: NodeId) {
        self.follow_edit = 0;
        self.heights.note_scroll();
        self.reveal(id);
        self.follow_row = Some((id, 8));
    }

    pub fn follow_row_frame(&mut self) {
        let Some((id, left)) = self.follow_row else { return };
        let Some(ix) = self.list_item(id) else {
            self.follow_row = None;
            return;
        };
        if self.row_fully_on_screen(id) {
            self.follow_row = None;
            return;
        }
        if !self.reveal_list_item_by_map(ix) {
            self.reveal_list_item(ix);
        }
        self.follow_row = (left > 1).then_some((id, left - 1));
    }

    /// Scrolls the least that shows item `ix` by the height map; false while the map is out
    /// of date (it's synced at the start of each frame).
    fn reveal_list_item_by_map(&self, ix: usize) -> bool {
        let Some(top) = self.heights.scroll_top(&self.list, self.zoom) else { return false };
        let Some((row_top, row_h)) = self.heights.item_span(ix) else { return false };
        let view = super::heights::Heights::viewport_height(&self.list);
        if view <= 0. {
            return false;
        }
        let goal = if row_top < top || row_h >= view {
            row_top
        } else if row_top + row_h > top + view {
            row_top + row_h - view
        } else {
            return true;
        };
        let moved = self.heights.scroll_to_px(&self.list, goal);
        self.sync_scroll_top_row();
        moved
    }

    pub fn reveal_edit(&self) {
        let Some(id) = self.editing_node() else { return };
        if self.row_fully_on_screen(id) {
            return;
        }
        self.reveal(id);
    }

    pub fn follow_edit(&mut self) {
        if self.editing_node().is_none() {
            return;
        }
        self.heights.note_scroll();
        self.follow_edit = 8;
        self.reveal_edit();
    }

    pub fn follow_edit_frame(&mut self) {
        if self.follow_edit == 0 {
            return;
        }
        self.reveal_edit();
        let done =
            self.editing_node().is_none_or(|id| self.anims.t(id, Channel::Enter).is_none_or(|t| t >= 1.0) && self.row_fully_on_screen(id));
        if done {
            self.follow_edit = 0;
        } else {
            self.follow_edit -= 1;
        }
    }

    fn row_fully_on_screen(&self, id: NodeId) -> bool {
        let Some(ix) = self.list_item(id) else { return false };
        let view = self.list.viewport_bounds();
        self.list.bounds_for_item(ix).is_some_and(|b| {
            (b.top() >= view.top() && b.bottom() <= view.bottom()) || (b.top() <= view.top() && b.bottom() >= view.bottom())
        })
    }
}
