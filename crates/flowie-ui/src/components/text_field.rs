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

pub struct TextField {
    focus: FocusHandle,
    text: String,
    sel: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    layout: Option<TextLayout>,
    bounds: Option<Bounds<Pixels>>,
    dragging: bool,
    was_focused: bool,
    kill_buffer: String,

    pub id: SharedString,
    pub placeholder: SharedString,
    placeholder_fn: Option<PlaceholderCallback>,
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
}

impl TextField {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            sel: 0..0,
            reversed: false,
            marked: None,
            layout: None,
            bounds: None,
            dragging: false,
            was_focused: false,
            kill_buffer: String::new(),
            id: SharedString::from("text-field"),
            placeholder: SharedString::default(),
            placeholder_fn: None,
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

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>, select_all: bool, cx: &mut Context<Self>) {
        let next = text.into();
        if next != self.text {
            self.text = next;
            self.marked = None;
            self.reversed = false;
        }
        let len = self.text.len();
        self.sel = if select_all { 0..len } else { len..len };
        cx.notify();
    }

    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.sel = 0..self.text.len();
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
        self.marked.is_some()
    }

    pub fn caret_offset(&self) -> usize {
        self.caret()
    }

    pub fn selection(&self) -> Range<usize> {
        self.sel.clone()
    }

    /// Move the caret one visual (or `\n`-delimited logical) line up or down.
    /// Returns `true` when the caret moved to an adjacent line inside this field, or `false`
    /// when already at the top (`!down`) or bottom (`down`) line so callers can chain focus.
    pub fn move_vertical(&mut self, down: bool, select: bool, cx: &mut Context<Self>) -> bool {
        let caret = self.caret();
        if let (Some(layout), Some(bounds)) = (self.layout.as_ref(), self.bounds) {
            let lh = layout.line_height();
            let dy = if down { lh } else { -lh };
            if let Some(next) = plain_layout_move_y(caret, dy, layout, bounds, self.text.len()) {
                if next != caret {
                    self.move_caret(next, select, cx);
                }
                return true;
            }
            return false;
        }

        // Headless / pre-paint fallback over `\n`-delimited logical lines.
        let line_start = logical_line_edge(&self.text, caret, false);
        let line_end = logical_line_edge(&self.text, caret, true);
        let col_graphemes = self.text[line_start..caret].graphemes(true).count();
        let (target_start, target_end) = if down {
            if line_end >= self.text.len() {
                return false;
            }
            let next_start = line_end + 1;
            (next_start, logical_line_edge(&self.text, next_start, true))
        } else {
            if line_start == 0 {
                return false;
            }
            let prev_end = line_start - 1;
            (logical_line_edge(&self.text, prev_end, false), prev_end)
        };
        let target_line = &self.text[target_start..target_end];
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
        self.text.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.text.len())
    }

    fn prev_word(&self, offset: usize) -> usize {
        self.text.split_word_bound_indices().rev().find(|(i, w)| *i < offset && !w.trim().is_empty()).map(|(i, _)| i).unwrap_or(0)
    }

    fn next_word(&self, offset: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .find(|(i, w)| i + w.len() > offset && !w.trim().is_empty())
            .map(|(i, w)| i + w.len())
            .unwrap_or(self.text.len())
    }

    fn word_range(&self, ix: usize) -> Range<usize> {
        for (i, w) in self.text.split_word_bound_indices() {
            if ix >= i && ix <= i + w.len() && !w.trim().is_empty() {
                return i..i + w.len();
            }
        }
        ix..ix
    }

    fn move_caret(&mut self, offset: usize, select: bool, cx: &mut Context<Self>) {
        let offset = self.text.floor_char_boundary(offset.min(self.text.len()));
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
        let start = self.text.floor_char_boundary(range.start.min(self.text.len()));
        let end = self.text.floor_char_boundary(range.end.min(self.text.len()));
        let clean =
            if self.allow_newlines { raw_new.replace("\r\n", "\n").replace('\r', "\n") } else { raw_new.replace(['\n', '\r'], " ") };
        let next = format!("{}{}{}", &self.text[..start], clean, &self.text[end..]);
        let caret = start + clean.len();
        // Some IMEs commit the exact text from their last composition update. Composition
        // updates are silent so that commit must still publish the field value.
        let changed = next != self.text || self.marked.is_some();
        self.text = next;
        self.sel = caret..caret;
        self.reversed = false;
        self.marked = (mark && !clean.is_empty()).then_some(start..caret);
        if changed && !mark {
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
        let Some(layout) = self.layout.as_ref() else { return self.text.len() };
        let ix = match caret_index_for_position(layout, p) {
            Ok(i) | Err(i) => i,
        };
        self.text.floor_char_boundary(ix.min(self.text.len()))
    }

    fn char_index_for_point(&self, p: Point<Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let ix = match layout.index_for_position(p) {
            Ok(i) | Err(i) => i,
        };
        Some(self.text.floor_char_boundary(ix.min(self.text.len())))
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        to_utf16(&self.text, r.start)..to_utf16(&self.text, r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        from_utf16(&self.text, r.start)..from_utf16(&self.text, r.end)
    }

    fn handle_dispatch(&mut self, action: &DispatchTarget, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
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
                let task = crate::platform::host(cx).read_clipboard(cx);
                cx.spawn_in(window, async move |this, cx| {
                    if let Some(text) = task.await.and_then(|item| item.text()) {
                        let _ = this.update_in(cx, |this, window, cx| {
                            let r = this.sel.clone();
                            this.replace_range(r, &text, false, window, cx);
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
            let base = div().text_color(theme.colors.faint).child(self.resolved_placeholder());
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

        let font = window.text_style().font();
        let (shown, runs, pills) = if self.text.is_empty() {
            (
                " ".to_string(),
                vec![TextRun { len: 1, font, color: theme.colors.caret, background_color: None, underline: None, strikethrough: None }],
                Vec::new(),
            )
        } else {
            (
                self.text.clone(),
                vec![TextRun {
                    len: self.text.len(),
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
        let text_len = self.text.len();
        let entity = cx.entity();
        let focus = self.focus.clone();
        let caret_color: Hsla = theme.colors.caret;
        let sel_color: Hsla = theme.colors.selection;

        let focused_placeholder = (self.placeholder_when_focused && self.text.is_empty() && self.marked.is_none())
            .then(|| self.resolved_placeholder())
            .filter(|p| !p.is_empty());

        div()
            .relative()
            .w_full()
            .when(single, |d| d.whitespace_nowrap())
            .when_some(focused_placeholder, |d, ph_text| {
                let ph = div().absolute().top_0().left_0().right_0().text_color(theme.colors.faint).child(ph_text);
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
        Some(self.text[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.sel), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|m| self.range_to_utf16(m))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.take().is_some() {
            self.fire_change(window, cx);
            cx.notify();
        }
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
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
        let range = range_utf16.as_ref().map(|r| self.range_from_utf16(r));
        if new_text.is_empty() && self.marked.is_none() && range.as_ref().is_none_or(Range::is_empty) {
            return;
        }
        let range = range.or_else(|| self.marked.clone()).unwrap_or_else(|| self.sel.clone());
        self.replace_range(range.clone(), new_text, true, window, cx);
        if let Some(sel) = new_selected_range_utf16.filter(|_| !new_text.is_empty()) {
            let start = self.text.floor_char_boundary((range.start + from_utf16(new_text, sel.start)).min(self.text.len()));
            let end = self.text.floor_char_boundary((range.start + from_utf16(new_text, sel.end)).min(self.text.len()));
            self.sel = start..end;
        }
        if new_text.is_empty() {
            self.marked = None;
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
        Some(to_utf16(&self.text, ix))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let focused = self.focus.is_focused(window);
        if self.was_focused && !focused {
            self.dragging = false;
            self.marked = None;
            if let Some(cb) = &self.on_blur {
                let text = self.text.clone();
                cb(&text, window, cx);
            }
            cx.emit(TextFieldEvent::Blurred);
        }
        self.was_focused = focused;

        let inner = self.render_editor_content(theme, window, cx);
        let has_text = !self.text.is_empty();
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
                    window.focus(&this.focus, cx);
                    if !was && this.layout.is_none() {
                        let len = this.text.len();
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
                        this.sel = 0..this.text.len();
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
                if this.marked.is_some() {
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
                            this.replace_range(0..this.text.len(), "", false, window, cx);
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
                        let len = this.text.len();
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
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::*;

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
}
