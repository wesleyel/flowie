//! Formatting for a single visible line of the active outline field. Rune owns
//! the selection, scrolling and IME. No toolbar press takes focus from the field.
use flowie_doc::api::TextFormat;
use flowie_editor::selection_format::{FormatSlotState, SelectionFormatState, inspect_selection_formats};
use rune::{Cursor, Cx, El, TextEdit, Tx, el, row};

use crate::{
    State,
    styles::{Palette, icon},
};

mod color;
pub(crate) use color::{ColorCommand, row_colors};

const WIDTH: f32 = 410.;
const COMPACT: f32 = 270.;
const TOOLS_ONLY: f32 = 185.;
const HEIGHT: f32 = 42.;
const OFFSET: f32 = 8.;

fn width(available: f32) -> f32 {
    if available >= WIDTH + OFFSET * 2. {
        WIDTH
    } else if available >= COMPACT + OFFSET * 2. {
        COMPACT
    } else {
        TOOLS_ONLY
    }
}

fn position([vx, vy, vw, vh]: [f32; 4], [x, y, w, h]: [f32; 4]) -> Option<(f32, f32)> {
    if ![vx, vy, vw, vh, x, y, w, h].into_iter().all(f32::is_finite)
        || vw < TOOLS_ONLY + 2. * OFFSET
        || w <= 0.
        || h <= 0.
        || x + w <= vx
        || x >= vx + vw
        || y < vy
        || y + h > vy + vh
    {
        return None;
    }
    let midpoint = (x.max(vx) + (x + w).min(vx + vw)) * 0.5;
    let width = width(vw);
    let left = (midpoint - width * 0.5).clamp(vx + OFFSET, vx + vw - width - OFFSET);
    let above = y - OFFSET - HEIGHT;
    let below = y + h + OFFSET;
    let top = if above >= vy + 2. {
        above
    } else if below + HEIGHT <= vy + vh - 2. {
        below
    } else {
        return None;
    };
    Some((left, top))
}

fn selection(s: &State) -> Option<&TextEdit> {
    if s.blocked
        || s.trash
        || s.drawer
        || s.lifting.is_some()
        || s.overlay.visible()
        || s.sidebar.calendar.is_some()
        || s.slash.is_some()
        || s.math.is_some()
        || !s.selected.is_empty()
        || s.pressed_markup.is_some()
        || s.narrow.get()
    {
        return None;
    }
    let id = s.editing.as_deref()?;
    let key = s.field_key.as_deref()?;
    if key.strip_prefix(if s.note_mode { "note-" } else { "edit-" }) != Some(id) {
        return None;
    }
    let edit = s.fields.get(key)?;
    let (start, end) = edit.range();
    if start == end || edit.is_composing() || edit.has_extra_carets() || crate::markup::link_source(edit) {
        return None;
    }
    let selected = edit.text.get(start..end)?;
    if selected.trim().is_empty() || selected.contains(['\r', '\n']) {
        return None;
    }
    if !s.note_mode {
        if s.root.as_deref() == Some(id) {
            let tree = &s.doc.ws.tree;
            let node = id.parse().ok()?;
            if !tree.contains(node) || tree.kind(node) == flowie_core::BlockKind::Code {
                return None;
            }
        } else if s.row_by_id.get(id).is_none_or(|&i| s.rows[i].kind == "code") {
            return None;
        }
    }
    Some(edit)
}

/// A late press must not style a different field or text after sync, undo
/// or focus changes, even if the new selection has the same byte offsets.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    field: u64,
    revision: u64,
    range: (usize, usize),
}

impl Target {
    fn new(edit: &TextEdit) -> Self {
        Self { field: edit.model_id(), revision: edit.content_revision(), range: edit.range() }
    }

    fn current(self, s: &State) -> bool {
        selection(s).is_some_and(|edit| self == Self::new(edit))
    }
}

fn formats(edit: &TextEdit) -> Option<SelectionFormatState> {
    let (start, end) = edit.range();
    inspect_selection_formats(&edit.text, start..end)
}

/// The keyboard reference and selection toolbar share labels and shortcuts.
pub(crate) struct Tool {
    pub(crate) glyph: &'static str,
    pub(crate) title: &'static str,
    pub(crate) shortcut: String,
    kind: TextFormat,
}

pub(crate) fn tools(s: &State) -> [Tool; 6] {
    let tool = |kind, glyph, title| {
        let shortcut = crate::overlays::Action::Inline(kind).shortcut(s);
        Tool { kind, glyph, title, shortcut }
    };
    [
        tool(TextFormat::Bold, "bold", s.tr("Bold", "加粗")),
        tool(TextFormat::Italic, "italic", s.tr("Italic", "斜体")),
        tool(TextFormat::Strikethrough, "strikethrough", s.tr("Strikethrough", "删除线")),
        tool(TextFormat::Highlight, "highlighter", s.tr("Highlight", "高亮")),
        tool(TextFormat::Code, "code", s.tr("Inline code", "行内代码")),
        tool(TextFormat::Link, "link", s.tr("Insert link", "插入链接")),
    ]
}

fn slot(kind: TextFormat, formats: &SelectionFormatState) -> FormatSlotState {
    match kind {
        TextFormat::Bold => formats.bold,
        TextFormat::Italic => formats.italic,
        TextFormat::Strikethrough => formats.strikethrough,
        TextFormat::Highlight => formats.highlight,
        TextFormat::Code => formats.code,
        TextFormat::Link => formats.link,
        TextFormat::Math | TextFormat::DisplayMath => FormatSlotState::default(),
    }
}

/// Add as an absolute child of the safe-area layer, outside the page scroller.
pub(crate) fn view(s: &State, cx: &Cx<State>, p: Palette) -> Option<El> {
    // The geometry used for native touch handles also exists on a mouse.
    // Use the active input device to avoid competing with native touch menus.
    if cx.touch_controls()
        || cx.hover_none()
        || !cx.window_focused()
        || cx.popup_menu_fallback_open()
        || cx.is_app_dragging()
        || cx.window_width() < 760.
    {
        return None;
    }
    let key = s.field_key.as_deref()?;
    // Subscribe before inspecting the model, including when there is only a
    // caret. Rune re-runs the view when the box moves or disappears on scroll.
    let boxes = cx.field_selection_rects(key);
    let [rect] = boxes.as_slice() else { return None };
    let edit = selection(s)?;
    let viewport = cx.window_layout("page-scroll")?;
    let (x, y) = position(viewport, *rect)?;
    // The document engine classifies all six tools in one parse. In particular
    // an existing Markdown link is active but cannot contain a second link.
    let states = formats(edit)?;
    let target = Target::new(edit);
    let width = width(viewport[2]);
    let [top, _, _, left] = crate::window::safe_area(cx);
    let mut bar = p
        .floating(row(), false)
        .key("format-bar")
        .role("toolbar")
        .label(s.tr("Text formatting", "文本格式"))
        .absolute(x - left, y - top)
        .size(width, HEIGHT)
        .center()
        .gap(2.)
        .preserve_focus_on_press(true)
        .keeps_text_selection();
    let mut available = false;
    for Tool { kind, glyph, title, shortcut } in tools(s) {
        let FormatSlotState { active, enabled } = slot(kind, &states);
        available |= enabled;
        if matches!(kind, TextFormat::Highlight | TextFormat::Link) {
            bar = bar.child(el().key(format!("before-{glyph}")).size(1., 16.).mx(1.).fill(p.line));
        }
        let mut button = el()
            .key(format!("format-{glyph}"))
            .role("button")
            .label(title)
            .help(if shortcut.is_empty() { title.to_owned() } else { format!("{title}   {shortcut}") })
            .size(if width == TOOLS_ONLY { 26. } else { 30. }, 32.)
            .center()
            .radius(crate::styles::CONTROL_RADIUS)
            .checked(active)
            .preserve_focus_on_press(true)
            .focusable(false)
            .cursor(Cursor::Pointer)
            .hover_fill(p.hover)
            .press_fill(p.selected)
            .child(icon(glyph, 16.5, if active { p.accent } else { p.text }))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if enabled && target.current(s) {
                    s.format(kind, tx);
                }
            });
        if !shortcut.is_empty() {
            button = button.shortcut_hint(shortcut);
        }
        if active {
            button = button.fill(p.tint);
        }
        if !enabled {
            button = button.disabled(true).opacity(if active { 0.65 } else { 0.36 });
        }
        bar = bar.child(button);
    }
    if width >= COMPACT && s.can_color_text(None) {
        // Skip color-range normalization for the common uncolored case.
        let current = if edit.text.contains('{') { color::Colors::for_field(edit).uniform() } else { Some(None) };
        let mut colors = row().key("format-colors").center_y().role("group").label(s.tr("Text color", "文字颜色"));
        for command in ColorCommand::ALL {
            let swatch = matches!(command, ColorCommand::Set(Some(_)));
            if width == COMPACT && swatch {
                continue;
            }
            let button = color::button(s, command, current, p, "format")
                .size(if swatch { 20. } else { 26. }, 32.)
                .preserve_focus_on_press(true)
                .focusable(false)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if target.current(s) {
                        s.color_text(command, None, tx);
                    }
                });
            colors = colors.child(button);
        }
        bar = bar.child(el().key("before-colors").size(1., 16.).mx(1.).fill(p.line)).child(colors);
        available = true;
    }
    available.then_some(bar)
}

#[cfg(test)]
mod tests;
