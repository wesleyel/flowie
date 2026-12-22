//! This draft never enters the document or MCP responses until saved.
use super::{El, Palette, State, Tx, clickable, col, icon, label, notebook, row};
use crate::styles::{CONTROL_RADIUS, font};
use flowie_agent::mcp::MAX_AGENT_INSTRUCTIONS_CHARS as LIMIT;
use rune::{Key, TextEdit, text_input};

#[cfg(test)]
mod tests;

const EDIT: &str = "mcp-edit-instructions";
const FIELD: &str = "mcp-instructions";

fn open(s: &mut State, tx: &mut Tx) {
    if !s.overlay.appearance_open() || notebook(s).is_none() {
        return;
    }
    let text = &s.prefs.agent.instructions;
    let mut edit = TextEdit::new(text);
    edit.set_caret(text.len());
    s.overlay.mcp_draft = Some(edit);
    tx.instant();
    tx.focus(FIELD, false);
    tx.scroll_into_view("mcp-guidance");
}

pub(in crate::overlays) fn cancel(s: &mut State, tx: &mut Tx) -> bool {
    let Some(draft) = s.overlay.mcp_draft.as_ref() else { return false };
    if !draft.is_composing() {
        s.overlay.mcp_draft = None;
        tx.instant();
        tx.focus(EDIT, true);
    }
    true
}

fn save(s: &mut State, tx: &mut Tx) {
    let Some(draft) = s.overlay.mcp_draft.as_ref() else { return };
    if !s.overlay.appearance_open() || draft.is_composing() || notebook(s).is_none() || draft.text.chars().count() > LIMIT {
        return;
    }
    let text = draft.text.trim().to_owned();
    // Do not publish edited instructions if the local save fails.
    if text != s.prefs.agent.instructions {
        let old = std::mem::replace(&mut s.prefs.agent.instructions, text);
        if let Err(error) = s.store.save_prefs(&s.prefs) {
            s.prefs.agent.instructions = old;
            s.error = Some(error);
            return;
        }
    }
    cancel(s, tx);
}

pub(super) fn control(s: &State, p: Palette, narrow: bool) -> El {
    let title = s.tr("Notebook instructions", "笔记库指令");
    let h = if narrow { 44. } else { 34. };
    let button = |key: &'static str, caption: &'static str| {
        row().key(key).role("button").label(caption).h(h).center_y().gap(6.).px(7.).radius(CONTROL_RADIUS)
    };
    let Some(draft) = &s.overlay.mcp_draft else {
        let status = if s.prefs.agent.instructions.is_empty() { s.tr("Add", "添加") } else { s.tr("Edit", "编辑") };
        return clickable(button(EDIT, title).w_full(), p)
            .child(icon("notebook-pen", 16., p.muted))
            .child(label(title, 14., 460., p.text).min_w(0.).grow(1.).truncate())
            .child(label(status, 13., 470., p.accent))
            .on_press(open);
    };
    let count = draft.text.chars().count();
    let ok = count <= LIMIT && !draft.is_composing();
    let save_title = s.tr("Save", "保存");
    let discard = s.tr("Cancel", "取消");
    let mut submit = button("mcp-save-instructions", save_title);
    if ok {
        submit = clickable(submit, p).on_press(save);
    } else {
        submit = submit.disabled(true);
    }
    let input = text_input(draft, font(14., 430.))
        .key(FIELD)
        .label(title)
        .w_full()
        .min_h(90.)
        .max_h(156.)
        .px(9.)
        .py(7.)
        .color(p.text)
        .caret(p.accent, p.tint)
        .return_inserts_newline(true)
        .placeholder(s.tr("For example, keep new tasks under Inbox", "例如，把新任务放进收件箱"), p.muted)
        .border(1., if count > LIMIT { p.danger } else { p.line })
        .radius(CONTROL_RADIUS)
        .on_edit_opt(|s: &mut State| s.overlay.mcp_draft.as_mut())
        .on_input_key(|s: &mut State, e, _| {
            s.overlay.mcp_draft.as_ref().and_then(|draft| crate::edit::composing_key(draft, e)).unwrap_or(false)
        });
    col()
        .key("mcp-guidance")
        .w_full()
        .gap(5.)
        .instant_changes()
        .on_key_preview(|s: &mut State, e, tx| {
            if tx.focused() == Some(FIELD)
                && e.key == Key::Enter
                && e.mods.cmd
                && !e.mods.shift
                && !e.mods.alt
                && s.overlay.mcp_draft.as_ref().is_some_and(|draft| !draft.is_composing())
            {
                save(s, tx);
                return true;
            }
            false
        })
        .child(label(title, 14., 510., p.text).pl(4.))
        .child(
            label(
                s.tr(
                    "Saved on this device. Local assistants can read these instructions when access is on. Leave blank to remove them.",
                    "仅保存在本机。允许访问后，本机助手可读取这些指令。清空并保存即可移除。",
                ),
                13.,
                410.,
                p.muted,
            )
            .w_full()
            .px(4.)
            .wrap_anywhere(),
        )
        .child(input)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(4.)
                .child(
                    label(format!("{count} / {LIMIT}"), 12., 450., if count > LIMIT { p.danger } else { p.muted })
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(clickable(button("mcp-cancel-instructions", discard), p).child(label(discard, 14., 460., p.muted)).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        cancel(s, tx);
                    },
                ))
                .child(submit.child(label(save_title, 14., 540., if ok { p.accent } else { p.muted }))),
        )
}
