//! What a row says about the bullets below it: how many to-dos are done, and how many
//! children a fold hides.
//!
//! Both are remembered per branch and forgotten when something below changes, so a page can
//! ask on every frame. A change forgets only the branches above it, which are then summed
//! again from their children's counts.

use std::cell::RefCell;

use super::{BlockKind, Node, NodeId, NodeIdMap, NodeIdSet, Tree, ROOT};

/// The to-dos below a bullet, at any depth. Mirrors count as what they show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TodoCount {
    pub done: u32,
    pub total: u32,
}

impl TodoCount {
    fn add(&mut self, other: Self) {
        self.done = self.done.saturating_add(other.done);
        self.total = self.total.saturating_add(other.total);
    }
}

/// Counts by the source record whose children they sum. A branch is in `todos` only if every
/// branch below it is too, which lets `Tree::forget_above` stop at the first one missing.
#[derive(Debug, Default)]
pub(super) struct BranchCounts {
    todos: NodeIdMap<TodoCount>,
    /// Children that aren't completed, for parents asked about with completed bullets hidden.
    open: NodeIdMap<u32>,
}

impl BranchCounts {
    pub(super) fn clear(&mut self) {
        self.todos.clear();
        self.open.clear();
    }

    pub(super) fn remove(&mut self, id: NodeId) {
        self.todos.remove(&id);
        self.open.remove(&id);
    }

    fn is_empty(&self) -> bool {
        self.todos.is_empty() && self.open.is_empty()
    }
}

/// Whether replacing one version of a record with the other changes what it adds to a count.
pub(super) fn counts_alike(a: &Node, b: &Node) -> bool {
    a.kind == b.kind && a.completed == b.completed && a.mirror == b.mirror
}

impl Tree {
    /// The to-dos below `id` (for a mirror, below its source).
    pub fn todos_below(&self, id: NodeId) -> TodoCount {
        let id = self.source(id);
        let children = self.children(id);
        if children.is_empty() {
            return TodoCount::default();
        }
        let todos = &mut self.counts.borrow_mut().todos;
        if let Some(known) = todos.get(&id) {
            return *known;
        }
        // A branch being summed counts as empty if it turns up below itself, which only
        // mirrors that arrived from another device can cause. The sums that leaves short
        // depend on where counting started, so they only serve this call.
        let mut unsettled = NodeIdSet::default();
        unsettled.insert(id);
        todos.insert(id, TodoCount::default());
        let mut stack = vec![(id, children.iter(), TodoCount::default(), false)];
        loop {
            let (branch, rest, sum, short) = stack.last_mut().expect("the asked branch ends the loop");
            let Some(&child) = rest.next() else {
                let (branch, sum, short) = (*branch, *sum, *short);
                todos.insert(branch, sum);
                if !short {
                    unsettled.remove(&branch);
                }
                stack.pop();
                let Some((_, _, above, above_short)) = stack.last_mut() else {
                    for branch in unsettled {
                        todos.remove(&branch);
                    }
                    return sum;
                };
                above.add(sum);
                *above_short |= short;
                continue;
            };
            let node = self.node_real(child);
            let source = if node.mirror == ROOT { node } else { self.content(child) };
            if source.kind == BlockKind::Todo {
                sum.add(TodoCount { done: u32::from(source.completed), total: 1 });
            }
            let below = self.children_unchecked(source.id);
            if below.is_empty() {
                continue;
            }
            if let Some(known) = todos.get(&source.id) {
                sum.add(*known);
                *short |= unsettled.contains(&source.id);
            } else {
                unsettled.insert(source.id);
                todos.insert(source.id, TodoCount::default());
                stack.push((source.id, below.iter(), TodoCount::default(), false));
            }
        }
    }

    /// How many children opening `id` shows, leaving out completed ones with `hide_completed`.
    pub fn child_count(&self, id: NodeId, hide_completed: bool) -> usize {
        let id = self.source(id);
        let children = self.children(id);
        if !hide_completed || children.is_empty() {
            return children.len();
        }
        let count = || children.iter().filter(|&&c| !self.content(c).completed).count() as u32;
        *self.counts.borrow_mut().open.entry(id).or_insert_with(count) as usize
    }

    /// `parent` gained, lost or reordered children.
    pub(super) fn forget_children(&self, parent: NodeId) {
        let mut counts = self.counts.borrow_mut();
        if !counts.is_empty() {
            counts.remove(parent);
            self.forget_above(parent, &mut counts);
        }
    }

    /// `child` came to or is leaving `parent`'s list. Most bullets have no to-dos to bring or
    /// take, and then a parent with thousands of children needn't be summed again.
    pub(super) fn forget_child(&self, parent: NodeId, child: NodeId) {
        let mut counts = self.counts.borrow_mut();
        if counts.is_empty() {
            return;
        }
        counts.open.remove(&parent);
        let brings_none = self.nodes.get(&child).is_some_and(|n| n.mirror == ROOT && n.kind != BlockKind::Todo)
            && (self.children_unchecked(child).is_empty() || counts.todos.get(&child).is_some_and(|c| c.total == 0));
        if !(brings_none && counts.todos.contains_key(&parent)) {
            counts.todos.remove(&parent);
            self.forget_above(parent, &mut counts);
        }
    }

    /// `id` itself changed what it adds to the branches showing it.
    pub(super) fn forget_record(&self, id: NodeId) {
        let mut counts = self.counts.borrow_mut();
        if !counts.is_empty() {
            for parent in self.shown_under(id) {
                counts.open.remove(&parent);
            }
            self.forget_above(id, &mut counts);
        }
    }

    fn forget_above(&self, id: NodeId, counts: &mut BranchCounts) {
        let mut stack: Vec<NodeId> = self.shown_under(id).collect();
        while let Some(branch) = stack.pop() {
            if counts.todos.remove(&branch).is_some() {
                stack.extend(self.shown_under(branch));
            }
        }
    }

    /// The parents of `id` and of its mirrors.
    fn shown_under(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let mirrors = self.index.mirrors.get(&id).into_iter().flatten().copied();
        std::iter::once(id).chain(mirrors).filter(|&n| n != ROOT).filter_map(|n| self.nodes.get(&n)).map(|n| self.view_parent(n))
    }
}

pub(super) type Counts = RefCell<BranchCounts>;

#[cfg(test)]
mod tests {
    use super::*;

    fn count(done: u32, total: u32) -> TodoCount {
        TodoCount { done, total }
    }

    fn todo(t: &mut Tree, parent: NodeId, text: &str) -> NodeId {
        let id = t.create_at(parent, usize::MAX, text);
        t.set_kind(id, BlockKind::Todo);
        id
    }

    #[test]
    fn a_count_cut_short_by_a_loop_is_not_remembered() {
        let mut t = Tree::new();
        let a = t.create_at(ROOT, 0, "a");
        let b = t.create_at(a, 0, "b");
        todo(&mut t, a, "task");
        // Another device put a mirror of `a` below `a` itself.
        let mut mirror = Node::new(NodeId::random(), b, "a0".into());
        mirror.mirror = a;
        t.apply_remote([crate::tree::Remote::Put(mirror)]);
        assert_eq!(t.todos_below(a), count(0, 1));
        // Once `b` is out, it shows all of `a` through the mirror.
        assert!(t.move_to(b, ROOT, 1));
        assert_eq!((t.todos_below(a), t.todos_below(b)), (count(0, 1), count(0, 1)));
        assert_eq!(t.todos_below(ROOT), count(0, 2));
    }

    #[test]
    fn todos_are_counted_at_any_depth_and_follow_every_edit() {
        let mut t = Tree::new();
        let page = t.create_at(ROOT, 0, "Page");
        let group = t.create_at(page, 0, "Group");
        assert_eq!(t.todos_below(page), count(0, 0));
        let a = todo(&mut t, group, "a");
        let b = todo(&mut t, a, "b");
        assert_eq!((t.todos_below(page), t.todos_below(a)), (count(0, 2), count(0, 1)));
        t.set_completed(b, true);
        assert_eq!((t.todos_below(page), t.todos_below(a)), (count(1, 2), count(1, 1)));
        // A bullet that had no children is no branch yet: the ones above still hear of it.
        let c = todo(&mut t, b, "c");
        assert_eq!(t.todos_below(page), count(1, 3));
        let other = t.create_at(ROOT, 1, "Other");
        assert!(t.move_to(a, other, 0));
        assert_eq!((t.todos_below(page), t.todos_below(other)), (count(0, 0), count(1, 3)));
        t.trash(b);
        assert_eq!(t.todos_below(other), count(0, 1));
        t.untrash(b);
        assert_eq!(t.todos_below(other), count(1, 3));
        t.set_kind(c, BlockKind::Bullet);
        assert_eq!(t.todos_below(other), count(1, 2));
    }

    #[test]
    fn a_mirror_counts_what_it_shows() {
        let mut t = Tree::new();
        let project = t.create_at(ROOT, 0, "Project");
        let task = todo(&mut t, project, "task");
        let week = t.create_at(ROOT, 1, "This week");
        let m = t.create_mirror(project, week, 0).unwrap();
        let alone = t.create_mirror(task, week, 1).unwrap();
        assert_eq!((t.todos_below(week), t.todos_below(m)), (count(0, 2), count(0, 1)));
        t.set_completed(task, true);
        assert_eq!(t.todos_below(week), count(2, 2));
        assert_eq!((t.child_count(week, false), t.child_count(week, true), t.child_count(m, true)), (2, 1, 0));
        t.trash(alone);
        assert_eq!((t.todos_below(week), t.child_count(week, true)), (count(1, 1), 1));
        t.trash(project);
        assert_eq!(t.todos_below(week), count(0, 0), "a mirror whose source is in the Trash shows nothing");
    }

    #[test]
    #[ignore = "timing, run with --release --ignored --nocapture"]
    fn time_counts_in_a_large_outline() {
        let mut t = Tree::new();
        let mut last = ROOT;
        for a in 0..25 {
            let a = t.create_at(ROOT, a, "a");
            for b in 0..100 {
                let b = t.create_at(a, b, "b");
                for c in 0..100 {
                    last = t.create_at(b, c, "c");
                    t.set_kind(last, BlockKind::Todo);
                }
            }
        }
        let time = |what: &str, f: &mut dyn FnMut()| {
            let start = std::time::Instant::now();
            f();
            eprintln!("{what}: {:?}", start.elapsed());
        };
        time("first count of 250k", &mut || assert_eq!(t.todos_below(ROOT).total, 250_000));
        time("1000 toggles, counted after each", &mut || {
            for i in 0..1000 {
                t.set_completed(last, i % 2 == 0);
                assert_eq!(t.todos_below(ROOT).done, u32::from(i % 2 == 0));
            }
        });
        time("1000 lookups", &mut || {
            (0..1000).for_each(|_| {
                std::hint::black_box(t.todos_below(ROOT));
            })
        });
    }

    #[test]
    fn hidden_children_leave_the_child_count() {
        let mut t = Tree::new();
        let page = t.create_at(ROOT, 0, "Page");
        let a = t.create_at(page, 0, "a");
        t.create_at(page, 1, "b");
        assert_eq!((t.child_count(page, false), t.child_count(page, true)), (2, 2));
        t.set_completed(a, true);
        assert_eq!((t.child_count(page, false), t.child_count(page, true)), (2, 1));
        t.set_completed(a, false);
        t.create_at(page, 2, "c");
        assert_eq!(t.child_count(page, true), 3);
    }
}
