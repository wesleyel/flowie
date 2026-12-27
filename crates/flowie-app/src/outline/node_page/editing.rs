//! Caret movement, text editing, line edge / visual vertical navigation, wrapping, notes, and Escape.

use std::ops::Range;

use flowie_core::{BlockKind, NodeId, ROOT};
use gpui::{App, Context, Pixels, Window};
use unicode_segmentation::UnicodeSegmentation;

use crate::config::ParagraphEnter;
use crate::page::PageEvent;
use flowie_ui::text::editor::EditLayout;
use flowie_ui::text::rich::{CaretFoot, EditMap};

use super::{BlockSel, Edit, ImeReset, NodePage, PendingStyles, Target};
use flowie_editor::rich_edit::{self, CaretToggle, StyleMarkers};

impl NodePage {
    pub fn edit_text(&self, cx: &App) -> String {
        self.input_text(cx).to_owned()
    }

    /// Read the active raw buffer. Input methods see uncommitted text before
    /// the source row or note; callers keeping a snapshot across writes use edit_text.
    pub(super) fn input_text<'a>(&'a self, cx: &'a App) -> &'a str {
        if let Some(p) = self.edit.as_ref().and_then(|e| e.preedit.as_ref()) {
            return &p.text;
        }
        let s = self.session.read(cx);
        match self.edit.as_ref().map(|e| e.target) {
            Some(Target::Text(id)) => s.ws.tree.get(s.ws.tree.source(id)).map_or("", |n| n.text.as_str()),
            Some(Target::Note(id)) => s.ws.tree.get(s.ws.tree.source(id)).map_or("", |n| n.note.as_str()),
            None => "",
        }
    }

    /// Kind of the outline row being edited. Page titles and notes have their own editing rules.
    pub(super) fn edit_body_kind(&self, cx: &App) -> Option<BlockKind> {
        let Target::Text(id) = self.edit_target()? else { return None };
        if id == self.model.zoom {
            return None;
        }
        let tree = &self.session.read(cx).ws.tree;
        tree.contains(id).then(|| tree.kind(id))
    }

    /// Whether the active editor is plain-text code (`BlockKind::Code` text; notes still allow rich markup).
    pub(super) fn edit_is_code(&self, cx: &App) -> bool {
        match self.edit_target() {
            Some(Target::Text(id)) => {
                let s = self.session.read(cx);
                s.ws.tree.contains(id) && s.ws.tree.kind(id) == BlockKind::Code
            }
            _ => false,
        }
    }

    /// Whether the active editor accepts inline markup/color formatting.
    pub(super) fn edit_allows_inline_formatting(&self, cx: &App) -> bool {
        self.edit.is_some() && !self.edit_is_code(cx)
    }

    fn edit_state<'a>(
        &'a self,
        s: &'a crate::services::session::DocumentSession,
        target: Target,
    ) -> (u64, u64, bool, std::borrow::Cow<'a, str>) {
        let code = match target {
            Target::Text(id) => s.ws.tree.contains(id) && s.ws.tree.kind(id) == BlockKind::Code,
            Target::Note(_) => false,
        };
        if let Some(p) = self.edit.as_ref().filter(|e| e.target == target).and_then(|e| e.preedit.as_ref()) {
            return (s.ws.tree.revision(), p.rev, code, std::borrow::Cow::Borrowed(p.text.as_str()));
        }
        let raw = match target {
            Target::Text(id) => s.ws.tree.get(s.ws.tree.source(id)).map_or("", |n| n.text.as_str()),
            Target::Note(id) => s.ws.tree.get(s.ws.tree.source(id)).map_or("", |n| n.note.as_str()),
        };
        (s.ws.tree.revision(), 0, code, std::borrow::Cow::Borrowed(raw))
    }

    pub(super) fn finish_edit_pointer_selection(&mut self, alt_down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let was_drag = if let Some(e) = self.edit.as_mut() {
            let drag = e.selecting_with_mouse && e.mouse_dragged;
            if e.selecting_with_mouse && !e.sel.is_empty() {
                self.selection_toolbar.show(Some(e), false);
                cx.notify();
            }
            e.selecting_with_mouse = false;
            e.mouse_dragged = false;
            e.mouse_anchor = None;
            e.selected_atom_on_press = None;
            drag
        } else {
            false
        };
        let was_block = self.mouse_block;
        self.mouse_block = false;
        if was_drag && !alt_down && !was_block && self.model.block.is_none() && self.math_bar.is_none() {
            if let Some(cap) = self.selected_capsule(cx).filter(|c| matches!(c.kind, super::capsule::CapsuleKind::Math { .. })) {
                self.open_math_bar(cap, window, cx);
            }
        }
    }

    pub fn edit_map(&self, cx: &App) -> std::borrow::Cow<'_, EditMap> {
        let Some(e) = self.edit.as_ref() else {
            return std::borrow::Cow::Owned(EditMap::folded("", true));
        };
        let s = self.session.read(cx);
        let (rev, preedit_rev, code, raw) = self.edit_state(s, e.target);
        if self
            .capsule_panel
            .as_ref()
            .is_some_and(|p| p.capsule.target == e.target && !matches!(p.capsule.kind, super::capsule::CapsuleKind::Image { .. }))
        {
            return std::borrow::Cow::Owned(EditMap::folded(&raw, code));
        }
        let display_sel = e.display_sel();
        if let Some((cached_rev, cached_preedit_rev, cached_sel, cached_code, map)) = &e.cached_map {
            if *cached_rev == rev
                && *cached_preedit_rev == preedit_rev
                && *cached_code == code
                && (*cached_sel == display_sel || !raw.contains('$'))
            {
                return std::borrow::Cow::Borrowed(map);
            }
        }
        std::borrow::Cow::Owned(EditMap::for_selection(&raw, code, &display_sel))
    }

    /// `raw` with the side of any hidden markers a moved caret takes. At a soft wrap the caret
    /// keeps its line.
    pub(super) fn settled_caret(&self, raw: usize, cx: &App) -> usize {
        let to = self.edit_map(cx).settle(raw);
        match self.edit.as_ref().and_then(|e| e.layout.as_ref()) {
            Some(EditLayout::Segmented(layout)) if !layout.same_line(raw, to) => raw,
            _ => to,
        }
    }

    /// Apply [`Self::settled_caret`] to the caret of a row just entered.
    pub(super) fn settle_caret(&mut self, cx: &App) {
        let Some(at) = self.edit.as_ref().filter(|e| e.sel.is_empty()).map(|e| e.sel.start) else { return };
        let at = self.settled_caret(at, cx);
        if let Some(e) = self.edit.as_mut() {
            e.sel = at..at;
        }
    }

    /// Styles waiting for text at the caret, while it and `text` are as they were.
    pub(super) fn pending_styles(&self, text: &str) -> Option<&PendingStyles> {
        let e = self.edit.as_ref().filter(|e| e.sel.is_empty() && e.preedit.is_none())?;
        e.pending.as_ref().filter(|p| p.at == e.sel.start && p.text == text)
    }

    /// The pending styles to change, or none yet for `text`.
    fn take_pending(&self, text: String) -> PendingStyles {
        let at = self.edit.as_ref().map_or(0, |e| e.sel.start);
        self.pending_styles(&text).cloned().unwrap_or(PendingStyles { at, text, styles: Vec::new(), color: None })
    }

    fn set_pending(&mut self, pending: PendingStyles, cx: &mut Context<Self>) {
        if let Some(e) = self.edit.as_mut() {
            e.pending = (!pending.is_empty()).then_some(pending);
        }
        self.close_inline();
        self.reveal_input_caret = true;
        cx.notify();
    }

    pub(super) fn caret_foot(&self, map: &EditMap, cx: &App) -> CaretFoot {
        let Some(e) = self.edit.as_ref().filter(|e| e.sel.is_empty() && !self.is_composing()) else { return CaretFoot::None };
        if e.pending.is_some() && self.pending_styles(self.input_text(cx)).is_some() {
            return CaretFoot::Both;
        }
        map.caret_foot(e.sel.start)
    }

    pub(super) fn ensure_edit_map(&mut self, cx: &App) -> &EditMap {
        let target = self.edit.as_ref().expect("ensure_edit_map requires active edit").target;
        let (rev, preedit_rev, display_sel, code, built) = {
            let s = self.session.read(cx);
            let (rev, preedit_rev, code, raw) = self.edit_state(s, target);
            let e = self.edit.as_ref().expect("checked above");
            let display_sel = e.display_sel();
            if e.cached_map.as_ref().is_some_and(|(r, pr, sel, c, _)| {
                *r == rev && *pr == preedit_rev && *c == code && (*sel == display_sel || !raw.contains('$'))
            }) {
                (rev, preedit_rev, display_sel, code, None)
            } else {
                let built = EditMap::for_selection(&raw, code, &display_sel);
                (rev, preedit_rev, display_sel, code, Some(built))
            }
        };
        let e = self.edit.as_mut().expect("checked above");
        if let Some(map) = built {
            e.cached_map = Some((rev, preedit_rev, display_sel, code, map));
        }
        &e.cached_map.as_ref().expect("filled above").4
    }

    /// Shift-Enter: a line break inside the bullet's text or its note. The page title stays
    /// one line, since it names the page in the path and the window title.
    pub fn line_break(&mut self, cx: &mut Context<Self>) {
        let Some((target, sel)) = self.edit.as_ref().map(|e| (e.target, e.sel.clone())) else { return };
        if target == Target::Text(self.model.zoom) {
            return;
        }
        self.replace_edit_text_with(sel, "\n", false, true, cx);
    }

    pub fn replace_edit_text(&mut self, range: Range<usize>, new: &str, mark: bool, cx: &mut Context<Self>) {
        self.replace_edit_text_with(range, new, mark, false, cx);
    }

    /// [`Self::replace_edit_text`]; `line_break` keeps newlines in a bullet's text, where pasted
    /// newlines otherwise become spaces.
    pub(super) fn replace_edit_text_with(&mut self, range: Range<usize>, new: &str, mark: bool, line_break: bool, cx: &mut Context<Self>) {
        self.replace_edit_text_opts(range, new, mark, line_break, false, None, cx);
    }

    /// Replace edited text as an isolated (non-coalescing) history step, optionally landing the
    /// selection on `final_sel` before committing so redo restores the exact caret.
    pub(super) fn replace_edit_text_sealed(
        &mut self,
        range: Range<usize>,
        new: &str,
        final_sel: Option<Range<usize>>,
        line_break: bool,
        cx: &mut Context<Self>,
    ) {
        self.replace_edit_text_opts(range, new, false, line_break, true, final_sel, cx);
    }

    pub(super) fn sanitize_edit_input<'a>(
        &self,
        target: Target,
        old: &str,
        range: &Range<usize>,
        raw_new: &'a str,
        line_break: bool,
        cx: &App,
    ) -> std::borrow::Cow<'a, str> {
        // Only line breaks depend on the edit context. In particular, don't parse
        // the entire formula-bearing row on each single-line IME update.
        if !raw_new.contains(['\r', '\n']) {
            return std::borrow::Cow::Borrowed(raw_new);
        }
        let body_kind = self.edit_body_kind(cx);
        let is_code = matches!(target, Target::Text(_)) && body_kind == Some(BlockKind::Code);
        let allow_newline = line_break
            || matches!(target, Target::Note(_))
            || match body_kind {
                Some(BlockKind::Code | BlockKind::Quote) => true,
                Some(BlockKind::Paragraph) => self.config.read(cx).config().paragraph_enter == ParagraphEnter::Newline,
                _ => false,
            }
            || flowie_editor::clipboard::inside_math_span(old, range, is_code);
        std::borrow::Cow::Owned(if allow_newline {
            raw_new.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            raw_new.replace(['\n', '\r'], " ")
        })
    }

    fn commit_edit_buffer(
        &mut self,
        target: Target,
        base_old: &str,
        text: &str,
        inserted_for_inline: &str,
        before: Option<flowie_core::Caret>,
        seal: bool,
        cx: &mut Context<Self>,
    ) {
        match target {
            Target::Text(id) => {
                let (new_stem, new_full) = flowie_core::markup::default_link_labels_for_text(text);
                let src_pre = self.session.read(cx).ws.tree.source(id);
                if self.pending_rename_base.as_ref().is_none_or(|(base_src, _, _)| *base_src != src_pre) {
                    let (old_stem, old_full) = flowie_core::markup::default_link_labels_for_text(base_old);
                    if !old_stem.is_empty() || !old_full.is_empty() {
                        self.pending_rename_base = Some((src_pre, old_stem, old_full));
                    }
                }
                let rename_base = if !new_stem.is_empty() {
                    self.pending_rename_base
                        .as_ref()
                        .filter(|(base_src, _, _)| *base_src == src_pre)
                        .map(|(_, old_stem, old_full)| (old_stem.clone(), old_full.clone()))
                } else {
                    None
                };
                let (src, synced) = self.session.update(cx, |s, _| {
                    let src = s.ws.tree.source(id);
                    s.ws.tree.set_text(src, text);
                    let synced = match &rename_base {
                        Some((old_stem, old_full)) => s.ws.tree.sync_default_link_labels(src, old_stem, old_full, &new_stem, &new_full),
                        None => Vec::new(),
                    };
                    (src, synced)
                });
                if !new_stem.is_empty() {
                    self.pending_rename_base = Some((src, new_stem, new_full));
                }
                self.commit_typing(src, before, cx);
                for synced_id in synced {
                    self.heights.invalidate_row(synced_id);
                }
                if seal {
                    self.seal_history(cx);
                }
                if !seal && !inserted_for_inline.is_empty() {
                    self.check_inline(inserted_for_inline, cx);
                }
            }
            Target::Note(id) => {
                let src = self.session.update(cx, |s, _| {
                    let src = s.ws.tree.source(id);
                    s.ws.tree.set_note(src, text);
                    src
                });
                self.commit_typing(src, before, cx);
                if seal {
                    self.seal_history(cx);
                }
            }
        }
    }

    pub(super) fn sync_pending_text_input(&mut self, window: &mut Window) {
        if std::mem::take(&mut self.pending_text_input_sync) {
            if let Some(edit) = self.edit.as_mut() {
                edit.ime_reset = None;
            }
            window.notify_text_input_changed(&self.focus);
        }
    }

    // A platform callback can beat the session event. Use the same cancellation,
    // caret and marked-range rules in either order. Ordinary typing has no preedit.
    fn reconcile_stale_preedit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.edit.as_ref() else { return false };
        let Some(preedit) = &edit.preedit else { return false };
        if preedit.matches(edit.target, &self.session.read(cx).ws.tree) {
            return false;
        }
        if self.reconcile_with_tree(cx) {
            self.refresh_reset(cx);
        }
        cx.notify();
        true
    }

    pub(super) fn commit_composition(&mut self, cx: &mut Context<Self>) {
        if self.reconcile_stale_preedit(cx) {
            return;
        }
        let Some((target, marked, preedit)) = self.edit.as_mut().and_then(|e| {
            if e.marked.is_none() && e.preedit.is_none() {
                return None;
            }
            let marked = e.marked.take();
            let preedit = e.preedit.take();
            e.pending = None;
            e.cached_map = None;
            Some((e.target, marked, preedit))
        }) else {
            return;
        };
        let Some(p) = preedit else {
            cx.notify();
            return;
        };
        let committed = marked
            .and_then(|m| {
                let s = p.text.floor_char_boundary(m.start.min(p.text.len()));
                let e = p.text.floor_char_boundary(m.end.min(p.text.len())).max(s);
                p.text.get(s..e)
            })
            .unwrap_or("")
            .to_string();
        if p.text == p.base_text {
            let src = self.session.read(cx).ws.tree.source(target.node());
            self.heights.invalidate_row(src);
            self.reveal_input_caret = true;
            if matches!(target, Target::Text(_)) && !committed.is_empty() {
                self.check_inline(&committed, cx);
            }
            cx.notify();
            return;
        }
        self.commit_edit_buffer(target, &p.base_text, &p.text, &committed, p.before_caret, false, cx);
    }

    pub fn cancel_composition(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if self.reconcile_stale_preedit(cx) {
            if let Some(window) = window {
                self.sync_pending_text_input(window);
            }
            return;
        }
        let Some((target, preedit, had_marked)) = self.edit.as_mut().and_then(|e| {
            if e.marked.is_none() && e.preedit.is_none() {
                return None;
            }
            let had_marked = e.marked.take().is_some();
            let preedit = e.preedit.take();
            e.cached_map = None;
            if let Some(p) = &preedit {
                e.sel = p.base_sel.clone();
                e.reversed = p.base_reversed;
            }
            Some((e.target, preedit, had_marked))
        }) else {
            return;
        };
        if preedit.is_some() {
            let src = self.session.read(cx).ws.tree.source(target.node());
            self.heights.invalidate_row(src);
        }
        if preedit.is_some() || had_marked {
            self.reveal_input_caret = true;
            if let Some(w) = window {
                self.pending_text_input_sync = false;
                w.notify_text_input_changed(&self.focus);
            } else {
                self.pending_text_input_sync = true;
            }
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn replace_edit_text_opts(
        &mut self,
        range: Range<usize>,
        new: &str,
        mark: bool,
        line_break: bool,
        seal: bool,
        final_sel: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if self.reading_mode {
            return;
        }
        let stale = self.reconcile_stale_preedit(cx);
        let Some(edit) = self.edit.as_mut() else { return };
        if matches!(edit.ime_reset, Some(ImeReset::Retargeted)) || (stale && (mark || seal || new.is_empty())) {
            return;
        }
        edit.ime_reset = None;
        // A confirmed insert still belongs to this field, but its old UTF-16 range
        // does not. Never replay that range against another writer's replacement.
        let range = if stale { edit.sel.clone() } else { range };
        let target = edit.target;
        if seal {
            self.commit_composition(cx);
            self.seal_history(cx);
        }
        let before = self.caret();
        let old = self.edit_text(cx);
        let range_start = old.floor_char_boundary(range.start.min(old.len()));
        let range_end = old.floor_char_boundary(range.end.min(old.len())).max(range_start);
        let range = range_start..range_end;
        let body_kind = self.edit_body_kind(cx);
        let is_code = matches!(target, Target::Text(_)) && body_kind == Some(BlockKind::Code);
        let new = self.sanitize_edit_input(target, &old, &range, new, line_break, cx);
        // Composing text already carries the pending styles, so later updates only replace it.
        let composing = self.edit.as_ref().is_some_and(|e| e.preedit.is_some());
        if composing && new.is_empty() && self.edit.as_ref().is_some_and(|e| e.pending.is_some()) {
            self.drop_styled_composition(cx);
            return;
        }
        let types = !is_code && !composing && !line_break && final_sel.is_none() && range.is_empty() && !new.contains('\n');
        let pending = if types { self.pending_styles(&old).cloned() } else { None };
        let (mut styles, color) = pending.map_or((Vec::new(), None), |p| (p.styles, p.color));
        // Spaces have no visible style: they pass by the markers, and the next letter takes it.
        let spaces = types && !new.is_empty() && new.trim().is_empty();
        let mut range = range;
        if spaces && styles.is_empty() && color.is_none() {
            if let Some(exit) = rich_edit::italic_space_exit(&old, range.start) {
                range = exit..exit;
                styles = vec![("*", "*")];
            }
        }
        let marked = self.edit.as_ref().and_then(|e| e.marked.clone());
        let rich_edit = if composing && !new.is_empty() && marked.as_ref() == Some(&range) {
            // The composed text is already in place: changing it must not move it across a marker.
            rich_edit::apply_rich_edit(&old, range, &new, true)
        } else if styles.is_empty() || spaces {
            rich_edit::apply_rich_edit(&old, range, &new, is_code)
        } else {
            rich_edit::insert_styled(&old, range.start, &new, &styles)
        };
        let mut text = rich_edit.text;
        let mut inserted_range = rich_edit.inserted_range;
        if let Some(color) = color.filter(|_| !spaces && !new.is_empty()) {
            let len = inserted_range.len();
            let (colored, caret) = rich_edit::color_inserted(&text, inserted_range, color);
            text = colored;
            inserted_range = caret.saturating_sub(len)..caret;
        }
        let caret = inserted_range.end;
        let sel = match final_sel {
            Some(sel) => {
                let s = text.floor_char_boundary(sel.start.min(text.len()));
                let e = text.floor_char_boundary(sel.end.min(text.len())).max(s);
                s..e
            }
            None => caret..caret,
        };
        if let Some(e) = self.edit.as_mut() {
            e.formatted = None;
            // Styles outlive a composition in case it is cancelled.
            if !mark {
                let waits = spaces && (!styles.is_empty() || color.is_some());
                e.pending = waits.then(|| PendingStyles { at: caret, text: text.clone(), styles, color });
            }
        }

        if mark {
            if new.is_empty() {
                let existing = self.edit.as_mut().and_then(|e| {
                    e.sel = sel;
                    e.reversed = false;
                    e.marked = None;
                    e.cached_map = None;
                    e.preedit.take()
                });
                match existing {
                    Some(p) if text == p.base_text => {
                        let src = self.session.read(cx).ws.tree.source(target.node());
                        self.heights.invalidate_row(src);
                        self.reveal_input_caret = true;
                        if matches!(target, Target::Text(_)) {
                            self.check_inline("", cx);
                        }
                        cx.notify();
                    }
                    Some(p) => {
                        self.commit_edit_buffer(target, &p.base_text, &text, "", p.before_caret, false, cx);
                        if matches!(target, Target::Text(_)) {
                            self.check_inline("", cx);
                        }
                    }
                    None if text != old => {
                        self.commit_edit_buffer(target, &old, &text, "", before, false, cx);
                        if matches!(target, Target::Text(_)) {
                            self.check_inline("", cx);
                        }
                    }
                    None => {}
                }
                return;
            }
            let src = self.session.read(cx).ws.tree.source(target.node());
            if let Some(e) = self.edit.as_mut() {
                let prev_sel = e.sel.clone();
                let prev_reversed = e.reversed;
                e.sel = sel;
                e.reversed = false;
                e.marked = Some(inserted_range);
                e.cached_map = None;
                match e.preedit.as_mut() {
                    Some(p) => {
                        p.text = text;
                        p.rev += 1;
                    }
                    None => {
                        e.preedit = Some(super::Preedit {
                            text,
                            before_caret: before,
                            base_source: src,
                            base_text: old,
                            base_sel: prev_sel,
                            base_reversed: prev_reversed,
                            rev: 1,
                        });
                    }
                }
            }
            self.heights.invalidate_row(src);
            self.reveal_input_caret = true;
            cx.notify();
            return;
        }

        let preedit = self.edit.as_mut().and_then(|e| {
            e.sel = sel;
            e.reversed = false;
            e.marked = None;
            e.cached_map = None;
            e.preedit.take()
        });
        let (base_old, commit_before) = match &preedit {
            Some(p) => (p.base_text.as_str(), p.before_caret),
            None => (old.as_str(), before),
        };
        if text == base_old {
            if preedit.is_some() {
                let src = self.session.read(cx).ws.tree.source(target.node());
                self.heights.invalidate_row(src);
                self.reveal_input_caret = true;
                cx.notify();
            }
            if !seal && !new.is_empty() {
                self.check_inline(&new, cx);
            }
            return;
        }
        self.commit_edit_buffer(target, base_old, &text, &new, commit_before, seal, cx);
        if !seal && new.is_empty() {
            // Non-IME deletions (Backspace / Delete) still update or close any active inline popup.
            self.check_inline("", cx);
        }
    }

    /// Every composed letter was deleted: drop the markers written around them and keep the
    /// styles for what is typed next.
    fn drop_styled_composition(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_mut() else { return };
        let Some(p) = e.preedit.take() else { return };
        e.sel = p.base_sel;
        e.reversed = p.base_reversed;
        e.marked = None;
        e.cached_map = None;
        let src = self.session.read(cx).ws.tree.source(p.base_source);
        self.heights.invalidate_row(src);
        self.reveal_input_caret = true;
        self.check_inline("", cx);
        cx.notify();
    }

    pub fn start_edit(&mut self, target: Target, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_edit(target, offset, true, cx);
        window.focus(&self.focus, cx);
    }

    pub fn begin_edit(&mut self, target: Target, offset: usize, reveal: bool, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        self.commit_composition(cx);
        if self.edit.as_ref().is_some_and(|e| e.target != target) {
            self.seal_history(cx);
        }
        let id = match target {
            Target::Text(id) | Target::Note(id) => Some(id),
        };
        self.model.block = None;
        self.close_inline();
        self.capsule_panel = None;
        if self.math_bar.as_ref().is_some_and(|b| b.capsule.target != target) {
            self.math_bar = None;
        }
        self.math_menu = None;
        self.popover.close();
        let len = {
            let s = self.session.read(cx);
            let n = s.ws.tree.node(s.ws.tree.source(target.node()));
            if matches!(target, Target::Note(_)) {
                n.note.len()
            } else {
                n.text.len()
            }
        };
        let off = offset.min(len);
        let prev = self.edit.as_ref().map(|e| e.target);
        let edit = match self.edit.take() {
            Some(mut prev) if prev.target == target => {
                prev.sel = off..off;
                prev.reversed = false;
                prev.marked = None;
                prev.ime_reset = None;
                prev.pending = None;
                prev.formatted = None;
                prev
            }
            _ => Edit::new(target, off),
        };
        self.edit = Some(edit);
        if off == len {
            self.settle_caret(cx);
        }
        self.reveal_input_caret = true;
        if prev != Some(target) {
            self.invalidate_query_row_if_needed(prev, cx);
            self.invalidate_query_row_if_needed(Some(target), cx);
            self.seed_pending_rename(Some(target), cx);
        } else if self.pending_rename_base.is_none() {
            self.seed_pending_rename(Some(target), cx);
        }
        self.session.update(cx, |s, _| s.set_editing_node(id));
        if reveal {
            if let Some(id) = id {
                self.reveal_in(id, cx);
            }
        }
        cx.notify();
    }

    pub fn editing_node(&self) -> Option<NodeId> {
        self.edit.as_ref().map(|e| e.target.node())
    }

    pub(super) fn edit_target(&self) -> Option<Target> {
        self.edit.as_ref().map(|e| e.target)
    }

    pub(super) fn move_caret(&mut self, offset: usize, select: bool, cx: &mut Context<Self>) {
        if self.edit.is_none() {
            return;
        }
        self.commit_composition(cx);
        let len = self.edit_text(cx).len();
        let Some(caret) = self.edit.as_ref().map(Edit::caret) else { return };
        let mut offset = self.ensure_edit_map(cx).snap(offset.min(len), offset >= caret);
        if !select {
            offset = self.settled_caret(offset, cx);
        }
        let Some(e) = self.edit.as_mut() else { return };
        e.ime_reset = None;
        e.pending = None;
        e.formatted = None;
        if select {
            let anchor = if e.reversed { e.sel.end } else { e.sel.start };
            e.reversed = offset < anchor;
            e.sel = anchor.min(offset)..anchor.max(offset);
        } else {
            e.sel = offset..offset;
            e.reversed = false;
        }
        e.marked = None;
        self.close_inline();
        self.reveal_input_caret = true;
        cx.notify();
    }

    pub(super) fn prev_boundary(&self, offset: usize, cx: &App) -> usize {
        let text = self.edit_text(cx);
        self.edit_map(cx).prev_cursor(&text, offset)
    }

    pub(super) fn next_boundary(&self, offset: usize, cx: &App) -> usize {
        let text = self.edit_text(cx);
        self.edit_map(cx).next_cursor(&text, offset)
    }

    fn word_skip_markers(text: &str, code: bool, edit_map: &EditMap) -> Vec<Range<usize>> {
        if code {
            return Vec::new();
        }
        let mut markers = edit_map.tokens().to_vec();
        for run in flowie_core::markup::parse(text) {
            if run.kind == flowie_core::markup::Kind::Marker {
                markers.push(run.range);
            }
        }
        markers
    }

    fn prev_word(&self, offset: usize, cx: &App) -> usize {
        let text = self.edit_text(cx);
        let code = self.edit_is_code(cx);
        let edit_map = self.edit_map(cx);
        let markers = Self::word_skip_markers(&text, code, &edit_map);
        let skip_left = |mut i: usize| {
            while let Some(next) = markers.iter().filter(|m| m.start < i && i <= m.end).map(|m| m.start).min() {
                i = next;
            }
            i
        };
        let is_word = |g: &str| g.chars().any(char::is_alphanumeric);
        let mut i = offset.min(text.len());
        loop {
            let skipped = skip_left(i);
            if skipped != i {
                i = skipped;
                continue;
            }
            let Some((idx, g)) = text[..i].grapheme_indices(true).next_back() else {
                break;
            };
            if is_word(g) {
                break;
            }
            i = idx;
        }
        while i > 0 {
            if markers.iter().any(|m| m.start < i && i <= m.end) {
                break;
            }
            let Some((idx, g)) = text[..i].grapheme_indices(true).next_back() else {
                break;
            };
            if !is_word(g) {
                break;
            }
            i = idx;
        }
        edit_map.snap_word(i, false)
    }

    fn next_word(&self, offset: usize, cx: &App) -> usize {
        let text = self.edit_text(cx);
        let code = self.edit_is_code(cx);
        let edit_map = self.edit_map(cx);
        let markers = Self::word_skip_markers(&text, code, &edit_map);
        let skip_right = |mut i: usize| {
            while let Some(next) = markers.iter().filter(|m| m.start <= i && i < m.end).map(|m| m.end).max() {
                i = next;
            }
            i
        };
        let is_word = |g: &str| g.chars().any(char::is_alphanumeric);
        let mut i = offset.min(text.len());
        loop {
            let skipped = skip_right(i);
            if skipped != i {
                i = skipped;
                continue;
            }
            let Some((_, g)) = text[i..].grapheme_indices(true).next() else {
                break;
            };
            if is_word(g) {
                break;
            }
            i += g.len();
        }
        while i < text.len() {
            if markers.iter().any(|m| m.start <= i && i < m.end) {
                break;
            }
            let Some((_, g)) = text[i..].grapheme_indices(true).next() else {
                break;
            };
            if !is_word(g) {
                break;
            }
            i += g.len();
        }
        edit_map.snap_word(i, true)
    }

    pub fn toggle_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.edit.as_ref().map(|e| (e.target, e.caret())) {
            Some((Target::Text(id), caret)) if id != self.model.zoom || self.model.zoom != ROOT => {
                let before = self.caret();
                let split = self.session.update(cx, |s, _| {
                    let ok = flowie_doc::keys::split_to_note(&mut s.ws.tree, id, caret);
                    let src = s.ws.tree.source(id);
                    let note_len = s.ws.tree.node(src).note.len();
                    (ok, note_len)
                });
                if split.0 {
                    self.set_edit_only(Some(Edit::new(Target::Note(id), 0)), cx);
                    self.commit_structure(before, false, cx);
                } else {
                    self.start_edit(Target::Note(id), split.1, window, cx);
                }
            }
            Some((Target::Note(id), _)) => {
                let len = {
                    let s = self.session.read(cx);
                    s.ws.tree.node(s.ws.tree.source(id)).text.len()
                };
                self.start_edit(Target::Text(id), len, window, cx);
            }
            _ => {}
        }
    }

    pub fn backspace(&mut self, cx: &mut Context<Self>) {
        if self.model.block.is_some() {
            self.delete_node(cx);
            return;
        }
        let Some(e) = self.edit.as_ref() else { return };
        if !e.sel.is_empty() {
            let r = e.sel.clone();
            self.replace_edit_text(r, "", false, cx);
            return;
        }
        let caret = e.caret();
        if caret > 0 {
            let text = self.edit_text(cx);
            let pos = self.ensure_edit_map(cx).skip_hidden_left(caret.min(text.len()));
            if let Some(atom) = self.ensure_edit_map(cx).atom_ending_at(pos) {
                if let Some(e) = self.edit.as_mut() {
                    e.sel = atom;
                    e.reversed = true;
                    e.marked = None;
                }
                self.close_inline();
                cx.notify();
                return;
            }
            if pos > 0 {
                let start = text[..pos].graphemes(true).next_back().map_or(0, |g| pos - g.len());
                self.replace_edit_text(start..pos, "", false, cx);
                return;
            }
        }
        match self.edit_target() {
            Some(Target::Text(id)) => {
                let before = self.caret();
                let prev = self.neighbor(id, -1);
                let zoom = self.model.zoom;
                let merged = self.session.update(cx, |s, _| flowie_doc::keys::backspace_at_start(&mut s.ws.tree, id, prev, zoom));
                if let Some(caret) = merged {
                    self.set_edit_only(Some(Edit::new(Target::Text(caret.node), caret.offset)), cx);
                    self.commit_structure(before, false, cx);
                }
            }
            Some(Target::Note(id)) => {
                let (note_empty, len) = {
                    let s = self.session.read(cx);
                    let n = s.ws.tree.content(id);
                    (n.note.is_empty(), n.text.len())
                };
                if note_empty {
                    self.begin_edit(Target::Text(id), len, true, cx);
                }
            }
            None => {}
        }
    }

    pub fn delete(&mut self, cx: &mut Context<Self>) {
        if self.model.block.is_some() {
            self.delete_node(cx);
            return;
        }
        let Some(e) = self.edit.as_ref() else { return };
        if !e.sel.is_empty() {
            let r = e.sel.clone();
            self.replace_edit_text(r, "", false, cx);
            return;
        }
        let caret = e.caret();
        let text = self.edit_text(cx);
        let len = text.len();
        if caret < len {
            let pos = self.ensure_edit_map(cx).skip_hidden_right(caret);
            if let Some(atom) = self.ensure_edit_map(cx).atom_starting_at(pos) {
                if let Some(e) = self.edit.as_mut() {
                    e.sel = atom;
                    e.reversed = false;
                    e.marked = None;
                }
                self.close_inline();
                cx.notify();
                return;
            }
            if pos < len {
                let end = text[pos..].graphemes(true).next().map_or(len, |g| pos + g.len());
                self.replace_edit_text(pos..end, "", false, cx);
                return;
            }
        }
        if let Some(Target::Text(id)) = self.edit_target() {
            let Some(next) = self.neighbor(id, 1) else { return };
            let before = self.caret();
            let off = self.session.update(cx, |s, _| {
                if s.ws.tree.has_children(next) {
                    return None;
                }
                s.ws.tree.merge_into(next, id)
            });
            if let Some(off) = off {
                self.set_edit_only(Some(Edit::new(Target::Text(id), off)), cx);
                self.commit_structure(before, false, cx);
            }
        }
    }

    pub fn delete_word_left(&mut self, cx: &mut Context<Self>) {
        let Some((caret, sel)) = self.edit.as_ref().map(|e| (e.caret(), e.sel.clone())) else { return };
        if !sel.is_empty() {
            self.replace_edit_text(sel, "", false, cx);
            return;
        }
        let _ = self.ensure_edit_map(cx);
        if self.edit_is_code(cx) {
            let start = self.prev_word(caret, cx);
            self.replace_edit_text(start..caret, "", false, cx);
            return;
        }
        let text = self.edit_text(cx);
        let parsed = flowie_core::markup::parse_markup(&text);
        let caret = caret.min(text.len());
        let mut end = caret;
        while let Some(span) = parsed.spans.iter().find(|s| rich_edit::is_folded_rich_span(s) && s.close.is_some() && s.open.end == end) {
            end = span.open.start;
        }
        let caret_shift = caret - end;
        if end == 0 {
            return;
        }
        let start = self.prev_word(end, cx);
        if start >= end {
            return;
        }
        let final_sel = (caret_shift > 0).then(|| {
            let preview = rich_edit::apply_rich_edit(&text, start..end, "", false);
            let tail_from_caret = text.len() - caret;
            let raw_pos = preview.text.floor_char_boundary(preview.text.len().saturating_sub(tail_from_caret));
            let pos = EditMap::for_selection(&preview.text, false, &(raw_pos..raw_pos)).snap(raw_pos, true);
            pos..pos
        });
        self.replace_edit_text_opts(start..end, "", false, false, false, final_sel, cx);
    }

    pub fn kill_line(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_ref() else { return };
        let start = e.sel.start;
        let text = self.edit_text(cx);
        let len = text.len();
        if start >= len || self.ensure_edit_map(cx).is_at_visual_end(start) {
            self.delete(cx);
            return;
        }
        let code = self.edit_is_code(cx);
        self.kill_buffer = rich_edit::copy_rich_range(&text, start..len, code);
        self.replace_edit_text(start..len, "", false, cx);
    }

    pub fn yank(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_ref() else { return };
        if self.kill_buffer.is_empty() {
            return;
        }
        let r = e.sel.clone();
        let text = self.kill_buffer.clone();
        self.replace_edit_text(r, &text, false, cx);
    }

    pub fn left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_ref() else { return };
        if !e.sel.is_empty() {
            let s = e.sel.start;
            self.move_caret(s, false, cx);
            return;
        }
        let caret = e.caret();
        if caret == 0 || self.ensure_edit_map(cx).is_at_visual_start(caret) {
            if let Some(Target::Text(id)) = self.edit_target() {
                if let Some(prev) = self.neighbor(id, -1) {
                    let len = self.session.read(cx).ws.tree.content(prev).text.len();
                    self.start_edit(Target::Text(prev), len, window, cx);
                }
            }
            return;
        }
        let to = self.prev_boundary(caret, cx);
        self.move_caret(to, false, cx);
    }

    pub fn right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_ref() else { return };
        if !e.sel.is_empty() {
            let s = e.sel.end;
            let exit = e.formatted.clone().filter(|(sel, _)| *sel == e.sel).map(|(_, exit)| exit);
            self.move_caret(s, false, cx);
            // After formatting a selection, Right goes on in the text around it.
            if let (Some(exit), Some(e)) = (exit, self.edit.as_mut()) {
                e.sel = exit..exit;
            }
            return;
        }
        let caret = e.caret();
        if caret >= self.edit_text(cx).len() || self.ensure_edit_map(cx).is_at_visual_end(caret) {
            if let Some(Target::Text(id)) = self.edit_target() {
                if let Some(next) = self.neighbor(id, 1) {
                    self.start_edit(Target::Text(next), 0, window, cx);
                }
            }
            return;
        }
        let to = self.next_boundary(caret, cx);
        self.move_caret(to, false, cx);
    }

    pub fn word_left(&mut self, cx: &mut Context<Self>) {
        if let Some(caret) = self.edit.as_ref().map(Edit::caret) {
            let _ = self.ensure_edit_map(cx);
            let to = self.prev_word(caret, cx);
            self.move_caret(to, false, cx);
        }
    }

    pub fn word_right(&mut self, cx: &mut Context<Self>) {
        if let Some(caret) = self.edit.as_ref().map(Edit::caret) {
            let _ = self.ensure_edit_map(cx);
            let to = self.next_word(caret, cx);
            self.move_caret(to, false, cx);
        }
    }

    pub fn select_left(&mut self, cx: &mut Context<Self>) {
        if let Some(caret) = self.edit.as_ref().map(Edit::caret) {
            let _ = self.ensure_edit_map(cx);
            let to = self.prev_boundary(caret, cx);
            self.move_caret(to, true, cx);
        }
    }

    pub fn select_right(&mut self, cx: &mut Context<Self>) {
        if let Some(caret) = self.edit.as_ref().map(Edit::caret) {
            let _ = self.ensure_edit_map(cx);
            let to = self.next_boundary(caret, cx);
            self.move_caret(to, true, cx);
        }
    }

    pub fn select_word_left(&mut self, cx: &mut Context<Self>) {
        if let Some(caret) = self.edit.as_ref().map(Edit::caret) {
            let _ = self.ensure_edit_map(cx);
            let to = self.prev_word(caret, cx);
            self.move_caret(to, true, cx);
        }
    }

    pub fn select_word_right(&mut self, cx: &mut Context<Self>) {
        if let Some(caret) = self.edit.as_ref().map(Edit::caret) {
            let _ = self.ensure_edit_map(cx);
            let to = self.next_word(caret, cx);
            self.move_caret(to, true, cx);
        }
    }

    pub fn move_to_line_edge(&mut self, forward: bool, select: bool, cx: &mut Context<Self>) {
        if let Some(e) = self.edit.as_ref() {
            let caret = e.caret();
            let layout = e.layout.clone();
            let bounds = e.bounds;
            let text = self.edit_text(cx);
            let map = self.ensure_edit_map(cx);
            let to = match &layout {
                Some(layout) => layout.visual_line_edge(&text, caret, map, forward),
                None => flowie_ui::text::editor::visual_line_edge(&text, caret, map, None, bounds, forward),
            };
            self.move_caret(to, select, cx);
            return;
        }
        if self.model.block.is_some() {
            self.select_block_edge(forward, select, cx);
            return;
        }
        if !select {
            if forward {
                self.scroll_to_bottom(cx);
            } else {
                self.scroll_to_top(cx);
            }
        } else {
            self.select_block_edge(forward, true, cx);
        }
    }

    pub(super) fn vertical(&mut self, dir: isize, select: bool, cx: &mut Context<Self>) -> bool {
        let Some(e) = self.edit.as_ref() else { return false };
        let Some(layout) = e.layout.clone() else { return false };
        let offset_y = layout.base_line_height() * dir as f32;
        self.move_in_layout_y(offset_y, select, &layout, cx)
    }

    pub(super) fn page_in_editor(&mut self, dir: isize, select: bool, page_step: f32, cx: &mut Context<Self>) -> bool {
        if page_step <= 0. {
            return false;
        }
        let Some(e) = self.edit.as_ref() else { return false };
        let Some(layout) = e.layout.clone() else { return false };
        let offset_y = gpui::px(dir as f32 * page_step);
        self.move_in_layout_y(offset_y, select, &layout, cx)
    }

    fn move_in_layout_y(&mut self, offset_y: Pixels, select: bool, layout: &EditLayout, cx: &mut Context<Self>) -> bool {
        let Some(caret) = self.edit.as_ref().map(Edit::caret) else { return false };
        let text = self.edit_text(cx);
        let map = self.ensure_edit_map(cx);
        let Some(to) = layout.move_y(&text, caret, offset_y, map) else {
            return false;
        };
        self.move_caret(to, select, cx);
        true
    }

    pub fn wrap(&mut self, open: &str, close: &str, cx: &mut Context<Self>) {
        let toolbar = self.toolbar_open();
        self.toggle_wrap(open, close, cx);
        self.keep_toolbar(toolbar);
    }

    fn toggle_wrap(&mut self, open: &str, close: &str, cx: &mut Context<Self>) {
        if !self.edit_allows_inline_formatting(cx) {
            return;
        }
        if self.edit.as_ref().is_some_and(|e| e.sel.is_empty()) {
            if let Some(style) = rich_edit::caret_style(open, close) {
                self.toggle_caret_style(style, cx);
                return;
            }
        }
        let Some(e) = self.edit.as_ref() else { return };
        let prev_sel = e.sel.clone();
        let text = self.edit_text(cx);
        let edit = rich_edit::rich_toggle_wrap(&text, prev_sel.clone(), open, close);
        if edit.range.is_empty() && edit.insert.is_empty() {
            if edit.sel == prev_sel {
                return;
            }
            if let Some(e) = self.edit.as_mut() {
                if edit.sel.is_empty() {
                    e.reversed = false;
                }
                e.sel = edit.sel;
                e.marked = None;
            }
            self.close_inline();
            self.reveal_input_caret = true;
            cx.notify();
            return;
        }
        let next = edit.apply(&text);
        self.replace_edit_text_sealed(0..text.len(), &next, Some(edit.sel), false, cx);
        if let Some(e) = self.edit.as_mut() {
            e.formatted = rich_edit::style_exit(&next, &e.sel).map(|exit| (e.sel.clone(), exit));
        }
        cx.notify();
    }

    /// Format command at a bare caret: enter or leave the style beside it, or keep the style for
    /// the text typed next. The bullet's text doesn't change yet, so there is nothing to undo.
    fn toggle_caret_style(&mut self, style: StyleMarkers, cx: &mut Context<Self>) {
        self.commit_composition(cx);
        self.seal_history(cx);
        let mut pending = self.take_pending(self.edit_text(cx));
        if let Some(ix) = pending.styles.iter().position(|s| *s == style) {
            pending.styles.remove(ix);
        } else {
            match rich_edit::toggle_at_caret(&pending.text, pending.at, style) {
                CaretToggle::Step(to) if pending.is_empty() => self.place_caret(to),
                CaretToggle::Refused => return,
                _ => pending.styles.push(style),
            }
        }
        self.set_pending(pending, cx);
    }

    fn place_caret(&mut self, to: usize) {
        if let Some(e) = self.edit.as_mut() {
            e.sel = to..to;
            e.reversed = false;
        }
    }

    /// The styles and color the next typed letter takes.
    pub(super) fn caret_styles(&self, text: &str) -> (Vec<StyleMarkers>, Option<u8>) {
        let at = self.edit.as_ref().map_or(0, |e| e.sel.start);
        let (mut styles, mut color) = rich_edit::styles_at_caret(text, at);
        if let Some(p) = self.pending_styles(text) {
            for style in &p.styles {
                match styles.iter().position(|s| s == style) {
                    Some(ix) => {
                        styles.remove(ix);
                    }
                    None => styles.push(*style),
                }
            }
            color = p.color.unwrap_or(color);
        }
        (styles, color)
    }

    /// Color at a bare caret: it applies to the text typed next, never to the whole bullet.
    pub(super) fn set_caret_color(&mut self, color: Option<u8>, cx: &mut Context<Self>) {
        self.commit_composition(cx);
        self.seal_history(cx);
        if let Some(c) = color {
            self.selection_toolbar.set_last_color(c);
        }
        let mut pending = self.take_pending(self.edit_text(cx));
        pending.color = None;
        if rich_edit::styles_at_caret(&pending.text, pending.at).1 != color {
            match rich_edit::color_at_caret(&pending.text, pending.at, color) {
                CaretToggle::Step(to) if pending.is_empty() => self.place_caret(to),
                CaretToggle::Refused => return,
                _ => pending.color = Some(color),
            }
        }
        self.set_pending(pending, cx);
    }

    /// Take every style off the selected text, or off the text typed next.
    pub(super) fn clear_formatting(&mut self, cx: &mut Context<Self>) {
        if !self.edit_allows_inline_formatting(cx) {
            return;
        }
        self.commit_composition(cx);
        let text = self.edit_text(cx);
        let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) else { return };
        if !sel.is_empty() {
            let (next, sel) = rich_edit::clear_styles(&text, sel);
            if next != text {
                self.replace_edit_text_sealed(0..text.len(), &next, Some(sel), false, cx);
                cx.notify();
            }
            return;
        }
        self.seal_history(cx);
        let (styles, color) = rich_edit::styles_at_caret(&text, sel.start);
        let mut pending = PendingStyles { at: sel.start, text, styles: Vec::new(), color: None };
        match rich_edit::plain_at_caret(&pending.text, sel.start) {
            CaretToggle::Step(to) => self.place_caret(to),
            CaretToggle::Refused => {}
            CaretToggle::Pending => {
                pending.styles = styles;
                pending.color = color.map(|_| None);
            }
        }
        self.set_pending(pending, cx);
    }

    pub fn insert_markdown_link(&mut self, cx: &mut Context<Self>) {
        if !self.edit_allows_inline_formatting(cx) {
            return;
        }
        let Some(e) = self.edit.as_ref() else { return };
        let text = self.edit_text(cx);
        let edit = rich_edit::rich_insert_link(&text, e.sel.clone());
        if edit.range.is_empty() && edit.insert.is_empty() {
            return;
        }
        let next = edit.apply(&text);
        self.replace_edit_text_sealed(0..text.len(), &next, Some(edit.sel), false, cx);
        cx.notify();
    }

    pub fn link_or_edit_capsule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing = self.selected_capsule(cx).or_else(|| self.capsule_at_caret(cx).filter(|c| c.is_link()));
        if let Some(cap) = existing {
            let fallback = self.edit.as_ref().and_then(|e| e.bounds.map(|b| b.origin)).unwrap_or_default();
            self.open_capsule_panel(cap, fallback, window, cx);
            return;
        }
        let prev_rev = self.session.read(cx).ws.tree.revision();
        self.insert_markdown_link(cx);
        if self.session.read(cx).ws.tree.revision() == prev_rev {
            return;
        }
        let inserted = self.edit.as_ref().and_then(|e| self.capsule_for_raw(e.target, e.sel.start.saturating_sub(1), cx));
        if let Some(cap) = inserted {
            let fallback = self.edit.as_ref().and_then(|e| e.bounds.map(|b| b.origin)).unwrap_or_default();
            self.open_capsule_panel(cap, fallback, window, cx);
            if let Some(panel) = self.capsule_panel.as_ref() {
                if let Some((_, url_field)) = panel.fields.iter().find(|(f, _)| *f == super::capsule::CapsuleField::Url) {
                    let url_field = url_field.clone();
                    url_field.update(cx, |f, cx| {
                        f.select_all_text(cx);
                        f.focus(window, cx);
                    });
                }
            }
        }
    }

    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.stop_active_drag(window) {
            self.clear_active_drag_state(cx);
            return;
        }
        if self.is_composing() {
            self.cancel_composition(Some(window), cx);
            return;
        }
        if self.close_capsule_overlays(window, cx) {
            return;
        }
        if self.popover.close() {
            cx.notify();
            return;
        }
        if self.inline.is_some() {
            self.close_inline();
            cx.notify();
            return;
        }
        if self.dismiss_selection_toolbar(window, cx) {
            return;
        }
        if self.search_field.read(cx).is_focused(window) {
            // Match TextField's handling of Escape during IME composition.
            if !self.search_field.read(cx).is_composing() {
                window.focus(&self.focus, cx);
                self.dismiss_search(cx);
            }
            return;
        }
        match self.edit_target() {
            Some(Target::Note(id)) => {
                let len = self.session.read(cx).ws.tree.content(id).text.len();
                self.begin_edit(Target::Text(id), len, true, cx);
            }
            Some(Target::Text(id)) => {
                if id != self.model.zoom {
                    self.seal_history(cx);
                    self.set_block_only(Some(BlockSel { anchor: id, head: id }), cx);
                } else if !self.model.query.is_empty() {
                    self.set_query(String::new(), cx);
                }
            }
            None => {
                if self.model.block.take().is_none() && !self.model.query.is_empty() {
                    self.set_query(String::new(), cx);
                }
            }
        }
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
    }
}
