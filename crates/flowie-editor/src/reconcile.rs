//! Keep page state that names bullets in line with the tree after changes the page did not
//! make itself (undo/redo, sync, an agent, a macro that rolled back). Pure: no UI context, so the
//! rules are unit-tested here and `NodePage::reconcile_with_tree` only wires them up.

use std::ops::Range;

use flowie_core::{NodeId, Tree, ROOT};

use crate::state::{BlockSel, DropTarget, Inline, Target};

/// A popover that can close itself when the bullets it names are gone.
pub trait NamesBullets {
    fn close_if_gone(&mut self, live: &dyn Fn(NodeId) -> bool);
}

/// The text being edited: its target and the selection ranges [`reconcile`] may clamp.
pub struct EditSpan<'a> {
    pub target: Target,
    pub sel: &'a mut Range<usize>,
    pub marked: &'a mut Option<Range<usize>>,
}

/// The parts of a page that name bullets, borrowed for [`reconcile`].
pub struct PageIds<'a> {
    pub zoom: &'a mut NodeId,
    pub edit: Option<EditSpan<'a>>,
    pub block: &'a mut Option<BlockSel>,
    pub inline: &'a mut Option<Inline>,
    pub drop: &'a mut Option<DropTarget>,
    pub popover: &'a mut dyn NamesBullets,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// The zoomed page was gone; the zoom is Home now and the list needs a reset.
    pub zoom_gone: bool,
    /// The edited bullet was gone; the caller stops editing (and the session's editing node follows).
    pub edit_dropped: bool,
}

/// Drop what names a bullet no longer in `tree`, and clamp the edit's selection (and IME marked
/// range) to the text it edits now, on a char boundary.
pub fn reconcile(tree: &Tree, page: PageIds<'_>) -> Reconciled {
    let live = |id: NodeId| id == ROOT || tree.contains(id);
    let mut out = Reconciled::default();

    if !live(*page.zoom) {
        *page.zoom = ROOT;
        out.zoom_gone = true;
    }

    let mut editing = None;
    if let Some(e) = page.edit {
        let id = e.target.node();
        let src = live(id).then(|| tree.get(tree.source(id))).flatten();
        match src {
            None => out.edit_dropped = true,
            Some(src) => {
                editing = Some(id);
                let text = match e.target {
                    Target::Text(_) => &src.text,
                    Target::Note(_) => &src.note,
                };
                let clamp = |at: usize| text.floor_char_boundary(at.min(text.len()));
                *e.sel = clamp(e.sel.start)..clamp(e.sel.end);
                *e.marked = e.marked.as_ref().map(|m| clamp(m.start)..clamp(m.end)).filter(|m| !m.is_empty());
            }
        }
    }

    if page.block.is_some_and(|b| !live(b.anchor) || !live(b.head)) {
        *page.block = None;
    }
    // The inline popup belongs to the text being edited; it can't outlive that edit.
    if page.inline.as_ref().is_some_and(|i| !live(i.node) || editing != Some(i.node)) {
        *page.inline = None;
    }
    // External mutations can reorder rows or shift gap indices even when named nodes stay live.
    *page.drop = None;
    page.popover.close_if_gone(&live);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::InlineKind;

    /// What the page keeps of an edit.
    struct Edit {
        target: Target,
        sel: Range<usize>,
        marked: Option<Range<usize>>,
    }

    impl Edit {
        fn new(target: Target, at: usize) -> Edit {
            Edit { target, sel: at..at, marked: None }
        }
    }

    /// A popover naming bullets, open or not.
    #[derive(Default)]
    struct PopoverState(Option<Vec<NodeId>>);

    impl PopoverState {
        fn any_open(&self) -> bool {
            self.0.is_some()
        }
    }

    impl NamesBullets for PopoverState {
        fn close_if_gone(&mut self, live: &dyn Fn(NodeId) -> bool) {
            if self.0.as_ref().is_some_and(|ids| ids.iter().any(|id| !live(*id))) {
                self.0 = None;
            }
        }
    }

    struct State {
        zoom: NodeId,
        edit: Option<Edit>,
        block: Option<BlockSel>,
        inline: Option<Inline>,
        drop: Option<DropTarget>,
        popover: PopoverState,
    }

    impl State {
        fn new(zoom: NodeId) -> Self {
            Self { zoom, edit: None, block: None, inline: None, drop: None, popover: PopoverState::default() }
        }

        fn run(&mut self, tree: &Tree) -> Reconciled {
            let out = reconcile(
                tree,
                PageIds {
                    zoom: &mut self.zoom,
                    edit: self.edit.as_mut().map(|e| EditSpan { target: e.target, sel: &mut e.sel, marked: &mut e.marked }),
                    block: &mut self.block,
                    inline: &mut self.inline,
                    drop: &mut self.drop,
                    popover: &mut self.popover,
                },
            );
            if out.edit_dropped {
                self.edit = None;
            }
            out
        }
    }

    /// Home > page > [a, b]; returns (tree, page, a, b).
    fn outline() -> (Tree, NodeId, NodeId, NodeId) {
        let mut tree = Tree::new();
        let page = tree.create_at(ROOT, 0, "page");
        let a = tree.create_at(page, 0, "héllo wörld");
        let b = tree.create_at(page, 1, "second");
        tree.take_journal();
        (tree, page, a, b)
    }

    #[test]
    fn nothing_changes_while_everything_is_live() {
        let (tree, page, a, b) = outline();
        let mut st = State::new(page);
        st.edit = Some(Edit { sel: 1..3, ..Edit::new(Target::Text(a), 0) });
        st.block = Some(BlockSel { anchor: a, head: b });
        st.inline = Some(Inline { kind: InlineKind::Link, node: a, start: 0, selected: 0 });
        st.popover.0 = Some(vec![b]);

        assert_eq!(st.run(&tree), Reconciled::default());
        assert_eq!(st.zoom, page);
        assert_eq!(st.edit.as_ref().map(|e| e.sel.clone()), Some(1..3));
        assert!(st.block.is_some() && st.inline.is_some() && st.popover.any_open());
    }

    /// Undo of the page's creation while zoomed into it and editing a child: the crash in 1.1.5.
    #[test]
    fn a_removed_zoom_and_edit_fall_back_to_home() {
        let (mut tree, page, a, _) = outline();
        let mut st = State::new(page);
        st.edit = Some(Edit::new(Target::Text(a), 4));
        st.inline = Some(Inline { kind: InlineKind::Slash('/'), node: a, start: 3, selected: 0 });
        tree.delete(page);

        let out = st.run(&tree);
        assert_eq!(out, Reconciled { zoom_gone: true, edit_dropped: true });
        assert_eq!(st.zoom, ROOT);
        assert!(st.edit.is_none());
        assert!(st.inline.is_none(), "the slash menu closes with its edit");
    }

    #[test]
    fn a_shortened_text_clamps_the_selection_to_a_char_boundary() {
        let (mut tree, page, a, _) = outline();
        let mut st = State::new(page);
        // "héllo wörld": byte 2 is inside "é"; select to the end and mark the tail.
        st.edit = Some(Edit { sel: 9..13, marked: Some(9..13), ..Edit::new(Target::Text(a), 0) });
        tree.set_text(a, "hé");

        assert_eq!(st.run(&tree), Reconciled::default());
        let e = st.edit.as_ref().unwrap();
        assert_eq!(e.sel, 3..3);
        assert_eq!(e.marked, None, "an empty marked range is dropped");

        // Byte 2 is inside "é": the caret moves back to its start.
        st.edit.as_mut().unwrap().sel = 2..2;
        st.run(&tree);
        assert_eq!(st.edit.as_ref().unwrap().sel, 1..1);
    }

    #[test]
    fn a_note_edit_clamps_against_the_note() {
        let (mut tree, page, a, _) = outline();
        tree.set_note(a, "note");
        let mut st = State::new(page);
        st.edit = Some(Edit { sel: 2..4, ..Edit::new(Target::Note(a), 0) });
        tree.set_note(a, "n");
        st.run(&tree);
        assert_eq!(st.edit.as_ref().unwrap().sel, 1..1);
    }

    #[test]
    fn a_block_selection_or_drop_naming_a_removed_bullet_is_cleared() {
        let (mut tree, page, a, b) = outline();
        let mut st = State::new(page);
        st.block = Some(BlockSel { anchor: a, head: b });
        st.drop = Some(DropTarget { node: b, below: true, depth: 1, parent: page, index: 2 });
        tree.delete(b);

        assert_eq!(st.run(&tree), Reconciled::default());
        assert!(st.block.is_none());
        assert!(st.drop.is_none());
    }

    #[test]
    fn any_active_drop_target_is_cleared_even_when_bullets_stay_live() {
        let (mut tree, page, a, b) = outline();
        let mut st = State::new(page);
        st.drop = Some(DropTarget { node: b, below: true, depth: 1, parent: page, index: 2 });
        tree.move_to(a, page, 2);

        assert_eq!(st.run(&tree), Reconciled::default());
        assert!(st.drop.is_none());
    }

    #[test]
    fn a_popover_about_a_removed_bullet_closes() {
        let (mut tree, page, a, b) = outline();
        let mut st = State::new(page);
        st.popover.0 = Some(vec![page, a]);
        tree.delete(b);
        st.run(&tree);
        assert!(st.popover.any_open(), "unrelated removal keeps it");
        tree.delete(a);
        st.run(&tree);
        assert!(!st.popover.any_open());
    }

    #[test]
    fn an_inline_popup_for_another_bullet_than_the_edit_closes() {
        let (tree, page, a, b) = outline();
        let mut st = State::new(page);
        st.edit = Some(Edit::new(Target::Text(b), 0));
        st.inline = Some(Inline { kind: InlineKind::Tag('#'), node: a, start: 0, selected: 0 });
        st.run(&tree);
        assert!(st.inline.is_none());
        assert!(st.edit.is_some());
    }
}
