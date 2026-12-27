//! Standalone, self-focused single-line text input entity (`Entity<TextField>`).
//!
//! Replaces the legacy global `Target::Field` / `field_key` hack: each input owns
//! its own `FocusHandle`, `KeyContext("TextField")`, IME `EntityInputHandler`,
//! clipboard actions, and typed change/submit/escape/blur callbacks.

use std::ops::Range;

use gpui::{
    canvas, div, fill, point, prelude::*, px, size, AnyElement, App, Bounds, ClipboardItem, Context, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    Point, SharedString, TextLayout, TextRun, UTF16Selection, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use outlinemd::utf16::{from_utf16, to_utf16};

use crate::command_schema::{BindingTarget, DispatchTarget};
use crate::components::button::IconButton;
use crate::text::editor::{caret_index_for_position, logical_line_edge, paint_selection, plain_layout_move_y};
use crate::ui::icons::{Icon, SM};
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, ControlSize, Theme};

#[derive(Clone, Debug)]
pub enum TextFieldEvent {
    Changed(String),
    Submitted(String),
    Escape,
    Blurred,
}

/// How a focused [`TextField`] handles `search.escape` (`Esc`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EscapePolicy {
    /// Consume `search.escape` after running `on_escape` and emitting [`TextFieldEvent::Escape`].
    #[default]
    Consume,
    /// Clear non-empty text and keep focus on the first `Esc`; only emit `Escape` and propagate
    /// once the field is already empty.
    ClearThenPropagate,
    /// Always propagate `search.escape` after running `on_escape` and emitting `Escape`.
    Propagate,
}

impl EventEmitter<TextFieldEvent> for TextField {}

pub type TextCallback = Box<dyn Fn(&str, &mut Window, &mut App) + 'static>;
pub type VoidCallback = Box<dyn Fn(&mut Window, &mut App) + 'static>;
pub type KeyIntercept = Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) -> bool + 'static>;
pub type PlaceholderCallback = Box<dyn Fn() -> SharedString + 'static>;

struct TextFieldPreedit {
    text: String,
    base_sel: Range<usize>,
    base_reversed: bool,
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    sel: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    preedit: Option<TextFieldPreedit>,
    pending_text_input_sync: bool,
    layout: Option<TextLayout>,
    bounds: Option<Bounds<Pixels>>,
    dragging: bool,
    was_focused: bool,
    kill_buffer: String,
    paste_revision: u64,
    #[cfg(test)]
    test_paste: Option<gpui::Task<Option<ClipboardItem>>>,

    pub id: SharedString,
    pub placeholder: SharedString,
    placeholder_fn: Option<PlaceholderCallback>,
    palette_prompt: bool,
    pub secret: bool,
    pub wrap: bool,
    /// Follow the active caret horizontally in a single-line field.
    pub single_line_viewport: bool,
    pub width_px: Option<f32>,
    pub leading_icon: Option<&'static str>,
    pub show_clear: bool,
    pub status_suffix: Option<SharedString>,
    pub embedded: bool,
    pub placeholder_when_focused: bool,
    pub allow_newlines: bool,
    pub enter_inserts_newline: bool,
    pub min_height_px: Option<f32>,
    escape_policy: EscapePolicy,

    on_change: Option<TextCallback>,
    on_submit: Option<TextCallback>,
    on_escape: Option<VoidCallback>,
    on_blur: Option<TextCallback>,
    on_tab: Option<Box<dyn Fn(bool, &mut Window, &mut App) + 'static>>,
    on_key: Option<KeyIntercept>,
    on_empty_backspace: Option<VoidCallback>,
}

impl TextField {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            sel: 0..0,
            reversed: false,
            marked: None,
            preedit: None,
            pending_text_input_sync: false,
            layout: None,
            bounds: None,
            dragging: false,
            was_focused: false,
            kill_buffer: String::new(),
            paste_revision: 0,
            #[cfg(test)]
            test_paste: None,
            id: SharedString::from("text-field"),
            placeholder: SharedString::default(),
            placeholder_fn: None,
            palette_prompt: false,
            secret: false,
            wrap: false,
            single_line_viewport: false,
            width_px: None,
            leading_icon: None,
            show_clear: false,
            status_suffix: None,
            embedded: false,
            placeholder_when_focused: false,
            allow_newlines: false,
            enter_inserts_newline: false,
            min_height_px: None,
            escape_policy: EscapePolicy::Consume,
            on_change: None,
            on_submit: None,
            on_escape: None,
            on_blur: None,
            on_tab: None,
            on_key: None,
            on_empty_backspace: None,
        }
    }

    /// A palette's query is embedded in the sheet and keeps its prompt on focus.
    pub fn palette_query(cx: &mut Context<Self>) -> Self {
        Self { embedded: true, placeholder_when_focused: true, palette_prompt: true, ..Self::new(cx) }
    }

    fn placeholder_ink(&self, theme: &Theme) -> Hsla {
        // The prompt is the palette's only search instruction. High-contrast
        // themes already keep the quieter tier above the text contrast floor.
        if self.palette_prompt && !theme.id.starts_with("high-contrast") {
            theme.colors.muted
        } else {
            theme.colors.faint
        }
    }

    pub fn with_id(mut self, id: impl Into<SharedString>) -> Self {
        self.id = id.into();
        self
    }

    pub fn set_on_tab(&mut self, cb: impl Fn(bool, &mut Window, &mut App) + 'static) {
        self.on_tab = Some(Box::new(cb));
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        let t = text.into();
        let len = t.len();
        self.text = t;
        self.sel = len..len;
        self
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn with_placeholder_fn(mut self, f: impl Fn() -> SharedString + 'static) -> Self {
        self.placeholder_fn = Some(Box::new(f));
        self
    }

    fn resolved_placeholder(&self) -> SharedString {
        match &self.placeholder_fn {
            Some(f) => f(),
            None => self.placeholder.clone(),
        }
    }

    pub fn with_secret(mut self, secret: bool) -> Self {
        self.secret = secret;
        self
    }

    pub fn with_wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    pub fn with_single_line_viewport(mut self, enabled: bool) -> Self {
        self.single_line_viewport = enabled;
        self
    }

    fn follows_caret_x(&self) -> bool {
        self.single_line_viewport && !self.wrap && !self.allow_newlines
    }

    pub fn with_width(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px);
        self
    }

    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn with_clear_button(mut self, show_clear: bool) -> Self {
        self.show_clear = show_clear;
        self
    }

    pub fn with_embedded(mut self, embedded: bool) -> Self {
        self.embedded = embedded;
        self
    }

    pub fn with_placeholder_when_focused(mut self, show: bool) -> Self {
        self.placeholder_when_focused = show;
        self
    }

    pub fn with_allow_newlines(mut self, allow: bool) -> Self {
        self.allow_newlines = allow;
        if allow {
            self.wrap = true;
        }
        self
    }

    pub fn with_enter_inserts_newline(mut self, enabled: bool) -> Self {
        self.enter_inserts_newline = enabled;
        if enabled {
            self.allow_newlines = true;
            self.wrap = true;
        }
        self
    }

    pub fn with_min_height(mut self, height_px: f32) -> Self {
        self.min_height_px = Some(height_px);
        self.wrap = true;
        self
    }

    pub fn with_escape_policy(mut self, policy: EscapePolicy) -> Self {
        self.escape_policy = policy;
        self
    }

    pub fn on_change(mut self, cb: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(cb));
        self
    }

    pub fn on_submit(mut self, cb: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Box::new(cb));
        self
    }

    pub fn on_escape(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_escape = Some(Box::new(cb));
        self
    }

    pub fn on_blur(mut self, cb: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_blur = Some(Box::new(cb));
        self
    }

    pub fn on_tab(mut self, cb: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_tab = Some(Box::new(cb));
        self
    }

    pub fn on_key_intercept(mut self, cb: impl Fn(&KeyDownEvent, &mut Window, &mut App) -> bool + 'static) -> Self {
        self.on_key = Some(Box::new(cb));
        self
    }

    pub fn on_empty_backspace(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_empty_backspace = Some(Box::new(cb));
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn display_text(&self) -> &str {
        self.preedit.as_ref().map_or(self.text.as_str(), |p| p.text.as_str())
    }

    fn clear_composition_state(&mut self) -> bool {
        let had_marked = self.marked.take().is_some();
        let preedit = self.preedit.take();
        if let Some(p) = &preedit {
            let len = self.text.len();
            let start = self.text.floor_char_boundary(p.base_sel.start.min(len));
            let end = self.text.floor_char_boundary(p.base_sel.end.min(len)).max(start);
            self.sel = start..end;
            self.reversed = p.base_reversed;
        }
        had_marked || preedit.is_some()
    }

    pub fn cancel_composition(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        if !self.clear_composition_state() {
            return false;
        }
        if let Some(w) = window {
            self.pending_text_input_sync = false;
            w.notify_text_input_changed(&self.focus);
        } else {
            self.pending_text_input_sync = true;
        }
        cx.notify();
        true
    }

    // A selection or focus can move away and back before a clipboard read
    // finishes. A redraw alone, including a notify(), is not an edit.
    fn invalidate_pastes(&mut self) {
        self.paste_revision = self.paste_revision.wrapping_add(1);
    }

    pub fn set_text(&mut self, text: impl Into<String>, select_all: bool, cx: &mut Context<Self>) {
        self.invalidate_pastes();
        let next = text.into();
        let had_composition = self.preedit.take().is_some() | self.marked.take().is_some();
        if next != self.text || had_composition {
            self.text = next;
            self.reversed = false;
        }
        if had_composition {
            self.pending_text_input_sync = true;
        }
        let len = self.text.len();
        self.sel = if select_all { 0..len } else { len..len };
        cx.notify();
    }

    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.invalidate_pastes();
        self.sel = 0..self.display_text().len();
        self.reversed = false;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> &gpui::FocusHandle {
        &self.focus
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    pub fn is_composing(&self) -> bool {
        self.marked.is_some() || self.preedit.is_some()
    }

    pub fn caret_offset(&self) -> usize {
        self.caret()
    }

    pub fn set_caret(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.move_caret(offset, false, cx);
    }

    pub fn selection(&self) -> Range<usize> {
        self.sel.clone()
    }

    /// Top and bottom local Y coordinates of the caret line inside this field, if laid out.
    pub fn caret_y_span(&self) -> Option<(Pixels, Pixels)> {
        let layout = self.layout.as_ref()?;
        let pos = layout.position_for_index(self.caret().min(self.display_text().len()))?;
        let lh = layout.line_height();
        Some((pos.y, pos.y + lh))
    }

    /// Move the caret one visual (or `\n`-delimited logical) line up or down.
    /// Returns `true` when the caret moved to an adjacent line inside this field, or `false`
    /// when already at the top (`!down`) or bottom (`down`) line so callers can chain focus.
    pub fn move_vertical(&mut self, down: bool, select: bool, cx: &mut Context<Self>) -> bool {
        let caret = self.caret();
        let text = self.display_text();
        if let (Some(layout), Some(bounds)) = (self.layout.as_ref(), self.bounds) {
            let lh = layout.line_height();
            let dy = if down { lh } else { -lh };
            if let Some(next) = plain_layout_move_y(caret, dy, layout, bounds, text.len()) {
                if next != caret {
                    self.move_caret(next, select, cx);
                }
                return true;
            }
            return false;
        }

        // Headless / pre-paint fallback over `\n`-delimited logical lines.
        let line_start = logical_line_edge(text, caret, false);
        let line_end = logical_line_edge(text, caret, true);
        let col_graphemes = text[line_start..caret].graphemes(true).count();
        let (target_start, target_end) = if down {
            if line_end >= text.len() {
                return false;
            }
            let next_start = line_end + 1;
            (next_start, logical_line_edge(text, next_start, true))
        } else {
            if line_start == 0 {
                return false;
            }
            let prev_end = line_start - 1;
            (logical_line_edge(text, prev_end, false), prev_end)
        };
        let target_line = &text[target_start..target_end];
        let byte_col = target_line.grapheme_indices(true).nth(col_graphemes).map_or(target_line.len(), |(i, _)| i);
        self.move_caret(target_start + byte_col, select, cx);
        true
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.sel.start
        } else {
            self.sel.end
        }
    }

    fn prev_boundary(&self, offset: usize) -> usize {
        self.display_text().grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        let text = self.display_text();
        text.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(text.len())
    }

    fn prev_word(&self, offset: usize) -> usize {
        self.display_text().split_word_bound_indices().rev().find(|(i, w)| *i < offset && !w.trim().is_empty()).map(|(i, _)| i).unwrap_or(0)
    }

    fn next_word(&self, offset: usize) -> usize {
        let text = self.display_text();
        text.split_word_bound_indices()
            .find(|(i, w)| i + w.len() > offset && !w.trim().is_empty())
            .map(|(i, w)| i + w.len())
            .unwrap_or(text.len())
    }

    fn word_range(&self, ix: usize) -> Range<usize> {
        for (i, w) in self.display_text().split_word_bound_indices() {
            if ix >= i && ix <= i + w.len() && !w.trim().is_empty() {
                return i..i + w.len();
            }
        }
        ix..ix
    }

    fn move_caret(&mut self, offset: usize, select: bool, cx: &mut Context<Self>) {
        self.invalidate_pastes();
        let text = self.display_text();
        let offset = text.floor_char_boundary(offset.min(text.len()));
        if select {
            if self.reversed {
                self.sel.start = offset;
            } else {
                self.sel.end = offset;
            }
            if self.sel.end < self.sel.start {
                self.reversed = !self.reversed;
                self.sel = self.sel.end..self.sel.start;
            }
        } else {
            self.sel = offset..offset;
            self.reversed = false;
        }
        cx.notify();
    }

    fn replace_range(&mut self, range: Range<usize>, raw_new: &str, mark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.invalidate_pastes();
        self.apply_replacement(range, raw_new, mark, window, cx);
    }

    fn apply_replacement(&mut self, range: Range<usize>, raw_new: &str, mark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let clean =
            if self.allow_newlines { raw_new.replace("\r\n", "\n").replace('\r', "\n") } else { raw_new.replace(['\n', '\r'], " ") };
        let current = self.display_text();
        let start = current.floor_char_boundary(range.start.min(current.len()));
        let end = current.floor_char_boundary(range.end.min(current.len())).max(start);
        let next = format!("{}{}{}", &current[..start], clean, &current[end..]);
        let caret = start + clean.len();
        if mark {
            if clean.is_empty() {
                self.preedit = None;
                self.marked = None;
                self.sel = caret..caret;
                self.reversed = false;
                self.pending_text_input_sync = false;
                if next != self.text {
                    self.text = next;
                    self.fire_change(window, cx);
                }
                cx.notify();
                return;
            }
            match self.preedit.as_mut() {
                Some(p) => p.text = next,
                None => {
                    self.preedit = Some(TextFieldPreedit { text: next, base_sel: self.sel.clone(), base_reversed: self.reversed });
                }
            }
            self.sel = caret..caret;
            self.reversed = false;
            self.marked = Some(start..caret);
            self.pending_text_input_sync = false;
            cx.notify();
            return;
        }
        self.preedit = None;
        self.marked = None;
        self.pending_text_input_sync = false;
        let changed = next != self.text;
        self.text = next;
        self.sel = caret..caret;
        self.reversed = false;
        if changed {
            self.fire_change(window, cx);
        }
        cx.notify();
    }

    fn fire_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.clone();
        if let Some(cb) = &self.on_change {
            let cb_ref = cb.as_ref();
            cb_ref(&text, window, cx);
        }
        cx.emit(TextFieldEvent::Changed(text));
    }

    fn index_for_point(&self, p: Point<Pixels>) -> usize {
        let text = self.display_text();
        let Some(layout) = self.layout.as_ref() else { return text.len() };
        let ix = match caret_index_for_position(layout, p) {
            Ok(i) | Err(i) => i,
        };
        text.floor_char_boundary(ix.min(text.len()))
    }

    fn char_index_for_point(&self, p: Point<Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let ix = match layout.index_for_position(p) {
            Ok(i) | Err(i) => i,
        };
        let text = self.display_text();
        Some(text.floor_char_boundary(ix.min(text.len())))
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        let text = self.display_text();
        to_utf16(text, r.start)..to_utf16(text, r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        let text = self.display_text();
        from_utf16(text, r.start)..from_utf16(text, r.end)
    }

    fn handle_dispatch(&mut self, action: &DispatchTarget, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        let BindingTarget::Command { id, .. } = &action.target else {
            cx.propagate();
            return;
        };
        match id.as_str() {
            "edit.left" => {
                if !self.sel.is_empty() {
                    self.move_caret(self.sel.start, false, cx);
                } else {
                    let to = self.prev_boundary(self.caret());
                    self.move_caret(to, false, cx);
                }
            }
            "edit.right" => {
                if !self.sel.is_empty() {
                    self.move_caret(self.sel.end, false, cx);
                } else {
                    let to = self.next_boundary(self.caret());
                    self.move_caret(to, false, cx);
                }
            }
            "edit.word_left" => {
                let to = self.prev_word(self.caret());
                self.move_caret(to, false, cx);
            }
            "edit.word_right" => {
                let to = self.next_word(self.caret());
                self.move_caret(to, false, cx);
            }
            "edit.home" => {
                let to = if self.allow_newlines { logical_line_edge(&self.text, self.caret(), false) } else { 0 };
                self.move_caret(to, false, cx);
            }
            "edit.end" => {
                let to = if self.allow_newlines { logical_line_edge(&self.text, self.caret(), true) } else { self.text.len() };
                self.move_caret(to, false, cx);
            }
            "edit.select_left" => {
                let to = self.prev_boundary(self.caret());
                self.move_caret(to, true, cx);
            }
            "edit.select_right" => {
                let to = self.next_boundary(self.caret());
                self.move_caret(to, true, cx);
            }
            "edit.select_word_left" => {
                let to = self.prev_word(self.caret());
                self.move_caret(to, true, cx);
            }
            "edit.select_word_right" => {
                let to = self.next_word(self.caret());
                self.move_caret(to, true, cx);
            }
            "edit.select_home" => {
                let to = if self.allow_newlines { logical_line_edge(&self.text, self.caret(), false) } else { 0 };
                self.move_caret(to, true, cx);
            }
            "edit.select_end" => {
                let to = if self.allow_newlines { logical_line_edge(&self.text, self.caret(), true) } else { self.text.len() };
                self.move_caret(to, true, cx);
            }
            "edit.select_all" => self.select_all_text(cx),
            "edit.backspace" => {
                if !self.sel.is_empty() {
                    let r = self.sel.clone();
                    self.replace_range(r, "", false, window, cx);
                } else {
                    let c = self.caret();
                    if c > 0 {
                        let start = self.prev_boundary(c);
                        self.replace_range(start..c, "", false, window, cx);
                    } else if self.text.is_empty() {
                        if let Some(cb) = &self.on_empty_backspace {
                            cb(window, cx);
                        }
                    }
                }
            }
            "edit.delete" => {
                if !self.sel.is_empty() {
                    let r = self.sel.clone();
                    self.replace_range(r, "", false, window, cx);
                } else {
                    let c = self.caret();
                    if c < self.text.len() {
                        let end = self.next_boundary(c);
                        self.replace_range(c..end, "", false, window, cx);
                    }
                }
            }
            "edit.delete_word" => {
                let c = self.caret();
                let start = if self.sel.is_empty() { self.prev_word(c) } else { self.sel.start };
                let end = if self.sel.is_empty() { c } else { self.sel.end };
                self.replace_range(start..end, "", false, window, cx);
            }
            "edit.kill_line" => {
                let start = self.sel.start;
                let len = self.text.len();
                if start < len {
                    self.kill_buffer = self.text[start..].to_string();
                    self.replace_range(start..len, "", false, window, cx);
                }
            }
            "edit.yank" => {
                if !self.kill_buffer.is_empty() {
                    let r = self.sel.clone();
                    let buf = self.kill_buffer.clone();
                    self.replace_range(r, &buf, false, window, cx);
                }
            }
            "edit.copy" => {
                if !self.sel.is_empty() {
                    crate::platform::host(cx).write_clipboard(ClipboardItem::new_string(self.text[self.sel.clone()].to_string()), cx);
                }
            }
            "edit.cut" => {
                if !self.sel.is_empty() {
                    let r = self.sel.clone();
                    crate::platform::host(cx).write_clipboard(ClipboardItem::new_string(self.text[r.clone()].to_string()), cx);
                    self.replace_range(r, "", false, window, cx);
                }
            }
            "edit.paste" => {
                #[cfg(not(test))]
                let task = crate::platform::host(cx).read_clipboard(cx);
                #[cfg(test)]
                let task = self.test_paste.take().unwrap_or_else(|| crate::platform::host(cx).read_clipboard(cx));
                let revision = self.paste_revision;
                let blur = cx.on_focus_out(&self.focus, window, |field, _, _, _| field.invalidate_pastes());
                cx.spawn_in(window, async move |this, cx| {
                    let reply = task.await;
                    drop(blur);
                    if let Some(text) = reply.and_then(|item| item.text()) {
                        let _ = this.update_in(cx, |this, window, cx| {
                            if this.paste_revision != revision || !this.is_focused(window) || this.is_composing() {
                                return;
                            }
                            // Consecutive reads at the same target advance the caret
                            // in delivery order without canceling each other.
                            // Even pasting the same text collapses a nonempty selection.
                            let changes_input = !text.is_empty() || !this.sel.is_empty();
                            this.apply_replacement(this.sel.clone(), &text, false, window, cx);
                            if changes_input && crate::platform::OS == crate::platform::Os::Web {
                                window.notify_text_input_changed(&this.focus);
                            }
                        });
                    }
                })
                .detach();
            }
            "edit.line_break" if self.allow_newlines => {
                let r = self.sel.clone();
                self.replace_range(r, "\n", false, window, cx);
            }
            "edit.up" if self.allow_newlines || self.wrap => {
                if !self.move_vertical(false, false, cx) {
                    cx.propagate();
                }
            }
            "edit.down" if self.allow_newlines || self.wrap => {
                if !self.move_vertical(true, false, cx) {
                    cx.propagate();
                }
            }
            "edit.newline" => {
                if self.enter_inserts_newline && self.allow_newlines {
                    let r = self.sel.clone();
                    self.replace_range(r, "\n", false, window, cx);
                } else {
                    let text = self.text.clone();
                    if let Some(cb) = &self.on_submit {
                        cb(&text, window, cx);
                    }
                    cx.emit(TextFieldEvent::Submitted(text));
                }
            }
            "search.escape" => match self.escape_policy {
                EscapePolicy::Consume => {
                    if let Some(cb) = &self.on_escape {
                        cb(window, cx);
                    }
                    cx.emit(TextFieldEvent::Escape);
                }
                EscapePolicy::ClearThenPropagate => {
                    if !self.text.is_empty() {
                        self.replace_range(0..self.text.len(), "", false, window, cx);
                    } else {
                        if let Some(cb) = &self.on_escape {
                            cb(window, cx);
                        }
                        cx.emit(TextFieldEvent::Escape);
                        cx.propagate();
                    }
                }
                EscapePolicy::Propagate => {
                    if let Some(cb) = &self.on_escape {
                        cb(window, cx);
                    }
                    cx.emit(TextFieldEvent::Escape);
                    cx.propagate();
                }
            },
            _ => cx.propagate(),
        }
    }

    /// Measure the original shaped line inside the real flex viewport. Translate
    /// its *layout*, not just its ink: hit testing, composition, selection and the
    /// input handler below all consume these same absolute glyph positions.
    fn single_line(&self, styled: crate::text::editor::PilledText, window: &Window) -> AnyElement {
        let last = self.bounds.zip(self.layout.as_ref()).map_or(px(0.), |(bounds, layout)| bounds.left() - layout.bounds().left());
        let caret = self.caret();
        let layout = styled.layout().clone();
        canvas(
            move |viewport, window, cx| {
                let mut line = styled.into_any_element();
                let max = gpui::AvailableSpace::MaxContent;
                line.layout_as_root(size(max, max), window, cx);
                let scroll = layout.line_layout_for_index(caret).map_or(px(0.), |row| {
                    let glyphs = &row.unwrapped_layout;
                    follow_caret(last, glyphs.x_for_index(caret), glyphs.width, viewport.size.width)
                });
                line.prepaint_at(point(viewport.left() - scroll, viewport.top()), window, cx);
                line
            },
            |_, mut line, window, cx| line.paint(window, cx),
        )
        .w_full()
        .h(window.line_height())
        .into_any_element()
    }

    fn render_editor_content(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let focused = self.focus.is_focused(window);
        if !focused && self.text.is_empty() {
            let base = div().text_color(self.placeholder_ink(&theme)).child(self.resolved_placeholder());
            return if self.wrap {
                base.into_any_element()
            } else {
                base.overflow_hidden().whitespace_nowrap().text_ellipsis().into_any_element()
            };
        }
        if !focused && self.secret {
            return div()
                .text_color(theme.colors.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child("•".repeat(self.text.chars().count().min(24)))
                .into_any_element();
        }
        if !focused {
            let base = div().text_color(theme.colors.text).child(self.text.clone());
            return if self.wrap {
                base.into_any_element()
            } else {
                base.overflow_hidden().whitespace_nowrap().text_ellipsis().into_any_element()
            };
        }

        let display = self.display_text();
        let font = window.text_style().font();
        let (shown, runs, pills) = if display.is_empty() {
            (
                " ".to_string(),
                vec![TextRun { len: 1, font, color: theme.colors.caret, background_color: None, underline: None, strikethrough: None }],
                Vec::new(),
            )
        } else {
            (
                display.to_string(),
                vec![TextRun {
                    len: display.len(),
                    font,
                    color: theme.colors.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                Vec::new(),
            )
        };
        // Programmatic values can bypass replace_range's line-break filter.
        // Keep byte offsets and the original value intact.
        let single = self.follows_caret_x();
        let shown = if single && shown.contains(['\n', '\r']) { shown.replace(['\n', '\r'], " ") } else { shown };
        let styled = crate::text::editor::PilledText::new(shown, runs, pills, theme.radius.sm);
        let layout = styled.layout().clone();
        let sel = self.sel.clone();
        let caret = self.caret();
        let marked = self.marked.clone();
        let text_len = display.len();
        let entity = cx.entity();
        let focus = self.focus.clone();
        let caret_color: Hsla = theme.colors.caret;
        let sel_color: Hsla = theme.colors.selection;

        let focused_placeholder = (self.placeholder_when_focused && display.is_empty() && !self.is_composing())
            .then(|| self.resolved_placeholder())
            .filter(|p| !p.is_empty());

        div()
            .relative()
            .w_full()
            .when(single, |d| d.whitespace_nowrap())
            .when_some(focused_placeholder, |d, ph_text| {
                let ph = div().absolute().top_0().left_0().right_0().text_color(self.placeholder_ink(&theme)).child(ph_text);
                d.child(if self.wrap { ph } else { ph.overflow_hidden().whitespace_nowrap().text_ellipsis() })
            })
            .child(if single { self.single_line(styled, window) } else { styled.into_any_element() })
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let lh = layout.line_height();
                        let pos = |ix: usize| layout.position_for_index(ix.min(text_len));
                        if !sel.is_empty() {
                            if let (Some(a), Some(b)) = (pos(sel.start), pos(sel.end)) {
                                paint_selection(a, b, lh, bounds, sel_color, window);
                            }
                        }
                        if let Some(m) = &marked {
                            if let (Some(a), Some(b)) = (pos(m.start), pos(m.end)) {
                                paint_selection(a, b, lh, bounds, sel_color.opacity(0.5), window);
                            }
                        }
                        if sel.is_empty() && focus.is_focused(window) {
                            if let Some(p) = pos(caret) {
                                window.paint_quad(fill(
                                    Bounds::new(point(p.x - px(0.5), p.y + lh * 0.12), size(px(2.), lh * 0.76)),
                                    caret_color,
                                ));
                            }
                        }
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                        entity.update(cx, |this, _| {
                            this.layout = Some(layout);
                            this.bounds = Some(bounds);
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }
}

/// Keep the view still until the caret crosses an edge. Leave room for the
/// caret stroke and release stale scroll when the line shrinks or the view grows.
fn follow_caret(last: Pixels, caret: Pixels, width: Pixels, viewport: Pixels) -> Pixels {
    let room = (viewport - px(2.)).max(px(0.));
    last.max((caret - room).ceil()).min(caret.floor()).min((width - room).ceil()).max(px(0.))
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.display_text()[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.sel), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        // Moving a system selection is not an edit or an IME commit.
        if self.is_composing() {
            return;
        }
        let selection = self.range_from_utf16(&range_utf16);
        if self.sel != selection {
            self.invalidate_pastes();
            self.sel = selection;
            self.reversed = false;
            cx.notify();
        }
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|m| self.range_to_utf16(m))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_marked = self.marked.take().is_some();
        let preedit = self.preedit.take();
        if let Some(p) = preedit {
            self.pending_text_input_sync = false;
            let changed = p.text != self.text;
            self.text = p.text;
            if changed {
                self.fire_change(window, cx);
            }
            cx.notify();
        } else if had_marked {
            cx.notify();
        }
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.cancel_composition(Some(window), cx);
            let r = self.sel.clone();
            self.replace_range(r, &text, false, window, cx);
        }
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = range_utf16.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.sel.clone());
        self.replace_range(range, text, false, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clean =
            if self.allow_newlines { new_text.replace("\r\n", "\n").replace('\r', "\n") } else { new_text.replace(['\n', '\r'], " ") };
        let explicit_range = range_utf16.as_ref().map(|r| {
            let r = self.range_from_utf16(r);
            let display = self.display_text();
            let s = display.floor_char_boundary(r.start.min(display.len()));
            let e = display.floor_char_boundary(r.end.min(display.len())).max(s);
            s..e
        });
        if clean.is_empty() {
            if !self.is_composing() && explicit_range.as_ref().is_none_or(Range::is_empty) {
                return;
            }
            if self.is_composing() && explicit_range.as_ref().is_some_and(|r| self.marked.as_ref() != Some(r) && r.is_empty()) {
                self.cancel_composition(Some(window), cx);
                return;
            }
        }
        let range = explicit_range.or_else(|| self.marked.clone()).unwrap_or_else(|| self.sel.clone());
        let range_start = {
            let display = self.display_text();
            display.floor_char_boundary(range.start.min(display.len()))
        };
        self.replace_range(range, &clean, true, window, cx);
        if let Some(sel) = new_selected_range_utf16.filter(|_| !clean.is_empty()) {
            let display = self.display_text();
            let start = display.floor_char_boundary((range_start + from_utf16(&clean, sel.start)).min(display.len()));
            let end = display.floor_char_boundary((range_start + from_utf16(&clean, sel.end)).min(display.len())).max(start);
            self.sel = start..end;
            self.reversed = false;
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let layout = self.layout.as_ref()?;
        let lh = layout.line_height();
        let start = layout.position_for_index(range.start).unwrap_or(element_bounds.origin);
        if self.follows_caret_x() && range.is_empty() {
            // The start of a long composition may lie behind the left clip.
            let x = start.x.clamp(element_bounds.left(), (element_bounds.right() - px(1.)).max(element_bounds.left()));
            return Some(Bounds::new(point(x, start.y), size(px(1.), lh)));
        }
        let end = layout.position_for_index(range.end).unwrap_or(start);
        let right = if (end.y - start.y).abs() < px(1.) { end.x } else { start.x + px(1.) };
        Some(Bounds::from_corners(start, point(right.max(start.x + px(1.)), start.y + lh)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let ix = self.char_index_for_point(p)?;
        Some(to_utf16(self.display_text(), ix))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let focused = self.focus.is_focused(window);
        if self.was_focused && !focused {
            self.invalidate_pastes();
            self.dragging = false;
            self.clear_composition_state();
            self.pending_text_input_sync = false;
            if let Some(cb) = &self.on_blur {
                let text = self.text.clone();
                cb(&text, window, cx);
            }
            cx.emit(TextFieldEvent::Blurred);
        } else if focused && std::mem::take(&mut self.pending_text_input_sync) {
            window.notify_text_input_changed(&self.focus);
        }
        self.was_focused = focused;

        let inner = self.render_editor_content(theme, window, cx);
        let has_text = !self.display_text().is_empty();
        let show_clear = self.show_clear && has_text;

        let body = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(inner)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let was = this.focus.is_focused(window);
                    this.invalidate_pastes();
                    window.focus(&this.focus, cx);
                    if !was && this.layout.is_none() {
                        let len = this.display_text().len();
                        this.sel = len..len;
                        this.reversed = false;
                        cx.notify();
                        return;
                    }
                    let ix = this.index_for_point(ev.position);
                    if ev.click_count == 2 {
                        this.sel = this.word_range(ix);
                        this.reversed = false;
                    } else if ev.click_count >= 3 {
                        this.sel = 0..this.display_text().len();
                        this.reversed = false;
                    } else if ev.modifiers.shift {
                        let anchor = if this.reversed { this.sel.end } else { this.sel.start };
                        this.sel = anchor.min(ix)..anchor.max(ix);
                        this.reversed = ix < anchor;
                    } else {
                        this.sel = ix..ix;
                        this.reversed = false;
                    }
                    this.dragging = true;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.dragging && ev.pressed_button == Some(MouseButton::Left) {
                    this.invalidate_pastes();
                    let ix = this.index_for_point(ev.position);
                    let anchor = if this.reversed { this.sel.end } else { this.sel.start };
                    this.sel = anchor.min(ix)..anchor.max(ix);
                    this.reversed = ix < anchor;
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false));

        let mut root = if self.embedded {
            let tight = self.follows_caret_x() && self.width_px.is_some_and(|w| w < 200. * theme.ui_scale);
            h_flex().id(self.id.clone()).w_full().gap_2().when(tight, |d| d.gap(px(6.))).cursor_text()
        } else if let Some(min_h) = self.min_height_px {
            let mut f = div()
                .id(self.id.clone())
                .relative()
                .flex()
                .items_start()
                .gap_2()
                .h_auto()
                .min_h(px(min_h * theme.ui_scale))
                .px(px(8.))
                .py(px(6.))
                .rounded(theme.radius.sm)
                .bg(theme.colors.input_bg)
                .border_1()
                .border_color(if focused { theme.colors.accent } else { theme.colors.border })
                .text_size(theme.font_size.body)
                .cursor_text();
            if let Some(w) = self.width_px {
                f = f.w(px(w));
            } else {
                f = f.w_full();
            }
            f
        } else {
            let mut f = crate::components::controls::search_field(theme, self.id.clone(), focused);
            if let Some(w) = self.width_px {
                f = f.w(px(w));
            } else {
                f = f.w_full();
            }
            if self.wrap {
                f = f.h_auto().min_h(px(28.)).py(px(4.));
            }
            f
        };

        root = root
            .key_context("TextField")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::handle_dispatch))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.is_composing() {
                    return;
                }
                if let Some(cb) = &this.on_key {
                    if cb(ev, window, cx) {
                        cx.stop_propagation();
                        return;
                    }
                }
                let ks = &ev.keystroke;
                if this.allow_newlines
                    && ks.key == "enter"
                    && ks.modifiers.shift
                    && !ks.modifiers.platform
                    && !ks.modifiers.control
                    && !ks.modifiers.alt
                {
                    let r = this.sel.clone();
                    this.replace_range(r, "\n", false, window, cx);
                    cx.stop_propagation();
                    return;
                }
                if (this.allow_newlines || this.wrap)
                    && (ks.key == "up" || ks.key == "down")
                    && !ks.modifiers.platform
                    && !ks.modifiers.control
                    && !ks.modifiers.alt
                {
                    let down = ks.key == "down";
                    if this.move_vertical(down, ks.modifiers.shift, cx) {
                        cx.stop_propagation();
                        return;
                    }
                }
                if ks.key == "tab" && !ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt {
                    if let Some(cb) = &this.on_tab {
                        cb(ks.modifiers.shift, window, cx);
                        cx.stop_propagation();
                    }
                }
            }))
            .when_some(self.leading_icon, |d, name| d.child(Icon::new(name).size(SM).color(theme.colors.muted)))
            .child(body)
            .when_some(self.status_suffix.clone(), |d, status| {
                d.child(div().flex_shrink_0().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(status))
            })
            .when(show_clear, |d| {
                d.child(
                    IconButton::new((self.id.clone(), 1usize), "circle-x")
                        .color(theme.colors.muted)
                        .control_size(ControlSize::Small)
                        .rounded_full()
                        .on_left_mouse_down(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            let len = this.display_text().len();
                            this.replace_range(0..len, "", false, window, cx);
                            window.focus(&this.focus, cx);
                        })),
                )
            });

        if !self.embedded {
            root = root.on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    if !this.focus.is_focused(window) {
                        this.invalidate_pastes();
                        let len = this.display_text().len();
                        this.sel = len..len;
                        this.reversed = false;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }
                }),
            );
        }

        root
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui::{Entity, TestAppContext};

    use super::*;

    struct FocusPairHost {
        field: Entity<TextField>,
        other: FocusHandle,
    }

    impl Render for FocusPairHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.field.clone()).child(div().id("other-focus-target").track_focus(&self.other))
        }
    }

    #[gpui::test]
    fn palette_prompts_use_hint_ink_without_restyling_ordinary_fields(cx: &mut TestAppContext) {
        use crate::ui::theme::{ThemeOptions, ThemeRegistry};

        let query = cx.new(TextField::palette_query);
        let ordinary = cx.new(|cx| TextField::new(cx).with_embedded(true).with_placeholder_when_focused(true));
        let registry = ThemeRegistry::builtin();
        for entry in registry.themes() {
            let theme = registry.resolve(&ThemeOptions { theme: entry.id, dark: entry.dark, ..Default::default() });
            let c = theme.colors;
            let prompt = query.read_with(cx, |field, _| {
                assert!(field.embedded && field.placeholder_when_focused);
                field.placeholder_ink(&theme)
            });
            let expected = if entry.id.starts_with("high-contrast") { c.faint } else { c.muted };
            assert_eq!(prompt, expected, "{}", entry.id);
            assert_eq!(ordinary.read_with(cx, |field, _| field.placeholder_ink(&theme)), c.faint);
        }
    }

    // No platform host is installed: the real key dispatcher receives a controlled
    // in-memory read. Only the virtual clipboard's delivery time is synthetic.
    struct PendingPaste {
        field: Entity<TextField>,
        other: FocusHandle,
        changes: Rc<Cell<usize>>,
        send: futures::channel::oneshot::Sender<ClipboardItem>,
    }

    fn begin_paste(cx: &mut TestAppContext) -> (PendingPaste, &mut gpui::VisualTestContext) {
        begin_paste_in_window(cx, false)
    }

    fn begin_paste_in_window(cx: &mut TestAppContext, activate: bool) -> (PendingPaste, &mut gpui::VisualTestContext) {
        cx.update(|app| {
            let context = Some(Rc::new(gpui::KeyBindingContextPredicate::parse("TextField").unwrap()));
            let action = Box::new(DispatchTarget::simple("edit.paste"));
            let binding = gpui::KeyBinding::load("alt-v", action, context, false, None, app).unwrap();
            app.bind_keys([binding]);
        });
        let (send, receive) = futures::channel::oneshot::channel::<ClipboardItem>();
        let changes = Rc::new(Cell::new(0usize));
        let changed = changes.clone();
        let (host, cx) = cx.add_window_view(move |_, cx| {
            let field = cx.new(move |cx| {
                let mut field = TextField::new(cx).with_text("甲乙").on_change(move |_, _, _| changed.set(changed.get() + 1));
                field.test_paste = Some(cx.spawn(async move |_, _| receive.await.ok()));
                field
            });
            FocusPairHost { field, other: cx.focus_handle() }
        });
        let (field, other) = host.read_with(cx, |h, _| (h.field.clone(), h.other.clone()));
        cx.update(|window, app| {
            field.update(app, |f, cx| {
                f.focus(window, cx);
                f.select_all_text(cx);
            });
            window.draw(app).clear(app);
        });
        if activate {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
            assert!(cx.update(|window, app| window.is_window_active() && field.read(app).is_focused(window)));
        }
        let revision = field.read_with(cx, |f, _| f.paste_revision);
        cx.simulate_keystrokes("alt-v");
        cx.run_until_parked();
        assert!(field.read_with(cx, |f, _| f.test_paste.is_none()), "the rebound paste must reach the field");
        assert_eq!(field.read_with(cx, |f, _| f.paste_revision), revision, "the fixture must not invalidate the read");
        (PendingPaste { field, other, changes, send }, cx)
    }

    fn delayed_paste(
        cx: &mut TestAppContext,
        should_apply: bool,
        before_reply: impl FnOnce(&Entity<TextField>, &FocusHandle, &mut gpui::VisualTestContext),
    ) {
        let (PendingPaste { field, other, changes, send }, cx) = begin_paste(cx);
        before_reply(&field, &other, cx);
        let state = |f: &TextField, _: &App| {
            (f.text.clone(), f.display_text().to_owned(), f.marked.clone(), f.selection(), f.reversed, changes.get())
        };
        let before = field.read_with(cx, state);
        let _ = send.send(ClipboardItem::new_string("粘贴".into()));
        cx.run_until_parked();
        if should_apply {
            let end = "粘贴".len();
            assert_eq!(field.read_with(cx, state), ("粘贴".into(), "粘贴".into(), None, end..end, false, 1));
            cx.simulate_keystrokes("x");
            assert_eq!(field.read_with(cx, |f, _| f.text.clone()), "粘贴x");
        } else {
            assert_eq!(field.read_with(cx, state), before, "a stale reply must not edit the field or publish a change");
        }
    }

    #[gpui::test]
    fn field_paste_survives_a_redraw_and_precedes_subsequent_typing(cx: &mut TestAppContext) {
        delayed_paste(cx, true, |_, _, cx| cx.update(|window, app| window.draw(app).clear(app)));
    }

    #[gpui::test]
    fn field_paste_survives_a_notification_without_an_edit(cx: &mut TestAppContext) {
        delayed_paste(cx, true, |field, _, cx| {
            field.update(cx, |_, cx| cx.notify());
            cx.update(|window, app| window.draw(app).clear(app));
        });
    }

    #[gpui::test]
    fn field_paste_rechecks_edits_in_the_same_batch_as_a_ready_reply(cx: &mut TestAppContext) {
        let (PendingPaste { field, changes, send, .. }, cx) = begin_paste(cx);
        cx.update(|_, app| {
            assert!(send.send(ClipboardItem::new_string("过期".into())).is_ok());
            field.update(app, |f, cx| {
                f.move_caret(0, false, cx);
                f.select_all_text(cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(field.read_with(cx, |f, _| f.text.clone()), "甲乙");
        assert_eq!(changes.get(), 0);
    }

    #[gpui::test]
    fn field_paste_keeps_two_pending_reads_at_the_same_target(cx: &mut TestAppContext) {
        let (PendingPaste { field, changes, send, .. }, cx) = begin_paste(cx);
        let (second, receive) = futures::channel::oneshot::channel::<ClipboardItem>();
        field.update(cx, |f, cx| f.test_paste = Some(cx.spawn(async move |_, _| receive.await.ok())));
        cx.simulate_keystrokes("alt-v");
        cx.run_until_parked();
        assert!(field.read_with(cx, |f, _| f.test_paste.is_none()));
        assert!(send.send(ClipboardItem::new_string("先".into())).is_ok());
        cx.run_until_parked();
        assert!(second.send(ClipboardItem::new_string("后".into())).is_ok());
        cx.run_until_parked();
        assert_eq!(field.read_with(cx, |f, _| f.text.clone()), "先后");
        assert_eq!(changes.get(), 2);
    }

    #[gpui::test]
    fn field_paste_applies_in_an_active_window(cx: &mut TestAppContext) {
        let (PendingPaste { field, changes, send, .. }, cx) = begin_paste_in_window(cx, true);
        assert!(send.send(ClipboardItem::new_string("粘贴".into())).is_ok());
        cx.run_until_parked();
        assert_eq!(field.read_with(cx, |f, _| f.text.clone()), "粘贴");
        assert_eq!(changes.get(), 1);
    }

    fn paste_across_window_blur(cx: &mut TestAppContext, reactivate: bool) {
        let (PendingPaste { field, changes, send, .. }, cx) = begin_paste_in_window(cx, true);
        let profile =
            |cx: &mut gpui::VisualTestContext| cx.update(|window, app| (window.is_window_active(), field.read(app).is_focused(window)));
        assert_eq!(profile(cx), (true, true));
        let issued = field.read_with(cx, |f, _| f.paste_revision);
        cx.deactivate_window();
        cx.run_until_parked();
        assert_eq!(profile(cx), (false, true), "the field must retain keyboard focus");
        assert_ne!(field.read_with(cx, |f, _| f.paste_revision), issued, "blur must invalidate the read before delivery");
        if reactivate {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
            assert_eq!(profile(cx), (true, true));
        }
        assert!(send.send(ClipboardItem::new_string("过期".into())).is_ok());
        cx.run_until_parked();
        assert_eq!(field.read_with(cx, |f, _| (f.text.clone(), f.selection())), ("甲乙".into(), 0.."甲乙".len()));
        assert_eq!(changes.get(), 0);
    }

    #[gpui::test]
    fn field_paste_ignores_a_reply_in_an_inactive_window(cx: &mut TestAppContext) {
        paste_across_window_blur(cx, false);
    }

    #[gpui::test]
    fn field_paste_does_not_revive_when_the_window_reactivates(cx: &mut TestAppContext) {
        paste_across_window_blur(cx, true);
    }

    #[gpui::test]
    fn field_paste_leaves_subsequent_typing_alone(cx: &mut TestAppContext) {
        delayed_paste(cx, false, |field, _, cx| {
            cx.simulate_keystrokes("x");
            assert_eq!(field.read_with(cx, |f, _| f.text.clone()), "x");
        });
    }

    #[gpui::test]
    fn field_paste_does_not_replace_a_new_selection(cx: &mut TestAppContext) {
        delayed_paste(cx, false, |field, _, cx| {
            cx.update(|window, app| field.update(app, |f, cx| f.set_selected_text_range(0..1, window, cx)));
        });
    }

    #[gpui::test]
    fn field_paste_does_not_revive_when_selection_returns(cx: &mut TestAppContext) {
        delayed_paste(cx, false, |field, _, cx| {
            field.update(cx, |f, cx| {
                f.move_caret(0, false, cx);
                f.select_all_text(cx);
            });
        });
    }

    #[gpui::test]
    fn field_paste_rejects_same_length_replacement_with_identical_selection(cx: &mut TestAppContext) {
        delayed_paste(cx, false, |field, _, cx| field.update(cx, |f, cx| f.set_text("丙丁", true, cx)));
    }

    #[gpui::test]
    fn field_paste_does_not_revive_when_focus_returns(cx: &mut TestAppContext) {
        delayed_paste(cx, false, |field, other, cx| {
            cx.update(|window, app| {
                window.focus(other, app);
                window.draw(app).clear(app);
            });
            cx.update(|window, app| {
                field.update(app, |f, cx| f.focus(window, cx));
                window.draw(app).clear(app);
            });
        });
    }

    #[gpui::test]
    fn field_paste_does_not_commit_later_preedit(cx: &mut TestAppContext) {
        delayed_paste(cx, false, |field, _, cx| {
            cx.update(|window, app| field.update(app, |f, cx| f.replace_and_mark_text_in_range(None, "ni", None, window, cx)));
            assert!(field.read_with(cx, |f, _| f.is_composing() && f.text() == "甲乙"));
        });
    }

    #[gpui::test]
    fn field_paste_preserves_a_newer_direct_paste(cx: &mut TestAppContext) {
        delayed_paste(cx, false, |field, _, cx| {
            cx.update(|window, app| field.update(app, |f, cx| f.paste(ClipboardItem::new_string("新".into()), window, cx)));
            assert_eq!(field.read_with(cx, |f, _| f.text.clone()), "新");
        });
    }

    #[test]
    fn single_line_scroll_follows_both_edges_and_releases_unneeded_offset() {
        let offset = |old, x, end, view| follow_caret(px(old), px(x), px(end), px(view));
        assert_eq!(offset(0., 141., 141., 158.), px(0.)); // fits
        assert_eq!(offset(0., 241.5, 241.5, 158.), px(86.)); // End
        assert_eq!(offset(86., 200., 241.5, 158.), px(86.)); // interior
        assert_eq!(offset(86., 54.5, 241.5, 158.), px(54.)); // reverse selection
        assert_eq!(offset(54., 0., 241.5, 158.), px(0.)); // Home
        assert_eq!(offset(86., 241.5, 241.5, 280.), px(0.)); // wider
        assert_eq!(offset(86., 15., 15., 158.), px(0.)); // replace all
        assert_eq!(offset(86., 0., 0., 0.), px(0.)); // collapsed
    }

    #[gpui::test]
    fn ime_composition_blocks_submit_and_escape_dispatch(cx: &mut TestAppContext) {
        let submitted = Rc::new(Cell::new(false));
        let escaped = Rc::new(Cell::new(false));
        let sub_flag = submitted.clone();
        let esc_flag = escaped.clone();
        let (field, cx) = cx.add_window_view(move |_, cx| {
            TextField::new(cx)
                .with_placeholder("Capture")
                .with_placeholder_when_focused(true)
                .on_submit(move |_, _, _| sub_flag.set(true))
                .on_escape(move |_, _| esc_flag.set(true))
        });

        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
                assert!(f.is_composing());
                f.handle_dispatch(&DispatchTarget::new(BindingTarget::simple("edit.newline")), window, cx);
                f.handle_dispatch(&DispatchTarget::new(BindingTarget::simple("search.escape")), window, cx);
            });
        });
        assert!(!submitted.get(), "Enter during IME composition must not submit");
        assert!(!escaped.get(), "Esc during IME composition must not dismiss");

        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_text_in_range(None, "你好", window, cx);
                f.unmark_text(window, cx);
                assert!(!f.is_composing());
                f.handle_dispatch(&DispatchTarget::new(BindingTarget::simple("edit.newline")), window, cx);
            });
        });
        assert!(submitted.get());
        assert_eq!(field.read_with(cx, |f, _| f.text().to_string()), "你好");
    }

    #[gpui::test]
    fn allow_newlines_preserves_line_breaks_and_navigates_logical_lines(cx: &mut TestAppContext) {
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new(cx).with_allow_newlines(true));
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_text_in_range(None, "first\r\nsecond", window, cx);
                f.handle_dispatch(&DispatchTarget::new(BindingTarget::simple("edit.line_break")), window, cx);
                f.replace_text_in_range(None, "third", window, cx);
            });
        });
        assert_eq!(field.read_with(cx, |f, _| f.text().to_string()), "first\nsecond\nthird");

        field.update_in(cx, |f, _, cx| {
            assert!(!f.move_vertical(true, false, cx), "already on bottom line");
            assert!(f.move_vertical(false, false, cx), "third -> second");
            assert!(f.move_vertical(false, false, cx), "second -> first");
            assert!(!f.move_vertical(false, false, cx), "already on top line");
            assert_eq!(f.caret_offset(), "first".len());
        });
    }

    #[gpui::test]
    fn enter_inserts_newline_when_configured_for_multiline_textarea(cx: &mut TestAppContext) {
        let submitted = Rc::new(Cell::new(false));
        let sub_flag = submitted.clone();
        let (field, cx) = cx.add_window_view(move |_, cx| {
            TextField::new(cx).with_enter_inserts_newline(true).with_min_height(88.).on_submit(move |_, _, _| sub_flag.set(true))
        });
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_text_in_range(None, "line one", window, cx);
                f.handle_dispatch(&DispatchTarget::new(BindingTarget::simple("edit.newline")), window, cx);
                f.replace_text_in_range(None, "line two", window, cx);
            });
        });
        assert!(!submitted.get(), "Enter in textarea mode inserts a newline instead of submitting");
        assert_eq!(field.read_with(cx, |f, _| f.text().to_string()), "line one\nline two");
    }

    #[gpui::test]
    fn ime_blur_after_select_all_and_tail_composition_restores_confirmed_text(cx: &mut TestAppContext) {
        let blurred = Rc::new(RefCell::new(Vec::<String>::new()));
        let changed = Rc::new(RefCell::new(Vec::<String>::new()));
        let blur_log = blurred.clone();
        let change_log = changed.clone();

        let (host, cx) = cx.add_window_view(move |_, cx| {
            let field = cx.new(|cx| {
                TextField::new(cx)
                    .with_text("已确认")
                    .on_blur(move |text, _, _| blur_log.borrow_mut().push(text.to_string()))
                    .on_change(move |text, _, _| change_log.borrow_mut().push(text.to_string()))
            });
            FocusPairHost { field, other: cx.focus_handle() }
        });
        let field = host.read_with(cx, |h, _| h.field.clone());
        let other = host.read_with(cx, |h, _| h.other.clone());
        let confirmed_len = "已确认".len();

        // Case 1: Select all -> compose "ni" -> "nihao" -> real focus switch blur.
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.select_all_text(cx);
            });
            window.draw(cx).clear(cx);
        });
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "ni", None, window, cx);
                f.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
                assert!(f.is_composing());
                assert_eq!(f.text(), "已确认");
                let mut actual = None;
                assert_eq!(f.text_for_range(0..5, &mut actual, window, cx).as_deref(), Some("nihao"));
            });
            window.draw(cx).clear(cx);
            window.focus(&other, cx);
            window.draw(cx).clear(cx);
        });

        assert_eq!(blurred.borrow().as_slice(), ["已确认"]);
        assert!(changed.borrow().is_empty(), "composition cancel on blur must not fire on_change");
        field.read_with(cx, |f, _| {
            assert!(!f.is_composing());
            assert_eq!(f.text(), "已确认");
            assert_eq!(f.selection(), 0..confirmed_len);
        });

        // Case 2: Caret at end -> compose "ni" -> "nihao" -> real focus switch blur.
        blurred.borrow_mut().clear();
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.move_caret(confirmed_len, false, cx);
            });
            window.draw(cx).clear(cx);
        });
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "ni", None, window, cx);
                f.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
                assert!(f.is_composing());
            });
            window.draw(cx).clear(cx);
            window.focus(&other, cx);
            window.draw(cx).clear(cx);
        });

        assert_eq!(blurred.borrow().as_slice(), ["已确认"]);
        assert!(changed.borrow().is_empty(), "tail composition cancel on blur must not fire on_change");
        field.read_with(cx, |f, _| {
            assert!(!f.is_composing());
            assert_eq!(f.text(), "已确认");
            assert_eq!(f.selection(), confirmed_len..confirmed_len);
        });
    }

    #[gpui::test]
    fn ime_commit_publishes_once_and_external_set_text_does_not_rollback(cx: &mut TestAppContext) {
        let blurred = Rc::new(RefCell::new(Vec::<String>::new()));
        let changed = Rc::new(RefCell::new(Vec::<String>::new()));
        let blur_log = blurred.clone();
        let change_log = changed.clone();

        let (host, cx) = cx.add_window_view(move |_, cx| {
            let field = cx.new(|cx| {
                TextField::new(cx)
                    .with_text("已确认")
                    .on_blur(move |text, _, _| blur_log.borrow_mut().push(text.to_string()))
                    .on_change(move |text, _, _| change_log.borrow_mut().push(text.to_string()))
            });
            FocusPairHost { field, other: cx.focus_handle() }
        });
        let field = host.read_with(cx, |h, _| h.field.clone());
        let other = host.read_with(cx, |h, _| h.other.clone());

        // 1. Explicit commit via replace_text_in_range + trailing unmark_text publishes once.
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.select_all_text(cx);
            });
            window.draw(cx).clear(cx);
            field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "ni", None, window, cx);
                f.replace_and_mark_text_in_range(None, "你好", None, window, cx);
                assert!(changed.borrow().is_empty());
                f.replace_text_in_range(None, "你好", window, cx);
                f.unmark_text(window, cx);
            });
        });
        assert_eq!(changed.borrow().as_slice(), ["你好"]);
        field.read_with(cx, |f, _| {
            assert!(!f.is_composing());
            assert_eq!(f.text(), "你好");
            assert_eq!(f.selection(), "你好".len().."你好".len());
        });

        // 2. Explicit commit via unmark_text alone publishes once.
        changed.borrow_mut().clear();
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "世界", None, window, cx);
                assert!(changed.borrow().is_empty());
                f.unmark_text(window, cx);
            });
        });
        assert_eq!(changed.borrow().as_slice(), ["你好世界"]);
        assert_eq!(field.read_with(cx, |f, _| f.text().to_string()), "你好世界");

        // 3. External set_text during composition (even matching preedit text) must not roll back on blur.
        changed.borrow_mut().clear();
        blurred.borrow_mut().clear();
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.select_all_text(cx);
                f.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
                f.set_text("nihao", false, cx);
            });
            window.draw(cx).clear(cx);
            window.focus(&other, cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(blurred.borrow().as_slice(), ["nihao"]);
        assert!(changed.borrow().is_empty());
        field.read_with(cx, |f, _| {
            assert!(!f.is_composing());
            assert_eq!(f.text(), "nihao");
            assert_eq!(f.selection(), "nihao".len().."nihao".len());
        });

        // 4. External set_text to the previous confirmed value during composition clears composition and keeps new selection.
        blurred.borrow_mut().clear();
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.select_all_text(cx);
            });
            window.draw(cx).clear(cx);
            field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "zhongwen", None, window, cx);
                f.set_text("nihao", false, cx);
            });
            window.draw(cx).clear(cx);
            window.focus(&other, cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(blurred.borrow().as_slice(), ["nihao"]);
        field.read_with(cx, |f, _| {
            assert!(!f.is_composing());
            assert_eq!(f.text(), "nihao");
            assert_eq!(f.selection(), "nihao".len().."nihao".len());
        });

        // 5. Explicit cancel_composition and empty-range setMarkedText("") restore original text and selection without on_change.
        changed.borrow_mut().clear();
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.focus(window, cx);
                f.select_all_text(cx);
                f.replace_and_mark_text_in_range(None, "ce", None, window, cx);
                assert!(f.cancel_composition(Some(window), cx));
                assert!(!f.is_composing());
                assert_eq!(f.text(), "nihao");
                assert_eq!(f.selection(), 0.."nihao".len());

                f.replace_and_mark_text_in_range(None, "ce", None, window, cx);
                f.replace_and_mark_text_in_range(Some(0..0), "", Some(0..0), window, cx);
                assert!(!f.is_composing());
                assert_eq!(f.text(), "nihao");
                assert_eq!(f.selection(), 0.."nihao".len());
            });
        });
        assert!(changed.borrow().is_empty());
    }
}
