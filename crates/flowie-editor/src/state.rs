//! Plain page state that names bullets, shared by the page's rules and its views.

use flowie_core::NodeId;

/// Which text of a bullet is being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Text(NodeId),
    Note(NodeId),
}

impl Target {
    pub fn node(self) -> NodeId {
        match self {
            Target::Text(id) | Target::Note(id) => id,
        }
    }
}

/// A block selection: bullets from `anchor` to `head`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockSel {
    pub anchor: NodeId,
    pub head: NodeId,
}

/// Where a dragged bullet would land.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropTarget {
    pub node: NodeId,
    pub below: bool,
    pub depth: u16,
    pub parent: NodeId,
    pub index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineKind {
    Slash(char),
    Tag(char),
    Link,
}

/// The inline autocomplete popup at the caret.
#[derive(Debug, Clone, PartialEq)]
pub struct Inline {
    pub kind: InlineKind,
    pub node: NodeId,
    pub start: usize,
    pub selected: usize,
}
