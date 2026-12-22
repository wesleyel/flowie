//! One modal, with a fixed destination and action row. The editor alone
//! scrolls as the draft grows or a software keyboard occupies the window.
use std::collections::HashSet;

use flowie_core::markup::plain_text;
use rune::{Chord, ChordKey, ChordMod, Cursor, El, Key, KeyEvent, ScrollSpec, col, el, row, text};

use super::{CaptureTarget, Mode, ROOT, State, Tx, choose, clear, dismiss, editor, pick, submit, valid};
use crate::{
    overlays::Action,
    styles::{CONTROL_RADIUS, Palette, font, icon},
};

fn choice_key(target: CaptureTarget) -> String {
    match target {
        CaptureTarget::TodayJournal => "capture-today".into(),
        CaptureTarget::Parent(ROOT) => "capture-home".into(),
        CaptureTarget::Parent(id) => format!("capture-star-{id}"),
    }
}

pub(super) fn focus_choice(target: CaptureTarget, tx: &mut Tx) {
    let key = choice_key(target);
    tx.focus(key.clone(), true);
    tx.scroll_into_view(key);
}

fn choices(s: &State) -> Vec<CaptureTarget> {
    let tree = &s.doc.ws.tree;
    let mut seen = HashSet::from([ROOT]);
    let mut targets = vec![CaptureTarget::TodayJournal, CaptureTarget::Parent(ROOT)];
    for id in tree.starred() {
        let source = tree.source(id);
        if tree.contains(source) && seen.insert(source) {
            targets.push(CaptureTarget::Parent(source));
        }
    }
    // Removing a star does not move an established draft to a different page.
    if let CaptureTarget::Parent(id) = s.capture.target
        && valid(s, s.capture.target)
        && seen.insert(id)
    {
        targets.push(s.capture.target);
    }
    targets
}

fn destination(s: &State, target: CaptureTarget) -> (&'static str, String) {
    match target {
        CaptureTarget::TodayJournal => ("calendar", s.tr("Today’s journal", "今日日记").into()),
        CaptureTarget::Parent(ROOT) => ("house", s.tr("Home", "首页").into()),
        CaptureTarget::Parent(id) => {
            let Some(node) = s.doc.ws.tree.get(id) else { return ("star", s.tr("Deleted item", "原位置已删除").into()) };
            let name = plain_text(node.text.lines().next().unwrap_or(""));
            ("star", if name.trim().is_empty() { s.tr("Untitled", "未命名").into() } else { name })
        }
    }
}

fn picker_key(s: &mut State, current: CaptureTarget, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !event.mods.is_empty() || !matches!(event.key, Key::Up | Key::Down | Key::Home | Key::End) {
        return false;
    }
    let targets = choices(s);
    let at = targets
        .iter()
        .position(|&v| Some(choice_key(v).as_str()) == tx.focused())
        .or_else(|| targets.iter().position(|&v| v == current))
        .unwrap_or(0);
    let next = match event.key {
        Key::Home => 0,
        Key::End => targets.len() - 1,
        Key::Up => at.saturating_sub(1),
        _ => (at + 1).min(targets.len() - 1),
    };
    s.capture.mode = Mode::Pick(targets[next]);
    focus_choice(targets[next], tx);
    true
}

fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    use ChordKey::{Backspace, Char, Enter};
    use ChordMod::{Primary, Shift};
    if s.capture.composing() || tx.key_modifier_state().alt_graph() {
        return false;
    }
    let epoch = s.capture.epoch;
    let primary = |key| Chord::new(key).with(Primary);
    if Action::from_event(s, event, tx) == Some(Action::QuickCapture) {
        if !tx.key_repeat() {
            super::open(s, tx);
        }
        return true;
    }
    if primary(Char('l')).matches_tx(event, tx) {
        if !tx.key_repeat() {
            pick(s, epoch, tx);
        }
        return true;
    }
    match s.capture.mode {
        Mode::Pick(current) => return picker_key(s, current, event, tx),
        Mode::Clear => return false,
        Mode::Write => {}
    }
    if primary(Enter).matches_tx(event, tx) || primary(Enter).with(Shift).matches_tx(event, tx) {
        if !tx.key_repeat() {
            submit(s, epoch, event.mods.shift, tx);
        }
        return true;
    }
    if primary(Backspace).matches_tx(event, tx) {
        if !tx.key_repeat() {
            clear(s, epoch, tx);
        }
        return true;
    }
    if !tx.text_focused() && !matches!(event.key, Key::Command('z' | 'y')) {
        return false;
    }
    if let Some(action) = Action::from_event(s, event, tx) {
        if action == Action::Note {
            // Alt+Enter may split the current selection into a note.
            return false;
        }
        return editor::run(s, epoch, action, tx);
    }
    false
}

fn button(key: impl Into<String>, title: &str, p: Palette) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(title.to_string())
        .help(title.to_string())
        .center()
        .gap(6.)
        .h(44.)
        .min_w(0.)
        .radius(CONTROL_RADIUS)
        .cursor(Cursor::Pointer)
        .tab_always(true)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -2., p.accent)
        .hover_fill(p.hover)
        .press_fill(p.selected)
}

fn header(s: &State, p: Palette, width: f32) -> El {
    let epoch = s.capture.epoch;
    let mut header = row().w_full().center_y().h(46.).px(6.).gap(4.);
    if s.capture.mode == Mode::Write {
        let (glyph, label) = destination(s, s.capture.target);
        if width >= 440. {
            header = header.child(text(s.tr("Quick capture", "快捷录入")).font(font(16., 610.)).color(p.text).ml(10.));
        }
        header = header
            .child(
                button("capture-destination", &label, p)
                    .w(0.)
                    .grow(1.)
                    .px(8.)
                    .disabled(s.capture.busy() || s.capture.recorded.is_some())
                    .child(icon(glyph, 15., p.muted))
                    .child(text(label).font(font(14., 510.)).color(p.muted).min_w(0.).shrink().truncate())
                    .child(icon("chevron-down", 14., p.muted))
                    .on_press(move |s: &mut State, tx: &mut Tx| pick(s, epoch, tx)),
            )
            .child(
                button("capture-clear", s.tr("Clear draft", "清空草稿"), p)
                    .w(44.)
                    .disabled(s.capture.busy() || s.capture.recorded.is_some())
                    .child(icon("trash-2", 16., p.muted))
                    .on_press(move |s: &mut State, tx: &mut Tx| clear(s, epoch, tx)),
            );
    } else {
        let label = if s.capture.mode == Mode::Clear { s.tr("Clear draft?", "清空草稿？") } else { s.tr("Save to", "保存到") };
        header = header.child(text(label).font(font(16., 600.)).color(p.text).ml(12.).grow(1.).truncate());
    }
    let title =
        if s.capture.mode == Mode::Write { s.tr("Keep draft and close", "保留草稿并关闭") } else { s.tr("Cancel", "取消") };
    header.child(button("capture-close", title, p).w(44.).child(icon("x", 17., p.muted)).on_press(dismiss))
}

fn destinations(s: &State, p: Palette) -> El {
    let epoch = s.capture.epoch;
    let mut list = col().w_full().px(6.);
    for target in choices(s) {
        let (glyph, title) = destination(s, target);
        let selected = target == s.capture.target;
        let key = choice_key(target);
        let item = button(key.clone(), &title, p)
            .role("radio")
            .checked(selected)
            .w_full()
            .px(12.)
            .child(icon(glyph, 16., p.muted))
            .child(text(title).font(font(15., 510.)).color(p.text).w(0.).grow(1.).truncate())
            .child(icon("check", 16., p.accent).opacity(if selected { 1. } else { 0. }))
            .on_focus_change(move |_: &mut State, focused, tx| {
                if focused {
                    tx.scroll_into_view(key.clone())
                }
            })
            .on_press(move |s: &mut State, tx: &mut Tx| choose(s, epoch, target, tx));
        list = list.child(item);
    }
    list
}

fn confirm_clear(s: &State, p: Palette) -> El {
    let epoch = s.capture.epoch;
    let cancel = s.tr("Cancel", "取消");
    let delete = s.tr("Clear draft", "清空草稿");
    row()
        .w_full()
        .gap(6.)
        .px(8.)
        .pb(6.)
        .child(
            button("capture-cancel-clear", cancel, p)
                .w(0.)
                .grow(1.)
                .child(text(cancel).font(font(15., 520.)).color(p.text))
                .on_press(dismiss),
        )
        .child(
            button("capture-confirm-clear", delete, p)
                .w(0.)
                .grow(1.)
                .fill(p.danger.alpha(0.1))
                .child(text(delete).font(font(15., 570.)).color(p.danger))
                .on_press(move |s: &mut State, tx: &mut Tx| clear(s, epoch, tx)),
        )
}

fn tools(s: &State, p: Palette, width: f32) -> El {
    let epoch = s.capture.epoch;
    let enabled = !s.capture.composing() && s.capture.recorded.is_none();
    let mut bar = row().w_full().h(50.).px(6.).center_y().gap(1.);
    let task = s
        .capture
        .draft
        .as_ref()
        .is_some_and(|d| d.editing.as_ref().and_then(|id| d.row_by_id.get(id)).is_some_and(|&i| d.rows[i].kind == "todo"));
    for (key, label, glyph, action) in [
        ("capture-outdent", s.tr("Outdent", "减少缩进"), "list-indent-decrease", Action::Outdent),
        ("capture-indent", s.tr("Indent", "增加缩进"), "list-indent-increase", Action::Indent),
        ("capture-task", s.tr("Toggle task", "切换待办"), "square-check", Action::Kind(if task { "bullet" } else { "todo" })),
        ("capture-note", s.tr("Edit note", "编辑备注"), "sticky-note", Action::Note),
        ("capture-undo", s.tr("Undo", "撤销"), "undo-2", Action::Undo),
        ("capture-redo", s.tr("Redo", "重做"), "redo-2", Action::Redo),
    ] {
        if width < 510. && matches!(action, Action::Undo | Action::Redo) {
            continue;
        }
        let available = enabled && s.capture.draft.as_deref().is_some_and(|d| action.available(d));
        bar = bar.child(
            button(key, label, p)
                .w(((width - 123.) / 4.).clamp(30., 44.))
                .shrink()
                .disabled(!available)
                .opacity(if available { 1. } else { 0.45 })
                .child(icon(glyph, 17., if task && key == "capture-task" { p.accent } else { p.muted }))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    editor::run(s, epoch, action, tx);
                }),
        );
    }
    let save = if s.capture.recorded.is_some() { s.tr("Retry", "重试") } else { s.tr("Save", "保存") };
    let open = s.tr("Save and open", "保存并打开");
    let can_save = !s.capture.busy() && s.capture.has_items();
    let secondary = if width < 412. {
        button("capture-open", open, p).w(44.).child(icon("arrow-right", 17., p.muted))
    } else {
        button("capture-open", open, p).px(10.).child(text(open).font(font(14., 490.)).color(p.muted))
    };
    bar.child(el().grow(1.))
        .child(
            secondary
                .disabled(!can_save)
                .opacity(if can_save { 1. } else { 0.45 })
                .on_press(move |s: &mut State, tx: &mut Tx| submit(s, epoch, true, tx)),
        )
        .child(
            button("capture-save", save, p)
                .px(12.)
                .fill(p.tint)
                .disabled(!can_save)
                .opacity(if can_save { 1. } else { 0.5 })
                .child(text(save).font(font(15., 610.)).color(p.accent))
                .on_press(move |s: &mut State, tx: &mut Tx| submit(s, epoch, false, tx)),
        )
}

pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32) -> El {
    let title = s.tr("Quick capture", "快捷录入");
    let panel = p
        .floating(col(), true)
        .key("capture-dialog")
        .role("dialog")
        .label(title)
        .w(width)
        .h(height.min(346.))
        .modal_tx(true, dismiss)
        .on_escape(dismiss);
    if s.capture.document != s.doc.ws.tree.instance_id() {
        let message = s.tr("This notebook changed. Close and reopen Quick Capture.", "笔记库已切换，请重新打开快捷录入。");
        let close = s.tr("Close", "关闭");
        return panel
            .padding(14.)
            .child(text(message).font(font(15., 440.)).color(p.text).w_full().wrap())
            .child(button("capture-close", close, p).child(text(close).font(font(15., 570.)).color(p.accent)).on_press(dismiss));
    }
    let mut panel = panel.on_key_preview(key).child(header(s, p, width));
    let mut scroll = col().key("capture-scroll").w_full().grow(1.).shrink().min_h(0.).scroll(ScrollSpec::default());
    let draft_error = s.capture.draft.as_deref().and_then(|d| d.error.as_deref());
    if s.capture.image.is_some() {
        let saving = s.tr("Adding images…", "正在添加图片…");
        scroll = scroll.child(text(saving).role("status").font(font(14., 450.)).color(p.muted).px(16.));
    }
    if let Some(error) = s.capture.notice.as_deref().or(draft_error) {
        scroll = scroll.child(text(error.to_string()).role("alert").font(font(14., 460.)).color(p.danger).w_full().px(16.).wrap());
    }
    match s.capture.mode {
        Mode::Write => {
            if s.capture.recorded.is_some() {
                let hint = s.tr(
                    "The items are in your outline. Retry saving without adding them again.",
                    "条目已在大纲中，重试只会保存，不会重复添加。",
                );
                scroll = scroll.child(text(hint).font(font(14., 430.)).color(p.text).px(16.).w_full().wrap());
            } else {
                scroll = scroll.child(editor::view(s, p, width));
            }
            panel = panel.child(scroll).child(tools(s, p, width));
        }
        Mode::Pick(_) => panel = panel.child(scroll.child(destinations(s, p))),
        Mode::Clear => {
            let hint = s.tr("This permanently removes the unsaved draft.", "这会永久删除尚未保存的草稿。");
            panel = panel
                .child(scroll.child(text(hint).font(font(15., 440.)).color(p.text).px(16.).w_full().wrap()))
                .child(confirm_clear(s, p));
        }
    }
    panel
}
