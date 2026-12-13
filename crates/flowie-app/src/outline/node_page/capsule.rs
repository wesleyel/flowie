//! Inline capsules (`[label](flowie:ID)`, external links, `#tags`, `@mentions`, `YYYY-MM-DD`
//! dates, inline `` `code` ``) and image bullets: hit-testing, and the one panel that edits
//! them. A click opens or searches a capsule; the panel (right-click, F2, ⌥-double-click)
//! edits the fields [`CapsuleKind::fields`] lists and runs the secondary actions
//! [`CapsuleKind::actions`] lists, never opening or searching.

use chrono::{Datelike, NaiveDate};
use flowie_core::{markup, search::today, BlockKind, NodeId};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, AnyElement, App, ClipboardItem, Context, Entity, FontWeight, MouseButton,
    MouseDownEvent, Pixels, Point, SharedString, Subscription, Window,
};

use crate::page::PageEvent;
use crate::services::session::DocumentSession;
use flowie_ui::components::{Button, IconButton, Popover, TextField, TextFieldEvent};
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, OpenSpec, PickedFile};
use flowie_ui::ui::styled::{h_flex, v_flex};
use flowie_ui::ui::theme::{ActiveTheme, ControlSize};

pub use flowie_editor::capsule::{capsule_at_raw, CapsuleAction, CapsuleError, CapsuleField, CapsuleKind, CapsuleSpan, CapsuleWrite};

use super::editor_view::is_standalone_iso_date;
use super::{Edit, NodePage, Target};

/// The capsule panel: one row per field, then the secondary actions.
pub struct CapsulePanel {
    pub capsule: CapsuleSpan,
    pub at: Point<Pixels>,
    pub fields: Vec<(CapsuleField, Entity<TextField>)>,
    /// A rejected commit: the field at fault and why.
    pub error: Option<(CapsuleField, CapsuleError)>,
    /// An internal link's target title; `None` once the target is deleted.
    pub target_title: Option<String>,
    /// How many times a tag is used, and in how many bullets, since renaming it renames all.
    pub tag_usage: Option<(usize, usize)>,
    /// Reading mode: values shown, only copying offered.
    pub read_only: bool,
    /// The month a date field's calendar shows.
    pub month: Option<(i32, u32)>,
    _subs: Vec<Subscription>,
}

fn target_raw_state(s: &DocumentSession, zoom: NodeId, target: Target) -> Option<(NodeId, String, bool, bool)> {
    let id = target.node();
    if !s.ws.tree.contains(id) {
        return None;
    }
    let src = s.ws.tree.source(id);
    let node = s.ws.tree.node(src);
    let kind = node.kind;
    let note = matches!(target, Target::Note(_));
    let raw = if note { node.note.clone() } else { node.text.clone() };
    let code_block = !note && kind == BlockKind::Code;
    let journal_title = !note && id == zoom && is_standalone_iso_date(&raw);
    Some((src, raw, code_block, journal_title))
}

fn field_label(field: CapsuleField) -> SharedString {
    match field {
        CapsuleField::Label => t!("capsule.field.label"),
        CapsuleField::Url => t!("capsule.field.url"),
        CapsuleField::Tag => t!("capsule.field.tag"),
        CapsuleField::Date => t!("capsule.field.date"),
        CapsuleField::Code => t!("capsule.field.code"),
        CapsuleField::Caption => t!("capsule.field.caption"),
    }
    .into()
}

fn error_field(error: CapsuleError) -> CapsuleField {
    match error {
        CapsuleError::InvalidUrl => CapsuleField::Url,
        CapsuleError::InvalidTag => CapsuleField::Tag,
        CapsuleError::InvalidDate => CapsuleField::Date,
        CapsuleError::Backtick => CapsuleField::Code,
    }
}

fn error_text(error: CapsuleError) -> SharedString {
    match error {
        CapsuleError::InvalidUrl => t!("capsule.error.url"),
        CapsuleError::InvalidTag => t!("capsule.error.tag"),
        CapsuleError::InvalidDate => t!("capsule.error.date"),
        CapsuleError::Backtick => t!("capsule.error.backtick"),
    }
    .into()
}

fn action_label(kind: &CapsuleKind, action: CapsuleAction) -> (&'static str, SharedString) {
    let (icon, label) = match action {
        CapsuleAction::CopyUrl => ("link", t!("capsule.action.copy_url")),
        CapsuleAction::CopyRaw if matches!(kind, CapsuleKind::Code(_)) => ("code", t!("capsule.action.copy_code")),
        CapsuleAction::CopyRaw => ("copy", t!("capsule.action.copy_link")),
        CapsuleAction::CopyPlain => ("copy", t!("capsule.action.copy_text")),
        CapsuleAction::Unlink => ("eraser", t!("capsule.action.unlink")),
        CapsuleAction::Unwrap => ("eraser", t!("capsule.action.unwrap")),
        CapsuleAction::Today => ("calendar", t!("capsule.action.today")),
        CapsuleAction::ReplaceImage => ("image", t!("capsule.action.replace_image")),
        CapsuleAction::CopyImage => ("copy", t!("capsule.action.copy_image")),
        CapsuleAction::SaveImage => ("download", t!("capsule.action.save_image")),
        CapsuleAction::More => ("ellipsis", t!("capsule.action.more")),
    };
    (icon, label.into())
}

/// Actions that only read, so reading mode keeps them.
fn reads_only(action: CapsuleAction) -> bool {
    matches!(
        action,
        CapsuleAction::CopyUrl | CapsuleAction::CopyRaw | CapsuleAction::CopyPlain | CapsuleAction::CopyImage | CapsuleAction::SaveImage
    )
}

fn parse_month(date: &str) -> Option<(i32, u32)> {
    let d = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    Some((d.year(), d.month()))
}

impl NodePage {
    pub fn capsule_for_raw(&self, target: Target, raw_ix: usize, cx: &App) -> Option<CapsuleSpan> {
        let s = self.session.read(cx);
        let (_, raw, code_block, journal_title) = target_raw_state(s, self.model.zoom, target)?;
        capsule_at_raw(&raw, target, raw_ix, code_block, journal_title)
    }

    pub fn capsule_at_edit_point(&self, p: Point<Pixels>, cx: &App) -> Option<CapsuleSpan> {
        let e = self.edit.as_ref()?;
        let disp = e.layout.as_ref()?.display_index_at_point(p)?;
        let raw_ix = self.edit_map(cx).raw_inside_at_display(disp)?;
        self.capsule_for_raw(e.target, raw_ix, cx)
    }

    pub fn selected_capsule(&self, cx: &App) -> Option<CapsuleSpan> {
        let e = self.edit.as_ref()?;
        if e.sel.is_empty() {
            return None;
        }
        let s = self.session.read(cx);
        let (_, raw, code_block, journal_title) = target_raw_state(s, self.model.zoom, e.target)?;
        let cap = capsule_at_raw(&raw, e.target, e.sel.start, code_block, journal_title)?;
        (cap.raw_range == e.sel).then_some(cap)
    }

    /// The capsule the selection is exactly, or else the one the caret touches (inside it, or
    /// at either edge, the one after the caret first).
    pub fn capsule_at_caret(&self, cx: &App) -> Option<CapsuleSpan> {
        if let Some(cap) = self.selected_capsule(cx) {
            return Some(cap);
        }
        let e = self.edit.as_ref().filter(|e| e.sel.is_empty())?;
        let caret = e.sel.start;
        self.capsule_for_raw(e.target, caret, cx).or_else(|| caret.checked_sub(1).and_then(|ix| self.capsule_for_raw(e.target, ix, cx)))
    }

    /// An image bullet as a capsule over its caption.
    pub fn image_capsule(&self, id: NodeId, cx: &App) -> Option<CapsuleSpan> {
        let s = self.session.read(cx);
        let n = s.ws.tree.content(id);
        (n.kind == BlockKind::Image && !n.image.is_empty()).then(|| CapsuleSpan {
            target: Target::Text(id),
            raw_range: 0..n.text.len(),
            kind: CapsuleKind::Image { caption: n.text.clone() },
        })
    }

    pub(super) fn reconcile_capsule_overlays(&mut self, cx: &App) {
        let live = |id| self.session.read(cx).ws.tree.contains(id);
        if self.capsule_panel.as_ref().is_some_and(|p| !live(p.capsule.target.node())) {
            self.capsule_panel = None;
        }
    }

    pub fn close_capsule_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.capsule_panel.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(super) fn can_activate_capsule(&self, cap: &CapsuleSpan) -> bool {
        match &cap.kind {
            CapsuleKind::ExternalLink { .. } => true,
            CapsuleKind::InternalLink { .. } | CapsuleKind::Tag(_) | CapsuleKind::Date(_) => !self.compact_capture,
            CapsuleKind::Code(_) | CapsuleKind::Image { .. } => false,
        }
    }

    pub fn activate_capsule(&mut self, cap: &CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        self.capsule_panel = None;
        self.popover.close();
        match &cap.kind {
            CapsuleKind::InternalLink { target, .. } if !self.compact_capture => self.open_internal_link(*target, window, cx),
            CapsuleKind::ExternalLink { url, .. } => platform::host(cx).open_url(url, cx),
            CapsuleKind::Tag(tag) if !self.compact_capture => self.search_for(tag, window, cx),
            CapsuleKind::Date(date) if !self.compact_capture => self.search_for(&format!("date:{date}"), window, cx),
            _ => {}
        }
    }

    pub fn try_open_capsule_panel_at_raw(
        &mut self,
        target: Target,
        raw_ix: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(cap) = self.capsule_for_raw(target, raw_ix, cx) else { return false };
        self.open_capsule_panel(cap, at, window, cx);
        true
    }

    pub fn copy_capsule(&mut self, cap: &CapsuleSpan, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some((_, raw, _, _)) = target_raw_state(s, self.model.zoom, cap.target) else { return };
        let Some(slice) = raw.get(cap.raw_range.clone()) else { return };
        self.write_clipboard_text(slice.to_string(), cx);
    }

    pub fn copy_capsule_plain(&mut self, cap: &CapsuleSpan, cx: &mut Context<Self>) {
        self.write_clipboard_text(cap.plain_text().to_string(), cx);
    }

    fn write_clipboard_text(&mut self, text: String, cx: &mut Context<Self>) {
        platform::host(cx).write_clipboard(ClipboardItem::new_string(text), cx);
        cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
    }

    fn rewrite_capsule_range(
        &mut self,
        cap: &CapsuleSpan,
        replacement: &str,
        select_replacement: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_mode {
            return;
        }
        let target = cap.target;
        let start = cap.raw_range.start;
        self.begin_edit(target, start, false, cx);
        window.focus(&self.focus, cx);
        self.replace_edit_text(cap.raw_range.clone(), replacement, false, cx);
        let end = (start + replacement.len()).min(self.edit_text(cx).len());
        if let Some(e) = self.edit.as_mut() {
            e.sel = if select_replacement && !replacement.is_empty() { start..end } else { end..end };
            e.reversed = false;
        }
        cx.notify();
    }

    /// Open the capsule panel for `cap`, under it when it is in the edited line, else at
    /// `fallback_at`.
    pub fn open_capsule_panel(&mut self, cap: CapsuleSpan, fallback_at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let read_only = self.reading_mode;
        let is_image = matches!(cap.kind, CapsuleKind::Image { .. });
        self.popover.close();
        self.close_inline();
        if !read_only && !is_image {
            self.begin_edit(cap.target, cap.raw_range.start, false, cx);
            if let Some(e) = self.edit.as_mut() {
                e.sel = cap.raw_range.clone();
                e.reversed = false;
            }
        }
        let anchor = (!is_image)
            .then(|| {
                let e = self.edit.as_ref().filter(|e| e.target == cap.target)?;
                let layout = e.layout.as_ref()?;
                let map = self.edit_map(cx);
                let (pos, lh) = layout.position_for_raw(cap.raw_range.start, &map)?;
                Some(point(pos.x - px(6.), pos.y + lh + px(4.)))
            })
            .flatten()
            .unwrap_or(fallback_at);

        let (target_title, tag_usage) = {
            let s = self.lookup_session().read(cx);
            let title = match &cap.kind {
                CapsuleKind::InternalLink { target, .. } => s.ws.tree.contains(*target).then(|| s.node_label(*target)),
                _ => None,
            };
            let usage = match &cap.kind {
                CapsuleKind::Tag(tag) => Some(s.ws.tree.tag_usage(tag)),
                _ => None,
            };
            (title, usage)
        };

        let entity = cx.weak_entity();
        let specs = cap.kind.fields();
        let count = specs.len();
        let mut fields = Vec::with_capacity(count);
        let mut subs = Vec::with_capacity(count);
        for (i, (field, value)) in specs.into_iter().enumerate() {
            let (submit, escape, keys, tab) = (entity.clone(), entity.clone(), entity.clone(), entity.clone());
            let placeholder = field_label(field);
            let input = cx.new(|cx| {
                TextField::new(cx)
                    .with_id(format!("capsule-field-{i}"))
                    .with_text(value)
                    .with_placeholder(placeholder)
                    .on_submit(move |_, window, cx| {
                        // Deferred: committing reads every field, this one included.
                        let weak = submit.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.commit_capsule_panel(false, window, cx));
                        });
                    })
                    .on_escape(move |window, cx| {
                        let _ = escape.update(cx, |this, cx| {
                            this.close_capsule_overlays(window, cx);
                        });
                    })
                    .on_tab(move |back, window, cx| {
                        let _ = tab.update(cx, |this, cx| this.focus_capsule_field(i, if back { -1 } else { 1 }, window, cx));
                    })
                    .on_key_intercept(move |ev, window, cx| {
                        let k = &ev.keystroke;
                        if k.modifiers.secondary(cx) && k.key == "enter" {
                            let weak = keys.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = weak.update(cx, |this, cx| this.commit_capsule_panel(true, window, cx));
                            });
                            return true;
                        }
                        if !k.modifiers.modified() && (k.key == "up" || k.key == "down") && count > 1 {
                            let step = if k.key == "up" { -1 } else { 1 };
                            let weak = keys.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = weak.update(cx, |this, cx| this.focus_capsule_field(i, step, window, cx));
                            });
                            return true;
                        }
                        false
                    })
            });
            subs.push(cx.subscribe(&input, |this, _, ev: &TextFieldEvent, cx| match ev {
                TextFieldEvent::Changed(text) => this.capsule_field_changed(text, cx),
                TextFieldEvent::Escape => {
                    this.capsule_panel = None;
                    cx.notify();
                }
                _ => {}
            }));
            fields.push((field, input));
        }
        if !read_only {
            if let Some((_, first)) = fields.first() {
                first.update(cx, |f, cx| {
                    f.select_all_text(cx);
                    f.focus(window, cx);
                });
            }
        }
        let month = match &cap.kind {
            CapsuleKind::Date(date) => parse_month(date),
            _ => None,
        };
        self.capsule_panel =
            Some(CapsulePanel { capsule: cap, at: anchor, fields, error: None, target_title, tag_usage, read_only, month, _subs: subs });
        cx.notify();
    }

    fn capsule_field_changed(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(panel) = self.capsule_panel.as_mut() {
            panel.error = None;
            if matches!(panel.capsule.kind, CapsuleKind::Date(_)) {
                if let Some(month) = parse_month(text) {
                    panel.month = Some(month);
                }
            }
        }
        cx.notify();
    }

    fn editable_capsule_panel(&self) -> Result<&CapsulePanel, &'static str> {
        let panel = self.capsule_panel.as_ref().ok_or("no active capsule panel")?;
        if panel.read_only {
            return Err("capsule panel is read-only");
        }
        Ok(panel)
    }

    /// Apply the field change synchronously so a caller can commit in the same update.
    pub fn set_capsule_field_text(&mut self, index: usize, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let panel = self.editable_capsule_panel()?;
        let (_, field) = panel.fields.get(index).ok_or("capsule field out of range")?;
        field.update(cx, |input, cx| {
            input.set_text(text, false, cx);
            input.focus(window, cx);
        });
        self.capsule_field_changed(text, cx);
        Ok(())
    }

    /// Report the validation error shown by the panel to callers that need a result.
    pub fn try_commit_capsule_panel(&mut self, open_after: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        self.editable_capsule_panel()?;
        self.commit_capsule_panel(open_after, window, cx);
        if let Some((field, error)) = self.capsule_panel.as_ref().and_then(|panel| panel.error) {
            return Err(format!("invalid capsule field {field:?}: {error:?}"));
        }
        Ok(())
    }

    fn focus_capsule_field(&mut self, from: usize, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_ref() else { return };
        let n = panel.fields.len() as isize;
        if n == 0 {
            return;
        }
        let next = (from as isize + step).rem_euclid(n) as usize;
        let field = panel.fields[next].1.clone();
        field.update(cx, |f, cx| {
            f.select_all_text(cx);
            f.focus(window, cx);
        });
    }

    fn panel_field(&self, field: CapsuleField) -> Option<Entity<TextField>> {
        self.capsule_panel.as_ref()?.fields.iter().find(|(f, _)| *f == field).map(|(_, e)| e.clone())
    }

    /// Write the panel's values (one undo step) and close it; with `open_after`, then open or
    /// search the capsule. A value that cannot be written keeps the panel open on that field.
    pub fn commit_capsule_panel(&mut self, open_after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut panel) = self.capsule_panel.take() else { return };
        if panel.read_only {
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        let values: Vec<(CapsuleField, String)> = panel.fields.iter().map(|(f, e)| (*f, e.read(cx).text().to_string())).collect();
        let cap = panel.capsule.clone();
        match cap.kind.apply(&values, panel.target_title.as_deref()) {
            Err(error) => {
                let field = error_field(error);
                panel.error = Some((field, error));
                if let Some((_, input)) = panel.fields.iter().find(|(f, _)| *f == field) {
                    input.update(cx, |f, cx| f.focus(window, cx));
                }
                self.capsule_panel = Some(panel);
                cx.notify();
            }
            Ok(CapsuleWrite::RenameTag { old, new }) => {
                if old != new {
                    self.rename_tag_everywhere(&cap, &old, &new, cx);
                }
                window.focus(&self.focus, cx);
                if open_after && !self.compact_capture {
                    self.search_for(&new, window, cx);
                }
                cx.notify();
            }
            Ok(CapsuleWrite::Replace(replacement)) => {
                let current = {
                    let s = self.session.read(cx);
                    target_raw_state(s, self.model.zoom, cap.target)
                        .and_then(|(_, raw, _, _)| raw.get(cap.raw_range.clone()).map(str::to_string))
                };
                if current.as_deref() != Some(replacement.as_str()) {
                    if let CapsuleKind::Image { .. } = cap.kind {
                        self.set_image_caption(cap.target.node(), &replacement, cx);
                    } else {
                        self.rewrite_capsule_range(&cap, &replacement, false, window, cx);
                    }
                }
                window.focus(&self.focus, cx);
                if open_after {
                    let start = cap.raw_range.start;
                    if let Some(next) = self.capsule_for_raw(cap.target, start, cx).filter(|c| self.can_activate_capsule(c)) {
                        self.activate_capsule(&next, window, cx);
                    }
                }
                cx.notify();
            }
        }
    }

    /// Rename `old` to `new` in every bullet as one undo step, keeping the caret after the
    /// renamed capsule when that line is being edited.
    fn rename_tag_everywhere(&mut self, cap: &CapsuleSpan, old: &str, new: &str, cx: &mut Context<Self>) {
        self.seal_history(cx);
        let before = self.caret();
        let shift_before = {
            let s = self.session.read(cx);
            let raw = target_raw_state(s, self.model.zoom, cap.target).map(|(_, raw, _, _)| raw).unwrap_or_default();
            let earlier = markup::tag_ranges(&raw, old).iter().filter(|r| r.end <= cap.raw_range.start).count() as isize;
            earlier * (new.len() as isize - old.len() as isize)
        };
        let changed = self.session.update(cx, |s, _| s.ws.tree.rename_tag(old, new));
        if changed.is_empty() {
            return;
        }
        for id in &changed {
            self.heights.invalidate_row(*id);
        }
        if self.edit.as_ref().is_some_and(|e| e.target == cap.target) {
            let caret = (cap.raw_range.start as isize + shift_before) as usize + new.len();
            self.set_edit_only(Some(Edit::new(cap.target, caret)), cx);
        }
        self.commit_structure(before, true, cx);
        cx.emit(PageEvent::Toast(t!("capsule.tag_renamed", count = changed.len())));
    }

    fn set_image_caption(&mut self, id: NodeId, caption: &str, cx: &mut Context<Self>) {
        let before = self.caret();
        self.session.update(cx, |s, _| {
            let src = s.ws.tree.source(id);
            s.ws.tree.set_text(src, caption);
        });
        self.heights.invalidate_row(id);
        self.commit_structure(before, false, cx);
    }

    /// Run one of the panel's secondary actions.
    pub fn run_capsule_action(&mut self, action: CapsuleAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_ref() else { return };
        let cap = panel.capsule.clone();
        let at = panel.at;
        match action {
            CapsuleAction::Today => {
                let date = today();
                if let Some(field) = self.panel_field(CapsuleField::Date) {
                    field.update(cx, |f, cx| {
                        f.set_text(date.clone(), false, cx);
                        f.focus(window, cx);
                    });
                }
                if let Some(panel) = self.capsule_panel.as_mut() {
                    panel.month = parse_month(&date);
                    panel.error = None;
                }
                cx.notify();
                return;
            }
            CapsuleAction::CopyUrl => {
                if let CapsuleKind::ExternalLink { url, .. } = &cap.kind {
                    self.write_clipboard_text(url.clone(), cx);
                }
            }
            CapsuleAction::CopyRaw => self.copy_capsule(&cap, cx),
            CapsuleAction::CopyPlain => self.copy_capsule_plain(&cap, cx),
            CapsuleAction::Unlink | CapsuleAction::Unwrap => {
                if let Some(replacement) = cap.kind.action_replacement(action) {
                    self.capsule_panel = None;
                    self.rewrite_capsule_range(&cap, &replacement, false, window, cx);
                    return;
                }
            }
            CapsuleAction::ReplaceImage => self.pick_replacement_image(cap.target.node(), cx),
            CapsuleAction::CopyImage => {
                if self.copy_image(cap.target.node(), cx) {
                    cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
                }
            }
            CapsuleAction::SaveImage => self.save_image(cap.target.node(), cx),
            CapsuleAction::More => {
                self.capsule_panel = None;
                self.open_bullet_menu(cap.target.node(), at, cx);
                cx.notify();
                return;
            }
        }
        self.close_capsule_overlays(window, cx);
    }

    fn pick_replacement_image(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let task = platform::host(cx).pick_files(
            OpenSpec {
                accept: "image/png,image/jpeg,image/gif,image/webp,image/svg+xml,.png,.jpg,.jpeg,.gif,.webp,.svg",
                prompt: t!("image.prompt"),
                multiple: false,
            },
            cx,
        );
        cx.spawn(async move |page, cx| match task.await {
            Ok(Some(files)) => {
                let Some(file) = files.into_iter().next() else { return };
                let bytes = match file {
                    PickedFile::Path(p) => match std::fs::read(&p) {
                        Ok(b) => b,
                        Err(e) => {
                            let _ = page.update(cx, |_, cx| {
                                cx.emit(PageEvent::Toast(t!("package.import.unreadable", path = p.display(), error = e)));
                            });
                            return;
                        }
                    },
                    PickedFile::Bytes { bytes, .. } => bytes,
                };
                let _ = page.update(cx, |this, cx| this.replace_image(id, &bytes, cx));
            }
            Ok(None) => {}
            Err(err) => {
                let _ = page.update(cx, |_, cx| cx.emit(PageEvent::Toast(err.display_message())));
            }
        })
        .detach();
    }

    /// Store `bytes` and show them in image bullet `id` instead, as one undo step.
    pub fn replace_image(&mut self, id: NodeId, bytes: &[u8], cx: &mut Context<Self>) {
        let name = match self.session.update(cx, |s, _| s.store_image_bytes(bytes)) {
            Ok(name) => name,
            Err(e) => {
                cx.emit(PageEvent::Toast(e));
                return;
            }
        };
        let before = self.caret();
        self.session.update(cx, |s, _| {
            let src = s.ws.tree.source(id);
            let mut node = s.ws.tree.node(src).clone();
            node.image = name;
            s.ws.tree.put(node);
        });
        self.heights.invalidate_row(id);
        self.commit_structure(before, false, cx);
        cx.notify();
    }

    fn save_image(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let (name, caption, bytes) = {
            let s = self.session.read(cx);
            let n = s.ws.tree.content(id);
            (n.image.clone(), n.text.clone(), s.read_image_bytes(&n.image))
        };
        let Some(bytes) = bytes else { return };
        let ext = name.rsplit_once('.').map_or("png", |(_, e)| e);
        let stem: String = caption.chars().filter(|c| !"/\\:*?\"<>|".contains(*c)).collect::<String>().trim().chars().take(60).collect();
        let stem = if stem.is_empty() { t!("capsule.image_file").to_string() } else { stem };
        let mime = flowie_core::images::mime_of(&name);
        cx.emit(PageEvent::SaveFile { file_name: format!("{stem}.{ext}"), mime, bytes });
    }

    fn shift_panel_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_mut() else { return };
        let Some((y, m)) = panel.month else { return };
        let ix = y * 12 + m as i32 - 1 + delta;
        panel.month = Some((ix.div_euclid(12), (ix.rem_euclid(12) + 1) as u32));
        cx.notify();
    }

    fn pick_panel_date(&mut self, date: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.panel_field(CapsuleField::Date) {
            field.update(cx, |f, cx| {
                f.set_text(date, false, cx);
                f.focus(window, cx);
            });
        }
        if let Some(panel) = self.capsule_panel.as_mut() {
            panel.error = None;
        }
        cx.notify();
    }

    /// The date field's month calendar, `width` wide: the month and its arrows on top, with
    /// Today beside them.
    fn render_month_grid(&self, (year, month): (i32, u32), selected: &str, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let first = NaiveDate::from_ymd_opt(year, month, 1);
        let next = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, month + 1, 1) };
        let (Some(first), Some(next)) = (first, next) else { return div().into_any_element() };
        let days = (next - first).num_days() as u32;
        let lead = first.weekday().num_days_from_monday();
        let today = today();
        let months = [
            t!("calendar.month.jan"),
            t!("calendar.month.feb"),
            t!("calendar.month.mar"),
            t!("calendar.month.apr"),
            t!("calendar.month.may"),
            t!("calendar.month.jun"),
            t!("calendar.month.jul"),
            t!("calendar.month.aug"),
            t!("calendar.month.sep"),
            t!("calendar.month.oct"),
            t!("calendar.month.nov"),
            t!("calendar.month.dec"),
        ];
        let title: SharedString = t!("calendar.title", month = months[month as usize - 1], year = year).into();
        let col = (width / 7.).floor();
        let row_h = (28. * theme.ui_scale).round();
        let dot = row_h.min(col);
        let mut cells: Vec<AnyElement> = (0..lead).map(|_| div().w(px(col)).h(px(row_h)).into_any_element()).collect();
        for d in 1..=days {
            let date = format!("{year:04}-{month:02}-{d:02}");
            let is_selected = date == selected.trim();
            let is_today = date == today;
            let pick = date.clone();
            cells.push(
                div()
                    .w(px(col))
                    .h(px(row_h))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id(SharedString::from(format!("capsule-day-{date}")))
                            .size(px(dot))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .text_size(theme.font_size.caption)
                            .cursor_pointer()
                            .when(is_selected, |s| {
                                s.bg(theme.colors.accent).text_color(theme.colors.on_accent).font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(!is_selected && is_today, |s| s.text_color(theme.colors.accent).font_weight(FontWeight::SEMIBOLD))
                            .when(!is_selected, |s| s.hover(|h| h.bg(theme.colors.hover)))
                            .child(d.to_string())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.pick_panel_date(pick.clone(), window, cx);
                                }),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let head = [
            t!("calendar.weekday.mon"),
            t!("calendar.weekday.tue"),
            t!("calendar.weekday.wed"),
            t!("calendar.weekday.thu"),
            t!("calendar.weekday.fri"),
            t!("calendar.weekday.sat"),
            t!("calendar.weekday.sun"),
        ]
        .into_iter()
        .map(|w| div().w(px(col)).flex().justify_center().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(w));
        let nav = |icon: &'static str, delta: i32, cx: &mut Context<Self>| {
            IconButton::new(icon, icon).color(theme.colors.muted).on_left_mouse_down(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.shift_panel_month(delta, cx);
            }))
        };
        let today_btn = Button::plain("capsule-today", t!("capsule.action.today"))
            .control_size(ControlSize::Small)
            .on_click(cx.listener(|this, _, window, cx| this.run_capsule_action(CapsuleAction::Today, window, cx)));
        v_flex()
            .w(px(col * 7.))
            .gap_1()
            .child(
                h_flex()
                    .items_center()
                    .child(div().flex_1().pl_1().text_size(theme.font_size.sub).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(today_btn)
                    .child(nav("chevron-left", -1, cx))
                    .child(nav("chevron-right", 1, cx)),
            )
            .child(div().flex().children(head))
            .child(div().flex().flex_wrap().children(cells))
            .into_any_element()
    }

    pub fn render_capsule_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.capsule_panel.as_ref()?;
        let theme = cx.theme();
        let cap = panel.capsule.clone();
        let pad = (12. * theme.ui_scale).round();
        let width = (320. * theme.ui_scale).round();
        let inner = width - pad * 2.;
        let caption = theme.font_size.caption;
        let (muted, faint, danger) = (theme.colors.muted, theme.colors.faint, theme.colors.danger);
        let note = |text: SharedString, color| div().text_size(caption).text_color(color).child(text);

        let mut body = v_flex().gap_3();
        let mut date_value = String::new();
        for (field, input) in &panel.fields {
            let value = input.read(cx).text().to_string();
            if *field == CapsuleField::Date {
                date_value = value.clone();
            }
            // Label above the field, with the field's own shortcut (a reset) on its right.
            let mut label_row = h_flex().items_center().justify_between().min_h(px(20.)).child(note(field_label(*field), muted));
            if let (CapsuleField::Label, CapsuleKind::InternalLink { .. }) = (field, &cap.kind) {
                if let Some(reset) = self.render_title_reset(panel, &value, cx) {
                    label_row = label_row.child(reset);
                }
            }
            let mut group = v_flex().gap_1().child(label_row).child(if panel.read_only {
                div().text_size(theme.font_size.sub).child(value.clone()).into_any_element()
            } else {
                input.clone().into_any_element()
            });
            if let Some((_, error)) = panel.error.filter(|(f, _)| f == field) {
                group = group.child(note(error_text(error), danger));
            } else if *field == CapsuleField::Label && matches!(cap.kind, CapsuleKind::InternalLink { .. }) {
                group = group.child(match &panel.target_title {
                    Some(title) => h_flex()
                        .gap_1()
                        .items_center()
                        .text_size(caption)
                        .text_color(faint)
                        .child(flowie_ui::ui::icons::icon("corner-down-right", 12., faint))
                        .child(div().flex_1().min_w_0().truncate().child(title.replace(['[', ']'], "")))
                        .into_any_element(),
                    None => note(t!("capsule.target_deleted").into(), danger).into_any_element(),
                });
            } else if let (CapsuleField::Tag, Some((uses, _))) = (field, panel.tag_usage) {
                group = group.child(note(t!("capsule.tag_uses", count = uses).into(), faint));
            } else if *field == CapsuleField::Code && !panel.read_only && value.is_empty() {
                group = group.child(note(t!("capsule.code_empty").into(), faint));
            }
            body = body.child(group);
        }
        if let (Some(month), false) = (panel.month, panel.read_only) {
            body = body.child(self.render_month_grid(month, &date_value, inner, cx));
        }

        let mut actions = h_flex().gap_1().flex_wrap().items_center();
        for (i, action) in cap.kind.actions().into_iter().enumerate() {
            if (panel.read_only && !reads_only(action)) || action == CapsuleAction::Today {
                continue;
            }
            let (icon, label) = action_label(&cap.kind, action);
            actions = actions.child(
                Button::plain(("capsule-action", i), label)
                    .control_size(ControlSize::Small)
                    .icon(icon)
                    .on_click(cx.listener(move |this, _, window, cx| this.run_capsule_action(action, window, cx))),
            );
        }
        // Icons line up with the fields' left edge.
        let footer = actions.ml(px(-6.));

        let popover = Popover::new("capsule-panel")
            .w(px(width))
            .p(px(pad))
            .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.commit_capsule_panel(false, window, cx);
            }))
            .child(v_flex().gap_3().child(body).child(footer));
        Some(deferred(anchored().position(panel.at).snap_to_window_with_margin(px(8.)).child(popover)).with_priority(3).into_any_element())
    }

    /// "Use page title" beside an internal link's text, while the text differs from the title.
    fn render_title_reset(&self, panel: &CapsulePanel, label: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let title = panel.target_title.as_ref().filter(|_| !panel.read_only)?;
        let full = title.replace(['[', ']'], "");
        let stem = markup::default_link_label(&full);
        let cur = label.trim();
        if cur == full || cur == stem {
            return None;
        }
        let field = panel.fields.first().map(|(_, e)| e.clone())?;
        let next = if stem.is_empty() { full } else { stem };
        Some(
            Button::link("capsule-reset-title", t!("capsule.reset_title"))
                .control_size(ControlSize::Small)
                .on_click(cx.listener(move |_, _, window, cx| {
                    let next = next.clone();
                    field.update(cx, |f, cx| {
                        f.set_text(next, true, cx);
                        f.focus(window, cx);
                    });
                }))
                .into_any_element(),
        )
    }
}
