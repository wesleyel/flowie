use crate::{NodeId, Tree};

/// Depth-first traversal in outline order. The cursor holds only the current branch and can
/// release the tree between batches. Restart it if the tree's revision changes.
pub struct OutlineCursor {
    parents: Vec<(NodeId, usize)>,
}

impl OutlineCursor {
    pub fn below(id: NodeId) -> Self {
        Self { parents: vec![(id, 0)] }
    }

    /// A real descendant and its depth (zero for a direct child).
    pub fn next(&mut self, tree: &Tree) -> Option<(NodeId, usize)> {
        while let Some((parent, next)) = self.parents.last_mut() {
            if let Some(&id) = tree.children(*parent).get(*next) {
                *next += 1;
                let depth = self.parents.len() - 1;
                self.parents.push((id, 0));
                return Some((id, depth));
            }
            self.parents.pop();
        }
        None
    }

    /// Skip the children of the node just returned by `next`.
    pub fn skip_children(&mut self) {
        self.parents.pop();
    }
}
