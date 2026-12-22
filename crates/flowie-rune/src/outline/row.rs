//! Rune's page and navigation tree usually show the same string under the
//! same ID. Keep one immutable snapshot until either view actually diverges.
use super::{Positions, heights::Width};
use flowie_core::{BlockKind, NodeId};
use flowie_doc::api::{ImageView, RowRef};
use std::{
    cell::OnceCell,
    ops::{Deref, Range},
    rc::Rc,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub id: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Content {
    pub node: NodeId,
    identity: OnceCell<Box<Identity>>,
    pub text: String,
}

impl PartialEq for Content {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node && self.text == other.text
    }
}

impl Eq for Content {}

// The virtualizer and the reverse index operate on the binary UUID. Format
// the canonical ID only for controls, commands and selected rows that need it.
impl Deref for Content {
    type Target = Identity;

    fn deref(&self) -> &Identity {
        self.identity.get_or_init(|| Box::new(Identity { id: self.node.to_string() }))
    }
}

impl Content {
    fn new(node: NodeId, text: String) -> Self {
        Self { node, text, identity: OnceCell::new() }
    }

    fn replace(this: &mut Rc<Self>, text: &str) -> bool {
        if this.text == text {
            return false;
        }
        if let Some(content) = Rc::get_mut(this) {
            text.clone_into(&mut content.text);
        } else {
            *this = Rc::new(Self::new(this.node, text.to_owned()));
        }
        true
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NavItem {
    pub title: Title,
    width: OnceCell<Width>,
    pub depth: usize,
    pub has_children: bool,
    // The physical tree stores nodes in u32 slots. Both counts fit even
    // when the entire document is a single branch.
    pub(super) child_count: u32,
    pub(super) end: u32,
    parent: u32,
}

impl NavItem {
    pub(crate) fn from_node(node: NodeId, title: String, depth: usize, children: usize) -> Self {
        Self {
            title: Title(Rc::new(Content::new(node, title))),
            width: OnceCell::new(),
            depth,
            has_children: children != 0,
            child_count: children as u32,
            end: 0,
            parent: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn new(id: String, title: String, depth: usize, has_children: bool) -> Self {
        let item = Self::from_node(flowie_core::ROOT, title, depth, usize::from(has_children));
        item.title.0.identity.set(Box::new(Identity { id })).unwrap();
        item
    }

    /// Close each branch once. Its direct children get a backlink so revealing
    /// a distant page never needs to walk past all its preceding siblings.
    pub(crate) fn set_ends(items: &mut [Self]) {
        let all = 0..items.len();
        Self::set_ends_in(items, all);
    }

    /// The range must consist of complete sibling subtrees. Their roots keep
    /// the same parent, and all offsets are absolute document positions.
    pub(super) fn set_ends_in(items: &mut [Self], siblings: Range<usize>) {
        let limit = siblings.end;
        for i in siblings.rev() {
            let mut end = i + 1;
            while end < limit && items[end].depth > items[i].depth {
                items[end].parent = i as u32;
                end = items[end].end as usize;
            }
            items[i].end = end as u32;
        }
    }

    pub(crate) fn parent(&self) -> Option<usize> {
        (self.depth > 0).then_some(self.parent as usize)
    }

    pub(crate) fn rename(&mut self, title: &str) {
        if Content::replace(&mut self.title.0, title) {
            self.width.take();
        }
    }
}

impl Deref for NavItem {
    type Target = Content;

    fn deref(&self) -> &Content {
        &self.title.0
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Title(Rc<Content>);

impl Title {
    pub(crate) fn as_str(&self) -> &str {
        &self.0.text
    }
}

impl Deref for Title {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<&str> for Title {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// The document already interns these ten names in its block-kind enum.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct Kind(BlockKind);

impl Kind {
    pub(crate) fn as_str(&self) -> &'static str {
        self.0.name()
    }
}

impl PartialEq<&str> for Kind {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Note(Box<str>);

impl Note {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for Note {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<&str> for Note {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Keep mutable display state next to the shared source. Rare image metadata
/// is separate so ordinary text rows never reserve space for a path.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowView {
    content: Rc<Content>,
    pub(super) width: Width,
    pub note: Note,
    pub image: Option<Box<ImageView>>,
    pub child_count: u32,
    pub number: u32,
    pub depth: u16,
    pub kind: Kind,
    pub completed: bool,
    pub collapsed: bool,
    pub has_children: bool,
    pub is_mirror: bool,
}

impl Deref for RowView {
    type Target = Content;

    fn deref(&self) -> &Content {
        &self.content
    }
}

impl RowView {
    pub(crate) fn update(&mut self, text: &str, note: &str) {
        if Content::replace(&mut self.content, text) {
            self.width = Width::OTHER;
        }
        if self.note.as_str() != note {
            self.width = Width::OTHER;
            self.note = Note(note.into());
        }
    }
}

pub(crate) struct Navigation<'a> {
    pub items: &'a [NavItem],
    pub by_id: &'a Positions,
    pub current: bool,
}

impl RowView {
    pub(super) fn materialize(item: Option<&NavItem>, row: RowRef<'_>) -> RowView {
        // Navigation strips markup and uses the first line. An editor must
        // always receive the complete source, even for hidden delimiters,
        // aliases, or a title awaiting a sync update.
        let mut width = Width::OTHER;
        let content = match item {
            Some(item) if item.title.as_str() == row.source.text => {
                if row.source.note.is_empty()
                    && matches!(row.source.kind, BlockKind::Bullet | BlockKind::Paragraph | BlockKind::Todo | BlockKind::Numbered)
                {
                    width = *item.width.get_or_init(|| Width::plain(&row.source.text));
                }
                Rc::clone(&item.title.0)
            }
            _ => Rc::new(Content::new(row.id, row.source.text.clone())),
        };
        RowView {
            content,
            width,
            depth: row.depth,
            note: Note(row.source.note.as_str().into()),
            kind: Kind(row.source.kind),
            completed: row.source.completed,
            collapsed: row.collapsed,
            child_count: row.child_count as u32,
            has_children: row.child_count != 0,
            is_mirror: row.is_mirror,
            number: row.number,
            image: row.image.map(Box::new),
        }
    }
}

#[cfg(test)]
impl PartialEq<flowie_doc::api::RowView> for RowView {
    fn eq(&self, other: &flowie_doc::api::RowView) -> bool {
        self.id == other.id
            && self.depth == other.depth
            && self.text == other.text
            && self.note.as_str() == other.note
            && self.kind.as_str() == other.kind
            && self.completed == other.completed
            && self.collapsed == other.collapsed
            && self.has_children == other.has_children
            && self.is_mirror == other.is_mirror
            && self.number == other.number
            && self.image.as_deref() == other.image.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::empty;

    #[test]
    fn projection_and_indexing_do_not_format_unmounted_ids() {
        let mut s = empty();
        s.doc.import_text(&"- line\n".repeat(480), None).unwrap();
        s.refresh(true);
        assert!(s.rows.iter().all(|r| r.identity.get().is_none()));
        let id = s.rows[113].node.to_string();
        assert_eq!(s.row_by_id.get(&id), Some(&113));
        assert_eq!(s.tree[113].id, id);
        assert_eq!(s.rows[113].id, id);
        assert_eq!(s.rows.iter().filter(|r| r.identity.get().is_some()).count(), 1);
        let original = s.rows[42].content.as_ref().clone();
        assert_eq!(s.rows[42].id, original.node.to_string());
        assert_eq!(&original, s.rows[42].content.as_ref());

        s.prefs.sidebar = false;
        let rt = crate::tests::window(s, (920., 540.));
        assert!(rt.state.rows[0].identity.get().is_some());
        assert!(rt.state.rows[420].identity.get().is_none());
    }

    #[test]
    fn opening_a_distant_page_only_needs_the_ancestor_labels() {
        let mut s = empty();
        s.doc.import_text(&format!("- page\n{}", "  - leaf\n".repeat(480)), None).unwrap();
        s.refresh(true);
        let id = s.tree.last().unwrap().node.to_string();
        s.go(Some(id.clone()), &mut rune::Tx::default());
        assert_eq!(s.root.as_ref(), Some(&id));
        assert!(s.tree[0].identity.get().is_some());
        assert!(s.tree[1..].iter().all(|item| item.identity.get().is_none()));
    }

    #[test]
    fn labels_share_plain_text_without_exposing_markup_or_truncating_source() {
        let mut s = empty();
        s.doc.import_text("- plain\n- second\n- third", None).unwrap();
        s.refresh(true);
        let bold = s.rows[1].id.clone();
        let lines = s.rows[2].id.clone();
        s.doc.set_text(&bold, "**bold**").unwrap();
        s.doc.set_text(&lines, "first\nsecond").unwrap();
        s.refresh(true);
        assert_eq!(s.rows, s.doc.page(None).unwrap());
        assert!(Rc::ptr_eq(&s.rows[0].content, &s.tree[0].title.0));
        assert_eq!(s.tree[1].title, "bold");
        assert_eq!(s.rows[1].text, "**bold**");
        assert_eq!(s.tree[2].title, "first");
        assert_eq!(s.rows[2].text, "first\nsecond");

        let before = s.rows[0].clone();
        s.rows[0].update("plain", "备注");
        assert!(Rc::ptr_eq(&s.rows[0].content, &before.content));
        assert_eq!(before.note, "");
        s.rows[0].update("edited", "备注");
        assert_eq!(s.tree[0].title, "plain");
        s.tree[0].rename("sidebar");
        assert_eq!(s.rows[0].text, "edited");
        assert_eq!(before.text, "plain");
    }

    #[test]
    fn page_reads_an_external_change_even_before_navigation_refreshes() {
        let mut s = empty();
        s.doc.import_text("- before", None).unwrap();
        s.refresh(true);
        s.doc.set_text(&s.rows[0].id, "after").unwrap();
        s.refresh(false);
        assert_eq!(s.rows[0].text, "after");
        assert_eq!(s.tree[0].title, "before");
        s.refresh(true);
        assert!(Rc::ptr_eq(&s.rows[0].content, &s.tree[0].title.0));
        assert_eq!(s.rows[0].text, "after");
    }
}
