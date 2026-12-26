//! The one number a row may show about the bullets below it, the same on every platform.

use flowie_core::{NodeId, TodoCount, Tree};

/// Rows this deep on a page say how far along the to-dos below them are.
pub const PROGRESS_LEVELS: u16 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RowSummary {
    #[default]
    None,
    /// How many children opening this folded row shows.
    Children(u32),
    /// The to-dos below this open row, at any depth.
    Todos(TodoCount),
}

impl RowSummary {
    /// For the row of `id`, `depth` levels into its page and shown folded or not.
    pub fn of(tree: &Tree, id: NodeId, depth: u16, collapsed: bool, hide_completed: bool) -> Self {
        if collapsed {
            return match tree.child_count(id, hide_completed) {
                0 => Self::None,
                n => Self::Children(u32::try_from(n).unwrap_or(u32::MAX)),
            };
        }
        if depth >= PROGRESS_LEVELS {
            return Self::None;
        }
        // One to-do already says itself whether it is done.
        match tree.todos_below(id) {
            count if count.total >= 2 => Self::Todos(count),
            _ => Self::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_core::{BlockKind, ROOT};

    #[test]
    fn a_row_shows_progress_while_open_and_its_children_while_folded() {
        let mut t = Tree::new();
        let page = t.create_at(ROOT, 0, "Page");
        let todos = [0, 1].map(|i| {
            let id = t.create_at(page, i, "todo");
            t.set_kind(id, BlockKind::Todo);
            id
        });
        t.set_completed(todos[0], true);
        let row = |depth, collapsed, hide| RowSummary::of(&t, page, depth, collapsed, hide);
        let progress = RowSummary::Todos(TodoCount { done: 1, total: 2 });
        assert_eq!((row(0, false, false), row(1, false, true), row(2, false, false)), (progress, progress, RowSummary::None));
        assert_eq!((row(5, true, false), row(0, true, true)), (RowSummary::Children(2), RowSummary::Children(1)));
        assert_eq!(RowSummary::of(&t, todos[0], 0, true, false), RowSummary::None, "a leaf has nothing to say");
        t.set_kind(todos[1], BlockKind::Bullet);
        assert_eq!(RowSummary::of(&t, page, 0, false, false), RowSummary::None, "one to-do speaks for itself");
        t.set_completed(todos[1], true);
        assert_eq!(RowSummary::of(&t, page, 0, true, true), RowSummary::None, "opening it would show nothing");
    }
}
