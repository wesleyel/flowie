//! The phone uses the header slot even while the software keyboard is up.
//! Keep hit targets stable as the caret moves, undo becomes available or the IME opens.
use crate::{
    State,
    chrome::{Metrics, action},
    overlays::Panel,
    styles::{Palette, font, icon},
};
use rune::{Color, El, TextEdit, Tx, el, row, text};

#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) mod back;
#[cfg(test)]
mod tests;

const TARGET: f32 = 44.;
const EDGE: f32 = 6.;
const FULL_BATCH: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Count,
    Outdent,
    Indent,
    Up,
    Down,
    Todo,
    Complete,
    Note,
    Undo,
    Redo,
    Copy,
    Duplicate,
    Delete,
    More,
    Done,
}

struct Layout {
    tools: Vec<Tool>,
    width: f32,
    paged: bool,
}

// All partial layouts keep the two direction controls together. On narrow
// phones the row menu provides both move actions and the block format menu.
// The selection counter switches between the two sets of batch commands.
fn layout(width: f32, batch: bool, more: bool) -> Layout {
    use Tool::*;
    let available = (width - 2. * EDGE).max(0.);
    let slots = (available / TARGET).floor() as usize;
    let paged = batch && slots < FULL_BATCH;
    let mut tools = Vec::with_capacity(12);
    if paged && more {
        tools.extend([Count, Up, Down, Todo, Duplicate, Undo]);
    } else {
        if batch {
            tools.push(Count);
        }
        tools.extend([Outdent, Indent]);
        if slots >= if batch { FULL_BATCH } else { 10 } {
            tools.extend([Up, Down]);
        }
        if slots >= if batch { 10 } else { 8 } {
            tools.push(Todo);
        }
        tools.push(Complete);
        if batch {
            tools.push(Copy);
            if slots >= 8 {
                tools.push(Duplicate);
            }
            if slots >= 9 {
                tools.push(Undo);
            }
            tools.push(Delete);
        } else {
            tools.extend([Note, Undo]);
            if slots >= 11 {
                tools.push(Redo);
            }
            tools.push(More);
        }
    }
    tools.push(Done);
    // Rounding down keeps the row inside the safe area at fractional scales.
    let width = (available / tools.len() as f32).floor().min(60.);
    Layout { tools, width, paged }
}

fn composing(s: &State) -> bool {
    s.fields.values().any(TextEdit::is_composing)
}

fn toggle_tasks(s: &mut State, tx: &mut Tx) {
    // Never replace image blocks. A mixed selection becomes a to-do list.
    let mut ids = Vec::new();
    let mut tasks = true;
    for row in &s.rows {
        if s.selected.contains(&row.id) {
            if row.kind == "image" {
                return;
            }
            tasks &= row.kind == "todo";
            ids.push(row.id.clone());
        }
    }
    if !ids.is_empty() {
        let result = s.doc.set_kind_many(&ids, if tasks { "bullet" } else { "todo" });
        s.finish_edit(result, tx);
    }
}

fn perform(s: &mut State, tool: Tool, tx: &mut Tx) {
    use Tool::*;
    // Recheck at delivery. A Chinese composition can start after layout but before release.
    if composing(s) || s.blocked || s.overlay.visible() || s.sidebar.calendar.is_some() || s.drawer {
        return;
    }
    if tool == Done {
        s.selected.clear();
        s.selection_anchor = None;
        s.settle();
        tx.blur();
        return;
    }
    if !s.selected.is_empty() {
        let more = s.touch_more;
        match tool {
            Count => {
                s.touch_more = !more;
                return;
            }
            Todo => toggle_tasks(s, tx),
            Undo => s.undo(tx),
            _ => s.selected_action(
                match tool {
                    Outdent => "outdent",
                    Indent => "indent",
                    Up => "up",
                    Down => "down",
                    Complete => "complete",
                    Copy => "copy",
                    Duplicate => "duplicate",
                    Delete => "delete",
                    _ => return,
                },
                tx,
            ),
        }
        // State::finish_edit settles the selection's fields. Keep this page for
        // repeated moves and undo without making the user reopen the controls.
        s.touch_more = more && !s.selected.is_empty();
        return;
    }
    let Some(id) = s.editing.clone() else { return };
    let Some(&index) = s.row_by_id.get(&id) else { return };
    match tool {
        Outdent | Indent => s.indent(&id, tool == Outdent, tx),
        Up | Down => s.move_row(&id, tool == Down, tx),
        Todo => {
            let kind = match s.rows[index].kind.as_str() {
                "image" => return,
                "todo" => "bullet",
                _ => "todo",
            };
            s.set_kind(&id, kind, tx);
        }
        Complete => s.toggle_completed(&id, tx),
        Note => s.edit_note(&id, tx),
        Undo => s.undo(tx),
        Redo => s.redo(tx),
        More => s.open(Panel::Row(id), tx),
        _ => {}
    }
}

fn counter(s: &State, p: Palette, layout: &Layout) -> El {
    let selected = s.selected.len();
    let mut label = if s.prefs.zh { format!("已选 {selected} 条") } else { format!("{selected} selected") };
    let short = if selected > 99 && layout.width < 56. {
        "99+".into()
    } else if selected > 999 {
        "999+".into()
    } else {
        selected.to_string()
    };
    let mut badge = row()
        .center()
        .gap(1.)
        .radius(10.)
        .size(layout.width - 4., 32.)
        .fill(p.tint)
        .child(text(short).font(font(13., 620.)).color(p.accent));
    let control = el().size(layout.width, TARGET).center().radius(11.);
    if !layout.paged {
        return control.key("toolbar-count").role("status").label(label).child(badge);
    }
    let (help, glyph) = if s.touch_more {
        (s.tr("Show primary actions", "返回常用操作"), "chevron-left")
    } else {
        (s.tr("More selection actions", "更多批量操作"), "chevron-right")
    };
    label.push_str(" · ");
    label.push_str(help);
    badge = badge.child(icon(glyph, 12., p.accent));
    action(control.key("toolbar-more"), &label, p)
        .checked(s.touch_more)
        .child(badge)
        .on_press(|s: &mut State, tx: &mut Tx| perform(s, Tool::Count, tx))
}

pub(crate) fn toolbar(s: &State, p: Palette, m: Metrics) -> El {
    use Tool::*;
    let batch = !s.selected.is_empty();
    let layout = layout(m.width, batch, s.touch_more);
    let active = s.editing.as_ref().and_then(|id| s.row_by_id.get(id)).and_then(|&i| s.rows.get(i));
    let kinds = || s.selected.iter().filter_map(|id| s.row_by_id.get(id)).filter_map(|&i| s.rows.get(i));
    let tasks = if batch { kinds().all(|row| row.kind == "todo") } else { active.is_some_and(|row| row.kind == "todo") };
    let images = if batch { kinds().any(|row| row.kind == "image") } else { active.is_some_and(|row| row.kind == "image") };
    let complete = !batch && active.is_some_and(|row| row.completed);
    let compose = composing(s);
    let task_title = if tasks { s.tr("Turn into bullets", "转为普通条目") } else { s.tr("Turn into to-dos", "转为待办") };
    let mut bar = row()
        .key("editing-tools")
        .role("toolbar")
        .label(if batch { s.tr("Edit selection", "批量编辑") } else { s.tr("Edit outline", "编辑大纲") })
        .w_full()
        .h(52.)
        .center()
        .fill(p.paper)
        .keeps_text_selection()
        .preserve_focus_on_press(true);
    for &tool in &layout.tools {
        if tool == Count {
            bar = bar.child(counter(s, p, &layout));
            continue;
        }
        let (suffix, glyph, title) = match tool {
            Count => unreachable!(),
            Outdent => ("outdent", "list-indent-decrease", s.tr("Outdent", "减少缩进")),
            Indent => ("indent", "list-indent-increase", s.tr("Indent", "增加缩进")),
            Up => ("up", "arrow-up", s.tr("Move up", "上移")),
            Down => ("down", "arrow-down", s.tr("Move down", "下移")),
            Todo => ("todo", "list-checks", task_title),
            Complete => (
                "complete",
                "square-check",
                if batch {
                    s.tr("Toggle done", "切换完成状态")
                } else if complete {
                    s.tr("Mark incomplete", "标为未完成")
                } else {
                    s.tr("Mark complete", "标为已完成")
                },
            ),
            Note => (
                "note",
                "message-square-plus",
                if s.note_mode { s.tr("Back to item text", "返回条目正文") } else { s.tr("Edit note", "编辑备注") },
            ),
            Undo => ("undo", "undo-2", s.tr("Undo", "撤销")),
            Redo => ("redo", "redo-2", s.tr("Redo", "重做")),
            Copy => ("copy", "copy", s.tr("Copy", "复制")),
            Duplicate => ("duplicate", "copy-plus", s.tr("Duplicate", "创建副本")),
            Delete => ("delete", "trash-2", s.tr("Move to Trash", "移至回收站")),
            More => ("more", "more", s.tr("Item actions", "条目操作")),
            Done if batch => ("done", "x", s.tr("Clear selection", "取消选择")),
            Done => ("done", "check", s.tr("Finish editing", "结束输入")),
        };
        let key = if tool == More { format!("row-more-{}", s.editing.as_deref().unwrap_or_default()) } else { format!("toolbar-{suffix}") };
        let checked = match tool {
            Note => Some(s.note_mode),
            Todo => Some(tasks),
            Complete if !batch => Some(complete),
            _ => None,
        };
        let disabled = compose
            || match tool {
                Undo => !s.doc.can_undo(),
                Redo => !s.doc.can_redo(),
                Todo => images,
                _ => false,
            };
        let highlighted = checked == Some(true);
        let done = tool == Done && !batch;
        let color = if done {
            if p.dark { p.paper } else { Color::WHITE }
        } else if tool == Delete {
            p.danger
        } else if highlighted || tool == Done {
            p.accent
        } else {
            p.muted
        };
        let mut face = el().size(34., 34.).center().radius(if done { 17. } else { 10. });
        if done {
            face = face.fill(p.accent);
        } else if highlighted || tool == Done {
            face = face.fill(p.tint);
        }
        let mut button = action(el().key(key).size(layout.width, TARGET).center().radius(11.), title, p)
            .preserve_focus_on_press(true)
            .disabled(disabled)
            .opacity(if disabled { 0.4 } else { 1. })
            .on_press(move |s: &mut State, tx: &mut Tx| perform(s, tool, tx))
            .child(face.child(icon(glyph, 19., color)));
        if let Some(value) = checked {
            button = button.checked(value);
        }
        if tool == Complete && !batch && !images && !layout.tools.contains(&Todo) {
            // On 320–363 pt screens the same command is also in More → Format.
            let help = if s.prefs.zh {
                format!("{title} · 长按{task_title}")
            } else {
                format!("{title} · Hold to {}", task_title.to_lowercase())
            };
            button = button.help(help).on_long_press(|s: &mut State, _, tx: &mut Tx| perform(s, Todo, tx));
        }
        bar = bar.child(button);
    }
    bar.child(el().pin(Some(12.), None, Some(12.), Some(0.)).h(1.).fill(p.line))
}
