//! All edits use Flowie's shared journal, including split, join and batch operations.
//! Rune selection offsets are UTF-8 byte offsets. The portable API counts UTF-16 units.
use crate::State;
use flowie_core::{Caret, NodeId, ROOT};
use flowie_doc::{
    api::{self, EditOutcome, ExportFormat, FocusView, TextFormat},
    utf16::{from_utf16, to_utf16},
};
use rune::{Chord, ChordKey, ChordMod, Key, KeyEvent, KeyPlatform, Mods, TextEdit, Tx};

mod clipboard;
pub(crate) use clipboard::Clipboard;
mod depth;
mod history;
pub(crate) mod keys;
mod navigation;
pub(crate) mod paragraph;
mod rich;
mod selection;
#[cfg(test)]
mod tests;

pub(crate) fn field(id: &str, note: bool) -> String {
    format!("{}-{id}", if note { "note" } else { "edit" })
}
pub(crate) fn range_utf16(edit: &TextEdit) -> (u32, u32) {
    let (start, end) = edit.range();
    (to_utf16(&edit.text, start) as u32, to_utf16(&edit.text, end) as u32)
}

/// Rune bypasses window shortcuts during preedit but still offers navigation
/// to the field. Shift+Up must not select the text preceding the candidate
/// and let an IME commit replace it. Leave IME confirmation to the host.
pub(crate) fn composing_key(edit: &TextEdit, e: &KeyEvent) -> Option<bool> {
    edit.is_composing().then_some(matches!(
        e.key,
        Key::Up
            | Key::Down
            | Key::Left
            | Key::Right
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::Tab
            | Key::Backspace
            | Key::Delete
            | Key::Command(_)
    ))
}

impl State {
    pub(crate) fn settle(&mut self) {
        if self.editing.take().is_some() {
            let before = self.doc.ws.tree.revision();
            if let Err(e) = self.doc.set_editing(None) {
                self.error = Some(e.to_string())
            }
            if before != self.doc.ws.tree.revision() {
                crate::sync::refresh(self)
            }
        }
        self.fields.clear();
        self.touch_more = false;
        self.note_mode = false;
        self.field_key = None;
        self.input_caret = None;
        self.pending_rename = None;
        self.slash = None;
    }

    pub(crate) fn raw(&self, id: &str, note: bool) -> Option<&str> {
        if self.root.as_deref() == Some(id) {
            return Some(self.page_text(note));
        }
        self.row_by_id.get(id).and_then(|&i| self.rows.get(i)).map(|r| if note { r.note.as_str() } else { r.text.as_str() })
    }

    pub(crate) fn bind_field(&mut self, id: &str, note: bool) -> Option<&mut TextEdit> {
        if self.reading_mode {
            return None;
        }
        let k = field(id, note);
        if !self.fields.contains_key(&k) {
            let text = self.raw(id, note)?.to_owned();
            self.fields.insert(k.clone(), TextEdit::new(&text));
            crate::formula::mark_field(self, id, note);
        }
        self.fields.get_mut(&k)
    }

    pub(crate) fn activate(&mut self, id: &str, note: bool) {
        if self.reading_mode {
            return;
        }
        self.find = None;
        let k = field(id, note);
        if self.field_key.as_deref() == Some(&k) || self.raw(id, note).is_none() {
            return;
        }
        self.slash = None;
        self.clear_selection();
        self.toast = None;
        self.fields.retain(|key, _| key == &k);
        if self.bind_field(id, note).is_none() {
            return;
        }
        // Body and note share a node in the journal. A new editor starts a
        // distinct typing run even when the user switches fields immediately.
        self.seal_input();
        self.editing = Some(id.to_owned());
        self.field_key = Some(k);
        self.note_mode = note;
        self.remember_input_caret();
        let before = self.doc.ws.tree.revision();
        if let Err(e) = self.doc.set_editing(Some(id)) {
            self.error = Some(e.to_string())
        }
        if before != self.doc.ws.tree.revision() {
            crate::sync::refresh(self)
        }
    }

    pub(crate) fn focus(&mut self, id: &str, note: bool, selection: Option<(u32, u32)>, tx: &mut Tx) {
        if self.raw(id, note).is_none() {
            return;
        }
        if self.reading_mode {
            // Search, query cards and link navigation can reveal an item
            // without mounting a text field or summoning a soft keyboard.
            tx.blur();
            if self.root.as_deref() == Some(id) {
                self.reading_match = None;
                tx.scroll_into_view("page-title");
            } else {
                self.reading_match = Some(id.to_owned());
                self.reveal_row(id, tx);
            }
            return;
        }
        self.activate(id, note);
        if let Some(e) = self.bind_field(id, note) {
            if let Some((a, b)) = selection {
                e.set_selection(from_utf16(&e.text, a as usize), from_utf16(&e.text, b as usize));
            } else {
                e.set_caret(e.text.len());
            }
        }
        self.remember_input_caret();
        let key = field(id, note);
        if self.virtualized() && self.root.as_deref() != Some(id) {
            tx.scroll_into_view_in("page-scroll", self.row_key(id));
            tx.focus_when_shown_in("lines", key, false);
        } else {
            tx.focus(key.clone(), false);
            tx.scroll_into_view(key);
        }
        self.follow_caret(tx);
    }

    pub(crate) fn field_changed(&mut self, id: &str, note: bool) {
        crate::formula::mark_field(self, id, note);
        let k = field(id, note);
        let Some(edit) = self.fields.get(&k) else { return };
        if edit.is_composing() {
            return;
        }
        let Some(previous) = self.raw(id, note) else { return };
        let Ok(node) = id.parse() else { return };
        let after = Caret { node, offset: edit.focus, in_note: note };
        let before = self.input_caret.filter(|c| c.node == node && c.in_note == note).unwrap_or_else(|| {
            let at = edit.last_edit().map_or(edit.focus, |e| e.at as usize + e.removed as usize);
            Caret { offset: previous.floor_char_boundary(at.min(previous.len())), ..after }
        });
        let text = edit.text.clone();
        self.activate(id, note);
        let result = if note {
            self.doc.type_note_with_caret(id, &text, before, after)
        } else {
            self.doc.set_text_with_rename(id, &text, Some(before), Some(after), &mut self.pending_rename)
        };
        let change = match result {
            Ok(out) => out,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        self.input_caret = Some(after);
        if change.structure_changed {
            // A source rendered under a mirror can have virtual IDs. Only the
            // document engine knows the visible aliases in that case.
            self.refresh(true);
        } else {
            let tree = &self.doc.ws.tree;
            for key in change.changed_ids.iter().map(String::as_str).chain(std::iter::once(id)) {
                let Ok(node) = key.parse() else { continue };
                let source = tree.content(node);
                if let Some(&i) = self.row_by_id.get(key) {
                    self.rows[i].update(&source.text, &source.note);
                    self.heights.changed(i);
                }
                if !note && let Some(&i) = self.nav_by_id.get(key) {
                    self.tree[i].rename(&flowie_core::markup::plain_text_cow(source.text.lines().next().unwrap_or("")));
                }
                if self.root.as_deref() == Some(key) {
                    self.page = self.doc.bullet(key).ok();
                }
            }
            self.row_by_id.after_input(tree, node);
            self.revision = self.revision.wrapping_add(1);
        }
        self.slash = if !note && self.root.as_deref() != Some(id) && self.suggestions().is_some() { Some(0) } else { None };
        self.persist();
    }

    pub(crate) fn current_focus(&self) -> Option<FocusView> {
        let id = self.editing.clone()?;
        let (start, end) = range_utf16(self.fields.get(self.field_key.as_ref()?)?);
        Some(FocusView { id, start, end })
    }

    /// A structural operation can return the real id of a node shown through
    /// several mirrors. Keep typing at the occurrence the user was editing.
    fn visible_target(&self, id: &str, near: Option<usize>, virtual_parent: Option<NodeId>) -> Option<String> {
        if self.root.as_deref() == Some(id) {
            return Some(id.to_owned());
        }
        let node = id.parse::<flowie_core::NodeId>().ok()?;
        if (virtual_parent.is_none() || node.is_virtual()) && self.row_by_id.contains_key(id) {
            return Some(id.to_owned());
        }
        let tree = &self.doc.ws.tree;
        let real = tree.resolve(node);
        if let Some(parent) = virtual_parent {
            // Inserting a subtree above a mirror shifts the mirror itself. Its
            // new sibling key stays exact even when the source is now closer.
            let sibling = flowie_core::tree::virtual_id(parent, real).to_string();
            if self.row_by_id.contains_key(&sibling) {
                return Some(sibling);
            }
        }
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let row_node = row.id.parse::<flowie_core::NodeId>().ok()?;
                (tree.resolve(row_node) == real).then_some((
                    row_node.is_virtual() != virtual_parent.is_some(),
                    index.abs_diff(near.unwrap_or_default()),
                    &row.id,
                ))
            })
            .min()
            .map(|(_, _, id)| id.clone())
    }

    pub(crate) fn finish_edit(&mut self, result: Result<EditOutcome, api::Error>, tx: &mut Tx) {
        // The next key or tap must hit the final row, even in the same frame.
        tx.instant();
        match result {
            Err(e) => self.error = Some(e.to_string()),
            Ok(outcome) => {
                self.after_edit(outcome.focus.map(|f| (f, false)), tx);
            }
        }
    }

    // FocusView alone cannot distinguish a body caret from a note caret.
    // Keep that bit from the shared journal when crossing between the two.
    pub(crate) fn finish_caret(&mut self, caret: Option<Caret>, tx: &mut Tx) {
        let tree = &self.doc.ws.tree;
        let focus = caret.filter(|c| tree.contains(c.node)).map(|c| {
            let node = tree.content(c.node);
            let raw = if c.in_note { &node.note } else { &node.text };
            let at = to_utf16(raw, c.offset) as u32;
            (FocusView { id: c.node.to_string(), start: at, end: at }, c.in_note)
        });
        tx.instant();
        self.after_edit(focus, tx);
    }

    fn after_edit(&mut self, focus: Option<(FocusView, bool)>, tx: &mut Tx) {
        let prior = self.current_focus();
        let near = prior.as_ref().and_then(|at| self.row_by_id.get(&at.id)).copied();
        let virtual_parent = prior.as_ref().and_then(|at| self.virtual_parent(&at.id));
        let target = focus.or_else(|| prior.map(|f| (f, self.note_mode)));
        self.settle();
        let keep = target.as_ref().map(|(f, _)| f.id.as_str());
        self.refresh_for_edit(true, keep);
        self.persist();
        if self.selected.is_empty()
            && let Some((FocusView { id, start, end }, note)) = target
        {
            if let Some(row) = self.visible_target(&id, near, virtual_parent) {
                self.focus(&row, note, Some((start, end)), tx);
            } else if let Some(index) = near
                && !self.rows.is_empty()
            {
                // Continue on the next visible line, or at the end of the last.
                let next = self.rows[index.min(self.rows.len() - 1)].id.clone();
                self.focus(&next, false, (index < self.rows.len()).then_some((0, 0)), tx);
            } else {
                tx.blur();
            }
        }
    }
    pub(crate) fn create(&mut self, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        if self.trash {
            self.go(None, tx)
        }
        self.drawer = false;
        self.filter.clear();
        self.clear_selection();
        let result = self.doc.create(self.root.as_deref(), u32::MAX, "");
        self.finish_edit(result, tx);
    }
    pub(crate) fn new_page(&mut self, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        match self.doc.create(None, u32::MAX, "") {
            Ok(outcome) => {
                if let Some(f) = outcome.focus {
                    self.refresh(true);
                    self.persist();
                    self.go(Some(f.id.clone()), tx);
                    self.focus(&f.id, false, None, tx);
                }
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(crate) fn insert_after(&mut self, id: &str, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        self.clear_selection();
        self.filter.clear();
        let result = self.doc.create_after(id, "");
        self.finish_edit(result, tx);
    }
    pub(crate) fn add_task(&mut self, tx: &mut Tx) {
        self.create(tx);
        if let Some(id) = self.editing.clone()
            && self.error.is_none()
        {
            self.set_kind(&id, "todo", tx);
        }
    }
    pub(crate) fn write_here(&mut self, tx: &mut Tx) {
        if let Some(last) = self.rows.last().filter(|r| r.text.is_empty() && r.note.is_empty() && r.image.is_none()) {
            self.focus(&last.id.clone(), false, None, tx);
        } else {
            self.create(tx);
        }
    }

    pub(crate) fn enter(&mut self, id: &str, tx: &mut Tx) {
        if self.root.as_deref() == Some(id) {
            if let Some(first) = self.rows.first().map(|r| r.id.clone()) {
                self.focus(&first, false, Some((0, 0)), tx);
            } else {
                self.create(tx);
            }
            return;
        }
        // The /query completion leaves the caret before the closing braces.
        // Return accepts the query there. At either outer edge it still inserts
        // a sibling, as it would for any other item.
        if id.parse().is_ok_and(|node| self.doc.ws.tree.is_inline_query(node))
            && let Some(edit) = self.fields.get(&field(id, false))
            && edit.focus > 0
            && edit.focus < edit.text.len()
        {
            self.settle();
            tx.blur();
            return;
        }
        let Some(edit) = self.bind_field(id, false) else { return };
        if edit.is_composing() || edit.has_extra_carets() {
            return;
        }
        let (a, b) = edit.range();
        let Ok(node) = id.parse() else { return };
        let root = self.root.as_deref().and_then(|id| id.parse().ok()).unwrap_or(ROOT);
        let ws = &mut self.doc.ws;
        if !ws.tree.contains(node) {
            return;
        }
        let before = Caret::text(node, a);
        let after = rich::enter(&mut ws.tree, node, a..b, root, self.prefs.paragraph_enter);
        ws.commit_with_imports(Some(before), Some(after), None);
        self.keep_search_row(node, false);
        self.keep_search_row(after.node, true);
        self.finish_structure(Some(before), Some(after), tx);
    }
    pub(crate) fn collapse(&mut self, id: &str, value: bool, tx: &mut Tx) {
        if self.editing.as_deref() == Some(id) && id.parse().is_ok_and(|node| self.doc.ws.tree.is_inline_query(node)) {
            self.settle();
            tx.blur();
        }
        if !self.filter.is_empty() {
            self.search_fold([id], value, tx);
            return;
        }
        self.resume_saved_folds();
        let Ok(node) = id.parse() else { return };
        let tree = &mut self.doc.ws.tree;
        if !tree.contains(node)
            || tree.node(node).collapsed == value
            || !(tree.has_children(tree.source(node)) || tree.is_inline_query(node))
        {
            return;
        }
        tree.set_collapsed(node, value);
        let hidden = value
            && self.row_by_id.get(id).is_some_and(|&parent| {
                self.editing
                    .as_ref()
                    .and_then(|k| self.row_by_id.get(k))
                    .is_some_and(|&child| parent < child && child < self.branches[parent].end)
            });
        self.finish_fold(hidden.then_some(node), tx);
    }
    pub(crate) fn toggle_completed(&mut self, id: &str, tx: &mut Tx) {
        let Ok(node) = id.parse() else { return };
        let tree = &self.doc.ws.tree;
        if !tree.contains(node) {
            return;
        }
        let source = tree.source(node);
        let done = !tree.node(source).completed;
        self.remember_input_caret();
        let before = self.input_caret;
        let hiding = done && self.doc.hide_completed() && (self.filter.is_empty() || !self.doc.parse_query(&self.filter).wants_completed());
        let after = if hiding { before.and_then(|caret| self.completion_caret(caret, source)) } else { before };
        let ws = &mut self.doc.ws;
        ws.tree.set_completed(source, done);
        ws.commit_with_imports(before, after, None);
        self.finish_caret(after, tx);
    }
    pub(crate) fn set_kind(&mut self, id: &str, kind: &str, tx: &mut Tx) {
        let res = self.doc.set_kind(id, kind);
        self.finish_edit(res, tx);
    }
    pub(crate) fn restore(&mut self, id: &str, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        let result = self.doc.restore(id);
        self.finish_edit(result, tx);
    }
    pub(crate) fn delete(&mut self, id: &str, tx: &mut Tx) {
        let result = self.doc.delete(id);
        self.finish_edit(result, tx);
        if self.error.is_none() {
            self.undo_notice(self.tr("Moved to Trash", "已移至回收站"));
        }
    }
    pub(crate) fn duplicate(&mut self, id: &str, tx: &mut Tx) {
        let offset = self.current_focus().filter(|f| f.id == id).map(|f| if self.note_mode { 0 } else { f.start });
        let mut result = self.doc.duplicate(id);
        if let Ok(out) = &mut result {
            if let Some(at) = offset
                && let Some(focus) = &mut out.focus
            {
                focus.start = at.min(focus.end);
                focus.end = focus.start;
            } else if self.editing.is_some() {
                // A context click on another bullet leaves the editor in place.
                out.focus = None;
            }
        }
        self.finish_edit(result, tx);
    }
    // Structural comparisons in Tree use physical parents. A mirror page
    // presents its source's children, so its floor is the source itself.
    fn movement_floor(&self) -> Option<String> {
        let root = self.root.as_ref()?.parse().ok()?;
        Some(self.doc.ws.tree.source(root).to_string())
    }

    pub(crate) fn indent(&mut self, id: &str, outdent: bool, tx: &mut Tx) {
        let parents = self.search_parents([id]);
        let res = if outdent { self.doc.outdent(id, self.movement_floor().as_deref()) } else { self.doc.indent(id) };
        self.retain_reparented(parents, outdent);
        self.finish_edit(res, tx)
    }
    pub(crate) fn move_row(&mut self, id: &str, down: bool, tx: &mut Tx) {
        let floor = self.movement_floor();
        let res = if down { self.doc.move_down(id, floor.as_deref()) } else { self.doc.move_up(id, floor.as_deref()) };
        self.finish_edit(res, tx)
    }
    pub(crate) fn edit_note(&mut self, id: &str, tx: &mut Tx) {
        let note = !(self.note_mode && self.editing.as_deref() == Some(id));
        self.focus(id, note, None, tx);
    }

    fn note_from_caret(&mut self, id: &str, at: usize, tx: &mut Tx) {
        let Ok(node) = id.parse::<NodeId>() else { return };
        let ws = &mut self.doc.ws;
        if !ws.tree.contains(node) {
            return;
        }
        if self.note_mode || at >= ws.tree.content(node).text.len() {
            self.edit_note(id, tx);
            return;
        }
        let src = ws.tree.source(node);
        let (stem, full) = flowie_core::markup::default_link_labels_for_text(&ws.tree.node(src).text);
        if flowie_doc::keys::split_to_note(&mut ws.tree, node, at) {
            let (new_stem, new_full) = flowie_core::markup::default_link_labels_for_text(&ws.tree.node(src).text);
            ws.tree.sync_default_link_labels(src, &stem, &full, &new_stem, &new_full);
            let note = Caret::note(node, 0);
            ws.commit_with_imports(Some(Caret::text(node, at)), Some(note), None);
            self.finish_caret(Some(note), tx);
        }
    }

    fn leave_note_on_blank_line(&mut self, id: &str, at: usize, tx: &mut Tx) -> bool {
        let Ok(node) = id.parse::<NodeId>() else { return false };
        let root = self.root.as_ref().and_then(|s| s.parse().ok()).unwrap_or(ROOT);
        if self.doc.ws.tree.contains(node)
            && let Some(caret) = self.doc.ws.note_enter(node, at, root)
        {
            self.keep_search_row(caret.node, true);
            self.finish_structure(Some(Caret::note(node, at)), Some(caret), tx);
            return true;
        }
        false
    }

    pub(crate) fn undo(&mut self, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        if let Some(caret) = self.doc.ws.undo() {
            self.toast = None;
            self.restore_history(caret, tx);
        }
    }
    pub(crate) fn redo(&mut self, tx: &mut Tx) {
        if self.reading_mode {
            return;
        }
        if let Some(caret) = self.doc.ws.redo() {
            if !self.filter.is_empty()
                && let Some(after) = caret
            {
                self.retain_recreated_row(after.node);
            }
            self.restore_history(caret, tx);
        }
    }
    pub(crate) fn export_clipboard(&mut self, tx: &mut Tx) {
        match self.doc.export_text(ExportFormat::Markdown, self.root.as_deref()) {
            Ok(s) => {
                self.copied.clear();
                tx.copy(s);
                self.toast = Some(self.tr("Markdown copied", "已复制 Markdown").into());
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(crate) fn selected_action(&mut self, action: &str, tx: &mut Tx) {
        let ids = self.rows.iter().filter(|r| self.selected.contains(&r.id)).map(|r| r.id.clone()).collect();
        self.apply_row_action(ids, action, tx);
    }

    pub(crate) fn apply_row_action(&mut self, mut ids: Vec<String>, action: &str, tx: &mut Tx) {
        if ids.is_empty() || self.reading_mode && !matches!(action, "copy" | "copy-plain") {
            return;
        }
        let floor = self.movement_floor();
        let page = floor.as_deref();
        if matches!(action, "indent" | "outdent" | "up" | "down" | "duplicate") && ids.len() > 1 && self.doc.ws.tree.has_mirrors() {
            // Selecting both an original and its virtual child must not move
            // the same physical record twice. Drop nested roots first.
            let mut seen = flowie_core::NodeIdSet::default();
            let tree = &self.doc.ws.tree;
            if ids.iter().filter_map(|raw| raw.parse().ok()).any(|id| !seen.insert(tree.resolve(id))) {
                let Ok(roots) = self.doc.block_roots(&ids, self.root.as_deref()) else { return };
                seen.clear();
                ids = roots.into_iter().filter(|raw| raw.parse().is_ok_and(|id| seen.insert(tree.resolve(id)))).collect();
            }
        }
        let parents = matches!(action, "indent" | "outdent").then(|| self.search_parents(ids.iter().map(String::as_str)));
        let res = match action {
            "indent" => self.doc.indent_many(&ids, page),
            "outdent" => self.doc.outdent_many(&ids, page),
            "up" => self.doc.move_up_many(&ids, page),
            "down" => self.doc.move_down_many(&ids, page),
            "complete" => self.doc.set_completed_many(&ids, None),
            "delete" => self.doc.delete_many(&ids),
            "duplicate" => self.duplicate_selected(&ids),
            "copy" | "copy-plain" | "cut" => {
                self.write_selection(&ids, action, tx);
                return;
            }
            "paste" => {
                self.paste_selection(tx);
                return;
            }
            _ => return,
        };
        let deleted = action == "delete" && res.as_ref().is_ok_and(|out| !out.is_empty());
        if let Some(parents) = parents {
            self.retain_reparented(parents, action == "outdent");
        }
        self.finish_edit(res, tx);
        if deleted {
            self.undo_notice(self.tr("Moved to Trash", "已移至回收站"));
        }
    }

    /// Keyboard zoom carries the caret between the document row and its title.
    /// A click on a bullet still opens the page for reading.
    fn zoom_into(&mut self, tx: &mut Tx) {
        let Some(at) = self.current_focus() else { return };
        if self.root.as_ref() == Some(&at.id) {
            return;
        }
        let note = self.note_mode;
        self.go(Some(at.id.clone()), tx);
        self.focus(&at.id, note, Some((at.start, at.end)), tx);
    }

    pub(crate) fn zoom_out(&mut self, tx: &mut Tx) {
        let Some(current) = self.root.clone() else {
            if self.trash || !self.filter.is_empty() {
                self.go(None, tx)
            }
            return;
        };
        let note = self.note_mode;
        let focus = self.current_focus();
        let parent = self.page.as_ref().and_then(|p| p.path.last()).map(|p| p.id.clone());
        self.go(parent, tx);
        if let Some(at) = focus {
            if self.raw(&at.id, note).is_some() {
                self.focus(&at.id, note, Some((at.start, at.end)), tx);
            } else if self.raw(&current, false).is_some() {
                self.focus(&current, false, None, tx);
            }
        } else {
            tx.scroll_into_view_in("page-scroll", self.row_key(&current));
        }
    }

    fn adjacent(&self, id: &str, previous: bool) -> Option<String> {
        if self.root.as_deref() == Some(id) {
            if previous {
                return None;
            }
            return self.rows.first().map(|r| r.id.clone());
        }
        let i = *self.row_by_id.get(id)?;
        if previous && i == 0 {
            return self.root.clone();
        }
        self.rows.get(i.checked_add_signed(if previous { -1 } else { 1 })?).map(|r| r.id.clone())
    }

    /// Keep the window column on a vertical move. Rune resolves the hit on
    /// a wrapped line before the next commit, including indented UTF-8 text.
    fn focus_adjacent(&mut self, id: &str, previous: bool, vertical: bool, tx: &mut Tx) -> bool {
        let from = field(id, false);
        if vertical && tx.input_at_visual_edge(&from, previous) != Some(true) {
            return false;
        }
        let Some(target) = self.adjacent(id, previous) else { return false };
        let destination = field(&target, false);
        if vertical && let Some([x, ..]) = tx.input_caret(&from) {
            let fallback = self.current_focus().map_or(0, |f| f.end);
            tx.text_offset_on_edge_line::<State>(destination, !previous, x, move |s, offset, tx| {
                let Some(raw) = s.raw(&target, false) else { return };
                let column = offset.filter(|&i| raw.is_char_boundary(i)).map_or(fallback, |i| to_utf16(raw, i) as u32);
                s.focus(&target, false, Some((column, column)), tx);
            });
        } else {
            self.focus(&target, false, if previous { None } else { Some((0, 0)) }, tx);
        }
        true
    }

    pub(crate) fn adjust_font(&mut self, step: i8) {
        let size = if step == 0 { crate::Prefs::default().font_size } else { (self.prefs.font_size + f32::from(step)).clamp(14., 22.) };
        if self.prefs.font_size != size {
            self.prefs.font_size = size;
            self.save_preferences();
        }
    }

    pub(crate) fn toggle_theme(&mut self) {
        self.set_theme(Some(!self.prefs.is_dark()));
    }
    pub(crate) fn show_levels(&mut self, depth: u32, tx: &mut Tx) {
        if self.trash || !self.filter.is_empty() {
            return;
        }
        self.resume_saved_folds();
        let Ok(page) = self.root.as_deref().map(str::parse).transpose() else { return };
        let tree = &mut self.doc.ws.tree;
        let levels = if depth == u32::MAX { usize::MAX } else { depth as usize };
        if page.is_some_and(|id| !tree.contains(id)) || !tree.expand_to_level(page.unwrap_or(ROOT), levels) {
            return;
        }
        let hidden_by = self.editing.as_ref().and_then(|id| {
            let i = *self.row_by_id.get(id)?;
            if u32::from(self.rows[i].depth) < depth {
                return None;
            }
            let parent = self.rows[..i].iter().rev().find(|r| u32::from(r.depth) < depth)?.id.parse().ok()?;
            tree.get(parent)?.collapsed.then_some(parent)
        });
        self.finish_fold(hidden_by, tx);
    }
    pub(crate) fn add_bullet(&mut self, tx: &mut Tx) {
        if let Some(id) = self.editing.clone().filter(|id| self.root.as_ref() != Some(id)) {
            self.insert_after(&id, tx);
        } else {
            self.create(tx)
        }
    }

    /// A filtered view can expose a collapsed child or skip the previous
    /// sibling. Never merge with a row the writer cannot see.
    fn can_join_previous(&mut self, id: &str) -> bool {
        if self.filter.is_empty() {
            return true;
        }
        let Some(&i) = self.row_by_id.get(id) else { return false };
        if self.rows[i].image.is_some() {
            return true;
        }
        let Ok(all) = self.doc.page(self.root.as_deref()) else { return false };
        let Some(full) = all.iter().position(|row| row.id == id) else { return false };
        i > 0 && full > 0 && self.rows[i - 1].id == all[full - 1].id
    }

    fn join_next(&mut self, id: &str, tx: &mut Tx) {
        let Some(next) = self.adjacent(id, false) else { return };
        if !self.can_join_previous(&next) {
            self.hint(self.tr("Clear the filter to join two items", "清除筛选后才能合并条目"));
            return;
        }
        let (Ok(node), Ok(next)) = (id.parse(), next.parse()) else { return };
        let ws = &mut self.doc.ws;
        if !ws.tree.contains(node) || !ws.tree.contains(next) || ws.tree.has_children(next) {
            return;
        }
        if let Some(at) = ws.tree.merge_into(next, node) {
            let caret = Some(Caret::text(node, at));
            ws.commit_with_imports(caret, caret, None);
            self.finish_caret(caret, tx);
        }
    }

    pub(crate) fn on_field_key(&mut self, id: &str, note: bool, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.reading_mode || self.overlay.visible() {
            return false;
        }
        let key = field(id, note);
        if let Some(handled) = self.fields.get(&key).and_then(|edit| composing_key(edit, e)) {
            return handled;
        }
        if self.slash.is_some() && e.mods.is_empty() && self.handle_suggestion(e, tx) {
            return true;
        }
        if let Some(handled) = self.folded_key(&key, id, note, e, tx) {
            return handled;
        }
        let Some(cur) = self.fields.get(&key) else { return false };
        let at_start = cur.focus == 0 && cur.anchor == 0;
        let at_end = cur.focus == cur.text.len() && cur.anchor == cur.focus;
        let row = self.root.as_deref() != Some(id);
        match e.key {
            Key::Escape => {
                self.settle();
                tx.blur();
            }
            Key::Enter if e.mods == Mods::ALT => self.note_from_caret(id, cur.focus, tx),
            Key::Enter if e.mods.cmd && e.mods.shift && !e.mods.alt => self.edit_note(id, tx),
            Key::Enter if note && e.mods.is_empty() && at_end && cur.text.ends_with('\n') => {
                return self.leave_note_on_blank_line(id, cur.focus, tx);
            }
            Key::Enter if !note && e.mods.is_empty() => self.enter(id, tx),
            Key::PageUp | Key::PageDown if row && !note && (e.mods.is_empty() || e.mods == Mods::SHIFT) => {
                self.page_from_editor(id, e.key == Key::PageDown, e.mods.shift, tx);
            }
            Key::Backspace if note && cur.text.is_empty() && e.mods.is_empty() => self.focus(id, false, None, tx),
            Key::Backspace if row && !note && at_start && e.mods.is_empty() => {
                if !self.can_join_previous(id) {
                    self.hint(self.tr("Clear the filter to join two items", "清除筛选后才能合并条目"));
                    return true;
                }
                let result = self.doc.backspace_at_start(id, self.root.as_deref());
                self.finish_edit(result, tx);
            }
            Key::Delete if row && !note && at_end && e.mods.is_empty() => self.join_next(id, tx),
            Key::Tab if row && (e.mods.is_empty() || e.mods == Mods::SHIFT) => self.indent(id, e.mods.shift, tx),
            Key::Up | Key::Down if e.mods == Mods::SHIFT => {
                let up = e.key == Key::Up;
                let edge = if up { 0 } else { cur.text.len() };
                if cur.focus == edge && row && !note {
                    self.select_from_editor(id, up, tx);
                } else if cur.focus != edge && tx.input_at_visual_edge(&key, up) == Some(true) {
                    // On the first/last visual line select to the text boundary
                    // first. Only the next stroke should include another row.
                    let anchor = cur.anchor;
                    if let Some(edit) = self.fields.get_mut(&key) {
                        edit.set_selection(anchor, edge);
                        self.selection_changed(tx);
                    }
                } else {
                    return false;
                }
            }
            Key::Up | Key::Down if note && e.mods.is_empty() && cur.anchor == cur.focus => {
                let up = e.key == Key::Up;
                if tx.input_at_visual_edge(&key, up) != Some(true) {
                    return false;
                }
                if up {
                    self.focus(id, false, Some((0, 0)), tx);
                } else if let Some(next) = self.adjacent(id, false) {
                    self.focus(&next, false, Some((0, 0)), tx);
                } else {
                    return false;
                }
            }
            Key::Up | Key::Down if !note && e.mods.is_empty() && cur.anchor == cur.focus => {
                return self.focus_adjacent(id, e.key == Key::Up, true, tx);
            }
            Key::Left | Key::Right if !note && e.mods.is_empty() && (e.key == Key::Left && at_start || e.key == Key::Right && at_end) => {
                return self.focus_adjacent(id, e.key == Key::Left, false, tx);
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn keys(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.sync.visible() {
            return false;
        }
        if self.overlay.visible() || self.sidebar.calendar.is_some() || self.blocked {
            return false;
        }
        if self.find.is_some() {
            return self.find_key(e, tx);
        }
        if let Some(handled) = crate::formula::keys(self, e, tx) {
            if !handled
                && e.key == Key::Function(2)
                && e.mods.is_empty()
                && let Some(id) = self.editing.clone()
            {
                return crate::overlays::tag::open(self, &id, self.note_mode, None, tx) || self.edit_link(&id, self.note_mode, None, tx);
            }
            return handled;
        }
        if tx.text_focused() && self.fields.values().any(TextEdit::is_composing) {
            return false;
        }
        let has_editor = tx.text_focused() && self.editing.is_some() && self.field_key.as_deref() == tx.focused();
        // Never leak editor commands into a dialog, a sidebar text field or
        // a control that acquired focus while a page field was still bound.
        if tx.text_focused() && !has_editor {
            return false;
        }
        if e.key == Key::Escape {
            if self.drawer {
                self.drawer = false;
                return true;
            }
            if self.slash.is_some() {
                self.slash = None;
                return true;
            }
            if !self.selected.is_empty() {
                self.clear_selection();
                return true;
            }
            if !tx.text_focused() && !self.filter.is_empty() {
                self.apply_filter(String::new(), tx);
                return true;
            }
            if self.dismiss_toast(tx) {
                return true;
            }
            return false;
        }
        if !self.selected.is_empty() && !tx.text_focused() && self.selection_key(e, tx) {
            return true;
        }
        if self.shortcut_key(e, tx, has_editor) {
            return true;
        }
        if has_editor
            && matches!(e.key, Key::Tab | Key::Enter | Key::Up | Key::Down | Key::PageUp | Key::PageDown)
            && let Some(id) = self.editing.clone()
        {
            return self.on_field_key(&id, self.note_mode, e, tx);
        }
        false
    }
}
