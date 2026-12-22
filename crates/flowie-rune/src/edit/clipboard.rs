//! Markdown is the portable form. Keep only the last successful write in memory
//! so a same-document round trip also restores folded branches and images.
use std::{collections::HashSet, sync::Arc};

use flowie_core::{BlockKind, Item, Tree, io, tree::virtual_id};
use flowie_editor::clipboard::{inside_math_span, is_structured_outline_text, items_to_plain_text};
use rune::ClipboardContent;

use super::{Caret, NodeId, ROOT, State, Tx, api};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct Clipboard {
    serial: u64,
    saved: Option<(u64, String, Arc<[Item]>)>,
}

impl Clipboard {
    pub(super) fn clear(&mut self) {
        self.saved = None;
        self.cancel_pending();
    }
    pub(crate) fn cancel_pending(&mut self) {
        self.serial = self.serial.wrapping_add(1);
    }
    fn lookup(&mut self, tree: u64, text: &str) -> Option<Arc<[Item]>> {
        let (source, markdown, items) = self.saved.as_ref()?;
        if *source == tree && (markdown == text || text.contains("\r\n") && markdown == &text.replace("\r\n", "\n")) {
            return Some(items.clone());
        }
        self.clear();
        None
    }
}

// A delayed clipboard acknowledgement must never delete a different selection.
struct Destination {
    serial: u64,
    tree: u64,
    revision: u64,
    page: Option<String>,
    filter: String,
    caret: Option<api::FocusView>,
    note: bool,
    head: Option<String>,
    selected: HashSet<String>,
}

impl Destination {
    fn capture(s: &State) -> Self {
        Self {
            serial: s.copied.serial,
            tree: s.doc.ws.tree.instance_id(),
            revision: s.doc.ws.tree.revision(),
            page: s.root.clone(),
            filter: s.filter.clone(),
            caret: s.current_focus(),
            note: s.note_mode,
            head: s.selection_head.clone(),
            selected: s.selected.clone(),
        }
    }

    fn unchanged(&self, s: &State, tx: &Tx) -> bool {
        if s.sync.visible() {
            return false;
        }
        !s.blocked
            && !s.reading_mode
            && s.copied.serial == self.serial
            && !s.trash
            && !s.overlay.visible()
            && s.find.is_none()
            && s.sidebar.calendar.is_none()
            && s.math.is_none()
            && self.caret == s.current_focus()
            && self.note == s.note_mode
            && s.editing.as_deref() == self.caret.as_ref().map(|c| c.id.as_str())
            && (!tx.text_focused() || tx.focused() == s.field_key.as_deref())
            && !s.field_key.as_ref().and_then(|k| s.fields.get(k)).is_some_and(|edit| edit.is_composing())
            && s.doc.ws.tree.instance_id() == self.tree
            && s.doc.ws.tree.revision() == self.revision
            && s.root == self.page
            && s.filter == self.filter
            && s.selection_head == self.head
            && s.selected == self.selected
    }
}

impl State {
    fn selected_items(&self, ids: &[String], cutting: bool) -> Result<Vec<Item>, api::Error> {
        let roots = self.doc.block_roots(ids, self.root.as_deref())?;
        let tree = &self.doc.ws.tree;
        let nodes: Vec<_> = roots.iter().filter_map(|id| id.parse().ok()).map(|id| tree.resolve(id)).collect();
        Ok(if cutting || self.filter.is_empty() {
            tree.to_items(&nodes)
        } else {
            let visible: HashSet<_> = self.rows.iter().filter_map(|r| r.id.parse().ok()).map(|id| tree.resolve(id)).collect();
            tree.to_items_where(&nodes, &|id| visible.contains(&id))
        })
    }

    #[cfg(test)]
    pub(crate) fn copy_branches(&self, ids: &[String]) -> Result<String, api::Error> {
        Ok(io::to_markdown(&self.selected_items(ids, false)?))
    }

    pub(super) fn write_selection(&mut self, ids: &[String], action: &str, tx: &mut Tx) {
        let cut = action == "cut";
        let items = match self.selected_items(ids, cut) {
            Ok(items) if !items.is_empty() => items,
            Ok(_) => return,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        self.copied.clear();
        if action == "copy-plain" {
            tx.copy(items_to_plain_text(&items));
            return;
        }
        let serial = self.copied.serial;
        let tree = self.doc.ws.tree.instance_id();
        // A context click outside a selection can cut an entirely different
        // branch. Check the old selection, then delete only what was copied.
        let destination = cut.then(|| (Destination::capture(self), ids.to_vec()));
        let markdown = io::to_markdown(&items);
        tx.copy_then(markdown.clone(), move |s: &mut State, result, tx| {
            if s.copied.serial != serial || s.doc.ws.tree.instance_id() != tree {
                return;
            }
            if result.is_err() {
                s.hint(s.tr("Couldn't copy to the clipboard", "无法写入剪贴板"));
                return;
            }
            s.copied.saved = Some((tree, markdown, items.into()));
            if let Some((destination, ids)) = destination {
                if destination.unchanged(s, tx) && ids.iter().all(|id| s.row_by_id.contains_key(id)) {
                    s.apply_row_action(ids, "delete", tx);
                } else {
                    s.hint(s.tr("Selection changed. Copied without removing items.", "已复制。选区已变化，原条目保留。"));
                }
            }
        });
    }

    fn field_code(&self) -> bool {
        !self.note_mode
            && self
                .editing
                .as_ref()
                .and_then(|id| id.parse().ok())
                .is_some_and(|id| self.doc.ws.tree.contains(id) && self.doc.ws.tree.kind(id) == BlockKind::Code)
    }

    pub(crate) fn copy_field(&mut self, _: bool, _: &mut Tx) -> Option<ClipboardContent> {
        self.copied.clear();
        let edit = self.fields.get(self.field_key.as_ref()?)?;
        if edit.is_composing() || edit.has_extra_carets() {
            return None;
        }
        let (a, b) = edit.range();
        let literal = self.field_code() || crate::markup::link_source(edit);
        let text = flowie_editor::rich_edit::copy_rich_range(&edit.text, a..b, literal);
        (!text.is_empty()).then(|| ClipboardContent::new(text))
    }

    pub(crate) fn copy_plain_field(&mut self, tx: &mut Tx) {
        let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get(key)) else { return };
        let (a, b) = edit.range();
        let range = if a == b { 0..edit.text.len() } else { a..b };
        if !range.is_empty() {
            self.copied.clear();
            let literal = self.field_code() || a != b && crate::markup::link_source(edit);
            tx.copy(flowie_core::markup::plain_text_range(&edit.text, range, literal));
        }
    }

    pub(super) fn paste_selection(&mut self, tx: &mut Tx) {
        let destination = Destination::capture(self);
        tx.read_clipboard(move |s: &mut State, content, tx| {
            if destination.unchanged(s, tx) {
                s.paste_outline_content(content, tx);
            }
        });
    }

    /// Native paste menus and browser paste events can arrive without a key
    /// event. Use the same clipboard precedence as the keyboard shortcut.
    pub(crate) fn paste_outline_content(&mut self, content: &ClipboardContent, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        let Some(head) = self.selection_head.clone() else {
            self.paste_images(content, tx);
            return;
        };
        let text = content.text();
        if let Some(items) = self.copied.lookup(self.doc.ws.tree.instance_id(), text) {
            self.insert_paste(&head, &items, None, tx);
            return;
        }
        if self.paste_images(content, tx) || text.is_empty() || text.contains('\0') {
            return;
        }
        let items = crate::compose::markdown::recognize("", text)
            .unwrap_or_else(|| text.lines().map(|line| Item { text: line.to_owned(), ..Item::default() }).collect());
        self.insert_paste(&head, &items, None, tx);
    }

    /// Preserve copied branches even in code. Treat external source code as
    /// literal text, including lines that look like a Markdown list.
    pub(crate) fn paste_field(&mut self, content: &ClipboardContent, tx: &mut Tx) -> bool {
        let Some(id) = self.editing.clone() else { return false };
        if self.blocked || self.reading_mode || self.trash || self.overlay.visible() || self.find.is_some() || self.math.is_some() {
            return false;
        }
        let Some(node) = id.parse().ok().and_then(|id| self.doc.ws.tree.get(id)) else { return false };
        let kind = self.doc.ws.tree.kind(node.id);
        let code = !self.note_mode && kind == BlockKind::Code;
        let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get(key)) else { return false };
        if edit.is_composing() || edit.has_extra_carets() {
            return false;
        }
        let text = content.text();
        let copied = self.copied.lookup(self.doc.ws.tree.instance_id(), text);
        if !self.note_mode && self.root.as_ref() == Some(&id) {
            return text.is_empty() && self.paste_images(content, tx);
        }
        if !code && !text.is_empty() && crate::markup::link_source(edit) {
            return false;
        }
        let at = edit.focus;
        if let Some(items) = copied {
            return !self.note_mode && self.insert_paste(&id, &items, Some(at), tx);
        }
        let (a, b) = edit.range();
        let in_math = inside_math_span(&edit.text, &(a..b), code);
        if text.is_empty() {
            return (self.note_mode || !in_math) && self.paste_images(content, tx);
        }
        let empty = edit.text.is_empty();
        let literal = self.note_mode || code || in_math;
        // Prefer text to alternate image representations inside literal fields.
        if !literal && self.paste_images(content, tx) {
            return true;
        }
        if !text.contains(['\n', '\r']) {
            return false;
        }
        let normalized;
        let lines = if text.contains('\r') {
            normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            normalized.as_str()
        } else {
            text
        };
        let fenced = !code && !in_math && lines.trim_start().starts_with("$$") && io::is_fenced_display_math_block(lines);
        let prose = matches!(kind, BlockKind::Quote | BlockKind::Paragraph);
        if literal || fenced || prose && !is_structured_outline_text(lines) {
            // Drop one clipboard line terminator, retaining intentional blank
            // lines and indentation within the snippet.
            let snippet = if fenced {
                lines.trim()
            } else if lines.trim_matches('\n').is_empty() {
                lines
            } else {
                lines.strip_suffix('\n').unwrap_or(lines)
            };
            if snippet == text {
                return false;
            }
            let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get_mut(key)) else { return false };
            // Rune's paste hook still triggers the ordinary input and caret
            // callbacks, which isolate this replacement as one undo step.
            edit.paste(snippet);
            return true;
        }
        // The normal empty-bullet composition path also preserves any old
        // children and can focus the last visible imported descendant.
        if empty && !prose {
            return false;
        }
        let Some(items) = crate::compose::markdown::recognize("", lines) else { return false };
        self.insert_paste(&id, &items, Some(at), tx)
    }

    fn insert_paste(&mut self, id: &str, items: &[Item], caret: Option<usize>, tx: &mut Tx) -> bool {
        let Ok(node) = id.parse::<NodeId>() else { return false };
        if !self.row_by_id.contains_key(id) || !self.doc.ws.tree.contains(node) || items.is_empty() {
            return false;
        }
        let parent = self.virtual_parent(id);
        let before = caret.map(|offset| Caret::text(node, offset));
        let after = std::cell::Cell::new(None);
        let added = self.doc.ws.try_transaction(
            before,
            |_| after.get(),
            |ws| {
                let added = insert(&mut ws.tree, node, items, caret.is_some())?;
                if caret.is_some()
                    && let Some(&last) = added.last()
                {
                    after.set(Some(Caret::text(last, ws.tree.content(last).text.len())));
                }
                Ok::<_, ()>(added)
            },
        );
        let Ok(added) = added else { return false };
        if caret.is_none() {
            self.select_created(added.into_iter().map(|id| parent.map_or(id, |p| virtual_id(p, id)).to_string()).collect());
        }
        self.finish_structure(before, after.get(), tx);
        if let Some(head) = &self.selection_head {
            self.reveal_row(head, tx);
        }
        true
    }
}

// Reuse an empty row's stable identity so incoming links and bookmarks survive.
// Nonempty rows remain intact, even when a range of text was selected.
fn insert(tree: &mut Tree, node: NodeId, items: &[Item], editing: bool) -> Result<Vec<NodeId>, ()> {
    let real = tree.resolve(node);
    let parent = tree.parent(real);
    let index = tree.index_in_parent(real);
    if tree.children(parent).get(index) != Some(&real) {
        return Err(());
    }
    let target = tree.node(real);
    let reuse = editing
        && target.mirror == ROOT
        && target.text.is_empty()
        && target.note.is_empty()
        && !target.completed
        && !tree.has_children(real)
        && target.kind != BlockKind::Image;
    let mut added = Vec::new();
    let rest = if reuse {
        let (first, rest) = items.split_first().ok_or(())?;
        let mut row = target.clone();
        row.text.clone_from(&first.text);
        row.note.clone_from(&first.note);
        let keep_prose = rest.is_empty()
            && matches!(row.kind, BlockKind::Quote | BlockKind::Paragraph)
            && matches!(first.kind, BlockKind::Bullet | BlockKind::Paragraph)
            && first.image.is_empty();
        if !keep_prose {
            row.kind = first.kind;
        }
        row.image.clone_from(&first.image);
        row.completed = first.completed;
        row.collapsed = first.collapsed;
        tree.put(row);
        if !first.children.is_empty() && tree.insert_items(real, 0, &first.children).len() != first.children.len() {
            return Err(());
        }
        added.push(real);
        rest
    } else {
        items
    };
    if !rest.is_empty() {
        added.extend(tree.insert_items(parent, index + 1, rest));
    }
    (added.len() == items.len()).then_some(added).ok_or(())
}
