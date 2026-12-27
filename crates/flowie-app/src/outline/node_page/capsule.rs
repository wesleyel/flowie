//! Inline capsules (`[label](flowie:ID)`, external links, `#tags`, `@mentions`, `YYYY-MM-DD`
//! dates, `==highlights==`, inline `` `code` ``) and image bullets: hit-testing, and the
//! popover that edits them directly below the capsule.

use std::cell::Cell;
use std::rc::Rc;

use chrono::{Datelike, NaiveDate};
use flowie_core::{markup, search::today, BlockKind, NodeId};
use flowie_doc::find::QuickFind;
use gpui::{
    point, prelude::*, px, AnyElement, App, ClipboardItem, Context, Entity, Pixels, Point, ScrollHandle, SharedString, Subscription, Window,
};

use crate::page::PageEvent;
use crate::services::session::DocumentSession;
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::components::outline::capsule::{
    capsule_panel_with_motion, shift_month, CapsuleActionButton, CapsuleDateGridProps, CapsuleFieldHint, CapsuleFieldRow,
    CapsulePanelIntent, CapsulePanelProps, CapsuleSuggestion, PanelFit,
};
use flowie_ui::components::{TextField, TextFieldEvent};
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, PickedFile};
use flowie_ui::ui::anim::EnterAnim;
use flowie_ui::ui::theme::ActiveTheme;

pub use flowie_editor::capsule::{capsule_at_raw, CapsuleAction, CapsuleError, CapsuleField, CapsuleKind, CapsuleSpan, CapsuleWrite};

use super::editor_view::is_standalone_iso_date;
use super::{Edit, NodePage, Target};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleSuggestionItem {
    Page { id: NodeId, title: String },
    Mention { name: String, count: usize },
}

enum CapsuleAnchor {
    Inline(String),
    // The caption already lives in CapsuleKind::Image and need not identify a unique picture.
    Image { tree_id: u64, key: String },
}

/// The capsule panel: one row per field, optional picker/calendar, and secondary actions.
pub struct CapsulePanel {
    pub capsule: CapsuleSpan,
    // The same byte range can belong to a different link after sync, undo or a mirror retarget.
    original_source: NodeId,
    original: CapsuleAnchor,
    stale_field: Option<CapsuleField>,
    /// F2 selects the whole link. Cancel keeps the live selection; accepting
    /// or invoking a secondary action still puts the caret after the capsule.
    keep_selection_on_cancel: bool,
    pub at: Point<Pixels>,
    above_y: Pixels,
    scroll: ScrollHandle,
    revealed_error: Cell<Option<CapsuleField>>,
    pub fields: Vec<(CapsuleField, Entity<TextField>)>,
    /// A rejected commit: the field at fault and why.
    pub error: Option<(CapsuleField, CapsuleError)>,
    /// An internal link's currently selected target node.
    pub selected_target: Option<NodeId>,
    /// Whether the user edited the internal-link target search field.
    target_edited: bool,
    /// An internal link's target title; `None` once the target is deleted.
    pub target_title: Option<String>,
    /// How many times a tag is used, and in how many bullets, since renaming it renames all.
    pub tag_usage: Option<(usize, usize)>,
    /// Selectable matches (page search for internal links, or existing `@mentions`).
    pub suggestions: Vec<CapsuleSuggestionItem>,
    pub suggestion_ix: usize,
    suggestion_navigated: bool,
    /// Reading mode: values shown, only copying/opening offered.
    pub read_only: bool,
    /// The month a date field's calendar shows.
    pub month: Option<(i32, u32)>,
    pub(crate) entrance: EnterAnim,
    _subs: Vec<Subscription>,
}

impl CapsulePanel {
    fn anchor_matches(&self, session: &DocumentSession, edit: Option<Target>) -> bool {
        let target = self.capsule.target;
        let tree = &session.ws.tree;
        if tree.source(target.node()) != self.original_source {
            return false;
        }
        let Some(node) = tree.get(self.original_source) else { return false };
        match &self.original {
            CapsuleAnchor::Image { tree_id, key } => {
                tree.instance_id() == *tree_id
                    && node.kind == BlockKind::Image
                    && node.image == *key
                    && node.text == self.capsule.plain_text()
            }
            CapsuleAnchor::Inline(text) => {
                edit == Some(target)
                    && match target {
                        Target::Text(_) => node.kind != BlockKind::Code && node.text == *text,
                        Target::Note(_) => node.note == *text,
                    }
            }
        }
    }

    // Compare actual values only on conflict. Date picks and programmatic field edits
    // need not emit Changed, and switching to a same-title page is still a draft.
    fn draft_field(&self, cx: &App) -> Option<CapsuleField> {
        if let CapsuleKind::InternalLink { target, .. } = &self.capsule.kind {
            if self.selected_target != Some(*target) || self.target_edited {
                return Some(CapsuleField::Target);
            }
        }
        self.fields.iter().zip(self.capsule.kind.fields()).find_map(|((field, input), (_, initial))| {
            let original = if *field == CapsuleField::Target { self.target_title.as_deref().unwrap_or("") } else { initial.as_str() };
            let input = input.read(cx);
            (input.is_composing() || input.text() != original).then_some(*field)
        })
    }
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
        CapsuleField::Target => t!("capsule.field.target"),
        CapsuleField::Url => t!("capsule.field.url"),
        CapsuleField::Tag => t!("capsule.field.tag"),
        CapsuleField::Mention => t!("capsule.field.mention"),
        CapsuleField::Date => t!("capsule.field.date"),
        CapsuleField::Highlight => t!("capsule.field.highlight"),
        CapsuleField::Code => t!("capsule.field.code"),
        CapsuleField::Formula => "",
        CapsuleField::Caption => t!("capsule.field.caption"),
    }
    .into()
}

pub(super) fn error_field(error: CapsuleError) -> CapsuleField {
    match error {
        CapsuleError::InvalidUrl => CapsuleField::Url,
        CapsuleError::InvalidTag => CapsuleField::Tag,
        CapsuleError::InvalidMention => CapsuleField::Mention,
        CapsuleError::InvalidDate => CapsuleField::Date,
        CapsuleError::TargetNotFound => CapsuleField::Target,
        CapsuleError::Backtick => CapsuleField::Code,
        CapsuleError::EmptyFormula | CapsuleError::InvalidFormulaDelimiter { .. } => CapsuleField::Formula,
    }
}

pub(super) fn error_text(error: CapsuleError) -> SharedString {
    match error {
        CapsuleError::InvalidUrl => t!("capsule.error.url"),
        CapsuleError::InvalidTag => t!("capsule.error.tag"),
        CapsuleError::InvalidMention => t!("capsule.error.mention"),
        CapsuleError::InvalidDate => t!("capsule.error.date"),
        CapsuleError::TargetNotFound => t!("capsule.error.target_not_found"),
        CapsuleError::Backtick => t!("capsule.error.backtick"),
        CapsuleError::EmptyFormula => t!("capsule.error.formula_empty"),
        CapsuleError::InvalidFormulaDelimiter { display: false } => t!("capsule.error.formula_inline_delim"),
        CapsuleError::InvalidFormulaDelimiter { display: true } => t!("capsule.error.formula_display_delim"),
    }
    .into()
}

fn action_label(kind: &CapsuleKind, action: CapsuleAction) -> (&'static str, SharedString) {
    let (icon, label) = match action {
        CapsuleAction::Open => match kind {
            CapsuleKind::Date(_) => ("calendar", t!("capsule.action.open_journal")),
            CapsuleKind::ExternalLink { .. } => ("link", t!("capsule.action.open_url")),
            _ => ("link", t!("capsule.action.open_page")),
        },
        CapsuleAction::FindRelated => ("search", t!("capsule.action.find_related")),
        CapsuleAction::CopyUrl => ("link", t!("capsule.action.copy_url")),
        CapsuleAction::CopyRaw if matches!(kind, CapsuleKind::Code(_)) => ("code", t!("capsule.action.copy_code")),
        CapsuleAction::CopyRaw if matches!(kind, CapsuleKind::Math { .. }) => ("sigma", t!("capsule.action.copy_formula")),
        CapsuleAction::CopyRaw => ("copy", t!("capsule.action.copy_link")),
        CapsuleAction::CopyPlain if matches!(kind, CapsuleKind::Math { .. }) => ("copy", t!("capsule.action.copy_latex")),
        CapsuleAction::CopyPlain => ("copy", t!("capsule.action.copy_text")),
        CapsuleAction::Unlink => ("eraser", t!("capsule.action.unlink")),
        CapsuleAction::RemoveHighlight => ("eraser", t!("capsule.action.remove_highlight")),
        CapsuleAction::Unwrap => ("eraser", t!("capsule.action.unwrap")),
        CapsuleAction::Today => ("calendar", t!("capsule.action.today")),
        CapsuleAction::ReplaceImage => ("image", t!("capsule.action.replace_image")),
        CapsuleAction::CopyImage => ("copy", t!("capsule.action.copy_image")),
        CapsuleAction::SaveImage => ("download", t!("capsule.action.save_image")),
        CapsuleAction::More => ("ellipsis", t!("capsule.action.more")),
    };
    (icon, label.into())
}

/// Actions that only read/navigate, so reading mode keeps them.
fn reads_only(action: CapsuleAction) -> bool {
    matches!(
        action,
        CapsuleAction::Open
            | CapsuleAction::FindRelated
            | CapsuleAction::CopyUrl
            | CapsuleAction::CopyRaw
            | CapsuleAction::CopyPlain
            | CapsuleAction::CopyImage
            | CapsuleAction::SaveImage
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
        let layout = e.layout.as_ref()?;
        if let Some(math_range) = layout.math_at_point(p) {
            return self.capsule_for_raw(e.target, math_range.start, cx);
        }
        let disp = layout.display_index_at_point(p)?;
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
        self.touched_capsule(cx, |_| true)
    }

    fn touched_capsule(&self, cx: &App, wanted: impl Fn(&CapsuleSpan) -> bool) -> Option<CapsuleSpan> {
        if let Some(cap) = self.selected_capsule(cx) {
            return Some(cap).filter(|c| wanted(c));
        }
        let e = self.edit.as_ref().filter(|e| e.sel.is_empty())?;
        let caret = e.sel.start;
        let at = |ix| self.capsule_for_raw(e.target, ix, cx).filter(|c| wanted(c));
        at(caret).or_else(|| caret.checked_sub(1).and_then(at))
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

    pub(super) fn place_caret_after_capsule(&mut self, cap: &CapsuleSpan, new_end: usize, cx: &mut Context<Self>) {
        if matches!(cap.kind, CapsuleKind::Image { .. }) {
            return;
        }
        let len = self.edit_text(cx).len();
        if let Some(e) = self.edit.as_mut().filter(|e| e.target == cap.target) {
            let pos = new_end.min(len);
            e.sel = pos..pos;
            e.reversed = false;
            e.marked = None;
            self.reveal_input_caret = true;
        }
    }

    pub fn close_capsule_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut closed = self.cancel_math_bar(window, cx);
        if self.math_menu.take().is_some() {
            closed = true;
            cx.notify();
        }
        self.close_capsule_panel(true, window, cx) || closed
    }

    // Never replay the old range. A clean panel can dismiss normally; retain a
    // conflicting draft and its text-field focus so the user can copy it before Esc.
    fn check_capsule_anchor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let edit = self.edit_target();
        let Some(panel) = self.capsule_panel.as_mut() else { return false };
        if panel.read_only || panel.anchor_matches(self.session.read(cx), edit) {
            panel.stale_field = None;
            return true;
        }
        if let Some(field) = panel.draft_field(cx) {
            panel.stale_field = Some(field);
            panel.error = None;
            if !panel.fields.iter().any(|(_, f)| f.read(cx).is_focused(window)) {
                if let Some((_, input)) = panel.fields.iter().find(|(f, _)| *f == field) {
                    input.update(cx, |f, cx| f.focus(window, cx));
                }
            }
            cx.notify();
        } else {
            self.close_capsule_panel(true, window, cx);
        }
        false
    }

    fn close_capsule_panel(&mut self, cancelled: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.capsule_panel.take() else { return false };
        if !panel.read_only && !panel.anchor_matches(self.session.read(cx), self.edit_target()) {
            // An external edit can arrive before its session event has clamped the selection.
            if self.edit_target() == Some(panel.capsule.target) {
                let text = self.edit_text(cx);
                if let Some(edit) = self.edit.as_mut() {
                    let bound = |i: usize| text.floor_char_boundary(i.min(text.len()));
                    edit.sel = bound(edit.sel.start)..bound(edit.sel.end);
                }
            }
        } else if !cancelled || !panel.keep_selection_on_cancel {
            self.place_caret_after_capsule(&panel.capsule, panel.capsule.raw_range.end, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(super) fn try_dismiss_capsule_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.try_dismiss_math_bar(window, cx) {
            return false;
        }
        if self.capsule_panel.is_none() {
            return true;
        }
        self.commit_capsule_panel(false, window, cx);
        self.capsule_panel.is_none()
    }

    pub(super) fn can_activate_capsule(&self, cap: &CapsuleSpan) -> bool {
        match &cap.kind {
            CapsuleKind::ExternalLink { .. } => true,
            CapsuleKind::InternalLink { .. } | CapsuleKind::Tag(_) | CapsuleKind::Mention(_) | CapsuleKind::Date(_) => {
                !self.compact_capture
            }
            CapsuleKind::Highlight(_) | CapsuleKind::Code(_) | CapsuleKind::Math { .. } | CapsuleKind::Image { .. } => false,
        }
    }

    pub fn activate_capsule(&mut self, cap: &CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        self.capsule_panel = None;
        self.popover.close();
        match &cap.kind {
            CapsuleKind::InternalLink { target, .. } if !self.compact_capture => self.open_internal_link(*target, window, cx),
            CapsuleKind::ExternalLink { url, .. } => platform::host(cx).open_url(url, cx),
            CapsuleKind::Tag(tag) | CapsuleKind::Mention(tag) if !self.compact_capture => self.search_for(tag, window, cx),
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

    pub(super) fn write_clipboard_text(&mut self, text: String, cx: &mut Context<Self>) {
        platform::host(cx).write_clipboard(ClipboardItem::new_string(text), cx);
        cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
    }

    pub(super) fn rewrite_capsule_range(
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
        let max_len = self.edit_text(cx).len();
        let old_end = cap.raw_range.end.min(max_len);
        let new_end = start + replacement.len();
        let final_sel = (select_replacement && !replacement.is_empty()).then_some(start..new_end);
        let allow_newline = matches!(cap.kind, CapsuleKind::Math { display: true, .. });
        self.replace_edit_text_sealed(start..old_end, replacement, final_sel, allow_newline, cx);
        self.reveal_input_caret = true;
        cx.notify();
    }

    fn page_suggestions(&self, query: &str, exclude_node: NodeId, cx: &App) -> Vec<CapsuleSuggestionItem> {
        let s = self.lookup_session().read(cx);
        let exclude = [exclude_node];
        let mut scan = QuickFind::new(&s.ws.tree, query, 6, &exclude, false);
        scan.advance(&s.ws.tree, usize::MAX);
        let (hits, _) = scan.finish();
        let exclude_src = s.ws.tree.contains(exclude_node).then(|| s.ws.tree.source(exclude_node));
        hits.into_iter()
            .filter(|id| *id != exclude_node && Some(*id) != exclude_src)
            .map(|id| CapsuleSuggestionItem::Page { id, title: s.node_label(id) })
            .collect()
    }

    fn mention_suggestions(&self, query: &str, cx: &App) -> Vec<CapsuleSuggestionItem> {
        let q = query.trim().trim_start_matches(['@', '#']);
        let hits = if self.reference_session.is_some() {
            let mut merged = self.lookup_session().read(cx).ws.complete_tags('@', q, usize::MAX);
            for (tag, n) in self.session.read(cx).ws.complete_tags('@', q, usize::MAX) {
                if let Some((_, existing)) = merged.iter_mut().find(|(t, _)| *t == tag) {
                    *existing += n;
                } else {
                    merged.push((tag, n));
                }
            }
            merged.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            merged.truncate(6);
            merged
        } else {
            self.session.read(cx).ws.complete_tags('@', q, 6)
        };
        hits.into_iter().map(|(name, count)| CapsuleSuggestionItem::Mention { name, count }).collect()
    }

    pub(super) fn edit_capsule_with_f2(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(cap) = self.touched_capsule(cx, |c| !c.kind.is_styled_text()) else { return false };
        let Some(edit) = self.edit.as_ref() else { return false };
        let fallback = edit.bounds.map(|b| b.origin).unwrap_or_default();
        let reversed = !edit.sel.is_empty() && edit.reversed;
        self.open_capsule_panel(cap, fallback, window, cx);
        if let Some(panel) = self.capsule_panel.as_mut().filter(|p| p.capsule.is_link()) {
            panel.keep_selection_on_cancel = true;
            // begin_edit resets the active end. Keep it on the live range
            // rather than replaying stale byte offsets when focus returns.
            if let Some(edit) = self.edit.as_mut() {
                edit.reversed = reversed;
            }
        }
        true
    }

    /// Open the capsule panel for `cap`, directly below it when it is in the edited line,
    /// else at `fallback_at`. Math formulas open in the dedicated compact bottom bar instead.
    pub fn open_capsule_panel(&mut self, cap: CapsuleSpan, fallback_at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(cap.kind, CapsuleKind::Math { .. }) {
            self.open_math_bar(cap, window, cx);
            return;
        }
        let read_only = self.reading_mode;
        let is_image = matches!(cap.kind, CapsuleKind::Image { .. });
        let tree = &self.session.read(cx).ws.tree;
        let original_source = tree.source(cap.target.node());
        let Some(node) = tree.get(original_source) else { return };
        let original = match cap.target {
            _ if is_image => CapsuleAnchor::Image { tree_id: tree.instance_id(), key: node.image.clone() },
            Target::Text(_) => CapsuleAnchor::Inline(node.text.clone()),
            Target::Note(_) => CapsuleAnchor::Inline(node.note.clone()),
        };
        self.math_bar = None;
        self.math_menu = None;
        self.popover.close();
        self.close_inline();
        if !read_only && !is_image {
            self.begin_edit(cap.target, cap.raw_range.start, false, cx);
            if let Some(e) = self.edit.as_mut() {
                e.sel = cap.raw_range.clone();
                e.reversed = false;
            }
        }
        let (anchor, above_y) = (!is_image)
            .then(|| {
                let e = self.edit.as_ref().filter(|e| e.target == cap.target)?;
                let layout = e.layout.as_ref()?;
                let map = self.edit_map(cx);
                let (pos, lh) = layout.position_for_raw(cap.raw_range.start, &map)?;
                Some((point(pos.x - px(6.), pos.y + lh + px(3.)), pos.y - px(3.)))
            })
            .flatten()
            .unwrap_or((fallback_at, fallback_at.y - px(3.)));

        let (selected_target, target_title, tag_usage) = {
            let s = self.lookup_session().read(cx);
            let (sel_target, title) = match &cap.kind {
                CapsuleKind::InternalLink { target, .. } => (Some(*target), s.ws.tree.contains(*target).then(|| s.node_label(*target))),
                _ => (None, None),
            };
            let usage = match &cap.kind {
                CapsuleKind::Tag(tag) => Some(s.ws.tree.tag_usage(tag)),
                _ => None,
            };
            (sel_target, title, usage)
        };

        let suggestions = match &cap.kind {
            CapsuleKind::InternalLink { .. } => self.page_suggestions("", cap.target.node(), cx),
            CapsuleKind::Mention(_) => self.mention_suggestions("", cx),
            _ => Vec::new(),
        };

        let entity = cx.weak_entity();
        let specs = cap.kind.fields();
        let count = specs.len();
        let mut fields = Vec::with_capacity(count);
        let mut subs = Vec::with_capacity(count + 1);
        for (i, (field, mut value)) in specs.into_iter().enumerate() {
            if field == CapsuleField::Target {
                value = target_title.clone().unwrap_or_default();
            }
            let (submit, escape, keys, tab) = (entity.clone(), entity.clone(), entity.clone(), entity.clone());
            let placeholder: SharedString = match field {
                CapsuleField::Target => t!("capsule.search_page").into(),
                _ => field_label(field),
            };
            let input = cx.new(|cx| {
                TextField::new(cx)
                    .with_id(format!("capsule-field-{i}"))
                    .with_text(value)
                    .with_embedded(true)
                    .with_placeholder(placeholder)
                    .with_single_line_viewport(true)
                    .on_submit(move |_, window, cx| {
                        // Deferred: committing reads every field, this one included.
                        let weak = submit.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.submit_capsule_field(field, window, cx));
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
                        if !k.modifiers.modified() && (k.key == "up" || k.key == "down") {
                            let step: isize = if k.key == "up" { -1 } else { 1 };
                            if matches!(field, CapsuleField::Target | CapsuleField::Mention) {
                                let weak = keys.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = weak.update(cx, |this, cx| this.move_capsule_suggestion(i, step, window, cx));
                                });
                                return true;
                            }
                            if count > 1 {
                                let weak = keys.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = weak.update(cx, |this, cx| this.focus_capsule_field(i, step, window, cx));
                                });
                                return true;
                            }
                        }
                        false
                    })
            });
            subs.push(cx.subscribe(&input, move |this, _, ev: &TextFieldEvent, cx| match ev {
                TextFieldEvent::Changed(text) => this.capsule_field_changed(i, text, cx),
                TextFieldEvent::Escape => {}
                _ => {}
            }));
            fields.push((field, input));
        }
        if !read_only {
            if let Some((_, first)) = fields.first() {
                // GPUI resolves Outline actions before TextField's raw on_tab.
                // Intercept only the two stock Tab bindings while a field of this
                // panel owns focus. Keep remaps, pending chords and IME intact.
                subs.push(cx.intercept_keystrokes(move |event, window, cx| {
                    let key = &event.keystroke;
                    let mods = key.modifiers;
                    if key.key != "tab" || mods.platform || mods.control || mods.alt || mods.function || window.has_pending_keystrokes() {
                        return;
                    }
                    let Some(page) = entity.upgrade() else { return };
                    let Some(panel) = page.read(cx).capsule_panel.as_ref() else { return };
                    let Some(i) = panel.fields.iter().position(|(_, field)| field.read(cx).is_focused(window)) else { return };
                    if panel.fields[i].1.read(cx).is_composing() {
                        return;
                    }
                    let (bindings, pending) =
                        cx.key_bindings().borrow().bindings_for_input(std::slice::from_ref(key), &event.context_stack);
                    let action = bindings.first().and_then(|binding| binding.action().as_any().downcast_ref::<DispatchTarget>());
                    let expected = if mods.shift { "edit.outdent" } else { "edit.indent" };
                    if pending || action.and_then(|a| a.target.simple_command_id()) != Some(expected) {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    page.update(cx, |this, cx| this.focus_capsule_field(i, if mods.shift { -1 } else { 1 }, window, cx));
                }));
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
        self.capsule_panel = Some(CapsulePanel {
            capsule: cap,
            original_source,
            original,
            stale_field: None,
            keep_selection_on_cancel: false,
            at: anchor,
            above_y,
            scroll: ScrollHandle::new(),
            revealed_error: Cell::new(None),
            fields,
            error: None,
            selected_target,
            target_edited: false,
            target_title,
            tag_usage,
            suggestions,
            suggestion_ix: 0,
            suggestion_navigated: false,
            read_only,
            month,
            entrance: EnterAnim::start(cx),
            _subs: subs,
        });
        cx.notify();
    }

    /// What typing in the panel's field `index` updates besides the field itself.
    fn capsule_field_changed(&mut self, index: usize, text: &str, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_mut() else { return };
        let Some((field, _)) = panel.fields.get(index) else { return };
        let field = *field;
        panel.error = None;
        panel.scroll.scroll_to_item(index);
        match field {
            CapsuleField::Date => {
                if let Some(month) = parse_month(text) {
                    panel.month = Some(month);
                }
            }
            CapsuleField::Target | CapsuleField::Mention => {
                panel.target_edited |= field == CapsuleField::Target;
                panel.suggestion_navigated = false;
                panel.suggestion_ix = 0;
                let exclude = panel.capsule.target.node();
                let next = if field == CapsuleField::Target {
                    self.page_suggestions(text, exclude, cx)
                } else {
                    self.mention_suggestions(text, cx)
                };
                if let Some(panel) = self.capsule_panel.as_mut() {
                    panel.suggestions = next;
                }
            }
            _ => {}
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
        self.capsule_field_changed(index, text, cx);
        Ok(())
    }

    /// Report why the panel kept its values to callers that need a result.
    pub fn try_commit_capsule_panel(&mut self, open_after: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        self.editable_capsule_panel()?;
        // A page typed into the link's target field names the first match, as Enter there does.
        if self.pick_submitted_suggestion(CapsuleField::Target, window, cx) {
            self.commit_capsule_panel(open_after, window, cx);
        }
        let Some(panel) = self.capsule_panel.as_ref() else { return Ok(()) };
        if let Some((field, error)) = panel.error {
            return Err(format!("invalid capsule field {field:?}: {error:?}"));
        }
        if let Some(field) = panel.stale_field {
            return Err(format!("the text changed under capsule field {field:?}"));
        }
        Ok(())
    }

    fn move_capsule_suggestion(&mut self, field_ix: usize, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_mut() else { return };
        if panel.suggestions.is_empty() {
            if panel.fields.len() > 1 {
                self.focus_capsule_field(field_ix, step, window, cx);
            }
            return;
        }
        let n = panel.suggestions.len() as isize;
        panel.suggestion_ix = (panel.suggestion_ix as isize + step).rem_euclid(n) as usize;
        panel.suggestion_navigated = true;
        cx.notify();
    }

    fn submit_capsule_field(&mut self, field: CapsuleField, window: &mut Window, cx: &mut Context<Self>) {
        if self.pick_submitted_suggestion(field, window, cx) {
            self.commit_capsule_panel(false, window, cx);
        }
    }

    /// Take the suggestion that submitting `field` stands for, if any; false when the panel
    /// can't be committed.
    fn pick_submitted_suggestion(&mut self, field: CapsuleField, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let should_pick = self.capsule_panel.as_ref().is_some_and(|panel| match field {
            CapsuleField::Target => panel.target_edited,
            CapsuleField::Mention => panel.suggestion_navigated && !panel.suggestions.is_empty(),
            _ => false,
        });
        if should_pick {
            if !self.check_capsule_anchor(window, cx) {
                return false;
            }
            let Some(panel) = self.capsule_panel.as_mut() else { return false };
            if panel.suggestions.is_empty() {
                if field == CapsuleField::Target {
                    panel.error = Some((CapsuleField::Target, CapsuleError::TargetNotFound));
                    cx.notify();
                    return false;
                }
            } else {
                let ix = panel.suggestion_ix.min(panel.suggestions.len() - 1);
                self.apply_capsule_suggestion(ix, false, window, cx);
            }
        }
        true
    }

    pub(super) fn apply_capsule_suggestion(&mut self, ix: usize, keep_open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_mut() else { return };
        let Some(item) = panel.suggestions.get(ix).cloned() else { return };
        match item {
            CapsuleSuggestionItem::Page { id, title } => {
                let old_title = panel.target_title.clone();
                let new_default = markup::default_link_label(&title.replace(['[', ']'], ""));
                panel.selected_target = Some(id);
                panel.target_title = Some(title.clone());
                panel.target_edited = false;
                panel.suggestion_navigated = false;
                panel.error = None;
                let label_field = panel.fields.iter().find(|(f, _)| *f == CapsuleField::Label).map(|(_, e)| e.clone());
                let target_field = panel.fields.iter().find(|(f, _)| *f == CapsuleField::Target).map(|(_, e)| e.clone());
                if let Some(tf) = target_field {
                    tf.update(cx, |f, cx| f.set_text(title.clone(), false, cx));
                }
                if let Some(lf) = label_field {
                    let cur = lf.read(cx).text().trim().to_string();
                    let matches_old_default = cur.is_empty()
                        || old_title.as_deref().is_some_and(|ot| {
                            let full = ot.replace(['[', ']'], "");
                            cur == full || cur == markup::default_link_label(&full)
                        });
                    if matches_old_default {
                        let next = if new_default.is_empty() { title } else { new_default };
                        lf.update(cx, |f, cx| {
                            f.set_text(next, true, cx);
                            if keep_open {
                                f.focus(window, cx);
                            }
                        });
                    } else if keep_open {
                        lf.update(cx, |f, cx| f.focus(window, cx));
                    }
                }
                cx.notify();
            }
            CapsuleSuggestionItem::Mention { name, .. } => {
                panel.suggestion_navigated = false;
                panel.error = None;
                if let Some(mf) = panel.fields.iter().find(|(f, _)| *f == CapsuleField::Mention).map(|(_, e)| e.clone()) {
                    mf.update(cx, |f, cx| f.set_text(name, false, cx));
                }
                if keep_open {
                    self.commit_capsule_panel(false, window, cx);
                }
            }
        }
    }

    fn focus_capsule_field(&mut self, from: usize, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_ref() else { return };
        let n = panel.fields.len() as isize;
        // An unbound Tab reaches on_tab inside the current TextField update.
        // Never re-enter that same entity when there is no other field.
        if n <= 1 {
            return;
        }
        let next = (from as isize + step).rem_euclid(n) as usize;
        panel.scroll.scroll_to_item(next);
        let field = panel.fields[next].1.clone();
        field.update(cx, |f, cx| {
            f.select_all_text(cx);
            f.focus(window, cx);
        });
        cx.notify();
    }

    fn panel_field(&self, field: CapsuleField) -> Option<Entity<TextField>> {
        self.capsule_panel.as_ref()?.fields.iter().find(|(f, _)| *f == field).map(|(_, e)| e.clone())
    }

    /// Commit or retain the capsule panel on scroll without letting caret-reveal
    /// scroll the viewport back to the capsule row.
    pub(super) fn commit_capsule_panel_on_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved_top = self.list.logical_scroll_top();
        self.commit_capsule_panel(false, window, cx);
        if self.capsule_panel.is_none() {
            self.list.scroll_to(saved_top);
            self.on_user_scroll();
        }
    }

    /// Write the panel's values (one undo step) and close it; with `open_after`, then open or
    /// search the capsule. A value that cannot be written keeps the panel open on that field.
    pub fn commit_capsule_panel(&mut self, open_after: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.check_capsule_anchor(window, cx) {
            return;
        }
        let Some(mut panel) = self.capsule_panel.take() else { return };
        if panel.read_only {
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        if let Some((_, composing)) = panel.fields.iter().find(|(_, e)| e.read(cx).is_composing()) {
            composing.update(cx, |f, cx| {
                if !f.is_focused(window) {
                    f.focus(window, cx);
                }
            });
            self.capsule_panel = Some(panel);
            cx.notify();
            return;
        }
        let values: Vec<(CapsuleField, String)> = panel.fields.iter().map(|(f, e)| (*f, e.read(cx).text().to_string())).collect();
        let cap = panel.capsule.clone();
        let result = if matches!(cap.kind, CapsuleKind::InternalLink { .. }) && panel.target_edited && panel.suggestions.is_empty() {
            Err(CapsuleError::TargetNotFound)
        } else {
            cap.kind.apply_with_target(&values, panel.selected_target, panel.target_title.as_deref())
        };
        match result {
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
                } else {
                    self.place_caret_after_capsule(&cap, cap.raw_range.end, cx);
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
                } else {
                    self.place_caret_after_capsule(&cap, cap.raw_range.end, cx);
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
        let shift_before: isize = {
            let s = self.session.read(cx);
            let raw = target_raw_state(s, self.model.zoom, cap.target).map(|(_, raw, _, _)| raw).unwrap_or_default();
            markup::tag_hierarchy_prefix_ranges(&raw, old)
                .into_iter()
                .filter(|r| r.end <= cap.raw_range.start)
                .map(|r| new.len() as isize - (r.end - r.start) as isize)
                .sum()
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
        self.seal_history(cx);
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
        if !self.check_capsule_anchor(window, cx) {
            return;
        }
        let Some(panel) = self.capsule_panel.as_ref() else { return };
        let cap = panel.capsule.clone();
        let at = panel.at;
        let selected_target = panel.selected_target;
        match action {
            CapsuleAction::Open => {
                self.capsule_panel = None;
                self.popover.close();
                window.focus(&self.focus, cx);
                match &cap.kind {
                    CapsuleKind::InternalLink { target, .. } if !self.compact_capture => {
                        self.open_internal_link(selected_target.unwrap_or(*target), window, cx);
                    }
                    CapsuleKind::ExternalLink { url, .. } => {
                        platform::host(cx).open_url(url, cx);
                    }
                    CapsuleKind::Date(date) if !self.compact_capture => {
                        let id = self.session.update(cx, |s, cx| s.open_day(date, cx));
                        self.zoom_to(id, window, cx);
                    }
                    _ => {}
                }
                cx.notify();
                return;
            }
            CapsuleAction::FindRelated => {
                self.capsule_panel = None;
                self.popover.close();
                window.focus(&self.focus, cx);
                if !self.compact_capture {
                    match &cap.kind {
                        CapsuleKind::Tag(t) | CapsuleKind::Mention(t) => self.search_for(t, window, cx),
                        CapsuleKind::Date(d) => self.search_for(&format!("date:{d}"), window, cx),
                        CapsuleKind::Highlight(h) | CapsuleKind::Code(h) => {
                            let q = h.trim();
                            if !q.is_empty() {
                                self.search_for(q, window, cx);
                            }
                        }
                        _ => {}
                    }
                }
                cx.notify();
                return;
            }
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
            CapsuleAction::Unlink | CapsuleAction::RemoveHighlight | CapsuleAction::Unwrap => {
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
        self.close_capsule_panel(false, window, cx);
    }

    // A replacement belongs to a specific picture, not its editable caption.
    fn replacement_image<'a>(&self, id: NodeId, cx: &'a App) -> Option<(u64, NodeId, &'a str)> {
        let tree = &self.session.read(cx).ws.tree;
        if self.reading_mode {
            return None;
        }
        let node = tree.get(self.live_row_source(id, tree)?)?;
        (node.kind == BlockKind::Image && !node.image.is_empty()).then_some((tree.instance_id(), node.id, node.image.as_str()))
    }

    fn pick_replacement_image(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some((tree_id, source, original)) = self.replacement_image(id, cx) else { return };
        let original = original.to_owned();
        let task = super::images::pick_image_files(false, cx);
        cx.spawn(async move |page, cx| match task.await {
            Ok(Some(files)) => {
                let Some(file) = files.into_iter().next() else { return };
                let _ = page.update(cx, |this, cx| {
                    if this.replacement_image(id, cx) != Some((tree_id, source, original.as_str())) {
                        return;
                    }
                    let bytes = match file {
                        PickedFile::Path(p) => match std::fs::read(&p) {
                            Ok(b) => b,
                            Err(e) => {
                                cx.emit(PageEvent::Toast(t!("package.import.unreadable", path = p.display(), error = e)));
                                return;
                            }
                        },
                        PickedFile::Bytes { bytes, .. } => bytes,
                    };
                    this.replace_image(id, &bytes, cx);
                });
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
        let tree = &self.session.read(cx).ws.tree;
        let Some(mut node) = tree.get(tree.source(id)).filter(|n| n.kind == BlockKind::Image).cloned() else { return };
        let name = match self.store_bullet_image(bytes, cx) {
            Ok(name) => name,
            Err(e) => {
                cx.emit(PageEvent::Toast(e));
                return;
            }
        };
        let before = self.caret();
        node.image = name;
        self.session.update(cx, |s, _| s.ws.tree.put(node));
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
        let Some(ym) = panel.month else { return };
        panel.month = Some(shift_month(ym, delta));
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

    fn reset_panel_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_ref() else { return };
        let Some(title) = panel.target_title.as_ref().filter(|_| !panel.read_only) else { return };
        let full = title.replace(['[', ']'], "");
        let stem = markup::default_link_label(&full);
        let next = if stem.is_empty() { full } else { stem };
        if let Some((_, field)) = panel.fields.first() {
            field.update(cx, |f, cx| {
                f.set_text(next, true, cx);
                f.focus(window, cx);
            });
        }
    }

    pub fn render_capsule_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let motion = self.capsule_panel.as_mut()?.entrance.sample(window, cx);
        let panel = self.capsule_panel.as_ref()?;
        let theme = cx.theme();
        let cap = panel.capsule.clone();
        // Follow the actual outline inset (including the host toolbar), without
        // requiring a platform host in detached or compact pages.
        let viewport = window.viewport_size();
        let chrome = self.list.viewport_bounds().top().min(viewport.height * 0.3).max(px(0.));
        let (at, above_y) = if !matches!(cap.kind, CapsuleKind::Image { .. }) {
            self.edit
                .as_ref()
                .filter(|e| e.target == cap.target)
                .and_then(|e| {
                    let layout = e.layout.as_ref()?;
                    let map = self.edit_map(cx);
                    let (pos, lh) = layout.position_for_raw(cap.raw_range.start, &map)?;
                    Some((point(pos.x - px(6.), pos.y + lh + px(3.)), pos.y - px(3.)))
                })
                .unwrap_or((panel.at, panel.above_y))
        } else {
            (panel.at, panel.above_y)
        };

        let show_suggestions = !panel.read_only
            && !panel.suggestions.is_empty()
            && match &cap.kind {
                CapsuleKind::InternalLink { .. } => {
                    panel.target_edited || panel.fields.iter().any(|(f, e)| *f == CapsuleField::Target && e.read(cx).is_focused(window))
                }
                CapsuleKind::Mention(_) => true,
                _ => false,
            };

        let (pref_w, desired_h) = match &cap.kind {
            CapsuleKind::Date(_) => (304., 320.),
            CapsuleKind::InternalLink { .. } => (272., if show_suggestions { 312. } else { 188. }),
            CapsuleKind::ExternalLink { .. } => (272., 196.),
            CapsuleKind::Mention(_) => (248., if show_suggestions { 235. } else { 125. }),
            CapsuleKind::Math { display: true, .. } => (340., 240.),
            CapsuleKind::Math { display: false, .. } => (304., 210.),
            CapsuleKind::Tag(_) | CapsuleKind::Highlight(_) | CapsuleKind::Code(_) | CapsuleKind::Image { .. } => (244., 125.),
        };
        let fit = PanelFit::for_popover(viewport, chrome, at, above_y, theme.ui_scale, pref_w, desired_h);

        // Each group is a direct child. Reveal a rejected field once, not on
        // every frame (which would trap the user above the other actions).
        let failed = panel.stale_field.or_else(|| panel.error.map(|(field, _)| field));
        if panel.revealed_error.replace(failed) != failed {
            if let Some(i) = panel.fields.iter().position(|(field, _)| Some(*field) == failed) {
                panel.scroll.scroll_to_item(i);
            }
        }

        let mut date_value = String::new();
        let mut fields = Vec::with_capacity(panel.fields.len());
        for (field, input) in &panel.fields {
            let value = input.read(cx).text().to_string();
            if *field == CapsuleField::Date {
                date_value = value.clone();
            }
            let reset_label = if matches!((field, &cap.kind), (CapsuleField::Label, CapsuleKind::InternalLink { .. })) {
                self.title_reset_label(panel, &value)
            } else {
                None
            };
            let hint = if panel.stale_field == Some(*field) {
                CapsuleFieldHint::Error(t!("capsule.error.stale").into())
            } else if let Some((_, error)) = panel.error.filter(|(f, _)| f == field) {
                CapsuleFieldHint::Error(error_text(error))
            } else if *field == CapsuleField::Label && matches!(cap.kind, CapsuleKind::InternalLink { .. }) {
                match &panel.target_title {
                    Some(title) => CapsuleFieldHint::TargetTitle(title.replace(['[', ']'], "").into()),
                    None => CapsuleFieldHint::TargetDeleted(t!("capsule.target_deleted").into()),
                }
            } else if let (CapsuleField::Tag, Some((uses, _))) = (field, panel.tag_usage) {
                CapsuleFieldHint::Info(t!("capsule.tag_uses", count = uses).into())
            } else if *field == CapsuleField::Code && !panel.read_only && value.is_empty() {
                CapsuleFieldHint::Info(t!("capsule.code_empty").into())
            } else {
                CapsuleFieldHint::None
            };
            fields.push(CapsuleFieldRow {
                label: field_label(*field),
                read_only_value: value.into(),
                input: Some(input.clone()),
                has_error: failed == Some(*field),
                mono: false,
                multiline: false,
                reset_label,
                hint,
            });
        }

        let suggestions: Vec<CapsuleSuggestion> = if show_suggestions {
            panel
                .suggestions
                .iter()
                .enumerate()
                .map(|(ix, item)| {
                    let selected = ix == panel.suggestion_ix;
                    match item {
                        CapsuleSuggestionItem::Page { title, .. } => {
                            CapsuleSuggestion { icon: "file-text", label: title.clone().into(), detail: SharedString::default(), selected }
                        }
                        CapsuleSuggestionItem::Mention { name, count } => {
                            CapsuleSuggestion { icon: "at-sign", label: name.clone().into(), detail: format!("{count}").into(), selected }
                        }
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        let date_grid = panel.month.filter(|_| !panel.read_only).map(|(year, month)| CapsuleDateGridProps {
            year,
            month,
            selected_date: date_value.into(),
            today: today().into(),
        });

        let mut action_ids = Vec::new();
        let mut actions = Vec::new();
        for action in cap.kind.actions() {
            if (panel.read_only && !reads_only(action)) || action == CapsuleAction::Today {
                continue;
            }
            if self.compact_capture && matches!(action, CapsuleAction::FindRelated | CapsuleAction::Open) {
                continue;
            }
            let (icon, label) = action_label(&cap.kind, action);
            action_ids.push(action);
            actions.push(CapsuleActionButton { icon, label });
        }

        let page = cx.entity();
        let guard = Rc::new(|focus: &gpui::FocusHandle, action: &DispatchTarget, window: &mut Window, cx: &mut App| {
            super::guard_outline_field_action(focus.clone())(action, window, cx);
        });
        Some(capsule_panel_with_motion(
            CapsulePanelProps { fit, read_only: panel.read_only, fields, suggestions, date_grid, actions, on_field_action: Some(guard) },
            &panel.scroll,
            motion,
            window,
            cx,
            move |intent, window, app| {
                page.update(app, |this, cx| match intent {
                    CapsulePanelIntent::Commit => this.commit_capsule_panel(false, window, cx),
                    CapsulePanelIntent::ResetField(_) => this.reset_panel_title(window, cx),
                    CapsulePanelIntent::PickSuggestion(ix) => this.apply_capsule_suggestion(ix, true, window, cx),
                    CapsulePanelIntent::PickDate(date) => this.pick_panel_date(date.to_string(), window, cx),
                    CapsulePanelIntent::PickToday => this.run_capsule_action(CapsuleAction::Today, window, cx),
                    CapsulePanelIntent::ShiftMonth(delta) => this.shift_panel_month(delta, cx),
                    CapsulePanelIntent::Action(ix) => {
                        if let Some(&action) = action_ids.get(ix) {
                            this.run_capsule_action(action, window, cx);
                        }
                    }
                    CapsulePanelIntent::DismissOutside => {
                        this.commit_capsule_panel(false, window, cx);
                    }
                });
            },
        ))
    }

    /// "Use page title" beside an internal link's text, while the text differs from the title.
    fn title_reset_label(&self, panel: &CapsulePanel, label: &str) -> Option<SharedString> {
        let title = panel.target_title.as_ref().filter(|_| !panel.read_only)?;
        let full = title.replace(['[', ']'], "");
        let stem = markup::default_link_label(&full);
        let cur = label.trim();
        if cur == full || cur == stem {
            return None;
        }
        Some(t!("capsule.reset_title").into())
    }
}

#[cfg(test)]
mod replacement_tests {
    use super::super::images::MemoryImages;
    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use flowie_editor::BlockSel;
    use gpui::TestAppContext;

    // Run the real context-menu action. Only the chooser and blob store are in memory.
    // Change the document before the picker task can deliver its result.
    fn replace_while(cx: &mut TestAppContext, action: &str) -> (Entity<DocumentSession>, NodeId, NodeId, NodeId) {
        cx.update(|cx| cx.set_global(MemoryImages));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (a, b, row) = session.update(cx, |s, cx| {
            let tree = &mut s.ws.tree;
            let a = tree.create_at(ROOT, 0, "图");
            let b = tree.create_at(ROOT, 1, "图");
            for id in [a, b] {
                let mut image = tree.node(id).clone();
                image.kind = BlockKind::Image;
                image.image = "old.svg".into();
                tree.put(image);
            }
            let row = if matches!(action, "mirror" | "caption") { tree.create_mirror(a, ROOT, 2).unwrap() } else { a };
            s.commit_structure(None, None, None, false, false, cx);
            (a, b, row)
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        page.update_in(cx, |p, window, cx| {
            let cap = p.image_capsule(row, cx).expect("image bullet");
            p.set_block_only(Some(BlockSel { anchor: row, head: row }), cx);
            p.open_capsule_panel(cap, point(px(10.), px(10.)), window, cx);
            assert!(p.capsule_panel.is_some());
            p.run_capsule_action(CapsuleAction::ReplaceImage, window, cx);
            assert!(p.capsule_panel.is_none());
            session.update(cx, |s, cx| {
                let tree = &mut s.ws.tree;
                match action {
                    "delete" => tree.delete(row),
                    "trash" => tree.trash(row),
                    "mirror" => {
                        let mut mirror = tree.node(row).clone();
                        mirror.mirror = b;
                        tree.put(mirror);
                        assert_eq!(tree.source(row), b);
                    }
                    "workspace" => {
                        let replacement = Tree::from_nodes(tree.nodes().cloned());
                        assert_ne!(replacement.instance_id(), tree.instance_id());
                        s.ws = Workspace::new(replacement);
                    }
                    "kind" => tree.set_kind(a, BlockKind::Bullet),
                    "newer" => {
                        let mut image = tree.node(a).clone();
                        image.image = "newer.svg".into();
                        tree.put(image);
                    }
                    "caption" => tree.set_text(a, "新标题"),
                    _ => unreachable!(),
                }
                s.commit_structure(None, None, None, false, false, cx);
            });
        });
        cx.run_until_parked();
        (session, a, b, row)
    }

    #[gpui::test]
    fn image_replacement_click_checks_the_picture_that_opened_the_menu(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(MemoryImages));
        for replaced in [false, true] {
            let mut tree = Tree::new();
            let row = tree.create_at(ROOT, 0, "同名图片");
            let mut image = tree.node(row).clone();
            image.kind = BlockKind::Image;
            image.image = "old.svg".into();
            image.note = "说明".into();
            tree.put(image);
            let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
            cx.simulate_resize(gpui::size(px(960.), px(720.)));
            page.update_in(cx, |p, window, cx| {
                let cap = p.image_capsule(row, cx).unwrap();
                p.set_block_only(Some(BlockSel { anchor: row, head: row }), cx);
                p.open_capsule_panel(cap, point(px(120.), px(120.)), window, cx);
                p.settle_motion(cx);
            });
            cx.run_until_parked();

            // Let the normal session event reach the mounted page before clicking Replace.
            session.update(cx, |s, cx| {
                let mut next = s.ws.tree.node(row).clone();
                if replaced {
                    next.image = "newer.svg".into();
                } else {
                    next.note = "新说明".into();
                }
                s.ws.tree.put(next);
                s.commit_structure(None, None, None, false, false, cx);
            });
            cx.run_until_parked();
            let actions = page.read_with(cx, |p, _| {
                let panel = p.capsule_panel.as_ref().expect("image menu after refresh");
                assert_eq!(panel.capsule.kind.actions().first(), Some(&CapsuleAction::ReplaceImage));
                panel.scroll.bounds_for_item(1).expect("painted actions below the caption")
            });
            cx.simulate_click(point(actions.left() + px(20.), actions.top() + px(16.)), gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(page.read_with(cx, |p, _| p.capsule_panel.is_none()));
            session.read_with(cx, |s, _| {
                let node = s.ws.tree.node(row);
                assert_eq!(node.text, "同名图片");
                if replaced {
                    assert_eq!((node.image.as_str(), node.note.as_str(), s.ws.blobs.len()), ("newer.svg", "说明", 0));
                } else {
                    assert_eq!(node.note, "新说明");
                    assert_eq!(s.ws.blobs.len(), 1);
                    assert!(s.ws.blobs.contains_key(&node.image));
                }
            });
        }
    }

    #[gpui::test]
    fn image_replacement_skips_a_deleted_row(cx: &mut TestAppContext) {
        let (session, _, _, row) = replace_while(cx, "delete");
        session.read_with(cx, |s, _| {
            assert!(s.ws.tree.record(row).is_none());
            assert!(s.ws.blobs.is_empty());
        });
    }

    #[gpui::test]
    fn image_replacement_rejects_a_changed_target_before_storage(cx: &mut TestAppContext) {
        let mut unexpected = Vec::new();
        for action in ["trash", "mirror", "workspace", "kind", "newer"] {
            let (session, a, b, _) = replace_while(cx, action);
            session.read_with(cx, |s, _| {
                let tree = &s.ws.tree;
                let first = &tree.node(a).image;
                let second = &tree.node(b).image;
                let expected = if action == "newer" { "newer.svg" } else { "old.svg" };
                if first != expected || second != "old.svg" || !s.ws.blobs.is_empty() {
                    unexpected.push((action, first.clone(), second.clone(), s.ws.blobs.len()));
                }
            });
        }
        assert!(unexpected.is_empty(), "{unexpected:?}");
    }

    #[gpui::test]
    fn image_replacement_preserves_a_new_caption_through_one_undo(cx: &mut TestAppContext) {
        let (session, a, b, row) = replace_while(cx, "caption");
        session.update(cx, |s, cx| {
            let tree = &s.ws.tree;
            assert_eq!(tree.source(row), a);
            assert_eq!(tree.node(a).text, "新标题");
            assert_eq!(s.ws.blobs.len(), 1);
            assert!(s.ws.blobs.contains_key(&tree.node(a).image));
            assert_eq!(tree.node(b).image, "old.svg");
            assert!(s.undo(cx).is_some());
            assert_eq!(s.ws.tree.content(row).image, "old.svg");
            assert_eq!(s.ws.tree.content(row).text, "新标题");
        });
    }

    #[gpui::test]
    fn image_replacement_checks_the_exact_projection_before_refresh(cx: &mut TestAppContext) {
        use flowie_core::tree::virtual_id;

        cx.update(|cx| cx.set_global(MemoryImages));
        for keep in [true, false] {
            let mut tree = Tree::new();
            let folder = tree.create_at(ROOT, 0, "文件夹");
            let child = tree.create_at(folder, 0, "图");
            let mut image = tree.node(child).clone();
            image.kind = BlockKind::Image;
            image.image = "old.svg".into();
            tree.put(image);
            let first = tree.create_mirror(folder, ROOT, 1).unwrap();
            let second = tree.create_mirror(folder, ROOT, 2).unwrap();
            let row = virtual_id(first, child);
            let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
            page.update_in(cx, |p, window, cx| {
                let cap = p.image_capsule(row, cx).unwrap();
                p.set_block_only(Some(BlockSel { anchor: row, head: row }), cx);
                p.open_capsule_panel(cap, point(px(10.), px(10.)), window, cx);
                p.run_capsule_action(CapsuleAction::ReplaceImage, window, cx);
                session.update(cx, |s, _| {
                    // The page has not received the change yet. Even a stale projection
                    // still resolves to a real, reachable image in the source folder.
                    s.ws.tree.trash(if keep { second } else { first });
                    assert!(s.ws.tree.contains(row));
                    assert_eq!(s.ws.tree.source(row), child);
                });
                assert!(p.model.row_index(row).is_some());
            });
            cx.run_until_parked();
            session.read_with(cx, |s, _| {
                assert_eq!(s.ws.blobs.len(), usize::from(keep));
                assert_eq!(s.ws.tree.node(child).image != "old.svg", keep);
            });
        }
    }
}
