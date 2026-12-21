//! Read-only equations in the outline. Activating the row swaps it for the
//! same text editor as a normal item. No replacement characters enter the model.
mod vector;

use std::ops::Range;

use flowie_core::markup::Kind;
use flowie_doc::utf16::to_utf16;
use rune::{Cursor, El, InlineBox, TextStyle, Tx, row, text};

use crate::{State, edit::field, markup, styles::Palette};
pub(crate) use vector::Cache;
use vector::Drawing;

struct Equation {
    full: Range<usize>,
    source: Range<usize>,
    display: bool,
    drawing: Drawing,
}

fn equations(cache: &Cache, raw: &str, note: bool, size: f32, p: Palette, completed: bool, width: f32) -> Vec<Equation> {
    let mut items = Vec::new();
    let base = if completed || note { p.muted } else { p.text };
    let mut remaining = 8192_usize;
    for run in flowie_core::markup::parse(raw) {
        let Kind::Math { source, display } = run.kind else { continue };
        let Some(budget) = remaining.checked_sub(source.len()) else { break };
        remaining = budget;
        let foreground = if completed { base } else { run.color.map_or(base, |c| markup::ink(p, c)) };
        if let Some(drawing) = vector::draw(cache, &raw[source.clone()], display, size, width, foreground, completed || run.strike) {
            items.push(Equation { full: run.range, source, display, drawing });
            if items.len() == 32 {
                break;
            }
        }
    }
    items
}

fn from_display(mut index: usize, hidden: &[Range<usize>]) -> usize {
    for range in hidden {
        if index < range.start {
            break;
        }
        index += range.len();
    }
    index
}

fn edit_at(s: &mut State, tx: &mut Tx, id: &str, note: bool, byte: Option<usize>) {
    if s.blocked || s.trash || s.overlay.visible() {
        return;
    }
    let caret = byte.and_then(|at| {
        let raw = s.raw(id, note)?;
        if !raw.is_char_boundary(at) {
            return None;
        }
        let at = to_utf16(raw, at) as u32;
        Some((at, at))
    });
    s.focus(id, note, caret, tx);
}

fn surface(drawing: Drawing, width: f32) -> El {
    if drawing.width > width {
        row().size(width, drawing.height).min_w(0.).scroll_x().child(drawing.element.min_w(drawing.width))
    } else {
        drawing.element
    }
}

fn edit_button(base: El, s: &State, p: Palette, source: &str, id: &str, note: bool, end: usize) -> El {
    let id = id.to_owned();
    let edit = s.tr("Edit formula", "编辑公式");
    base.role("button")
        .label(format!("{edit} · {source}"))
        .help(edit)
        .cursor(Cursor::Text)
        .hover_fill(p.tint)
        .press_fill(p.selected)
        .radius(5.)
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .focus_ring(1.5, -1., p.accent)
        .on_press(move |s: &mut State, tx: &mut Tx| edit_at(s, tx, &id, note, Some(end)))
}

/// Called only for inactive, non-code fields. None keeps Flowie's normal
/// text input, including when all equations have unsupported syntax or glyphs.
pub(crate) fn preview(s: &State, id: &str, raw: &str, note: bool, style: TextStyle, p: Palette, completed: bool, max_w: f32) -> Option<El> {
    if !raw.contains('$') || raw.len() > 65_536 {
        return None;
    }
    let mut items = equations(&s.formulas, raw, note, style.size, p, completed, max_w);
    let only = items.first()?;
    let key = field(id, note);
    if items.len() == 1 && raw.trim() == &raw[only.full.clone()] {
        let eq = items.pop()?;
        let padding = if eq.display { 6. } else { 1. };
        let mut base = row().key(key).w_full().min_w(0.).min_h(style.line_height).center_y().py(padding);
        if eq.display && eq.drawing.width < max_w {
            base = base.center();
        }
        let base = base.child(surface(eq.drawing, max_w));
        return Some(edit_button(base, s, p, &raw[eq.source.clone()], id, note, eq.source.end));
    }

    let ink = if note || completed { p.muted } else { p.text };
    let base = text(raw.to_owned()).key(key.clone()).w_full().min_h(style.line_height).font(style).color(ink).wrap();
    let ranges = items.iter().map(|eq| eq.full.clone()).collect::<Vec<_>>();
    let (mut line, hidden) = markup::with_equations(s, base, raw, p, completed, &ranges);
    for eq in items {
        let slot = InlineBox::new(eq.drawing.width.min(max_w), eq.drawing.height).baseline(eq.drawing.baseline);
        let base = surface(eq.drawing, max_w).key(format!("{key}-formula-{}", eq.full.start));
        let child = edit_button(base, s, p, &raw[eq.source.clone()], id, note, eq.source.end);
        line = line.inline(eq.full.start, slot, child);
    }

    let id = id.to_owned();
    Some(line.cursor(Cursor::Text).on_press(move |s: &mut State, tx: &mut Tx| {
        let Some(point) = tx.press_point() else {
            edit_at(s, tx, &id, note, None);
            return;
        };
        let id = id.clone();
        let hidden = hidden.clone();
        tx.text_offset_at(key.clone(), point.window_x, point.window_y, move |s: &mut State, index, tx| {
            edit_at(s, tx, &id, note, index.map(|i| from_display(i, &hidden)));
        });
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::styles::font;
    use rune::{Cx, Env, Runtime, col};

    fn state() -> State {
        State::new(Default::default(), flowie_doc::api::Outline::in_memory(), false)
    }

    #[test]
    fn vector_baseline_and_display_limits() {
        let cache = &Cache::default();
        let p = Palette::new(&Default::default());
        let source = r"\sum_{i=1}^n i";
        let inline = vector::draw(cache, source, false, 17., 520., p.text, false).unwrap();
        let display = vector::draw(cache, source, true, 17., 520., p.text, false).unwrap();
        assert!(inline.baseline > 0. && inline.baseline < inline.height);
        assert!(display.height > inline.height);
        let fraction = vector::draw(cache, r"\frac{\sqrt{x^2+y^2}}{2}", true, 17., 520., p.text, false).unwrap();
        assert!(fraction.width > 24. && fraction.height > 24.);
        assert!(vector::draw(cache, r"\text{速度}=\frac{\text{距离}}{t}", false, 17., 320., p.text, false).is_some());
        assert!(vector::draw(cache, source, false, 17., f32::NAN, p.text, false).is_none());
        assert!(vector::draw(cache, &"x".repeat(4097), false, 17., 520., p.text, false).is_none());
    }

    #[test]
    fn bad_math_currency_and_code_keep_the_editor() {
        let s = state();
        for raw in [r"$$\frac{a}$$", "$5 and $6", "\u{60}$x$\u{60}", r"\$x\$", "$$  $$"] {
            assert!(preview(&s, "test", raw, false, font(17., 430.), Palette::new(&s.prefs), false, 360.).is_none(), "{raw}");
        }
    }

    #[test]
    fn inline_anchors_survive_hidden_unicode_and_keep_the_source() {
        const RAW: &str = "**中文** $x^2$ + $y$ #work";
        fn view(s: &State, _: &mut Cx<State>) -> El {
            let line = preview(s, "sample", RAW, false, font(17., 430.), Palette::new(&s.prefs), false, 360.).unwrap();
            col().w_full().h_full().child(line)
        }
        let mut rt = Runtime::new(state(), view, (360., 190.), Env::new(true, 1.));
        rt.frame(0.);
        let (x1, _) = rt.find(&format!("edit-sample-formula-{}", RAW.find("$x").unwrap())).unwrap();
        let (x2, _) = rt.find(&format!("edit-sample-formula-{}", RAW.find("$y").unwrap())).unwrap();
        let (x3, _) = rt.find("edit-sample-link-0").unwrap();
        assert!(x1 < x2 && x2 < x3);
        let hidden = [0..2, 8..10, 11..16];
        assert_eq!(from_display(3, &hidden), 5);
        assert_eq!(from_display(7, &hidden), 16);
    }

    #[test]
    fn pressing_display_math_opens_exact_source_before_closing_dollars() {
        const RAW: &str = r"$$\frac{1}{2} + \sqrt{x}$$";
        fn view(s: &State, _: &mut Cx<State>) -> El {
            let id = s.rows[0].id.clone();
            let key = field(&id, false);
            let line = match s.fields.get(&key) {
                None => preview(s, &id, RAW, false, font(17., 430.), Palette::new(&s.prefs), false, 340.).unwrap(),
                Some(edit) => {
                    rune::text_input(edit, font(17., 430.)).key(key).w_full().on_edit_opt(move |s: &mut State| s.bind_field(&id, false))
                }
            };
            col().w_full().h_full().child(line)
        }
        let mut doc = flowie_doc::api::Outline::in_memory();
        doc.import_text(&format!("- {RAW}"), None).unwrap();
        let state = State::new(Default::default(), doc, false);
        let key = field(&state.rows[0].id, false);
        let mut rt = Runtime::new(state, view, (340., 190.), Env::new(true, 1.));
        rt.frame(0.);
        let (x, y) = rt.find(&key).unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        let edit = &rt.state.fields[&key];
        assert_eq!(edit.text, RAW);
        assert_eq!(edit.range(), (RAW.len() - 2, RAW.len() - 2));
    }
}
