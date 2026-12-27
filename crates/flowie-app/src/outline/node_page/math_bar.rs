//! Compact bottom-docked LaTeX editor bar and right-click context menu for Paper math capsules.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use flowie_core::markup;
use flowie_editor::capsule::{normalize_math_formula, CapsuleAction, CapsuleError, CapsuleKind, CapsuleSpan};
use gpui::{
    prelude::*, px, AnyElement, App, Context, Entity, EntityInputHandler, Pixels, Point, ScrollHandle, SharedString, Subscription, Window,
};
use mathglyph::MathLayout;

use crate::actions::icons;
use crate::page::PageEvent;
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::components::menu::reading::{MenuCursor, ReadingItem, ReadingMenu, ReadingMenuDock, ReadingMenuIntent};
use flowie_ui::components::outline::math_bar::{math_bar, MathBarAnchor, MathBarMetrics, MathBarProps};
use flowie_ui::components::outline::popover::recovery_code_label;
use flowie_ui::components::{TextField, TextFieldEvent, VisualIcon};
use flowie_ui::i18n::t;
use flowie_ui::text::rich::{self, LiveMathPreview};
use flowie_ui::ui::anim::EnterAnim;
use flowie_ui::ui::theme::ActiveTheme;

use super::capsule::error_text;
use super::{NodePage, Target};

/// Active compact LaTeX editor state for an existing or brand-new math capsule.
pub struct MathBar {
    pub capsule: CapsuleSpan,
    // Undo, sync or a mirror retarget can invalidate byte offsets without changing the row id.
    original_source: flowie_core::NodeId,
    original_text: String,
    pub field: Entity<TextField>,
    pub scroll: ScrollHandle,
    pub display: bool,
    pub is_new: bool,
    pub opened_by_dollar: bool,
    pub last_valid: Option<Arc<MathLayout>>,
    pub live_source: SharedString,
    pub live_layout: Option<Arc<MathLayout>>,
    pub live_warning: Option<SharedString>,
    pub commit_error: Option<(CapsuleError, SharedString)>,
    pub(crate) entrance: EnterAnim,
    _subs: [Subscription; 2],
}

/// Right-click context menu action for a rendered math capsule or active math bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MathMenuAction {
    CopyLatex,
    CopyRaw,
    Unwrap,
    KeepLiteralDollar,
}

/// Contextual right-click menu state for math formula copy / unwrap actions.
pub struct MathContextMenu {
    pub at: Point<Pixels>,
    pub capsule: CapsuleSpan,
    // A mirror can display the very same formula at the same offset after a retarget.
    original_source: flowie_core::NodeId,
    pub from_bar: bool,
    pub cursor: MenuCursor,
    pub scroll: ScrollHandle,
    pub(crate) entrance: EnterAnim,
}

fn short_math_diagnostic(diag: &mathglyph::RepairDiagnostic) -> SharedString {
    let label = recovery_code_label(diag.code);
    let msg = if diag.message.trim().is_empty() { label.to_string() } else { format!("{label} · {}", diag.message) };
    SharedString::from(msg)
}

fn format_math_source(raw: &str, display: bool) -> String {
    if display {
        format!("$${raw}$$")
    } else {
        format!("${raw}$")
    }
}

fn is_dollar_keystroke(ks: &gpui::Keystroke) -> bool {
    (ks.key_char.as_deref() == Some("$") || ks.key == "$") && !ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt
}

impl NodePage {
    pub(super) fn reconcile_math_overlays(&mut self, cx: &App) {
        let live = |id| self.session.read(cx).ws.tree.contains(id);
        if self.math_bar.as_ref().is_some_and(|b| !live(b.capsule.target.node())) {
            self.math_bar = None;
        }
        if self.math_menu.as_ref().is_some_and(|m| !live(m.capsule.target.node())) {
            self.math_menu = None;
        }
    }

    pub(super) fn math_bar_bottom_reserve(&self, cx: &App) -> Pixels {
        let Some(bar) = &self.math_bar else { return px(0.) };
        let ui_scale = cx.theme().ui_scale;
        let base = px((72. * ui_scale).round());
        let err_extra = if bar.commit_error.is_some() || bar.live_warning.is_some() { px((22. * ui_scale).round()) } else { px(0.) };
        let wrapped_extra = if bar.field.read(cx).text().contains('\n') { px((24. * ui_scale).round()) } else { px(0.) };
        base + err_extra + wrapped_extra
    }

    // Check the actual edited field, not the document revision: updates to other
    // rows (or to a note while editing its title) must not invalidate a draft.
    fn math_anchor_matches(&self, bar: &MathBar, cx: &App) -> bool {
        let target = bar.capsule.target;
        if self.edit_target() != Some(target) || self.reading_mode || self.is_composing() {
            return false;
        }
        let tree = &self.session.read(cx).ws.tree;
        if tree.source(target.node()) != bar.original_source {
            return false;
        }
        let Some(n) = tree.get(bar.original_source) else { return false };
        match target {
            Target::Text(_) => n.kind != flowie_core::BlockKind::Code && n.text == bar.original_text,
            Target::Note(_) => n.note == bar.original_text,
        }
    }

    pub(super) fn live_math_preview(&self, cx: &App) -> Option<LiveMathPreview> {
        let bar = self.math_bar.as_ref().filter(|bar| self.math_anchor_matches(bar, cx))?;
        Some(LiveMathPreview {
            raw_range: bar.capsule.raw_range.clone(),
            source: bar.live_source.clone(),
            display: bar.display,
            layout: bar.live_layout.clone(),
        })
    }

    pub(super) fn active_math_ring(&self, cx: &App) -> Option<(Range<usize>, gpui::Hsla, gpui::Hsla)> {
        let bar = self.math_bar.as_ref().filter(|bar| self.math_anchor_matches(bar, cx))?;
        let theme = cx.theme();
        let warn = bar.commit_error.is_some() || bar.live_warning.is_some();
        let border = if warn { theme.colors.orange.opacity(0.8) } else { theme.colors.accent.opacity(0.7) };
        let bg = if warn { theme.colors.orange.opacity(0.06) } else { theme.colors.accent.opacity(0.06) };
        Some((bar.capsule.raw_range.clone(), border, bg))
    }

    /// True when typing a literal single `$` in the bullet editor should enter the math bar.
    pub(super) fn should_trigger_math_bar_on_dollar(&self, range_utf16: Option<&Range<usize>>, raw_range: &Range<usize>, cx: &App) -> bool {
        if self.reading_mode || !self.edit_allows_inline_formatting(cx) {
            return false;
        }
        if self.inline.is_some() || self.capsule_panel.is_some() || self.math_bar.is_some() {
            return false;
        }
        let Some(e) = self.edit.as_ref() else { return false };
        if self.is_composing() || !e.sel.is_empty() || range_utf16.is_some_and(|_| raw_range != &e.sel) {
            return false;
        }
        let raw = self.edit_text(cx);
        let pos = raw_range.start.min(raw.len());
        // Keep backslash-escaped `\$` literal.
        let backslashes = raw[..pos].bytes().rev().take_while(|&b| b == b'\\').count();
        if backslashes % 2 == 1 {
            return false;
        }
        // Keep inline backtick code spans literal.
        let parsed = markup::parse_markup(&raw);
        !parsed.spans.iter().any(|s| matches!(s.kind, markup::SpanKind::Code) && s.range.start < pos && pos < s.range.end)
    }

    /// Forward input arriving on `NodePage` immediately after `$` opened the bar before the next frame.
    pub(super) fn forward_text_to_math_bar(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if text == "$" && self.try_switch_empty_math_to_display(cx) {
            return;
        }
        let Some(field) = self.math_bar.as_ref().map(|b| b.field.clone()) else { return };
        field.update(cx, |f, cx| f.replace_text_in_range(None, text, window, cx));
        self.refresh_math_bar_preview(cx);
    }

    pub(super) fn forward_mark_to_math_bar(
        &mut self,
        new_text: &str,
        new_sel_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.math_bar.as_ref().map(|b| b.field.clone()) else { return };
        field.update(cx, |f, cx| f.replace_and_mark_text_in_range(None, new_text, new_sel_utf16, window, cx));
        self.refresh_math_bar_preview(cx);
    }

    /// Open an existing math capsule in the LaTeX bar (displaying live preview in place).
    pub fn open_math_bar(&mut self, cap: CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        let CapsuleKind::Math { source, display } = cap.kind.clone() else { return };
        self.open_math_bar_inner(cap.target, cap.raw_range, source, display, false, false, window, cx);
    }

    /// Open the LaTeX bar to create a new formula at `replace_range` without mutating the bullet until confirm.
    pub fn open_new_math_bar(
        &mut self,
        display: bool,
        replace_range: Range<usize>,
        initial_source: String,
        opened_by_dollar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_mode || !self.edit_allows_inline_formatting(cx) {
            return;
        }
        let Some(target) = self.edit_target() else { return };
        self.open_math_bar_inner(target, replace_range, initial_source, display, true, opened_by_dollar, window, cx);
    }

    /// Shortcut / slash entry (`Cmd+Shift+E`, `/math`, `/display_math`): edit touching math capsule or wrap selection.
    pub fn math_or_edit_capsule(&mut self, display: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode || !self.edit_allows_inline_formatting(cx) {
            return;
        }
        let existing = self
            .selected_capsule(cx)
            .filter(|c| matches!(c.kind, CapsuleKind::Math { .. }))
            .or_else(|| self.capsule_at_caret(cx).filter(|c| matches!(c.kind, CapsuleKind::Math { .. })));
        if let Some(cap) = existing {
            self.open_math_bar(cap, window, cx);
            return;
        }
        let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) else { return };
        let initial = if sel.is_empty() {
            String::new()
        } else {
            let raw = self.edit_text(cx);
            flowie_core::markup::plain_text_range(&raw, sel.clone(), false)
        };
        self.open_new_math_bar(display, sel, initial, false, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn open_math_bar_inner(
        &mut self,
        target: Target,
        raw_range: Range<usize>,
        source: String,
        display: bool,
        is_new: bool,
        opened_by_dollar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.capsule_panel = None;
        self.math_menu = None;
        self.popover.close();
        self.close_inline();

        self.begin_edit(target, raw_range.end, false, cx);
        if let Some(e) = self.edit.as_mut() {
            e.sel = raw_range.end..raw_range.end;
            e.reversed = false;
            e.marked = None;
        }

        let entity = cx.weak_entity();
        let (submit, escape, backspace) = (entity.clone(), entity.clone(), entity);
        let initial_value = source.clone();
        let field = cx.new(|cx| {
            let field_id = cx.entity_id();
            let tf = TextField::new(cx)
                .with_id("math-bar-field")
                .with_text(initial_value)
                .with_embedded(true)
                .with_wrap(true)
                .with_allow_newlines(display)
                .with_placeholder(t!("capsule.math_placeholder"))
                .with_placeholder_when_focused(true)
                .on_submit(move |_, window, cx| {
                    let weak = submit.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if this.math_bar.as_ref().is_some_and(|b| b.field.entity_id() == field_id) {
                                this.commit_math_bar(window, cx);
                            }
                        });
                    });
                })
                .on_escape(move |window, cx| {
                    let _ = escape.update(cx, |this, cx| {
                        if this.math_bar.as_ref().is_some_and(|b| b.field.entity_id() == field_id) {
                            this.cancel_math_bar(window, cx);
                        }
                    });
                })
                .on_empty_backspace(move |window, cx| {
                    let weak = backspace.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if this.math_bar.as_ref().is_some_and(|b| {
                                b.field.entity_id() == field_id
                                    && b.is_new
                                    && !b.field.read(cx).is_composing()
                                    && b.field.read(cx).text().is_empty()
                            }) {
                                this.cancel_math_bar(window, cx);
                            }
                        });
                    });
                });
            tf.focus(window, cx);
            tf
        });

        let sub = cx.subscribe(&field, |this, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed(_)) {
                this.refresh_math_bar_preview(cx);
            }
        });

        // GPUI resolves Outline's Tab binding before the field sees the key.
        let page = cx.weak_entity();
        let tab = cx.intercept_keystrokes(move |event, window, cx| {
            let key = &event.keystroke;
            let mods = key.modifiers;
            if key.key != "tab" || mods.platform || mods.control || mods.alt || mods.function || window.has_pending_keystrokes() {
                return;
            }
            let Some(page) = page.upgrade() else { return };
            let Some(field) = page.read(cx).math_bar.as_ref().map(|bar| bar.field.clone()) else { return };
            if !field.read(cx).is_focused(window) || field.read(cx).is_composing() {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            field.update(cx, |f, cx| {
                let to = flowie_editor::math_context::bracket_stop(f.text(), f.caret_offset(), mods.shift);
                f.set_caret(to, cx);
            });
        });

        self.math_bar = Some(MathBar {
            original_source: self.session.read(cx).ws.tree.source(target.node()),
            original_text: self.edit_text(cx),
            capsule: CapsuleSpan { target, raw_range, kind: CapsuleKind::Math { source, display } },
            field,
            scroll: ScrollHandle::new(),
            display,
            is_new,
            opened_by_dollar,
            last_valid: None,
            live_source: SharedString::default(),
            live_layout: None,
            live_warning: None,
            commit_error: None,
            entrance: EnterAnim::start(cx),
            _subs: [sub, tab],
        });
        self.refresh_math_bar_preview(cx);
        self.follow_edit();
        cx.notify();
    }

    /// Capture before TextField borrows its own entity for key handling. Reading or
    /// updating that entity from its own key callback would re-enter the GPUI lease.
    pub(super) fn capture_math_bar_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if is_dollar_keystroke(&ev.keystroke)
            && self.math_menu.is_none()
            && self.math_bar.as_ref().is_some_and(|bar| bar.field.read(cx).is_focused(window))
            && self.try_switch_empty_math_to_display(cx)
        {
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    fn try_switch_empty_math_to_display(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(bar) = self.math_bar.as_mut() else { return false };
        if bar.display || bar.field.read(cx).is_composing() || !bar.field.read(cx).text().is_empty() {
            return false;
        }
        bar.display = true;
        bar.field.update(cx, |f, cx| {
            f.allow_newlines = true;
            f.wrap = true;
            cx.notify();
        });
        self.refresh_math_bar_preview(cx);
        true
    }

    pub(super) fn refresh_math_bar_preview(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = self.math_bar.as_mut() else { return };
        let entered = bar.field.read(cx).text().to_string();
        bar.commit_error = None;
        let normalized = if bar.display {
            entered.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            entered.replace("\r\n", " ").replace(['\n', '\r'], " ")
        };
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            bar.live_warning = None;
            if let Some(prev) = &bar.last_valid {
                bar.live_layout = Some(prev.clone());
            } else {
                bar.live_source = SharedString::default();
                bar.live_layout = None;
            }
            cx.notify();
            return;
        }
        if let Err(err) = normalize_math_formula(&entered, bar.display) {
            bar.live_warning = Some(error_text(err));
            bar.live_layout = bar.last_valid.clone();
            cx.notify();
            return;
        }
        match rich::layout_math_tolerant(trimmed, bar.display) {
            Ok(tol) if tol.diagnostics.is_empty() => {
                bar.last_valid = Some(tol.layout.clone());
                bar.live_layout = Some(tol.layout);
                bar.live_source = SharedString::from(trimmed.to_string());
                bar.live_warning = None;
            }
            Ok(tol) => {
                bar.live_warning = tol.diagnostics.first().map(short_math_diagnostic);
                bar.live_layout = bar.last_valid.clone();
            }
            Err(err) => {
                bar.live_warning = Some(SharedString::from(err));
                bar.live_layout = bar.last_valid.clone();
            }
        }
        cx.notify();
    }

    /// Commit the math bar's draft in ONE undo step, returning focus and caret directly after the capsule.
    pub fn commit_math_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut bar) = self.math_bar.take() else { return };
        self.math_menu = None;
        if !self.math_anchor_matches(&bar, cx) {
            // Keep the field (and its copy menu) live. Never clamp and overwrite
            // whatever now occupies the original byte range.
            self.math_bar = Some(bar);
            cx.notify();
            return;
        }
        let entered = bar.field.read(cx).text().to_string();
        if bar.is_new && entered.trim().is_empty() {
            self.restore_selection_and_focus(&bar.capsule.target, bar.capsule.raw_range.clone(), window, cx);
            return;
        }
        let replacement = match normalize_math_formula(&entered, bar.display) {
            Ok((_, wrapped)) => wrapped,
            Err(err) => {
                bar.commit_error = Some((err, error_text(err)));
                let field = bar.field.clone();
                self.math_bar = Some(bar);
                field.update(cx, |f, cx| f.focus(window, cx));
                cx.notify();
                return;
            }
        };
        let cap = bar.capsule.clone();
        let raw_text = self.edit_text(cx);
        let unchanged = !bar.is_new && raw_text.get(cap.raw_range.clone()) == Some(replacement.as_str());
        if unchanged {
            self.place_caret_after_capsule(&cap, cap.raw_range.end, cx);
        } else {
            let start = cap.raw_range.start.min(raw_text.len());
            let old_end = cap.raw_range.end.min(raw_text.len()).max(start);
            let new_end = start + replacement.len();
            self.replace_edit_text_sealed(start..old_end, &replacement, Some(new_end..new_end), bar.display, cx);
        }
        window.focus(&self.focus, cx);
        self.reveal_input_caret = true;
        self.follow_edit();
        cx.notify();
    }

    /// Cancel the math bar without mutating the bullet, restoring pre-edit selection/caret and focus.
    pub fn cancel_math_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(bar) = self.math_bar.take() else {
            return false;
        };
        self.math_menu = None;
        if !self.math_anchor_matches(&bar, cx) {
            // A stale draft has no binding to restore. Preserve the new selection
            // and keep both endpoints on valid UTF-8 boundaries.
            if self.edit_target() == Some(bar.capsule.target) {
                let text = self.edit_text(cx);
                if let Some(edit) = self.edit.as_mut() {
                    let boundary = |i: usize| text.floor_char_boundary(i.min(text.len()));
                    edit.sel = boundary(edit.sel.start)..boundary(edit.sel.end);
                }
                window.focus(&self.focus, cx);
            }
            cx.notify();
            return true;
        }
        if bar.is_new {
            self.restore_selection_and_focus(&bar.capsule.target, bar.capsule.raw_range, window, cx);
        } else {
            self.place_caret_after_capsule(&bar.capsule, bar.capsule.raw_range.end, cx);
            window.focus(&self.focus, cx);
            cx.notify();
        }
        true
    }

    fn restore_selection_and_focus(&mut self, target: &Target, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.edit_text(cx).len();
        if let Some(e) = self.edit.as_mut().filter(|e| &e.target == target) {
            let s = range.start.min(len);
            let end = range.end.min(len).max(s);
            e.sel = s..end;
            e.reversed = false;
            e.marked = None;
            self.reveal_input_caret = true;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn try_dismiss_math_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(bar) = self.math_bar.as_mut() else {
            return true;
        };
        let entered = bar.field.read(cx).text().to_string();
        let trimmed = entered.trim();
        if bar.is_new && trimmed.is_empty() {
            self.cancel_math_bar(window, cx);
            return true;
        }
        if bar.live_warning.is_some() {
            let field = bar.field.clone();
            field.update(cx, |f, cx| f.focus(window, cx));
            cx.notify();
            return false;
        }
        self.commit_math_bar(window, cx);
        self.math_bar.is_none()
    }

    /// Open the right-click context menu for a math formula (either in the bullet or on the bottom bar).
    pub(super) fn open_math_context_menu(&mut self, cap: CapsuleSpan, at: Point<Pixels>, from_bar: bool, cx: &mut Context<Self>) {
        self.popover.close();
        self.capsule_panel = None;
        self.math_menu = Some(MathContextMenu {
            original_source: self.session.read(cx).ws.tree.source(cap.target.node()),
            at,
            capsule: cap,
            from_bar,
            cursor: MenuCursor::default(),
            scroll: ScrollHandle::new(),
            entrance: EnterAnim::start(cx),
        });
        cx.notify();
    }

    pub(super) fn run_math_menu_action(&mut self, action: MathMenuAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.math_menu.take() else { return };
        let cap = menu.capsule;
        let bar = self.math_bar.as_ref().filter(|b| b.capsule.target == cap.target && b.capsule.raw_range == cap.raw_range);
        if matches!(action, MathMenuAction::Unwrap | MathMenuAction::KeepLiteralDollar) {
            let valid = match bar {
                Some(b) => self.math_anchor_matches(b, cx),
                None => {
                    !menu.from_bar
                        && self.session.read(cx).ws.tree.source(cap.target.node()) == menu.original_source
                        && self.capsule_for_raw(cap.target, cap.raw_range.start, cx).as_ref() == Some(&cap)
                }
            };
            if !valid {
                cx.notify();
                return;
            }
        }
        let bar_state = bar.map(|b| (b.field.read(cx).text().to_string(), b.display, b.is_new));

        match action {
            MathMenuAction::CopyLatex => {
                let text = bar_state.map(|(t, _, _)| t).unwrap_or_else(|| cap.plain_text().to_string());
                if !text.is_empty() {
                    self.write_clipboard_text(text, cx);
                    cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
                }
            }
            MathMenuAction::CopyRaw => {
                if let Some((draft, display, is_new)) = bar_state {
                    let trimmed = draft.trim();
                    if !trimmed.is_empty() {
                        self.write_clipboard_text(format_math_source(trimmed, display), cx);
                        cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
                    } else if !is_new {
                        if let Some(original) = bar.and_then(|b| b.original_text.get(cap.raw_range.clone())) {
                            self.write_clipboard_text(original.to_owned(), cx);
                        }
                    }
                } else {
                    self.copy_capsule(&cap, cx);
                }
            }
            MathMenuAction::Unwrap => {
                if let Some(replacement) = cap.kind.action_replacement(CapsuleAction::Unwrap) {
                    self.math_bar = None;
                    self.rewrite_capsule_range(&cap, &replacement, false, window, cx);
                }
            }
            MathMenuAction::KeepLiteralDollar => {
                if let Some((draft, _, _)) = bar_state {
                    self.math_bar = None;
                    let clean = draft.replace(['\r', '\n'], " ");
                    let literal = format!("\\${clean}");
                    let raw_len = self.edit_text(cx).len();
                    let s = cap.raw_range.start.min(raw_len);
                    let end = cap.raw_range.end.min(raw_len).max(s);
                    let new_end = s + literal.len();
                    self.replace_edit_text_sealed(s..end, &literal, Some(new_end..new_end), false, cx);
                    window.focus(&self.focus, cx);
                    self.reveal_input_caret = true;
                }
            }
        }
        cx.notify();
    }

    /// Where the edited formula was last painted. `None` while its row is not laid out.
    pub(super) fn math_bar_anchor(&self, cx: &App) -> Option<MathBarAnchor> {
        let bar = self.math_bar.as_ref()?;
        let row = self.list.bounds_for_item(self.list_item(bar.capsule.target.node())?)?;
        let edit = self.edit.as_ref()?;
        // A row that left the screen keeps its old layout.
        edit.bounds.filter(|b| b.bottom() >= row.top() - px(4.) && b.top() <= row.bottom() + px(4.))?;
        let layout = edit.layout.as_ref()?;
        let start = bar.capsule.raw_range.start;
        let (left, top, bottom) = layout.math_anchor_bounds(start).or_else(|| {
            let (pos, line_height) = layout.position_for_raw(start, &self.edit_map(cx))?;
            Some((pos.x, pos.y, pos.y + line_height))
        })?;
        // Line up with the outline drawn around the formula.
        Some(MathBarAnchor { left: left - px(3.), top, bottom, pane: self.list.viewport_bounds() })
    }

    pub(super) fn render_math_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let col_w = px(self.content_width(window, cx));
        let pane_w = self.list.viewport_bounds().size.width;
        let avail_w = if pane_w > px(0.) { col_w.min(pane_w) } else { col_w }.max(px(220.));
        let avail_h = px(super::heights::Heights::viewport_height(&self.list)).max(px(240.));
        let ui_scale = cx.theme().ui_scale;
        let page = cx.entity();
        let stale = !self.math_anchor_matches(self.math_bar.as_ref()?, cx);
        let anchor = if stale { None } else { self.math_bar_anchor(cx) };
        let bar = self.math_bar.as_mut()?;
        let status = if stale {
            Some((true, t!("capsule.error.formula_stale").into()))
        } else {
            bar.commit_error
                .as_ref()
                .map(|(_, msg)| (true, msg.clone()))
                .or_else(|| bar.live_warning.as_ref().map(|msg| (false, msg.clone())))
        };
        let bar_cap = bar.capsule.clone();
        let guard = Rc::new(|focus: &gpui::FocusHandle, action: &DispatchTarget, window: &mut Window, cx: &mut App| {
            super::guard_outline_field_action(focus.clone())(action, window, cx);
        });
        let page_ctx = page;
        let on_context_menu = Rc::new(move |at: Point<Pixels>, _window: &mut Window, app: &mut App| {
            page_ctx.update(app, |this, cx| {
                this.open_math_context_menu(bar_cap.clone(), at, true, cx);
            });
        });
        let motion = bar.entrance.sample(window, cx);
        let _ = MathBarMetrics::compute(px(0.), bar.display, avail_w, avail_h, ui_scale);
        let field = bar.field.clone();
        let display = bar.display;
        let scroll = bar.scroll.clone();
        Some(math_bar(
            MathBarProps {
                field,
                display,
                available_width: avail_w,
                viewport_height: avail_h,
                status,
                anchor,
                on_action_guard: Some(guard),
                on_context_menu: Some(on_context_menu),
            },
            &scroll,
            motion,
            window,
            cx,
        ))
    }

    pub(super) fn render_math_context_menu(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu_target = self.math_menu.as_ref()?.capsule.target;
        let menu_range = self.math_menu.as_ref()?.capsule.raw_range.clone();
        let is_new =
            self.math_bar.as_ref().is_some_and(|b| b.capsule.target == menu_target && b.capsule.raw_range == menu_range && b.is_new);
        let opened_by_dollar = self
            .math_bar
            .as_ref()
            .is_some_and(|b| b.capsule.target == menu_target && b.capsule.raw_range == menu_range && b.opened_by_dollar);
        let focus = self.focus.clone();
        let entity = cx.entity();
        let menu_state = self.math_menu.as_mut()?;
        let mut menu = ReadingMenu::new("math-context-menu", ReadingMenuDock::Point(menu_state.at), menu_state.cursor);
        menu.item(ReadingItem::new(
            ("math-menu-item", 0),
            VisualIcon::Svg("copy"),
            t!("capsule.action.copy_latex"),
            None,
            MathMenuAction::CopyLatex,
        ));
        menu.item(ReadingItem::new(
            ("math-menu-item", 1),
            VisualIcon::Svg("sigma"),
            t!("capsule.action.copy_formula"),
            None,
            MathMenuAction::CopyRaw,
        ));
        if !is_new {
            menu.separator();
            menu.item(ReadingItem::new(
                ("math-menu-item", 2),
                VisualIcon::Svg("eraser"),
                t!("capsule.action.unwrap"),
                None,
                MathMenuAction::Unwrap,
            ));
        }
        if opened_by_dollar {
            menu.item(ReadingItem::new(
                ("math-menu-item", 3),
                icons::EXTERNAL_LINK,
                t!("capsule.action.literal_dollar"),
                None,
                MathMenuAction::KeepLiteralDollar,
            ));
        }
        let motion = menu_state.entrance.sample(window, cx);
        let scroll = menu_state.scroll.clone();
        Some(menu.with_motion(motion).paint(&focus, &scroll, window, cx, move |intent, window, app| {
            entity.update(app, |this, cx| match intent {
                ReadingMenuIntent::Pick(action) => this.run_math_menu_action(*action, window, cx),
                ReadingMenuIntent::CursorChanged(cursor) => {
                    if let Some(m) = this.math_menu.as_mut() {
                        m.cursor = *cursor;
                        cx.notify();
                    }
                }
                ReadingMenuIntent::Close => {
                    this.math_menu = None;
                    if let Some(field) = this.math_bar.as_ref().map(|b| b.field.clone()) {
                        field.update(cx, |f, cx| f.focus(window, cx));
                    }
                    cx.notify();
                }
            });
        }))
    }
}
