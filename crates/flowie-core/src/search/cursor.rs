use crate::{NodeId, Tree};

/// Depth-first traversal in outline order. The cursor holds only the current branch and can
/// release the tree between batches. Restart it if the tree's revision changes.
pub struct OutlineCursor {
    parents: Vec<(NodeId, usize)>,
    last_pushed: bool,
}

impl OutlineCursor {
    pub fn below(id: NodeId) -> Self {
        Self { parents: vec![(id, 0)], last_pushed: false }
    }

    /// A real descendant and its depth (zero for a direct child).
    #[inline]
    pub fn next(&mut self, tree: &Tree) -> Option<(NodeId, usize)> {
        while let Some((parent, next)) = self.parents.last_mut() {
            if let Some(&id) = tree.children(*parent).get(*next) {
                *next += 1;
                let depth = self.parents.len() - 1;
                if tree.has_children_unchecked(id) {
                    self.parents.push((id, 0));
                    self.last_pushed = true;
                } else {
                    self.last_pushed = false;
                }
                return Some((id, depth));
            }
            self.parents.pop();
        }
        self.last_pushed = false;
        None
    }

    /// Skip the children of the node just returned by `next`.
    #[inline]
    pub fn skip_children(&mut self) {
        if self.last_pushed {
            self.parents.pop();
            self.last_pushed = false;
        }
    }
}
