//! Rune's page and navigation tree usually show the same string under the
//! same ID. Keep one immutable snapshot until either view actually diverges.
use super::Positions;
use flowie_core::{BlockKind, NodeId};
use flowie_doc::api::{ImageView, RowRef};
use std::{ops::Deref, rc::Rc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Content {
    pub node: NodeId,
    pub id: String,
    pub text: String,
}

impl Content {
    fn replace(this: &mut Rc<Self>, text: &str) {
        if this.text == text {
            return;
        }
        if let Some(content) = Rc::get_mut(this) {
            text.clone_into(&mut content.text);
        } else {
            *this = Rc::new(Self { node: this.node, id: this.id.clone(), text: text.to_owned() });
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NavItem {
    pub title: Title,
    pub depth: usize,
    pub has_children: bool,
    // The physical tree stores nodes in u32 slots. Both counts fit even
    // when the entire document is a single branch.
    pub(super) child_count: u32,
    pub(super) end: u32,
}

impl NavItem {
    pub(crate) fn from_node(node: NodeId, title: String, depth: usize, children: usize) -> Self {
        Self {
            title: Title(Rc::new(Content { node, id: node.to_string(), text: title })),
            depth,
            has_children: children != 0,
            child_count: children as u32,
            end: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn new(id: String, title: String, depth: usize, has_children: bool) -> Self {
        let mut item = Self::from_node(flowie_core::ROOT, title, depth, usize::from(has_children));
        Rc::get_mut(&mut item.title.0).unwrap().id = id;
        item
    }

    /// Close each branch once, even on a deeply nested page.
    pub(crate) fn set_ends(items: &mut [Self]) {
        for i in (0..items.len()).rev() {
            let mut end = i + 1;
            while end < items.len() && items[end].depth > items[i].depth {
                end = items[end].end as usize;
            }
            items[i].end = end as u32;
        }
    }

    pub(crate) fn rename(&mut self, title: &str) {
        Content::replace(&mut self.title.0, title);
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
        Content::replace(&mut self.content, text);
        if self.note.as_str() != note {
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
        let content = match item {
            Some(item) if item.title.as_str() == row.source.text => Rc::clone(&item.title.0),
            _ => Rc::new(Content {
                node: row.id,
                id: item.map_or_else(|| row.id.to_string(), |v| v.id.clone()),
                text: row.source.text.clone(),
            }),
        };
        RowView {
            content,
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
