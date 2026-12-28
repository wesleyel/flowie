//! Formulas edited in the text: the floating result, Enter, Tab and `$` inside a formula, and the
//! right-click menu.

use std::ops::Range;
use std::time::Duration;

use flowie_core::markup::{self, SpanKind};
use flowie_editor::capsule::{CapsuleAction, CapsuleKind, CapsuleSpan};
use gpui::{px, AnyElement, App, Context, Pixels, Point, ScrollHandle, SharedString, Task, Window};

use flowie_ui::components::menu::reading::{MenuCursor, ReadingItem, ReadingMenu, ReadingMenuDock, ReadingMenuIntent};
use flowie_ui::components::outline::math_preview::{math_preview, LineAnchor, MathPreviewMetrics, MathPreviewProps, LINE_GAP};
use flowie_ui::components::outline::popover::recovery_code_label;
use flowie_ui::components::VisualIcon;
use flowie_ui::i18n::t;
use flowie_ui::text::rich::{self, RevealedMath};
use flowie_ui::ui::anim::EnterAnim;
use flowie_ui::ui::theme::ActiveTheme;

use super::{NodePage, Target};

/// Passing through a formula with the arrow keys shouldn't flash its result.
const PASSING: Duration = Duration::from_millis(120);
/// A formula is wrong most of the time it is being typed. Say why only after a pause.
const PAUSE: Duration = Duration::from_millis(800);

/// The result shown for the formula at the caret.
pub(super) struct MathPreview {
    target: Target,
    /// Where the formula starts, which typing inside it doesn't move.
    start: usize,
    shown: bool,
    /// Escape hid it until the caret leaves the formula.
    dismissed: bool,
    /// Which side of the line it took. It keeps it while the formula grows.
    above: Option<bool>,
    anchor: Option<LineAnchor>,
    /// The source whose fault has been shown.
    fault_for: Option<String>,
    waiting_for: Option<String>,
    entrance: EnterAnim,
    _show: Option<Task<()>>,
    _pause: Option<Task<()>>,
}

/// Right-click menu action for a formula.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MathMenuAction {
    CopyLatex,
    CopyRaw,
    Unwrap,
}

/// The right-click menu of a formula.
pub struct MathContextMenu {
    pub at: Point<Pixels>,
    pub capsule: CapsuleSpan,
    // A mirror can display the very same formula at the same offset after a retarget.
    original_source: flowie_core::NodeId,
    pub cursor: MenuCursor,
    pub scroll: ScrollHandle,
    pub(crate) entrance: EnterAnim,
}

/// Why a formula can't be read as typed.
fn fault_text(source: &str, display: bool) -> Option<SharedString> {
    match rich::layout_math_tolerant(source, display) {
        Ok(laid) => laid.diagnostics.first().map(|d| recovery_code_label(d.code).into()),
        Err(err) => Some(err.into()),
    }
}

impl NodePage {
    pub(super) fn reconcile_math_overlays(&mut self, cx: &App) {
        let live = |id| self.session.read(cx).ws.tree.contains(id);
        if self.math_menu.as_ref().is_some_and(|m| !live(m.capsule.target.node())) {
            self.math_menu = None;
        }
    }

    /// The formula the caret touches, shown as source; the one it is inside of comes first.
    pub(super) fn math_at_caret(&self, cx: &App) -> Option<(RevealedMath, String)> {
        let edit = self.edit.as_ref()?;
        let at = edit.reveal()?;
        let raw = self.input_text(cx);
        if !raw.contains('$') || self.edit_is_code(cx) {
            return None;
        }
        let spans = markup::parse_markup(raw).spans;
        let touched = spans.iter().filter_map(|sp| match &sp.kind {
            SpanKind::Math { source, display } if sp.is_revealed_by(&at) && !raw[source.clone()].trim().is_empty() => {
                Some(RevealedMath { range: sp.range.clone(), source: source.clone(), display: *display })
            }
            _ => None,
        });
        let math = touched.min_by_key(|m| !(m.range.start < at.end && at.start < m.range.end))?;
        let source = raw[math.source.clone()].to_string();
        Some((math, source))
    }

    /// Keep the preview's timers in step with the formula at the caret.
    fn sync_math_preview(&mut self, cx: &mut Context<Self>) -> Option<(RevealedMath, String)> {
        let busy = self.reading_mode || self.capsule_panel.is_some() || self.math_menu.is_some();
        let found = if busy { None } else { self.math_at_caret(cx) };
        let (Some((math, source)), Some(target)) = (found, self.edit_target()) else {
            self.math_preview = None;
            self.passing_math = false;
            return None;
        };
        let passing = std::mem::take(&mut self.passing_math);
        if !self.math_preview.as_ref().is_some_and(|p| p.target == target && p.start == math.range.start) {
            let show = passing.then(|| {
                cx.spawn(async move |page, cx| {
                    cx.background_executor().timer(PASSING).await;
                    let _ = page.update(cx, |this, cx| {
                        if let Some(p) = this.math_preview.as_mut() {
                            p.shown = true;
                            p.entrance = EnterAnim::start(cx);
                            cx.notify();
                        }
                    });
                })
            });
            self.math_preview = Some(MathPreview {
                target,
                start: math.range.start,
                shown: !passing,
                dismissed: false,
                above: None,
                anchor: None,
                fault_for: None,
                waiting_for: None,
                entrance: EnterAnim::start(cx),
                _show: show,
                _pause: None,
            });
        }
        let preview = self.math_preview.as_mut()?;
        let known = |s: &Option<String>| s.as_ref() == Some(&source);
        if !known(&preview.fault_for) && !known(&preview.waiting_for) {
            preview.fault_for = None;
            preview.waiting_for = Some(source.clone());
            preview._pause = fault_text(&source, math.display).is_some().then(|| {
                cx.spawn(async move |page, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    let _ = page.update(cx, |this, cx| {
                        if let Some(p) = this.math_preview.as_mut() {
                            p.fault_for = p.waiting_for.take();
                            cx.notify();
                        }
                    });
                })
            });
        }
        Some((math, source))
    }

    /// Why the formula `source` at the caret can't be read, once typing has paused.
    pub(super) fn math_fault(&self, source: &str, display: bool) -> Option<SharedString> {
        self.math_preview.as_ref().filter(|p| p.fault_for.as_deref() == Some(source))?;
        fault_text(source, display)
    }

    /// The line a popover about `raw_start` belongs to, from the last paint. It clears the whole
    /// bullet, so it never covers the sentence being typed, unless that would take it far away.
    pub(super) fn line_anchor(&self, raw_start: usize, cx: &App) -> Option<LineAnchor> {
        let edit = self.edit.as_ref()?;
        let text = edit.bounds?;
        let pane = self.list.viewport_bounds();
        if let Some(row) = self.list_item(edit.target.node()).and_then(|ix| self.list.bounds_for_item(ix)) {
            // A row that left the screen keeps its old layout.
            if text.bottom() < row.top() - px(4.) || text.top() > row.bottom() + px(4.) {
                return None;
            }
        }
        let live = self.edit_map(cx);
        let map = edit.layout_map.as_ref().unwrap_or(&live);
        let (at, line_height) = edit.layout.as_ref()?.position_for_raw(raw_start.min(edit.layout_raw_len), map)?;
        let far = line_height * 2.5;
        let line_bottom = at.y + line_height;
        Some(LineAnchor {
            left: at.x,
            top: if at.y - text.top() > far { at.y } else { text.top() },
            bottom: if text.bottom() - line_bottom > far { line_bottom } else { text.bottom().max(line_bottom) },
            pane,
        })
    }

    /// After a paint moved the edited text, the preview has to follow. True when it does.
    pub(super) fn math_preview_moved(&mut self, cx: &App) -> bool {
        let Some((math, _)) = self.math_preview.as_ref().and_then(|_| self.math_at_caret(cx)) else { return false };
        let anchor = self.line_anchor(math.source.start, cx);
        let Some(preview) = self.math_preview.as_mut() else { return false };
        std::mem::replace(&mut preview.anchor, anchor) != anchor
    }

    /// Show the preview's end state at once.
    pub(super) fn settle_math_preview(&mut self) {
        if let Some(p) = self.math_preview.as_mut() {
            p.shown = true;
            p.entrance.finish();
            if let Some(source) = p._pause.take().and_then(|_| p.waiting_for.take()) {
                p.fault_for = Some(source);
            }
        }
    }

    pub(super) fn hide_math_preview(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((math, _)) = self.math_at_caret(cx) else { return false };
        match self.math_preview.as_mut() {
            Some(p) if p.shown && !p.dismissed && !math.display => {
                p.dismissed = true;
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub(super) fn render_math_preview(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (math, source) = self.sync_math_preview(cx)?;
        // A display formula has its line to itself, so its result stays in the page.
        if math.display || self.inline.is_some() {
            return None;
        }
        let anchor = self.line_anchor(math.source.start, cx).filter(|a| !a.is_out_of_sight());
        let fault = self.math_fault(&source, false);
        let preview = self.math_preview.as_mut()?;
        preview.anchor = anchor;
        let anchor = anchor.filter(|_| preview.shown && !preview.dismissed)?;
        let layout = rich::layout_math_tolerant(&source, false).ok().map(|laid| laid.layout);
        if layout.is_none() && fault.is_none() {
            return None;
        }
        let theme = cx.theme();
        let font_size = theme.content.body.size;
        let measured = MathPreviewMetrics::measure(layout.as_deref(), font_size, anchor.pane.size.width, fault.is_some(), theme.ui_scale);
        let above = *preview.above.get_or_insert_with(|| anchor.prefers_above(measured.height, px(LINE_GAP * theme.ui_scale)));
        let motion = preview.entrance.sample(window, cx);
        let page = cx.entity();
        let range = math.range;
        Some(math_preview(
            MathPreviewProps { source: source.into(), layout, fault, font_size, anchor, above },
            &theme,
            motion,
            move |at, _, app| {
                page.update(app, |this, cx| {
                    let cap = this.edit_target().and_then(|target| this.capsule_for_raw(target, range.start, cx));
                    if let Some(cap) = cap {
                        this.open_math_context_menu(cap, at, cx);
                    }
                });
            },
        ))
    }

    /// Put the caret at the end of the formula's source.
    pub(super) fn enter_math(&mut self, cap: &CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        let CapsuleKind::Math { display, .. } = &cap.kind else { return };
        if self.reading_mode {
            return;
        }
        self.capsule_panel = None;
        self.math_menu = None;
        self.popover.close();
        self.begin_edit(cap.target, cap.raw_range.end - if *display { 2 } else { 1 }, false, cx);
        window.focus(&self.focus, cx);
    }

    /// Shortcut and slash entry (`Cmd+Shift+E`, `/math`, `/display_math`): go into the formula at
    /// the caret, make the selection one, or start an empty one with the caret inside.
    pub fn math_at_selection(&mut self, display: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode || !self.edit_allows_inline_formatting(cx) {
            return;
        }
        let is_math = |c: &CapsuleSpan| matches!(c.kind, CapsuleKind::Math { .. });
        if let Some(cap) = self.selected_capsule(cx).filter(is_math).or_else(|| self.capsule_at_caret(cx).filter(is_math)) {
            self.enter_math(&cap, window, cx);
            return;
        }
        let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) else { return };
        let delimiter = if display { "$$" } else { "$" };
        let text = self.edit_text(cx);
        let edit = flowie_editor::rich_edit::rich_toggle_wrap(&text, sel.clone(), delimiter, delimiter);
        if edit.range.is_empty() && edit.insert.is_empty() {
            return;
        }
        let next = edit.apply(&text);
        self.replace_edit_text_sealed(0..text.len(), &next, Some(edit.sel.end..edit.sel.end), display, cx);
    }

    /// The formula whose source holds all of `sel`: its whole range and its source. Counts a pair
    /// of `$$` with nothing in it yet.
    fn math_source_around(raw: &str, sel: &Range<usize>) -> Option<(Range<usize>, Range<usize>, bool)> {
        let inside = |s: &Range<usize>| s.start <= sel.start && sel.end <= s.end;
        let spans = markup::parse_markup(raw).spans;
        let found = spans.iter().find_map(|sp| match &sp.kind {
            SpanKind::Math { source, display } if inside(source) => Some((sp.range.clone(), source.clone(), *display)),
            _ => None,
        });
        found.or_else(|| {
            let (before, after) = (&raw[..sel.start], &raw[sel.end..]);
            let open = before.trim_end().strip_suffix("$$")?.len();
            let close = raw.len() - after.trim_start().strip_prefix("$$")?.len();
            // Between two formulas is not inside one.
            if spans.iter().any(|sp| sp.range.end == open + 2 || sp.range.start == close - 2) {
                return None;
            }
            Some((open..close, open + 2..close - 2, true))
        })
    }

    /// Enter inside a formula starts a new line of LaTeX. Where a break would stop it being a
    /// formula (right before the closing `$`), Enter leaves it instead.
    pub(super) fn math_newline(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((target, sel)) = self.edit.as_ref().map(|e| (e.target, e.sel.clone())) else { return false };
        if self.edit_is_code(cx) {
            return false;
        }
        let raw = self.edit_text(cx);
        if !raw.contains('$') {
            return false;
        }
        let Some((range, source, display)) = Self::math_source_around(&raw, &sel) else { return false };
        // The page title stays one line.
        let title = target == Target::Text(self.model.zoom);
        let next = [&raw[..sel.start], "\n", &raw[sel.end..]].concat();
        let holds = raw[source].trim().is_empty() && display
            || markup::parse_markup(&next)
                .spans
                .iter()
                .any(|sp| sp.range.start == range.start && matches!(sp.kind, SpanKind::Math { .. }) && sp.range.end > sel.start);
        if title || !holds {
            self.move_caret(range.end, false, cx);
        } else {
            self.replace_edit_text_with(sel, "\n", false, true, cx);
        }
        true
    }

    /// Tab inside a formula goes to the next bracket, and out of the formula past the last one.
    pub(super) fn math_tab(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()).filter(Range::is_empty) else { return false };
        if self.edit_is_code(cx) || self.is_composing() {
            return false;
        }
        let raw = self.edit_text(cx);
        if !raw.contains('$') {
            return false;
        }
        let Some((range, source, _)) = Self::math_source_around(&raw, &sel) else { return false };
        let at = sel.start.clamp(source.start, source.end) - source.start;
        let stop = flowie_editor::math_context::bracket_stop(&raw[source.clone()], at, back);
        let to = if stop != at {
            source.start + stop
        } else if back {
            range.start
        } else {
            range.end
        };
        self.move_caret(to, false, cx);
        true
    }

    /// `$` typed at a bare caret, where it means more than the character: over a closing `$`, or
    /// as the second of `$$`, which brings its closing pair.
    pub(super) fn type_dollar(&mut self, at: usize, cx: &mut Context<Self>) -> bool {
        if !self.edit_allows_inline_formatting(cx) || self.is_composing() || self.edit.as_ref().is_none_or(|e| !e.sel.is_empty()) {
            return false;
        }
        let raw = self.edit_text(cx);
        let spans = markup::parse_markup(&raw).spans;
        let closes = spans.iter().any(|sp| {
            matches!(sp.kind, SpanKind::Math { .. }) && sp.close.as_ref().is_some_and(|close| close.start <= at && at < close.end)
        });
        if closes {
            if let Some(e) = self.edit.as_mut() {
                e.sel = at + 1..at + 1;
                e.pending = None;
            }
            self.reveal_input_caret = true;
            cx.notify();
            return true;
        }
        let before = &raw[..at];
        let lone = before.ends_with('$') && !before.ends_with("$$") && !before.ends_with("\\$");
        if !lone || spans.iter().any(|sp| !matches!(sp.kind, SpanKind::Style) && sp.range.start < at && at <= sp.range.end) {
            return false;
        }
        // `$|$` from the shortcut becomes `$$|$$`, the same as `$` typed twice.
        let end = if raw[at..].starts_with('$') && !raw[at..].starts_with("$$") { at + 1 } else { at };
        if end == at && raw[at..].starts_with('$') {
            return false;
        }
        self.replace_edit_text_sealed(at..end, "$$$", Some(at + 1..at + 1), false, cx);
        true
    }

    /// Open the right-click menu for a formula.
    pub(super) fn open_math_context_menu(&mut self, cap: CapsuleSpan, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.popover.close();
        self.capsule_panel = None;
        self.math_menu = Some(MathContextMenu {
            original_source: self.session.read(cx).ws.tree.source(cap.target.node()),
            at,
            capsule: cap,
            cursor: MenuCursor::default(),
            scroll: ScrollHandle::new(),
            entrance: EnterAnim::start(cx),
        });
        cx.notify();
    }

    pub(super) fn run_math_menu_action(&mut self, action: MathMenuAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.math_menu.take() else { return };
        let cap = menu.capsule;
        let valid = self.session.read(cx).ws.tree.source(cap.target.node()) == menu.original_source
            && self.capsule_for_raw(cap.target, cap.raw_range.start, cx).as_ref() == Some(&cap);
        if valid {
            match action {
                MathMenuAction::CopyLatex => self.copy_capsule_plain(&cap, cx),
                MathMenuAction::CopyRaw => self.copy_capsule(&cap, cx),
                MathMenuAction::Unwrap => {
                    if let Some(replacement) = cap.kind.action_replacement(CapsuleAction::Unwrap) {
                        self.rewrite_capsule_range(&cap, &replacement, false, window, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_math_context_menu(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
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
        if !self.reading_mode {
            menu.separator();
            menu.item(ReadingItem::new(
                ("math-menu-item", 2),
                VisualIcon::Svg("eraser"),
                t!("capsule.action.unwrap"),
                None,
                MathMenuAction::Unwrap,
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
                    cx.notify();
                }
            });
        }))
    }
}
