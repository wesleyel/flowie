//! Undo/redo over journaled tree changes. Consecutive typing in the same
//! node coalesces into one step, and so do back-to-back folds.

use std::time::Duration;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::time::Instant;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_time::Instant;

use std::collections::HashMap;

use crate::tree::{Change, Edit, Field, NodeId, NodeIdSet, Tree, Value};

/// Where the caret was, so undo/redo can put it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub node: NodeId,
    pub offset: usize,
    pub in_note: bool,
}

impl Caret {
    #[inline]
    pub const fn text(node: NodeId, offset: usize) -> Self {
        Self { node, offset, in_note: false }
    }

    #[inline]
    pub const fn note(node: NodeId, offset: usize) -> Self {
        Self { node, offset, in_note: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Typing(NodeId),
    Structure,
}

#[derive(Debug)]
struct Step {
    imports: Option<(crate::imports::ImportState, crate::imports::ImportState)>,
    changes: Vec<Change>,
    kind: Kind,
    /// Only expands and collapses, still open to the next one: folding one bullet after
    /// another undoes as a single step.
    folds: bool,
    caret_before: Option<Caret>,
    caret_after: Option<Caret>,
    at: Instant,
}

/// What a step keeps of its changes (oldest first): one patch per field of each record,
/// from the value before the step to the value after it, so typing a sentence keeps one
/// text patch instead of one per keystroke, and none for a field that ends where it
/// started. A record created or removed in between starts its fields afresh, so they still
/// undo in order around it.
fn compact(changes: Vec<Change>) -> Vec<Change> {
    if changes.len() <= 1 {
        if changes.first().is_some_and(|c| match &c.edit {
            Edit::Fold { before, after } => before == after,
            Edit::Set(patch) => patch.before == patch.after,
            _ => false,
        }) {
            return Vec::new();
        }
        return changes;
    }
    let mut kept: Vec<Change> = Vec::with_capacity(changes.len());
    let mut open: HashMap<(NodeId, Field), usize> = HashMap::new();
    for change in changes {
        match change.edit {
            Edit::Fold { before, after } => {
                let key = (change.id, Field::Collapsed);
                if let Some(&ix) = open.get(&key) {
                    match &mut kept[ix].edit {
                        Edit::Fold { after: first_after, .. } => *first_after = after,
                        Edit::Set(first) => first.after = Value::Collapsed(after),
                        _ => {}
                    }
                    continue;
                }
                open.insert(key, kept.len());
                kept.push(Change { id: change.id, edit: Edit::Fold { before, after } });
            }
            Edit::Set(patch) => {
                let key = (change.id, patch.after.field());
                if let Some(&ix) = open.get(&key) {
                    match &mut kept[ix].edit {
                        Edit::Fold { before, .. } => {
                            let before = *before;
                            kept[ix].edit = Edit::set(Value::Collapsed(before), patch.after);
                        }
                        Edit::Set(first) => first.after = patch.after,
                        _ => {}
                    }
                    continue;
                }
                open.insert(key, kept.len());
                kept.push(Change { id: change.id, edit: Edit::Set(patch) });
            }
            edit => {
                for field in Field::ALL {
                    open.remove(&(change.id, field));
                }
                kept.push(Change { id: change.id, edit });
            }
        }
    }
    kept.retain(|c| match &c.edit {
        Edit::Fold { before, after } => before != after,
        Edit::Set(patch) => patch.before != patch.after,
        _ => true,
    });
    kept.shrink_to_fit();
    kept
}

/// Share the boundary of two independent edits, never the steps or their carets.
/// A content change may also stamp Modified (in reverse order after a redo).
/// Skip batches rather than scanning them, and check the actual bytes: a sync
/// between edits can replace this field without creating a local undo step.
fn share_text_boundary(previous: &[Change], next: &mut [Change]) {
    fn index(step: &[Change]) -> Option<usize> {
        match step {
            [_] => Some(0),
            [a, b] if a.id == b.id && b.field() == Some(Field::Modified) => Some(0),
            [a, b] if a.id == b.id && a.field() == Some(Field::Modified) => Some(1),
            _ => None,
        }
    }

    let (Some(i), Some(j)) = (index(previous), index(next)) else { return };
    let (a, b) = (&previous[i], &mut next[j]);
    if a.id != b.id {
        return;
    }
    let (Edit::Set(old), Edit::Set(new)) = (&a.edit, &mut b.edit) else { return };
    match (&old.after, &mut new.before) {
        (Value::Text(from), Value::Text(to)) | (Value::Note(from), Value::Note(to)) if from.as_ref() == to.as_ref() => to.clone_from(from),
        _ => {}
    }
}

#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Back-to-back folds share one step. Off unless the host ends a run when the outline is
    /// left for another page ([`History::seal_all`]); otherwise every commit is its own step.
    merge_folds: bool,
}

const COALESCE: Duration = Duration::from_millis(1200);
const LIMIT: usize = 2000;

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// Let back-to-back folds undo as one step (see [`History::seal_all`]).
    pub fn set_merge_folds(&mut self, merge: bool) {
        self.merge_folds = merge;
    }

    /// Record everything journaled in `tree` since the last commit as one step.
    pub fn commit(&mut self, tree: &mut Tree, kind: Kind, caret_before: Option<Caret>, caret_after: Option<Caret>) {
        self.commit_with_imports(tree, kind, caret_before, caret_after, None);
    }

    pub fn commit_with_imports(
        &mut self,
        tree: &mut Tree,
        kind: Kind,
        caret_before: Option<Caret>,
        caret_after: Option<Caret>,
        imports: Option<(crate::imports::ImportState, crate::imports::ImportState)>,
    ) {
        let (changes, needs_compact) = tree.take_journal_with_compact();
        if changes.is_empty() && imports.is_none() {
            return;
        }
        self.redo.clear();
        if let (Kind::Typing(id), Some(last)) = (kind, self.undo.last_mut()) {
            if last.kind == Kind::Typing(id) && last.at.elapsed() < COALESCE {
                let mut all = std::mem::take(&mut last.changes);
                all.extend(changes);
                last.changes = compact(all);
                last.caret_after = caret_after;
                last.at = Instant::now();
                return;
            }
        }
        let folds = self.merge_folds && imports.is_none() && changes.iter().all(|c| matches!(c.edit, Edit::Fold { .. }));
        if let (true, Some(last)) = (folds, self.undo.last_mut()) {
            if last.folds {
                let mut all = std::mem::take(&mut last.changes);
                all.extend(changes);
                last.changes = compact(all);
                last.caret_after = caret_after;
                last.at = Instant::now();
                if last.changes.is_empty() {
                    // Folded back to where the run started: nothing left to undo.
                    self.undo.pop();
                }
                return;
            }
        }
        let mut changes = if needs_compact { compact(changes) } else { changes };
        if let Some(last) = self.undo.last() {
            share_text_boundary(&last.changes, &mut changes);
        }
        self.undo.push(Step { imports, changes, kind, folds, caret_before, caret_after, at: Instant::now() });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    /// Remember where the just-committed structural edit landed after flattening a mirror.
    /// Change only the occurrence of the same real node, never the undo caret or the text offset.
    pub fn settle_mirror_caret(&mut self, tree: &Tree, before: Caret, after: Caret, row: NodeId) {
        let Some(step) = self.undo.last_mut() else { return };
        if step.kind == Kind::Structure
            && !step.folds
            && step.caret_before == Some(before)
            && step.caret_after == Some(after)
            && row.is_virtual()
            && tree.resolve(row) == after.node
        {
            step.caret_after = Some(Caret { node: row, ..after });
        }
    }

    /// Stop the current typing step from absorbing further keystrokes. A run of folds goes
    /// on across caret moves, so folding bullet after bullet stays one step.
    pub fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.kind = Kind::Structure;
        }
    }

    /// Stop the last step from absorbing anything further, folds included: the outline is
    /// being left for another page.
    pub fn seal_all(&mut self) {
        self.seal();
        if let Some(last) = self.undo.last_mut() {
            last.folds = false;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_imports(&self) -> Option<&crate::imports::ImportState> {
        self.undo.last()?.imports.as_ref().map(|pair| &pair.0)
    }
    pub fn redo_imports(&self) -> Option<&crate::imports::ImportState> {
        self.redo.last()?.imports.as_ref().map(|pair| &pair.1)
    }

    /// The changes the next undo reverts, oldest first (a field changed since is left alone
    /// then, `Tree::revert`).
    pub fn undo_changes(&self) -> &[Change] {
        self.undo.last().map_or(&[], |step| &step.changes)
    }

    /// The changes the next redo makes again, in the same form.
    pub fn redo_changes(&self) -> &[Change] {
        self.redo.last().map_or(&[], |step| &step.changes)
    }

    /// Drop every recorded change to `ids` (records deleted for good, `Tree::purge`), and
    /// every move into or out of them, so undo and redo never bring back part of what is
    /// gone or put a node under it. Steps left with nothing to do go too.
    pub fn forget(&mut self, ids: &[NodeId]) {
        if ids.is_empty() {
            return;
        }
        let ids: NodeIdSet = ids.iter().copied().collect();
        let touches = |c: &Change| ids.contains(&c.id) || c.parents().iter().any(|p| ids.contains(p));
        for stack in [&mut self.undo, &mut self.redo] {
            for step in stack.iter_mut() {
                step.changes.retain(|c| !touches(c));
            }
            stack.retain(|step| !step.changes.is_empty() || step.imports.is_some());
        }
    }

    pub fn undo(&mut self, tree: &mut Tree) -> Option<Option<Caret>> {
        let step = self.undo.pop()?;
        let inverse = tree.revert(&step.changes);
        let caret = step.caret_before;
        self.redo.push(Step { changes: inverse, kind: Kind::Structure, folds: false, ..step });
        Some(caret)
    }

    pub fn redo(&mut self, tree: &mut Tree) -> Option<Option<Caret>> {
        let step = self.redo.pop()?;
        let inverse = tree.revert(&step.changes);
        let caret = step.caret_after;
        self.undo.push(Step { changes: inverse, kind: Kind::Structure, folds: false, ..step });
        Some(caret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::ROOT;

    #[test]
    fn a_change_stays_small() {
        // An import keeps one of these per bullet (#18).
        assert!(std::mem::size_of::<Change>() <= 48, "{}", std::mem::size_of::<Change>());
    }

    #[test]
    fn a_step_keeps_one_patch_per_field() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "");
        t.take_journal();
        let mut h = History::new();
        for len in 1..=50 {
            t.set_text(a, &"x".repeat(len));
            h.commit(&mut t, Kind::Typing(a), None, None);
        }
        t.set_note(a, "n");
        t.set_note(a, "");
        h.commit(&mut t, Kind::Typing(a), None, None);
        let step = &h.undo[0].changes;
        let texts = step.iter().filter(|c| c.field() == Some(Field::Text)).count();
        assert_eq!(texts, 1, "{step:?}");
        assert!(step.iter().all(|c| c.field() != Some(Field::Note)), "a note back where it was keeps no patch");

        h.undo(&mut t).unwrap();
        assert_eq!(t.node(a).text, "");
        h.redo(&mut t).unwrap();
        assert_eq!(t.node(a).text, "x".repeat(50));
    }

    /// Count live UTF-8 storage once per backing allocation, not once per handle.
    fn text_bytes(steps: &[Step]) -> usize {
        let mut buffers = HashMap::new();
        for change in steps.iter().flat_map(|s| &s.changes) {
            let Edit::Set(patch) = &change.edit else { continue };
            for value in [&patch.before, &patch.after] {
                if let Value::Text(s) | Value::Note(s) = value {
                    buffers.insert(s.as_ptr(), s.len());
                }
            }
        }
        buffers.values().sum()
    }

    #[test]
    fn sealed_edits_share_boundaries_without_sharing_undo_steps() {
        const STEPS: usize = 64;
        let prefix = format!("{}页🙂", "a".repeat(8181));
        let version = |n: usize| format!("{prefix}{n:04}");
        let expected = (STEPS + 1) * version(0).len();
        for note in [false, true] {
            let mut t = Tree::new();
            let id = t.create_at(ROOT, 0, "");
            let set = |t: &mut Tree, n| if note { t.set_note(id, &version(n)) } else { t.set_text(id, &version(n)) };
            let caret = |n| Some(if note { Caret::note(id, n) } else { Caret::text(id, n) });
            set(&mut t, 0);
            t.take_journal();
            let mut h = History::new();
            for n in 1..=STEPS {
                set(&mut t, n);
                h.commit(&mut t, Kind::Typing(id), caret(n - 1), caret(n));
                h.seal();
            }
            assert_eq!(h.undo.len(), STEPS);
            assert_eq!(text_bytes(&h.undo), expected);
            for n in (1..=STEPS).rev() {
                assert_eq!(h.undo(&mut t), Some(caret(n - 1)));
                let node = t.node(id);
                assert_eq!(if note { &node.note } else { &node.text }, &version(n - 1));
            }
            assert!(!h.can_undo());
            assert_eq!(text_bytes(&h.redo), expected);
            for n in 1..=STEPS {
                assert_eq!(h.redo(&mut t), Some(caret(n)));
                let node = t.node(id);
                assert_eq!(if note { &node.note } else { &node.text }, &version(n));
            }
            assert!(!h.can_redo());
            assert_eq!(text_bytes(&h.undo), expected);
        }
    }

    #[test]
    fn independent_edits_preserve_intervening_remote_text() {
        let mut t = Tree::new();
        let id = t.create_at(ROOT, 0, "original");
        t.take_journal();
        let mut h = History::new();
        let prefix = "行".repeat(1024);
        t.set_text(id, &format!("{prefix}A"));
        h.commit(&mut t, Kind::Structure, None, None);
        let remote = format!("{prefix}B");
        t.set_text(id, &remote);
        t.take_journal(); // Not part of local undo.
        let local = format!("{prefix}C");
        t.set_text(id, &local);
        h.commit(&mut t, Kind::Structure, None, None);
        h.undo(&mut t).unwrap();
        assert_eq!(t.node(id).text, remote);
        h.undo(&mut t).unwrap();
        assert_eq!(t.node(id).text, remote);
        h.redo(&mut t).unwrap();
        assert_eq!(t.node(id).text, remote);
        h.redo(&mut t).unwrap();
        assert_eq!(t.node(id).text, local);
    }

    #[test]
    fn a_record_created_and_removed_in_one_step_undoes_in_order() {
        let mut t = Tree::new();
        let mut h = History::new();
        let a = t.create_at(ROOT, 0, "one");
        t.set_text(a, "two");
        t.remove(a);
        let b = t.create_at(ROOT, 0, "three");
        t.set_text(b, "four");
        h.commit(&mut t, Kind::Structure, None, None);
        h.undo(&mut t).unwrap();
        assert!(!t.contains(a) && !t.contains(b));
        h.redo(&mut t).unwrap();
        assert!(!t.contains(a));
        assert_eq!(t.node(b).text, "four");
    }

    #[test]
    fn back_to_back_folds_undo_as_one_step() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "a");
        let b = t.create_at(ROOT, 1, "b");
        t.create_at(a, 0, "a1");
        t.create_at(b, 0, "b1");
        let mut h = History::new();
        h.set_merge_folds(true);
        h.commit(&mut t, Kind::Structure, None, None);
        t.set_text(a, "edited");
        h.commit(&mut t, Kind::Structure, None, None);

        t.set_collapsed(a, true);
        h.commit(&mut t, Kind::Structure, None, Some(Caret::text(a, 0)));
        t.set_collapsed(b, true);
        h.commit(&mut t, Kind::Structure, None, Some(Caret::text(b, 0)));
        assert_eq!(h.undo.len(), 3);
        h.undo(&mut t).unwrap();
        assert!(!t.node(a).collapsed && !t.node(b).collapsed, "one undo reopens both");
        assert_eq!(t.node(a).text, "edited", "the edit before them is a step of its own");
        h.redo(&mut t).unwrap();
        assert!(t.node(a).collapsed && t.node(b).collapsed);

        // A caret move (seal) keeps the run; moving to another page (seal_all) ends it.
        h.seal();
        t.set_collapsed(a, false);
        h.commit(&mut t, Kind::Structure, None, None);
        h.seal_all();
        t.set_collapsed(b, false);
        h.commit(&mut t, Kind::Structure, None, None);
        h.undo(&mut t).unwrap();
        assert!(!t.node(a).collapsed && t.node(b).collapsed);
        assert_eq!(h.undo.len(), 4, "a step brought back by redo takes no more folds");

        // Folding back to where the run began leaves no empty step behind.
        let steps = h.undo.len();
        t.set_collapsed(b, false);
        h.commit(&mut t, Kind::Structure, None, None);
        t.set_collapsed(b, true);
        h.commit(&mut t, Kind::Structure, None, None);
        assert_eq!(h.undo.len(), steps);
    }

    #[test]
    fn folds_stay_separate_steps_unless_the_host_merges_them() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "a");
        t.create_at(a, 0, "a1");
        let mut h = History::new();
        h.commit(&mut t, Kind::Structure, None, None);
        t.set_collapsed(a, true);
        h.commit(&mut t, Kind::Structure, None, None);
        t.set_collapsed(a, false);
        h.commit(&mut t, Kind::Structure, None, None);
        assert_eq!(h.undo.len(), 3);
    }
}
