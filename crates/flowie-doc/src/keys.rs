//! What Return and Backspace do to the outline, shared by the desktop and the native apps. These
//! only change the tree and say where the caret goes; the caller commits the change as one undo
//! step (`Workspace::commit_with_imports`), or uses the `Workspace` methods below, which do both.

use std::ops::Range;

use flowie_core::{Caret, NodeId, Tree, ROOT};

use crate::Workspace;

/// What Return does inside a [`flowie_core::BlockKind::Paragraph`] row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ParagraphEnter {
    /// First Return inserts a line break inside the paragraph; a second Return
    /// right after a line break splits into a new paragraph.
    #[default]
    Newline,
    /// Return splits into a new paragraph right away (and turns an empty
    /// paragraph back into a bullet).
    Split,
}

/// Return in row `id`'s text with the bytes `sel` selected (a caret when empty), on the page
/// at `zoom`, using the default [`ParagraphEnter`] behavior. Returns where the caret goes.
pub fn enter(tree: &mut Tree, id: NodeId, sel: Range<usize>, zoom: NodeId) -> Caret {
    enter_with(tree, id, sel, zoom, ParagraphEnter::default())
}

/// Return in row `id`'s text with the bytes `sel` selected (a caret when empty), on the page
/// at `zoom`. Returns where the caret goes.
///
/// - In the page's title (`id == zoom`): a new first child.
/// - On a mirror: a plain bullet after it.
/// - On a paragraph with [`ParagraphEnter::Newline`]: the first Return inserts a newline
///   inside the row (unless empty, which turns back into a bullet), and a second Return right
///   after a newline removes that newline and splits the row into a new paragraph.
/// - Otherwise the selection goes, and the row splits at the caret (`Tree::split`): the text
///   after it moves to a new bullet below, where the caret goes. At the start of a row an
///   empty bullet goes above, at the end of an expanded parent a first child, and an empty
///   to-do, numbered item or paragraph turns back into a bullet.
pub fn enter_with(tree: &mut Tree, id: NodeId, sel: Range<usize>, zoom: NodeId, paragraph_enter: ParagraphEnter) -> Caret {
    if id == zoom {
        let first = tree.children(id).first().map(|&c| tree.node(c).kind);
        let child = tree.create_at(id, 0, "");
        if let Some(kind) = first {
            tree.set_kind(child, kind.list_kind());
        }
        return Caret { node: child, offset: 0 };
    }
    if tree.node(id).mirror != ROOT {
        let n = tree.create_after(id, "");
        return Caret { node: n, offset: 0 };
    }
    let kind = tree.node(id).kind;
    let text = tree.node(tree.source(id)).text.clone();
    let start = floor_boundary(&text, sel.start);
    let end = floor_boundary(&text, sel.end).max(start);
    if kind == flowie_core::BlockKind::Paragraph && paragraph_enter == ParagraphEnter::Newline {
        if start != end {
            tree.set_text(id, &format!("{}\n{}", &text[..start], &text[end..]));
            return Caret { node: id, offset: start + 1 };
        }
        if text.is_empty() {
            let (node, offset) = tree.split(id, 0);
            return Caret { node, offset };
        }
        if let Some(head) = text[..start].strip_suffix('\n') {
            let split_at = head.len();
            tree.set_text(id, &format!("{head}{}", &text[start..]));
            let (node, offset) = tree.split(id, split_at);
            return Caret { node, offset };
        }
        tree.set_text(id, &format!("{}\n{}", &text[..start], &text[start..]));
        return Caret { node: id, offset: start + 1 };
    }
    if start != end {
        tree.set_text(id, &format!("{}{}", &text[..start], &text[end..]));
    }
    let (node, offset) = tree.split(id, start);
    Caret { node, offset }
}

/// Return in row `id`'s note with the caret at byte `at` (nothing selected), on the page at
/// `zoom`. Inside a note Return inserts a line break, so a second Return on the empty last
/// line leaves the note: that empty line goes, and a new row follows as Return at the end of
/// the row's text would make it (a first child of an expanded parent, else a sibling below;
/// a new first child in the page's title; a plain bullet after a mirror). Returns where the
/// caret goes, or `None` when the caret isn't at the end of a note ending in a line break, and
/// Return should insert one.
pub fn note_enter(tree: &mut Tree, id: NodeId, at: usize, zoom: NodeId) -> Option<Caret> {
    let src = tree.source(id);
    let note = tree.node(src).note.clone();
    if at != note.len() {
        return None;
    }
    let head = note.strip_suffix('\n')?;
    tree.set_note(src, head);
    if id == zoom || tree.node(id).mirror != ROOT {
        let len = tree.node(src).text.len();
        return Some(enter_with(tree, id, len..len, zoom, ParagraphEnter::Split));
    }
    // What `Tree::split` does at the end of the text, except that an empty to-do, numbered
    // item or paragraph keeps its kind: the Return was for the note, not for the row.
    let new = if tree.has_children(id) && !tree.node(id).collapsed {
        let first = tree.node(tree.children(id)[0]).kind;
        let child = tree.create_at(id, 0, "");
        tree.set_kind(child, first.list_kind());
        child
    } else {
        let kind = tree.node(id).kind;
        let sibling = tree.create_after(id, "");
        tree.set_kind(sibling, kind.list_kind());
        sibling
    };
    Some(Caret { node: new, offset: 0 })
}

/// Backspace with the caret at the very start of row `id`'s text (nothing selected), on the
/// page at `zoom`; `prev` is the row shown above it. Returns where the caret goes, or `None`
/// when nothing changes.
///
/// - On an image row (not a mirror), removes its image and turns it back into a plain bullet
///   (keeping its caption text, note, and children), leaving the caret at the start.
/// - An empty plain row (no note, image, mirror or children) goes away; the caret goes to the
///   end of the row above.
/// - Otherwise the row's text joins the end of the row above (`Tree::merge_into`: its note
///   follows that row's note, its children follow that row's children). A row with children
///   doesn't merge into its parent or into a row that has children of its own, and mirror rows
///   don't merge.
pub fn backspace_at_start(tree: &mut Tree, id: NodeId, prev: Option<NodeId>, zoom: NodeId) -> Option<Caret> {
    if id == zoom {
        return None;
    }
    let real = tree.resolve(id);
    let node = tree.node(real);
    if node.mirror == ROOT && node.kind == flowie_core::BlockKind::Image {
        let mut updated = node.clone();
        updated.kind = flowie_core::BlockKind::Bullet;
        updated.image.clear();
        tree.put(updated);
        return Some(Caret { node: id, offset: 0 });
    }
    let prev = prev?;
    if node.mirror == ROOT && node.text.is_empty() && node.note.is_empty() && node.image.is_empty() && !tree.has_children(real) {
        tree.delete(real);
        let offset = tree.node(tree.source(prev)).text.len();
        return Some(Caret { node: prev, offset });
    }
    if tree.has_children(id) && (prev == tree.parent(id) || tree.has_children(prev)) {
        return None;
    }
    let offset = tree.merge_into(id, prev)?;
    Some(Caret { node: prev, offset })
}

/// Move the text at and after `at` in row `id` into the start of its note (when pressing
/// Shift+Enter in the middle of a row's text). Strips one adjacent newline at the split point
/// so multiline paragraphs don't leave an extra blank line on either side.
/// Returns `true` if the node changed.
pub fn split_to_note(tree: &mut Tree, id: NodeId, at: usize) -> bool {
    let src = tree.source(id);
    let node = tree.node(src);
    let text = node.text.clone();
    let at = floor_boundary(&text, at);
    if at >= text.len() {
        return false;
    }
    let (head, tail) = text.split_at(at);
    let head = head.strip_suffix('\n').unwrap_or(head);
    let tail = tail.strip_prefix('\n').unwrap_or(tail);
    let old_note = node.note.clone();
    let new_note = if old_note.is_empty() {
        tail.to_string()
    } else if tail.is_empty() {
        old_note
    } else {
        format!("{tail}\n{old_note}")
    };
    tree.set_text(src, head);
    tree.set_note(src, &new_note);
    true
}

/// The largest char boundary of `text` at or before `at`.
fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

impl Workspace {
    /// [`enter`], as one undo step.
    pub fn enter(&mut self, id: NodeId, sel: Range<usize>, zoom: NodeId) -> Caret {
        self.enter_with(id, sel, zoom, ParagraphEnter::default())
    }

    /// [`enter_with`], as one undo step.
    pub fn enter_with(&mut self, id: NodeId, sel: Range<usize>, zoom: NodeId, paragraph_enter: ParagraphEnter) -> Caret {
        let before = Caret { node: id, offset: sel.start };
        let after = enter_with(&mut self.tree, id, sel, zoom, paragraph_enter);
        self.commit_with_imports(Some(before), Some(after), None);
        after
    }

    /// [`note_enter`], as one undo step when something changed.
    pub fn note_enter(&mut self, id: NodeId, at: usize, zoom: NodeId) -> Option<Caret> {
        let after = note_enter(&mut self.tree, id, at, zoom)?;
        self.commit_with_imports(None, Some(after), None);
        Some(after)
    }

    /// [`backspace_at_start`], as one undo step when something changed.
    pub fn backspace_at_start(&mut self, id: NodeId, prev: Option<NodeId>, zoom: NodeId) -> Option<Caret> {
        let after = backspace_at_start(&mut self.tree, id, prev, zoom)?;
        self.commit_with_imports(Some(Caret { node: id, offset: 0 }), Some(after), None);
        Some(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_core::{flatten, BlockKind};

    /// Text of the page at `root`, one line per visible row, indented.
    fn page(tree: &Tree, root: NodeId) -> String {
        flatten(tree, root, &Default::default())
            .iter()
            .map(|row| format!("{}{}", "  ".repeat(row.depth as usize), tree.node(tree.source(row.id)).text))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The row shown above `id` on the page at `root`.
    fn above(tree: &Tree, root: NodeId, id: NodeId) -> Option<NodeId> {
        let rows = flatten(tree, root, &Default::default());
        let ix = rows.iter().position(|r| r.id == id)?;
        ix.checked_sub(1).map(|i| rows[i].id)
    }

    fn ws() -> Workspace {
        Workspace::new(Tree::new())
    }

    #[test]
    fn return_splits_at_the_caret_and_undoes_in_one_step() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "hello world");
        ws.tree.set_note(a, "note");
        ws.commit_with_imports(None, None, None);
        let caret = ws.enter(a, 5..5, ROOT);
        assert_eq!(page(&ws.tree, ROOT), "hello\n world");
        assert_eq!(caret.offset, 0);
        assert_eq!(ws.tree.node(caret.node).text, " world");
        assert_eq!(ws.tree.node(a).note, "note", "the note stays with the first half");
        assert_eq!(ws.undo(), Some(Some(Caret { node: a, offset: 5 })));
        assert_eq!(page(&ws.tree, ROOT), "hello world");
        assert!(ws.redo().is_some());
        assert_eq!(page(&ws.tree, ROOT), "hello\n world");
    }

    #[test]
    fn return_on_the_empty_last_line_of_a_note_adds_the_next_row() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "a");
        let b = ws.tree.create_at(ROOT, 1, "b");
        ws.tree.set_note(a, "first\n");
        ws.tree.set_note(b, "line");
        ws.commit_with_imports(None, None, None);
        // Not at the end, or no empty last line: Return is a line break.
        assert_eq!(ws.note_enter(a, 2, ROOT), None);
        assert_eq!(ws.note_enter(b, 4, ROOT), None);
        assert_eq!(ws.tree.node(b).note, "line");
        let caret = ws.note_enter(a, "first\n".len(), ROOT).unwrap();
        assert_eq!(caret.offset, 0);
        assert_eq!(ws.tree.node(a).note, "first", "the empty line goes");
        assert_eq!(page(&ws.tree, ROOT), "a\n\nb");
        assert_eq!(ws.tree.children(ROOT)[1], caret.node);
        assert!(ws.undo().is_some());
        assert_eq!(ws.tree.node(a).note, "first\n");
        assert_eq!(page(&ws.tree, ROOT), "a\nb", "one step undoes both");
    }

    #[test]
    fn return_leaving_a_note_follows_the_row() {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "parent");
        let child = tree.create_at(parent, 0, "child");
        tree.set_note(parent, "\n");
        // An expanded parent gets a first child, like Return at the end of its text.
        let caret = note_enter(&mut tree, parent, 1, ROOT).unwrap();
        assert_eq!(tree.children(parent), &[caret.node, child]);
        assert_eq!(tree.node(parent).note, "");
        // An empty to-do keeps its kind and gets a new to-do below.
        let todo = tree.create_at(ROOT, 1, "");
        tree.set_kind(todo, BlockKind::Todo);
        tree.set_note(todo, "x\n");
        let caret = note_enter(&mut tree, todo, 2, ROOT).unwrap();
        assert_eq!(tree.node(todo).kind, BlockKind::Todo);
        assert_eq!(tree.node(caret.node).kind, BlockKind::Todo);
        assert_eq!(tree.children(ROOT)[2], caret.node);
        // In the page's title: a new first child.
        tree.set_note(parent, "\n");
        let caret = note_enter(&mut tree, parent, 1, parent).unwrap();
        assert_eq!(tree.children(parent)[0], caret.node);
    }

    #[test]
    fn return_replaces_the_selection() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "one two three");
        ws.commit_with_imports(None, None, None);
        let caret = ws.enter(a, 3..8, ROOT);
        assert_eq!(page(&ws.tree, ROOT), "one\nthree");
        assert_eq!(ws.tree.node(caret.node).text, "three");
        assert!(ws.undo().is_some());
        assert_eq!(page(&ws.tree, ROOT), "one two three", "one step brings the selection back too");
    }

    #[test]
    fn return_at_the_ends_of_a_row() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "a");
        let b = ws.tree.create_at(ROOT, 1, "b");
        let c = ws.tree.create_at(b, 0, "c");
        ws.commit_with_imports(None, None, None);
        // At the start: an empty bullet above, the caret stays.
        assert_eq!(ws.enter(a, 0..0, ROOT), Caret { node: a, offset: 0 });
        assert_eq!(page(&ws.tree, ROOT), "\na\nb\n  c");
        // At the end of a leaf: an empty bullet below.
        let below = ws.enter(a, 1..1, ROOT);
        assert_eq!(page(&ws.tree, ROOT), "\na\n\nb\n  c");
        assert_eq!(ws.tree.parent(below.node), ROOT);
        // At the end of an expanded parent: a first child.
        let child = ws.enter(b, 1..1, ROOT);
        assert_eq!(ws.tree.children(b), &[child.node, c]);
        // A collapsed one gets a sibling instead.
        ws.tree.set_collapsed(b, true);
        let next = ws.enter(b, 1..1, ROOT);
        assert_eq!(ws.tree.parent(next.node), ROOT);
    }

    #[test]
    fn return_on_an_empty_row() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "");
        let t = ws.tree.create_at(ROOT, 1, "");
        ws.tree.set_kind(t, BlockKind::Todo);
        ws.commit_with_imports(None, None, None);
        // An empty bullet gets another below it, like any row ending at the caret.
        let next = ws.enter(a, 0..0, ROOT);
        assert_ne!(next.node, a);
        assert_eq!(ws.tree.children(ROOT), &[a, next.node, t]);
        // An empty to-do turns into a bullet first.
        assert_eq!(ws.enter(t, 0..0, ROOT), Caret { node: t, offset: 0 });
        assert_eq!(ws.tree.node(t).kind, BlockKind::Bullet);
        assert_eq!(ws.tree.children(ROOT).len(), 3);
    }

    #[test]
    fn return_in_the_title_and_on_a_mirror() {
        let mut ws = ws();
        let page_root = ws.tree.create_at(ROOT, 0, "page");
        let first = ws.tree.create_at(page_root, 0, "first");
        ws.tree.set_kind(first, BlockKind::Todo);
        ws.commit_with_imports(None, None, None);
        let child = ws.enter(page_root, 2..2, page_root);
        assert_eq!(ws.tree.children(page_root), &[child.node, first]);
        assert_eq!(ws.tree.node(child.node).kind, BlockKind::Todo);
        assert_eq!(ws.tree.node(page_root).text, "page", "the title isn't split");

        let mirror = ws.tree.create_mirror(first, ROOT, 1).unwrap();
        ws.commit_with_imports(None, None, None);
        let after = ws.enter(mirror, 2..2, ROOT);
        assert_eq!(ws.tree.children(ROOT), &[page_root, mirror, after.node]);
        assert_eq!(ws.tree.node(first).text, "first");
    }

    #[test]
    fn return_keeps_to_byte_boundaries() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "日记");
        ws.commit_with_imports(None, None, None);
        // Byte 4 is inside 记: the split falls back to the boundary before it.
        ws.enter(a, 4..4, ROOT);
        assert_eq!(page(&ws.tree, ROOT), "日\n记");
    }

    #[test]
    fn backspace_at_the_start_merges_into_the_row_above() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "hello ");
        let b = ws.tree.create_at(ROOT, 1, "world");
        ws.tree.set_note(a, "a's note");
        ws.tree.set_note(b, "b's note");
        ws.tree.set_completed(b, true);
        ws.commit_with_imports(None, None, None);
        let caret = ws.backspace_at_start(b, above(&ws.tree, ROOT, b), ROOT).unwrap();
        assert_eq!(caret, Caret { node: a, offset: 6 });
        assert_eq!(page(&ws.tree, ROOT), "hello world");
        assert_eq!(ws.tree.node(a).note, "a's note\nb's note");
        assert!(!ws.tree.node(a).completed, "the row above keeps its own state");
        assert_eq!(ws.undo(), Some(Some(Caret { node: b, offset: 0 })));
        assert_eq!(page(&ws.tree, ROOT), "hello \nworld");
        assert!(ws.tree.node(b).completed);
    }

    #[test]
    fn backspace_takes_the_children_along() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "a");
        let b = ws.tree.create_at(ROOT, 1, "b");
        let c = ws.tree.create_at(b, 0, "c");
        ws.commit_with_imports(None, None, None);
        let caret = ws.backspace_at_start(b, Some(a), ROOT).unwrap();
        assert_eq!(caret, Caret { node: a, offset: 1 });
        assert_eq!(page(&ws.tree, ROOT), "ab\n  c");
        assert_eq!(ws.tree.children(a), &[c]);
        assert!(ws.undo().is_some());
        assert_eq!(page(&ws.tree, ROOT), "a\nb\n  c");
    }

    #[test]
    fn backspace_on_an_empty_row_deletes_it() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "a");
        let empty = ws.tree.create_at(ROOT, 1, "");
        ws.commit_with_imports(None, None, None);
        assert_eq!(ws.backspace_at_start(empty, Some(a), ROOT), Some(Caret { node: a, offset: 1 }));
        assert!(!ws.tree.contains(empty));
        assert!(ws.undo().is_some());
        assert!(ws.tree.contains(empty));
        // An empty row with a note merges instead, so the note is kept.
        ws.tree.set_note(empty, "keep");
        ws.commit_with_imports(None, None, None);
        assert_eq!(ws.backspace_at_start(empty, Some(a), ROOT), Some(Caret { node: a, offset: 1 }));
        assert_eq!(ws.tree.node(a).note, "keep");
    }

    #[test]
    fn backspace_does_nothing_where_the_desktop_does_nothing() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "a");
        ws.tree.create_at(a, 0, "a1");
        let b = ws.tree.create_at(ROOT, 1, "b");
        let b1 = ws.tree.create_at(b, 0, "b1");
        ws.tree.create_at(b1, 0, "c");
        ws.commit_with_imports(None, None, None);
        let whole = page(&ws.tree, ROOT);
        // The first row, and the page's title.
        assert_eq!(ws.backspace_at_start(a, None, ROOT), None);
        assert_eq!(ws.backspace_at_start(b, Some(b1), b), None);
        // A row with children into a row with children of its own, or into its parent.
        assert_eq!(ws.backspace_at_start(b, Some(a), ROOT), None);
        assert_eq!(ws.backspace_at_start(b1, Some(b), ROOT), None);
        assert_eq!(page(&ws.tree, ROOT), whole);
    }

    #[test]
    fn backspace_at_start_of_image_caption_removes_image_and_keeps_caption() {
        let mut ws = ws();
        let img = ws.tree.create_at(ROOT, 0, "diagram");
        let child = ws.tree.create_at(img, 0, "detail");
        ws.tree.set_note(img, "source note");
        let image_name = "0".repeat(64) + ".png";
        let mut node = ws.tree.node(img).clone();
        node.kind = BlockKind::Image;
        node.image = image_name.clone();
        ws.tree.put(node);
        ws.commit_with_imports(None, None, None);

        // Even as the first row (`prev == None`), Backspace removes the image and converts to a bullet.
        let caret = ws.backspace_at_start(img, None, ROOT).unwrap();
        assert_eq!(caret, Caret { node: img, offset: 0 });
        let after = ws.tree.node(img);
        assert_eq!(after.kind, BlockKind::Bullet);
        assert!(after.image.is_empty());
        assert_eq!(after.text, "diagram");
        assert_eq!(after.note, "source note");
        assert_eq!(ws.tree.children(img), &[child]);

        // Undo brings back the image and its kind.
        assert_eq!(ws.undo(), Some(Some(Caret { node: img, offset: 0 })));
        let restored = ws.tree.node(img);
        assert_eq!(restored.kind, BlockKind::Image);
        assert_eq!(restored.image, image_name);
        assert_eq!(restored.text, "diagram");

        // An image with an empty caption also converts to an empty bullet first instead of deleting the row.
        ws.tree.set_text(img, "");
        ws.commit_with_imports(None, None, None);
        let caret = ws.backspace_at_start(img, None, ROOT).unwrap();
        assert_eq!(caret, Caret { node: img, offset: 0 });
        assert!(ws.tree.contains(img));
        assert_eq!(ws.tree.node(img).kind, BlockKind::Bullet);
        assert!(ws.tree.node(img).image.is_empty());
    }

    #[test]
    fn return_on_a_completed_row_with_a_note_and_children() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "done task");
        ws.tree.set_note(a, "note");
        ws.tree.set_completed(a, true);
        let kid = ws.tree.create_at(a, 0, "kid");
        ws.commit_with_imports(None, None, None);
        let caret = ws.enter(a, 4..4, ROOT);
        assert_eq!(page(&ws.tree, ROOT), "done\n  kid\n task");
        let (head, tail) = (ws.tree.node(a), ws.tree.node(caret.node));
        assert!(head.completed && head.note == "note", "the first half keeps its state and note");
        assert!(!tail.completed && tail.note.is_empty(), "the new bullet starts plain");
        assert_eq!(ws.tree.children(a), &[kid], "the children stay with the first half");
        assert!(ws.undo().is_some());
        assert_eq!(page(&ws.tree, ROOT), "done task\n  kid", "one step undoes it");
        assert!(ws.tree.node(a).completed);
    }

    #[test]
    fn backspace_on_and_below_a_mirror() {
        let mut ws = ws();
        let src = ws.tree.create_at(ROOT, 0, "source");
        let mirror = ws.tree.create_mirror(src, ROOT, 1).unwrap();
        let below = ws.tree.create_at(ROOT, 2, " more");
        ws.commit_with_imports(None, None, None);
        // A mirror row doesn't merge (its link would be lost), and doesn't go when empty.
        assert_eq!(ws.backspace_at_start(mirror, Some(src), ROOT), None);
        assert!(ws.tree.contains(mirror));
        // A row below a mirror joins the mirrored bullet's text.
        assert_eq!(ws.backspace_at_start(below, Some(mirror), ROOT), Some(Caret { node: mirror, offset: 6 }));
        assert_eq!(ws.tree.node(src).text, "source more");
        assert!(!ws.tree.contains(below));
        assert!(ws.undo().is_some());
        assert_eq!(ws.tree.node(src).text, "source");
        assert!(ws.tree.contains(below));
    }

    #[test]
    fn paragraph_newline_mode_inserts_line_break_first_and_splits_on_second_enter() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "hello");
        ws.tree.set_kind(a, BlockKind::Paragraph);
        ws.commit_with_imports(None, None, None);

        // First Enter inserts a newline inside the paragraph.
        let caret = ws.enter_with(a, 5..5, ROOT, ParagraphEnter::Newline);
        assert_eq!(caret, Caret { node: a, offset: 6 });
        assert_eq!(ws.tree.node(a).text, "hello\n");
        assert_eq!(ws.tree.children(ROOT), &[a]);

        // Second Enter right after the newline removes it and creates the next paragraph.
        let caret = ws.enter_with(a, 6..6, ROOT, ParagraphEnter::Newline);
        assert_ne!(caret.node, a);
        assert_eq!(caret.offset, 0);
        assert_eq!(ws.tree.node(a).text, "hello");
        assert_eq!(ws.tree.node(caret.node).kind, BlockKind::Paragraph);
        assert_eq!(ws.tree.node(caret.node).text, "");
        assert_eq!(ws.tree.children(ROOT), &[a, caret.node]);

        // Enter on the empty paragraph turns it back into a bullet.
        let empty = caret.node;
        let caret = ws.enter_with(empty, 0..0, ROOT, ParagraphEnter::Newline);
        assert_eq!(caret, Caret { node: empty, offset: 0 });
        assert_eq!(ws.tree.node(empty).kind, BlockKind::Bullet);

        // Undo steps cleanly walk back: bullet -> empty paragraph -> "hello\n" -> "hello".
        assert!(ws.undo().is_some());
        assert_eq!(ws.tree.node(empty).kind, BlockKind::Paragraph);
        assert_eq!(ws.undo(), Some(Some(Caret { node: a, offset: 6 })));
        assert_eq!(ws.tree.node(a).text, "hello\n");
        assert_eq!(ws.undo(), Some(Some(Caret { node: a, offset: 5 })));
        assert_eq!(ws.tree.node(a).text, "hello");
    }

    #[test]
    fn paragraph_newline_mode_in_middle_and_selection() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "hello world");
        ws.tree.set_kind(a, BlockKind::Paragraph);
        ws.commit_with_imports(None, None, None);

        // Selection replacement inserts a newline inside the paragraph.
        let caret = ws.enter_with(a, 5..6, ROOT, ParagraphEnter::Newline);
        assert_eq!(caret, Caret { node: a, offset: 6 });
        assert_eq!(ws.tree.node(a).text, "hello\nworld");

        // Second Enter right after that newline splits into two paragraphs.
        let caret = ws.enter_with(a, 6..6, ROOT, ParagraphEnter::Newline);
        assert_eq!(ws.tree.node(a).text, "hello");
        assert_eq!(ws.tree.node(caret.node).text, "world");
        assert_eq!(ws.tree.node(caret.node).kind, BlockKind::Paragraph);
    }

    #[test]
    fn paragraph_split_mode_splits_immediately() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "hello");
        ws.tree.set_kind(a, BlockKind::Paragraph);
        ws.commit_with_imports(None, None, None);

        let caret = ws.enter_with(a, 5..5, ROOT, ParagraphEnter::Split);
        assert_ne!(caret.node, a);
        assert_eq!(caret.offset, 0);
        assert_eq!(ws.tree.node(a).text, "hello");
        assert_eq!(ws.tree.node(caret.node).kind, BlockKind::Paragraph);
        assert_eq!(ws.tree.node(caret.node).text, "");
    }

    #[test]
    fn split_to_note_moves_trailing_text_and_handles_existing_note_and_newlines() {
        let mut ws = ws();
        let a = ws.tree.create_at(ROOT, 0, "hello world");
        ws.commit_with_imports(None, None, None);

        // At the end: nothing moves.
        assert!(!split_to_note(&mut ws.tree, a, 11));
        assert_eq!(ws.tree.node(a).text, "hello world");
        assert_eq!(ws.tree.node(a).note, "");

        // In the middle: trailing text moves into the empty note.
        assert!(split_to_note(&mut ws.tree, a, 5));
        assert_eq!(ws.tree.node(a).text, "hello");
        assert_eq!(ws.tree.node(a).note, " world");

        // Existing note: new tail goes before it on a new line.
        ws.tree.set_text(a, "first second");
        ws.tree.set_note(a, "existing");
        assert!(split_to_note(&mut ws.tree, a, 6));
        assert_eq!(ws.tree.node(a).text, "first ");
        assert_eq!(ws.tree.node(a).note, "second\nexisting");

        // Multiline paragraph: strips the newline at the split boundary.
        ws.tree.set_text(a, "line1\nline2");
        ws.tree.set_note(a, "");
        assert!(split_to_note(&mut ws.tree, a, 5));
        assert_eq!(ws.tree.node(a).text, "line1");
        assert_eq!(ws.tree.node(a).note, "line2");

        ws.tree.set_text(a, "line1\nline2");
        ws.tree.set_note(a, "");
        assert!(split_to_note(&mut ws.tree, a, 6));
        assert_eq!(ws.tree.node(a).text, "line1");
        assert_eq!(ws.tree.node(a).note, "line2");
    }
}
