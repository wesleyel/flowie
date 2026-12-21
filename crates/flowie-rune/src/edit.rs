//! All edits use Flowie's shared journal, including split, join and batch operations.
//! Rune selection offsets are UTF-8 byte offsets. The portable API counts UTF-16 units.
use crate::{State, overlays::Panel};
use flowie_doc::{
    api::{self, EditOutcome, ExportFormat, FocusView, TextFormat},
    utf16::{from_utf16, to_utf16},
};
use rune::{Key, KeyEvent, TextEdit, Tx};

pub(crate) fn field(id: &str, note: bool) -> String {
    format!("{}-{id}", if note { "note" } else { "edit" })
}
pub(crate) fn range_utf16(edit: &TextEdit) -> (u32, u32) {
    let (start, end) = edit.range();
    (to_utf16(&edit.text, start) as u32, to_utf16(&edit.text, end) as u32)
}

impl State {
    pub(crate) fn settle(&mut self) {
        if self.editing.take().is_some() {
            #[cfg(not(target_arch = "wasm32"))]
            let before = self.doc.ws.tree.revision();
            if let Err(e) = self.doc.set_editing(None) {
                self.error = Some(e.to_string())
            }
            #[cfg(not(target_arch = "wasm32"))]
            if before != self.doc.ws.tree.revision() {
                crate::sync::refresh(self)
            }
        }
        self.fields.clear();
        self.touch_more = false;
        self.note_mode = false;
        self.field_key = None;
        self.slash = None;
    }

    pub(crate) fn raw(&self, id: &str, note: bool) -> Option<&str> {
        if self.root.as_deref() == Some(id) {
            return Some(self.page_text(note));
        }
        self.row_by_id.get(id).and_then(|&i| self.rows.get(i)).map(|r| if note { r.note.as_str() } else { r.text.as_str() })
    }

    pub(crate) fn bind_field(&mut self, id: &str, note: bool) -> Option<&mut TextEdit> {
        let k = field(id, note);
        if !self.fields.contains_key(&k) {
            let text = self.raw(id, note)?.to_owned();
            self.fields.insert(k.clone(), TextEdit::new(&text));
        }
        self.fields.get_mut(&k)
    }

    pub(crate) fn activate(&mut self, id: &str, note: bool) {
        self.find = None;
        let k = field(id, note);
        if self.field_key.as_deref() == Some(&k) || self.raw(id, note).is_none() {
            return;
        }
        self.slash = None;
        self.selected.clear();
        self.touch_more = false;
        self.selection_anchor = None;
        self.toast = None;
        self.fields.retain(|key, _| key == &k);
        if self.bind_field(id, note).is_none() {
            return;
        }
        self.editing = Some(id.to_owned());
        self.field_key = Some(k);
        self.note_mode = note;
        #[cfg(not(target_arch = "wasm32"))]
        let before = self.doc.ws.tree.revision();
        if let Err(e) = self.doc.set_editing(Some(id)) {
            self.error = Some(e.to_string())
        }
        #[cfg(not(target_arch = "wasm32"))]
        if before != self.doc.ws.tree.revision() {
            crate::sync::refresh(self)
        }
    }

    pub(crate) fn focus(&mut self, id: &str, note: bool, selection: Option<(u32, u32)>, tx: &mut Tx) {
        if self.raw(id, note).is_none() {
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
        let key = field(id, note);
        if self.virtualized() && self.root.as_deref() != Some(id) {
            tx.scroll_into_view_in("page-scroll", id.to_owned());
            tx.focus_when_shown_in("lines", key, false);
        } else {
            tx.focus(key.clone(), false);
            tx.scroll_into_view(key);
        }
    }

    pub(crate) fn field_changed(&mut self, id: &str, note: bool) {
        let k = field(id, note);
        let Some(text) = self.fields.get(&k).map(|e| e.text.clone()) else { return };
        if self.raw(id, note).is_none() {
            return;
        }
        self.activate(id, note);
        let result = if note { self.doc.set_note(id, &text) } else { self.doc.set_text(id, &text) };
        let change = match result {
            Ok(out) => out,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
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
                    self.rows[i].text.clone_from(&source.text);
                    self.rows[i].note.clone_from(&source.note);
                }
                if !note && let Some(&i) = self.nav_by_id.get(key) {
                    self.tree[i].title = flowie_core::markup::plain_text(source.text.lines().next().unwrap_or(""));
                }
                if self.root.as_deref() == Some(key) {
                    self.page = self.doc.bullet(key).ok();
                }
            }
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
    fn visible_target(&self, id: &str, near: Option<usize>, was_virtual: bool) -> Option<String> {
        if self.root.as_deref() == Some(id) {
            return Some(id.to_owned());
        }
        let node = id.parse::<flowie_core::NodeId>().ok()?;
        if (!was_virtual || node.is_virtual()) && self.row_by_id.contains_key(id) {
            return Some(id.to_owned());
        }
        let tree = &self.doc.ws.tree;
        let real = tree.resolve(node);
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let row_node = row.id.parse::<flowie_core::NodeId>().ok()?;
                (tree.resolve(row_node) == real).then_some((index.abs_diff(near.unwrap_or_default()), !row_node.is_virtual(), &row.id))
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
                let prior = self.current_focus();
                let near = prior.as_ref().and_then(|at| self.row_by_id.get(&at.id)).copied();
                let was_virtual = prior.as_ref().and_then(|at| at.id.parse::<flowie_core::NodeId>().ok()).is_some_and(|n| n.is_virtual());
                let note = self.note_mode && outcome.focus.is_none();
                let target = outcome.focus.or(prior);
                self.settle();
                self.refresh_for_edit(true, target.as_ref().map(|f| f.id.as_str()));
                self.persist();
                if self.selected.is_empty()
                    && let Some(FocusView { id, start, end }) = target
                {
                    if let Some(row) = self.visible_target(&id, near, was_virtual) {
                        self.focus(&row, note, Some((start, end)), tx);
                    } else if let Some(index) = near
                        && !self.rows.is_empty()
                    {
                        // The active line was deleted or just hidden. Continue
                        // on the next visible line, or at the end of the last.
                        let next = self.rows[index.min(self.rows.len() - 1)].id.clone();
                        self.focus(&next, false, (index < self.rows.len()).then_some((0, 0)), tx);
                    } else {
                        tx.blur();
                    }
                }
            }
        }
    }
    pub(crate) fn create(&mut self, tx: &mut Tx) {
        if self.trash {
            self.go(None, tx)
        }
        self.drawer = false;
        self.filter.clear();
        self.selected.clear();
        self.touch_more = false;
        let result = self.doc.create(self.root.as_deref(), u32::MAX, "");
        self.finish_edit(result, tx);
    }
    pub(crate) fn new_page(&mut self, tx: &mut Tx) {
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
        self.selected.clear();
        self.touch_more = false;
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
        let Some(edit) = self.bind_field(id, false) else { return };
        let (a, b) = range_utf16(edit);
        let result = self.doc.enter(id, a, b, self.root.as_deref());
        self.finish_edit(result, tx);
    }
    pub(crate) fn collapse(&mut self, id: &str, value: bool, tx: &mut Tx) {
        let res = self.doc.set_collapsed(id, value);
        self.finish_edit(res, tx);
    }
    pub(crate) fn toggle_completed(&mut self, id: &str, tx: &mut Tx) {
        let completed = self.rows.iter().find(|r| r.id == id).is_some_and(|r| r.completed);
        let res = self.doc.set_completed(id, !completed);
        self.finish_edit(res, tx);
    }
    pub(crate) fn set_kind(&mut self, id: &str, kind: &str, tx: &mut Tx) {
        let res = self.doc.set_kind(id, kind);
        self.finish_edit(res, tx);
    }
    pub(crate) fn restore(&mut self, id: &str, tx: &mut Tx) {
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
        let result = self.doc.duplicate(id);
        self.finish_edit(result, tx);
    }
    pub(crate) fn indent(&mut self, id: &str, outdent: bool, tx: &mut Tx) {
        let res = if outdent { self.doc.outdent(id, self.root.as_deref()) } else { self.doc.indent(id) };
        self.finish_edit(res, tx)
    }
    pub(crate) fn move_row(&mut self, id: &str, down: bool, tx: &mut Tx) {
        let res = if down { self.doc.move_down(id, self.root.as_deref()) } else { self.doc.move_up(id, self.root.as_deref()) };
        self.finish_edit(res, tx)
    }
    pub(crate) fn edit_note(&mut self, id: &str, tx: &mut Tx) {
        let note = !(self.note_mode && self.editing.as_deref() == Some(id));
        self.focus(id, note, None, tx);
    }
    pub(crate) fn undo(&mut self, tx: &mut Tx) {
        if self.doc.can_undo() {
            self.toast = None;
            let result = self.doc.undo();
            self.finish_edit(Ok(result), tx);
        }
    }
    pub(crate) fn redo(&mut self, tx: &mut Tx) {
        if self.doc.can_redo() {
            let result = self.doc.redo();
            self.finish_edit(Ok(result), tx);
        }
    }
    pub(crate) fn export_clipboard(&mut self, tx: &mut Tx) {
        match self.doc.export_text(ExportFormat::Markdown, self.root.as_deref()) {
            Ok(s) => {
                tx.copy(s);
                self.toast = Some(self.tr("Markdown copied", "已复制 Markdown").into());
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(crate) fn format(&mut self, what: TextFormat, tx: &mut Tx) {
        let Some(f) = self.current_focus() else { return };
        let Some(edit) = self.fields.get_mut(self.field_key.as_deref().unwrap_or_default()) else { return };
        if edit.is_composing() {
            return;
        }
        let result = api::toggle_format(&edit.text, f.start, f.end, what);
        let mut e = TextEdit::new(&result.text);
        e.set_selection(from_utf16(&result.text, result.start as usize), from_utf16(&result.text, result.end as usize));
        *edit = e;
        self.isolated_field_change(&f.id, self.note_mode);
        self.restore_focus(tx);
    }
    pub(crate) fn select_all_rows(&mut self, tx: &mut Tx) {
        self.settle();
        self.selected = self.rows.iter().map(|r| r.id.clone()).collect();
        self.selection_anchor = self.rows.first().map(|r| r.id.clone());
        tx.blur();
    }
    pub(crate) fn select(&mut self, id: &str, extend: bool, tx: &mut Tx) {
        self.find = None;
        self.settle();
        if extend
            && let Some(anchor) = &self.selection_anchor
            && let (Some(a), Some(b)) = (self.rows.iter().position(|r| &r.id == anchor), self.rows.iter().position(|r| r.id == id))
        {
            self.selected = self.rows[a.min(b)..=a.max(b)].iter().map(|r| r.id.clone()).collect();
        } else {
            if !self.selected.remove(id) {
                self.selected.insert(id.into());
            }
            self.selection_anchor = Some(id.into());
        }
        tx.blur();
    }
    pub(crate) fn copy_branches(&self, ids: &[String]) -> Result<String, api::Error> {
        let roots = self.doc.block_roots(ids, self.root.as_deref())?;
        let tree = &self.doc.ws.tree;
        let nodes: Vec<_> = roots.iter().filter_map(|id| id.parse().ok()).map(|id| tree.resolve(id)).collect();
        let items = if self.filter.is_empty() {
            tree.to_items(&nodes)
        } else {
            let visible: std::collections::HashSet<_> =
                self.rows.iter().filter_map(|r| r.id.parse().ok()).map(|id| tree.resolve(id)).collect();
            tree.to_items_where(&nodes, &|id| visible.contains(&id))
        };
        Ok(flowie_core::io::to_markdown(&items))
    }

    pub(crate) fn selected_action(&mut self, action: &str, tx: &mut Tx) {
        let ids: Vec<_> = self.rows.iter().filter(|r| self.selected.contains(&r.id)).map(|r| r.id.clone()).collect();
        if ids.is_empty() {
            return;
        }
        let page = self.root.as_deref();
        let res = match action {
            "indent" => self.doc.indent_many(&ids, page),
            "outdent" => self.doc.outdent_many(&ids, page),
            "up" => self.doc.move_up_many(&ids, page),
            "down" => self.doc.move_down_many(&ids, page),
            "complete" => self.doc.set_completed_many(&ids, None),
            "delete" => self.doc.delete_many(&ids),
            "duplicate" => self.doc.duplicate_many(&ids).map(|out| out.outcome),
            "copy" => {
                match self.copy_branches(&ids) {
                    Ok(data) => tx.copy(data),
                    Err(e) => self.error = Some(e.to_string()),
                }
                return;
            }
            _ => return,
        };
        let deleted = action == "delete" && res.as_ref().is_ok_and(|out| !out.is_empty());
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
            tx.scroll_into_view_in("page-scroll", if self.virtualized() { current } else { format!("item-{current}") });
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

    pub(crate) fn toggle_theme(&mut self) {
        self.prefs.dark = !self.prefs.dark;
        self.save_preferences();
    }
    pub(crate) fn show_levels(&mut self, depth: u32, tx: &mut Tx) {
        if self.trash || !self.filter.is_empty() {
            return;
        }
        let result = self.doc.expand_to_level(self.root.as_deref(), depth);
        self.finish_edit(result, tx);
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

    pub(crate) fn on_field_key(&mut self, id: &str, note: bool, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.overlay.visible() {
            return false;
        }
        if self.slash.is_some() && self.handle_suggestion(e, tx) {
            return true;
        }
        let Some(cur) = self.fields.get(&field(id, note)) else { return false };
        let at_start = cur.focus == 0 && cur.anchor == 0;
        if cur.is_composing() {
            return false;
        }
        let at_end = cur.focus == cur.text.len() && cur.anchor == cur.focus;
        let row = self.root.as_deref() != Some(id);
        match e.key {
            Key::Escape => {
                self.settle();
                tx.blur();
            }
            Key::Enter if row && e.mods.cmd && e.mods.shift => self.edit_note(id, tx),
            Key::Enter if row && e.mods.cmd => self.toggle_completed(id, tx),
            Key::Enter if !note && !e.mods.alt && !e.mods.shift => self.enter(id, tx),
            Key::Backspace if row && !note && at_start => {
                if !self.can_join_previous(id) {
                    self.hint(self.tr("Clear the filter to join two items", "清除筛选后才能合并条目"));
                    return true;
                }
                let result = self.doc.backspace_at_start(id, self.root.as_deref());
                self.finish_edit(result, tx);
            }
            Key::Tab if row && !e.mods.cmd && !e.mods.alt => self.indent(id, e.mods.shift, tx),
            Key::Up | Key::Down if row && e.mods.alt => self.move_row(id, e.key == Key::Down, tx),
            Key::Up | Key::Down if row && !note && e.mods.cmd && !e.mods.shift => {
                if self.rows.iter().find(|r| r.id == id).is_some_and(|r| r.has_children) {
                    self.collapse(id, e.key == Key::Up, tx)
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
        #[cfg(not(target_arch = "wasm32"))]
        if self.sync.visible() {
            return false;
        }
        if self.overlay.visible() || self.sidebar.calendar.is_some() || self.blocked {
            return false;
        }
        if self.find.is_some() {
            return self.find_key(e, tx);
        }
        if tx.text_focused() && self.fields.values().any(TextEdit::is_composing) {
            return false;
        }
        let shift = e.mods.shift;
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
                self.selected.clear();
                self.touch_more = false;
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
        if e.mods.alt && matches!(e.key, Key::Left | Key::Right) {
            self.move_history(e.key == Key::Left, tx);
            return true;
        }
        if !self.selected.is_empty() && !tx.text_focused() {
            let action = match e.key {
                Key::Tab if shift => "outdent",
                Key::Tab => "indent",
                Key::Backspace | Key::Delete => "delete",
                Key::Up if e.mods.alt => "up",
                Key::Down if e.mods.alt => "down",
                Key::Enter if e.mods.cmd => "complete",
                Key::Command('c') => "copy",
                Key::Command('d') => "duplicate",
                _ => "",
            };
            if !action.is_empty() {
                self.selected_action(action, tx);
                return true;
            }
        }
        let has_editor = self.editing.is_some() && tx.text_focused();
        match e.key {
            Key::Command(']') if has_editor => self.zoom_into(tx),
            Key::Command('[') => self.zoom_out(tx),
            Key::Command('h') if shift => self.go(None, tx),
            Key::Text(ref digit) if e.mods.alt && !e.mods.cmd && !e.mods.ctrl && !shift && !cfg!(target_vendor = "apple") => {
                let level = match digit.as_str() {
                    "0" => u32::MAX,
                    "1" => 1,
                    "2" => 2,
                    "3" => 3,
                    _ => return false,
                };
                self.show_levels(level, tx)
            }
            Key::Command('k') => self.open(if shift { Panel::Commands } else { Panel::Search }, tx),
            Key::Command('f') => self.find_here(tx),
            Key::Command(',') => self.open(Panel::Appearance, tx),
            Key::Command('/') => self.open(Panel::Help, tx),
            Key::Command('l') if shift => self.toggle_theme(),
            Key::Command('\\') => self.toggle_sidebar(),
            Key::Command('n') if shift => self.new_page(tx),
            Key::Command('n') => self.add_bullet(tx),
            Key::Command('j') => self.today(tx),
            Key::Command('s') => self.flush(),
            Key::Command('a') if !tx.text_focused() => self.select_all_rows(tx),
            Key::Command('z') if !tx.text_focused() || has_editor => {
                if shift {
                    self.redo(tx)
                } else {
                    self.undo(tx)
                }
            }
            Key::Command('y') if shift && has_editor => self.format(TextFormat::Highlight, tx),
            Key::Command('y') if !tx.text_focused() || has_editor => self.redo(tx),
            Key::Command('b') if has_editor => self.format(TextFormat::Bold, tx),
            Key::Command('i') if has_editor => self.format(TextFormat::Italic, tx),
            Key::Command('x') if shift && has_editor => self.format(TextFormat::Strikethrough, tx),
            Key::Command('e') if has_editor => self.format(TextFormat::Code, tx),
            Key::Command('d') if has_editor => {
                if let Some(id) = self.editing.clone() {
                    self.duplicate(&id, tx)
                }
            }
            Key::Backspace if e.mods.cmd && shift && has_editor => {
                if let Some(id) = self.editing.clone() {
                    self.delete(&id, tx)
                }
            }
            Key::Tab | Key::Enter | Key::Up | Key::Down if has_editor => {
                if let Some(id) = self.editing.clone() {
                    return self.on_field_key(&id, self.note_mode, e, tx);
                }
                return false;
            }
            _ => return false,
        }
        true
    }
}
