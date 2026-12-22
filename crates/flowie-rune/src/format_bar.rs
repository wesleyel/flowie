//! Formatting for a single visible line of the active outline field. Rune owns
//! the selection, scrolling and IME. No toolbar press takes focus from the field.
use flowie_doc::api::TextFormat;
use flowie_editor::rich_edit::rich_toggle_wrap;
use rune::{Cursor, Cx, El, TextEdit, Tx, el, row};

use crate::{
    State,
    styles::{Palette, icon},
};

mod color;
pub(crate) use color::{ColorCommand, row_colors};

const WIDTH: f32 = 424.;
const COMPACT: f32 = 242.;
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
    if !s.note_mode && s.root.as_deref() != Some(id) && s.row_by_id.get(id).is_none_or(|&i| s.rows[i].kind == "code") {
        return None;
    }
    Some(edit)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    Off,
    On,
    Disabled,
}

/// The keyboard reference and selection toolbar share labels and shortcuts.
pub(crate) struct Tool {
    pub(crate) glyph: &'static str,
    pub(crate) title: &'static str,
    pub(crate) shortcut: String,
    kind: TextFormat,
    delimiter: &'static str,
}

pub(crate) fn tools(s: &State) -> [Tool; 5] {
    let tool = |kind, glyph, delimiter, title| {
        let shortcut = crate::overlays::Action::Inline(kind).shortcut(s);
        Tool { kind, glyph, delimiter, title, shortcut }
    };
    [
        tool(TextFormat::Bold, "bold", "**", s.tr("Bold", "加粗")),
        tool(TextFormat::Italic, "italic", "*", s.tr("Italic", "斜体")),
        tool(TextFormat::Code, "code", "\u{60}", s.tr("Inline code", "行内代码")),
        tool(TextFormat::Highlight, "highlighter", "==", s.tr("Highlight", "高亮")),
        tool(TextFormat::Strikethrough, "strikethrough", "~~", s.tr("Strikethrough", "删除线")),
    ]
}

fn status(edit: &TextEdit, delimiter: &str) -> Status {
    // Ask the document engine what the command would do. It distinguishes
    // triple asterisks, code and math, where adding more markup can be invalid.
    let (a, b) = edit.range();
    let change = rich_toggle_wrap(&edit.text, a..b, delimiter, delimiter);
    if change.range.is_empty() && change.insert.is_empty() {
        Status::Disabled
    } else if change.range.len() > change.insert.len() {
        Status::On
    } else {
        Status::Off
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
    for Tool { kind, glyph, delimiter, title, shortcut } in tools(s) {
        let state = status(edit, delimiter);
        let enabled = state != Status::Disabled;
        let active = state == Status::On;
        available |= enabled;
        let field = key.to_owned();
        let range = edit.range();
        if kind == TextFormat::Highlight {
            bar = bar.child(el().size(1., 16.).mx(1.).fill(p.line));
        }
        let mut button = el()
            .key(format!("format-{glyph}"))
            .role("button")
            .label(title)
            .help(if shortcut.is_empty() { title.to_owned() } else { format!("{title}   {shortcut}") })
            .size(32., 32.)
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
                if s.field_key.as_deref() == Some(field.as_str())
                    && let Some(current) = selection(s)
                    && current.range() == range
                    && status(current, delimiter) != Status::Disabled
                {
                    s.format(kind, tx);
                }
            });
        if !shortcut.is_empty() {
            button = button.shortcut_hint(shortcut);
        }
        if active {
            button = button.fill(p.tint);
        } else if !enabled {
            button = button.disabled(true).opacity(0.36);
        }
        bar = bar.child(button);
    }
    if width >= COMPACT && s.can_color_text(None) {
        let current = color::Colors::for_field(edit).uniform();
        bar = bar.child(el().size(1., 16.).mx(1.).fill(p.line));
        for command in ColorCommand::ALL {
            if width == COMPACT && matches!(command, ColorCommand::Set(Some(_))) {
                continue;
            }
            let field = key.to_owned();
            let range = edit.range();
            let button =
                color::button(s, command, current, p, "format").size(24., 32.).preserve_focus_on_press(true).focusable(false).on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        if s.field_key.as_deref() == Some(field.as_str()) && selection(s).is_some_and(|e| e.range() == range) {
                            s.color_text(command, None, tx);
                        }
                    },
                );
            bar = bar.child(button);
            available = true;
        }
    }
    available.then_some(bar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::styles::font;
    use rune::{Env, Ime, Runtime, col, text_input};

    fn selected(source: &str) -> State {
        let mut doc = flowie_doc::api::Outline::in_memory();
        doc.import_text(&format!("- {source}"), None).unwrap();
        let mut s = State::new(Default::default(), doc, false);
        let id = s.rows[0].id.clone();
        s.activate(&id, false);
        let edit = s.bind_field(&id, false).unwrap();
        edit.focused = true;
        edit.set_selection(0, edit.text.len());
        s
    }

    #[test]
    fn centers_above_selection_flips_below_header_and_clamps_to_page() {
        let bounds = [200., 56., 760., 400.];
        let mid = position(bounds, [412., 192., 64., 24.]).unwrap();
        assert_eq!(mid, (444. - WIDTH * 0.5, 192. - OFFSET - HEIGHT));
        assert_eq!(position(bounds, [201., 56., 16., 26.]), Some((208., 90.)));
        assert_eq!(position(bounds, [945., 420., 15., 24.]).unwrap().0, 960. - WIDTH - OFFSET);
        for b in [[200., 32., 64., 24.], [201., 442., 14., 24.], [201., 94., 0., 24.], [f32::NAN, 95., 22., 22.]] {
            assert!(position(bounds, b).is_none());
        }
    }

    #[test]
    fn guards_against_composition_multiple_items_and_transient_layers() {
        let mut s = selected("书写");
        let id = s.editing.clone().unwrap();
        assert!(selection(&s).is_some());
        s.selected.insert(id.clone());
        assert!(selection(&s).is_none());
        s.clear_selection();
        s.narrow.set(true);
        assert!(selection(&s).is_none());
        s.narrow.set(false);
        s.overlay.open(crate::overlays::Panel::Search, &mut Tx::default());
        assert!(selection(&s).is_none());
        s.overlay.close();
        s.bind_field(&id, false).unwrap().ime(&Ime::Preedit("shu".into(), None, vec![]));
        assert!(selection(&s).is_none());
        let edit = s.bind_field(&id, false).unwrap();
        edit.cancel_composition();
        edit.set_caret(0);
        assert!(selection(&s).is_none());
        let edit = s.bind_field(&id, false).unwrap();
        *edit = TextEdit::new("first\nsecond");
        edit.set_selection(0, edit.text.len());
        assert!(selection(&s).is_none());
    }

    #[test]
    fn current_style_follows_the_document_engine() {
        let mut edit = TextEdit::new("***word***");
        edit.set_selection(3, 7);
        assert_eq!(status(&edit, "**"), Status::On);
        assert_eq!(status(&edit, "*"), Status::On);
        assert_eq!(status(&edit, "~~"), Status::Off);
        let mut math = TextEdit::new("$x^2$");
        math.set_selection(1, 4);
        // The GPUI rich editor normalizes an inner math selection to the
        // whole capsule. Style markers must never land in the formula.
        assert_eq!(status(&math, "*"), Status::Off);
        assert_eq!(rich_toggle_wrap(&math.text, 1..4, "*", "*").apply(&math.text), "*$x^2$*");
        assert_eq!(status(&math, "\u{60}"), Status::Disabled);
    }

    #[test]
    fn all_buttons_keep_a_multibyte_selection_and_can_toggle_back() {
        fn scene(s: &State, cx: &mut Cx<State>) -> El {
            let id = s.editing.clone().unwrap();
            let key = s.field_key.as_ref().unwrap();
            let field = text_input(&s.fields[key], font(17., 430.))
                .key(key.clone())
                .label("Outline item")
                .w_full()
                .on_edit_opt(move |s: &mut State| s.bind_field(&id, false));
            let mut root = col().w_full().h_full().child(col().key("page-scroll").w_full().h_full().padding(112.).child(field));
            if let Some(bar) = view(s, cx, Palette::new(&s.prefs)) {
                root = root.child(bar);
            }
            root
        }
        const TEXT: &str = "编辑 😀";
        let mut rt = Runtime::new(selected(TEXT), scene, (840., 360.), Env::new(true, 1.));
        rt.window_focus(true);
        rt.frame(0.);
        let (x, y) = rt.find(rt.state.field_key.as_deref().unwrap()).unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        rt.key(rune::KeyEvent { key: rune::Key::Command('a'), mods: rune::Mods { cmd: true, ..Default::default() } });
        for (target, marker) in [("bold", "**"), ("italic", "*"), ("code", "\u{60}"), ("highlighter", "=="), ("strikethrough", "~~")] {
            for expected in [format!("{marker}{TEXT}{marker}"), TEXT.to_string()] {
                rt.frame(1. / 60.);
                rt.frame(1. / 60.);
                assert!(selection(&rt.state).is_some(), "field has a live text selection before {expected}");
                let (x, y) = rt.find(&format!("format-{target}")).unwrap_or_else(|| panic!("missing toolbar before {expected}"));
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.frame(1. / 60.);
                rt.pointer_up(x, y);
                rt.frame(1. / 60.);
                let edit = selection(&rt.state).unwrap();
                let (a, b) = edit.range();
                assert_eq!(&edit.text[a..b], TEXT);
                assert_eq!(edit.text, expected);
                assert_eq!(rt.state.rows[0].text, expected);
            }
        }
        rt.window_focus(false);
        rt.frame(1. / 60.);
        assert!(rt.find("format-bar").is_none());
    }
}
