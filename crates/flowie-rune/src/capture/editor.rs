//! Reuse the outline's document commands and caret handling. Each input lens
//! resolves through the current sheet, never through the underlying page.
use std::rc::Rc;

use rune::{El, InputCause, Key, KeyEvent, TextEdit, Tx, col, el, row, text, text_input};

use super::{State, writable};
use crate::{
    edit::field,
    outline::{RowView, checkbox},
    overlays::Action,
    styles::{Palette, font},
};

fn draft(s: &mut State, epoch: u64) -> Option<&mut State> {
    if !writable(s, epoch) {
        return None;
    }
    s.capture.draft.as_deref_mut()
}

fn source(edit: &mut TextEdit) {
    // Formula editing in this sheet is literal. No pill should launch an
    // editing session in the notebook behind the sheet.
    if !edit.is_composing() && !edit.marks().is_empty() {
        edit.set_marks(Vec::new());
    }
}

fn refresh(d: &mut State, tx: &mut Tx) {
    d.slash = None;
    if let Some(key) = &d.field_key
        && let Some(edit) = d.fields.get_mut(key)
    {
        source(edit);
        if d.virtualized() {
            // A capture is shown in its own scroll viewport, not page-scroll.
            tx.focus(key.clone(), false);
            tx.scroll_into_view(key.clone());
        }
    }
}

fn changed(d: &mut State, id: &str, note: bool, tx: &mut Tx) {
    if !d.compose_input(id, note, tx) {
        d.balance_input(id, note, tx.input_cause());
        if matches!(tx.input_cause(), Some(InputCause::Paste | InputCause::Cut | InputCause::Drop | InputCause::Replace)) {
            d.isolated_field_change(id, note);
        } else {
            d.field_changed(id, note);
        }
    }
    refresh(d, tx);
}

pub(super) fn run(s: &mut State, epoch: u64, action: Action, tx: &mut Tx) -> bool {
    use Action::*;
    let Some(d) = draft(s, epoch) else { return false };
    if d.fields.values().any(TextEdit::is_composing) {
        return false;
    }
    match action {
        Inline(format) => d.format(format, tx),
        Delete if d.rows.len() <= 1 => return true,
        Undo | Redo | Duplicate | MoveUp | MoveDown | Indent | Outdent | Delete | Note | Kind(_) | Collapse | Expand | TextColor(_) => {
            action.run(d, tx);
        }
        _ => return false,
    }
    refresh(d, tx);
    true
}

fn input(s: &State, d: &State, item: &RowView, note: bool, p: Palette) -> El {
    let epoch = s.capture.epoch;
    let id = item.id.as_str();
    let key = field(id, note);
    let active = d.field_key.as_deref() == Some(&key);
    let raw = if note { item.note.as_str() } else { item.text.as_str() };
    let style = if note {
        font(14., 410.)
    } else {
        let base = s.prefs.font_size.max(16.);
        match item.kind.as_str() {
            "h1" => font(base + 5., 680.),
            "h2" => font(base + 3., 670.),
            "h3" => font(base + 1., 640.),
            "code" => font(base - 1., 420.).family(rune::Family::Mono),
            _ => font(base, 430.),
        }
    };
    let model = d.fields.get(&key);
    let input = match model {
        Some(edit) => text_input(edit, style),
        None => El::text_input_owned(TextEdit::new(raw), style),
    };
    let hint = if note {
        s.tr("Add a note…", "添加备注…")
    } else if active {
        s.tr("Write something…", "记点什么…")
    } else {
        ""
    };
    let bind: Rc<str> = id.into();
    let activate = bind.clone();
    let update = bind.clone();
    let press = bind.clone();
    let submit = bind.clone();
    let input = input
        .key(key.clone())
        .label(if note { s.tr("Note", "备注") } else { s.tr("Capture item", "录入条目") })
        .placeholder(hint, p.faint)
        .w_full()
        .min_h(style.line_height)
        .color(if item.completed {
            p.faint
        } else if note {
            p.muted
        } else {
            p.text
        })
        .caret_color(p.accent)
        .return_inserts_newline(note)
        .on_edit_opt(move |s: &mut State| {
            let edit = draft(s, epoch)?.bind_field(&bind, note)?;
            source(edit);
            Some(edit)
        })
        .on_focus_change(move |s: &mut State, focused, tx| {
            if focused && let Some(d) = draft(s, epoch) {
                d.activate(&activate, note);
                refresh(d, tx);
                tx.scroll_into_view(key.clone());
            }
        })
        .on_input_selection(move |s: &mut State, tx: &mut Tx| {
            if let Some(d) = draft(s, epoch) {
                d.selection_changed(tx);
            }
        })
        .on_input_copy(move |s: &mut State, cut, tx| draft(s, epoch)?.copy_field(cut, tx))
        .on_input_paste(move |s: &mut State, content, tx| {
            if let Some(handled) = super::images::paste(s, epoch, content, tx) {
                return handled;
            }
            let Some(d) = draft(s, epoch) else { return false };
            let handled = d.paste_field(content, tx);
            if handled {
                refresh(d, tx);
            }
            handled
        })
        .on_input_change(move |s: &mut State, tx: &mut Tx| {
            if let Some(d) = draft(s, epoch) {
                changed(d, &update, note, tx);
            }
        })
        .on_input_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| {
            let Some(d) = draft(s, epoch) else { return false };
            // Selection across draft rows and paging are not notebook actions.
            if matches!(event.key, Key::Escape | Key::PageUp | Key::PageDown)
                || event.mods.shift && matches!(event.key, Key::Up | Key::Down)
            {
                return false;
            }
            let handled = d.on_field_key(&press, note, event, tx);
            if handled {
                refresh(d, tx);
            }
            handled
        })
        .on_submit(move |s: &mut State, tx: &mut Tx| {
            if let Some(d) = draft(s, epoch)
                && !d.fields.values().any(TextEdit::is_composing)
            {
                if note {
                    d.focus(&submit, false, None, tx);
                } else {
                    d.enter(&submit, tx);
                }
                refresh(d, tx);
            }
        });
    if item.kind != "code"
        && active
        && let Some(edit) = model
    {
        crate::markup::live(d, input, edit, p, item.completed)
    } else {
        input
    }
}

fn marker(s: &State, item: &RowView, p: Palette) -> El {
    let base = el().w(26.).h(28.).center();
    if item.kind == "todo" {
        let epoch = s.capture.epoch;
        let id = item.id.clone();
        base.key(format!("capture-done-{id}"))
            .role("checkbox")
            .label(s.tr("Toggle task", "切换待办状态"))
            .checked(item.completed)
            .cursor(rune::Cursor::Pointer)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1., p.accent)
            .child(checkbox(p, item.completed, s.prefs.font_size))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if let Some(d) = draft(s, epoch)
                    && !d.fields.values().any(TextEdit::is_composing)
                {
                    d.toggle_completed(&id, tx);
                    refresh(d, tx);
                }
            })
    } else if item.kind == "numbered" {
        base.child(text(format!("{}.", item.number)).font(font(14., 460.)).color(p.muted))
    } else {
        base.child(el().size(6., 6.).radius(3.).fill(p.muted))
    }
}

pub(super) fn view(s: &State, p: Palette, width: f32) -> El {
    let Some(d) = s.capture.draft.as_deref() else { return el() };
    let mut body = col().w_full().gap(4.).pl(9.).pr(16.).py(8.);
    for item in &d.rows {
        let indent = (f32::from(item.depth) * 21.).min((width * 0.4).max(0.));
        let mut content = col().w(0.).grow(1.).min_w(0.).gap(2.);
        if let Some(info) = &item.image {
            content = content.child(crate::picture::picture(s, &item.id, info, p, (width - indent - 60.).min(300.)));
        }
        content = content.child(input(s, d, item, false, p));
        if !item.note.is_empty() || d.note_mode && d.editing.as_ref() == Some(&item.id) {
            content = content.child(input(s, d, item, true, p));
        }
        body = body.child(row().key(format!("capture-row-{}", item.id)).w_full().pl(indent).child(marker(s, item, p)).child(content));
    }
    body
}
