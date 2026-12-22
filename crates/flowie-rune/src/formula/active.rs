//! Rune keeps formula text in the same editable UTF-8 buffer as its neighbours.
//! Pill marks make the supported single-line spans atomic for movement, native
//! selection, composition and deletion, without replacing LaTeX with a sentinel.
use super::{Palette, State, field, markup, session, vector};
use flowie_core::markup::{Kind, parse};
use rune::{El, Mark, MarkRange, Tx};

fn marks(raw: &str) -> Vec<MarkRange> {
    if !raw.contains('$') || raw.len() > 65_536 {
        return Vec::new();
    }
    let mut budget = 8192usize;
    let mut marks = Vec::new();
    for run in parse(raw) {
        let Kind::Math { source, display } = run.kind else { continue };
        let Some(left) = budget.checked_sub(source.len()) else { break };
        budget = left;
        if source.len() > vector::MAX_SOURCE || raw[run.range.clone()].contains('\n') {
            continue;
        }
        let Ok(layout) = mathglyph::layout(&raw[source], display) else { continue };
        if layout.width > 32. || layout.total_height() > 9. || layout.items().is_empty() || layout.items().len() > 768 {
            continue;
        }
        let token = format!("math:{}", marks.len());
        marks.push(MarkRange::new(run.range, Mark::Pill(token)));
        if marks.len() == 32 {
            break;
        }
    }
    marks
}

fn press(s: &mut State, id: &str, note: bool, token: &str, secondary: bool, tx: &mut Tx) -> bool {
    let Some(edit) = s.fields.get(&field(id, note)) else { return false };
    if edit.is_composing() || edit.has_extra_carets() {
        return false;
    }
    let Some((span, _)) = edit.pills().find(|(_, mark)| *mark == token) else { return false };
    let display = edit.text[span.clone()].starts_with("$$");
    session::press(s, id, note, span, display, secondary, tx);
    true
}

pub(crate) fn decorate_input(s: &State, input: El, id: &str, note: bool, size: f32, p: Palette, completed: bool, width: f32) -> El {
    let Some(edit) = s.fields.get(&field(id, note)) else { return input };
    if edit.marks().is_empty() {
        return input;
    }
    let base = if note || completed { p.muted } else { p.text };
    let mut images = Vec::new();
    let mut marks = edit.pills().peekable();
    for run in parse(&edit.text) {
        let Kind::Math { source, display } = run.kind else { continue };
        let Some((span, _)) = marks.peek() else { break };
        if *span != run.range {
            continue;
        }
        let Some((_, token)) = marks.next() else { break };
        let color = if completed { base } else { run.color.map_or(base, |index| markup::ink(p, index)) };
        if let Some(image) = vector::input(&s.formulas, &edit.text[source.clone()], display, size, width, color, completed || run.strike) {
            images.push((token.to_owned(), image.label(&edit.text[source]).help(s.tr("Edit formula", "编辑公式"))));
        }
    }
    let primary = id.to_owned();
    let menu = primary.clone();
    input
        .pill_inline_image(move |token| images.iter().find(|(key, _)| key == token).map(|(_, image)| image.clone()))
        .on_pill_press(move |s: &mut State, token, _, tx| press(s, &primary, note, token, false, tx))
        .on_pill_secondary(move |s: &mut State, token, _, tx| press(s, &menu, note, token, true, tx))
}

pub(crate) fn mark_field(s: &mut State, id: &str, note: bool) {
    let key = field(id, note);
    let Some(edit) = s.fields.get(&key) else { return };
    if edit.is_composing() || (!edit.text.contains('$') && edit.marks().is_empty()) {
        return;
    }
    let code = !note && s.row_by_id.get(id).and_then(|&index| s.rows.get(index)).is_some_and(|r| r.kind == "code");
    let spans = if code { Vec::new() } else { marks(&edit.text) };
    if edit.marks() != spans
        && let Some(edit) = s.fields.get_mut(&key)
    {
        edit.set_marks(spans);
    }
}
