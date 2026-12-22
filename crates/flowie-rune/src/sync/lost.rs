//! Local conflict copies remain accessible even without a configured server.
//! Only the visible copy is retained. Re-resolve it before applying an action:
//! sync can append versions and removing another copy can shift every index.
use std::sync::Arc;

use flowie_core::ROOT;
use flowie_doc::LostCopy;
use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row};

use super::{
    close, composing,
    dialog::{button, line},
};
use crate::{
    State,
    styles::{Palette, icon},
};

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;

#[derive(Clone)]
pub(super) struct Review {
    document: u64,
    slot: usize,
    copy: Arc<LostCopy>,
    confirming: bool,
    failed: bool,
}

impl Review {
    fn index(&self, s: &State) -> Option<usize> {
        if self.document != s.doc.ws.tree.instance_id() {
            return None;
        }
        let copies = s.doc.ws.sync.lost();
        // Identical versions may have been recorded in the same millisecond.
        // Prefer the original slot only while its full contents still match.
        if copies.get(self.slot) == Some(self.copy.as_ref()) {
            return Some(self.slot);
        }
        copies.iter().rposition(|copy| copy == self.copy.as_ref())
    }
}

fn show(s: &mut State, review: Review, tx: &mut Tx) {
    tx.instant();
    tx.focus(if review.confirming { "sync-copy-cancel" } else { "sync-copy-back" }, true);
    tx.scroll_to_instant("sync-copy-scroll", 0., 0.);
    s.sync.review = Some(Arc::new(review));
}

fn select(s: &mut State, index: usize, tx: &mut Tx) {
    let Some(copy) = s.doc.ws.sync.lost().get(index) else { return };
    let review =
        Review { document: s.doc.ws.tree.instance_id(), slot: index, copy: Arc::new(copy.clone()), confirming: false, failed: false };
    show(s, review, tx);
}

fn leave(s: &mut State, tx: &mut Tx) {
    s.sync.review = None;
    tx.instant();
    tx.scroll_to_instant("sync-scroll", 0., 0.);
    tx.focus(if s.doc.ws.sync.lost().is_empty() { "sync-close" } else { "sync-copies" }, true);
}

pub(super) fn back(s: &mut State, tx: &mut Tx) {
    let Some(review) = &s.sync.review else { return };
    if review.confirming {
        show(s, Review { confirming: false, failed: false, ..(**review).clone() }, tx);
    } else {
        leave(s, tx);
    }
}

fn ready(s: &State) -> bool {
    !s.blocked
        && !composing(s)
        && s.math.is_none()
        && s.find.is_none()
        && s.lifting.is_none()
        && s.editing.as_deref().is_none_or(|id| {
            let field = s.field_key.as_ref().and_then(|key| s.fields.get(key));
            field.is_some_and(|edit| s.raw(id, s.note_mode) == Some(edit.text.as_str()))
        })
}

#[derive(Clone, Copy)]
enum Action {
    Newer,
    Older,
    Restore,
    Ask,
    Dismiss,
}

fn apply(s: &mut State, review: &Arc<Review>, action: Action, tx: &mut Tx) {
    // Each navigation and confirmation gets a new ticket. A press from a
    // previous page (or the same copy reopened later) has no authority.
    if !s.sync.visible || !s.sync.review.as_ref().is_some_and(|r| Arc::ptr_eq(r, review)) {
        return;
    }
    let Some(index) = review.index(s) else { return };
    match (action, review.confirming) {
        (Action::Newer, false) => return select(s, index + 1, tx),
        (Action::Older, false) if index > 0 => return select(s, index - 1, tx),
        (Action::Ask, false) => return show(s, Review { confirming: true, failed: false, ..(**review).clone() }, tx),
        (Action::Restore, false) | (Action::Dismiss, true) if ready(s) => {}
        _ => return,
    }
    if s.doc.flush().is_err() {
        return show(s, Review { failed: true, ..(**review).clone() }, tx);
    }

    if review.confirming {
        if !s.doc.dismiss_lost(index as u32) {
            return;
        }
        s.persist();
        let count = s.doc.ws.sync.lost().len();
        if count == 0 {
            leave(s, tx);
        } else {
            select(s, index.saturating_sub(1).min(count - 1), tx);
        }
        return;
    }

    // End the held edit first. A remote deletion or move may have changed
    // the destination. Outline creates a new sibling or falls back to Home.
    s.settle();
    let Some(index) = review.index(s) else { return };
    let Some(focus) = s.doc.restore_lost(index as u32).focus else { return };
    close(s, tx);
    tx.instant();
    s.clear_selection();
    s.refresh(true);
    if !s.row_by_id.contains_key(&focus.id) || s.trash || !s.filter.is_empty() {
        let tree = &s.doc.ws.tree;
        let parent = focus.id.parse().ok().map(|id| tree.parent(id)).filter(|&id| id != ROOT);
        s.go(parent.map(|id| id.to_string()), tx);
    }
    s.persist();
    s.focus(&focus.id, review.copy.field == "note", None, tx);
    s.undo_notice(s.tr("Restored as a new item", "已恢复为新条目"));
}

pub(super) fn entry(s: &State, p: Palette) -> Option<El> {
    let count = s.doc.ws.sync.lost().len();
    if count == 0 {
        return None;
    }
    let title = s.tr("Conflict copies", "冲突副本");
    Some(
        button("sync-copies", title, p)
            .w_full()
            .px(10.)
            .fill(p.tint)
            .hover_fill(p.selected)
            .child(line(title, 15., 560., p.accent).grow(1.).min_w(0.).truncate())
            .child(line(count.to_string(), 14., 530., p.muted))
            .child(icon("chevron-right", 16., p.muted))
            .on_press(|s: &mut State, tx: &mut Tx| {
                if s.sync.visible
                    && s.sync.review.is_none()
                    && !s.sync.server.is_composing()
                    && !s.sync.token.is_composing()
                    && let Some(index) = s.doc.ws.sync.lost().len().checked_sub(1)
                {
                    select(s, index, tx);
                }
            }),
    )
}

fn pager(s: &State, review: &Arc<Review>, index: usize, p: Palette) -> El {
    let count = s.doc.ws.sync.lost().len();
    let arrow = |key, title, glyph, action, disabled: bool| {
        let ticket = review.clone();
        button(key, title, p)
            .w(44.)
            .hover_fill(p.hover)
            .disabled(disabled)
            .opacity(if disabled { 0.35 } else { 1. })
            .child(icon(glyph, 16., p.text))
            .on_press(move |s: &mut State, tx: &mut Tx| apply(s, &ticket, action, tx))
    };
    row()
        .w_full()
        .center_y()
        .child(arrow("sync-copy-newer", s.tr("Newer", "较新"), "chevron-left", Action::Newer, index + 1 == count))
        .child(row().grow(1.).center().child(line(format!("{} / {count}", count - index), 14., 510., p.muted)))
        .child(arrow("sync-copy-older", s.tr("Older", "较早"), "chevron-right", Action::Older, index == 0))
}

// Keep a very long pasted field out of the dialog's shaping and layout path.
// The shared recovery operation always receives the original, complete copy.
fn excerpt(raw: &str, limit: usize) -> String {
    if let Some((end, _)) = raw.char_indices().nth(limit) { format!("{}…", &raw[..end]) } else { raw.to_owned() }
}

fn preview(s: &State, review: &Review, p: Palette) -> El {
    let copy = &review.copy;
    let note = copy.field == "note";
    let field = if note { s.tr("Note", "备注") } else { s.tr("Text", "正文") };
    let when = chrono::DateTime::from_timestamp_millis(copy.at)
        .map(|dt| format!(" · {}", dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")))
        .unwrap_or_default();
    let source = s.doc.ws.tree.get(copy.id);
    let hint = if review.confirming {
        s.tr(
            "Permanently discard this copy? You can’t undo this. The current item will stay unchanged.",
            "永久忽略这份副本？此操作无法撤销，当前条目不受影响。",
        )
    } else if source.is_none() {
        s.tr("The original item was deleted. Restore adds a new item at the end of Home.", "原条目已删除。恢复会在首页末尾新建一个条目。")
    } else {
        s.tr("Restore adds a new item after the original, keeping the current text.", "恢复会在原条目后新建一个条目，保留当前内容。")
    };
    let mut body = col().w_full().gap(8.);
    if !ready(s) || review.failed {
        let error = if review.failed {
            s.tr("Couldn’t save. The copy is still here.", "保存失败，副本仍在。")
        } else {
            s.tr("Finish editing before changing this copy.", "请先完成当前编辑，再处理副本。")
        };
        body = body.child(line(error, 14., 490., p.danger).role("alert").w_full().wrap());
    }
    let value = if copy.value.is_empty() { s.tr("(empty)", "（空白）").to_string() } else { excerpt(&copy.value, 1200) };
    let preview = if copy.value.chars().nth(1200).is_some() { s.tr(" · Excerpt", " · 节选") } else { "" };
    body = body
        .child(line(hint, 14., 460., if review.confirming { p.danger } else { p.muted }).w_full().wrap())
        .child(line(format!("{field}{when}{preview}"), 13., 550., p.muted).mt(4.).w_full().wrap())
        .child(line(value, 16., 450., p.text).key("sync-copy-value").w_full().wrap());
    if let Some(item) = source {
        let title = s.tr("Current item", "当前条目");
        let text = if item.text.is_empty() { s.tr("Untitled", "未命名").into() } else { excerpt(&item.text, 180) };
        body = body.child(line(title, 13., 550., p.muted).mt(6.)).child(line(text, 15., 430., p.text).w_full().wrap());
        if note && !item.note.is_empty() {
            body = body.child(line(excerpt(&item.note, 180), 14., 430., p.muted).w_full().wrap());
        }
    }
    body
}

fn footer(s: &State, review: &Arc<Review>, p: Palette) -> El {
    let choice =
        |key, name, color| button(key, name, p).w(0.).grow(1.).min_w(0.).hover_fill(p.hover).child(line(name, 15., 560., color).truncate());
    let mut actions = row().w_full().py(6.).px(8.).gap(6.);
    let (key, name, color, action) = if review.confirming {
        actions = actions.child(choice("sync-copy-cancel", s.tr("Cancel", "取消"), p.text).on_press(back));
        ("sync-copy-confirm", s.tr("Discard", "永久忽略"), p.danger, Action::Dismiss)
    } else {
        let ticket = review.clone();
        actions = actions.child(
            choice("sync-copy-ignore", s.tr("Dismiss…", "忽略…"), p.muted)
                .on_press(move |s: &mut State, tx: &mut Tx| apply(s, &ticket, Action::Ask, tx)),
        );
        ("sync-copy-restore", s.tr("Restore", "恢复"), p.accent, Action::Restore)
    };
    let ticket = review.clone();
    let enabled = ready(s);
    actions.child(
        choice(key, name, color)
            .fill(color.alpha(0.10))
            .disabled(!enabled)
            .opacity(if enabled { 1. } else { 0.45 })
            .on_press(move |s: &mut State, tx: &mut Tx| apply(s, &ticket, action, tx)),
    )
}

fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(review) = s.sync.review.clone() else { return false };
    if !event.mods.is_empty() {
        return false;
    }
    match event.key {
        Key::Left if !review.confirming => apply(s, &review, Action::Newer, tx),
        Key::Right if !review.confirming => apply(s, &review, Action::Older, tx),
        Key::PageUp => tx.scroll_page("sync-copy-scroll", -1),
        Key::PageDown => tx.scroll_page("sync-copy-scroll", 1),
        Key::Home => tx.scroll_to_instant("sync-copy-scroll", 0., 0.),
        Key::End => tx.scroll_to_bottom_instant("sync-copy-scroll"),
        _ => return false,
    }
    true
}

pub(super) fn view(s: &State, review: &Arc<Review>, p: Palette, mut panel: El, pad: f32) -> El {
    panel = panel.on_escape(back).on_key_preview(key);
    let scroll = col().key("sync-copy-scroll").w_full().shrink().min_h(0.).scroll(ScrollSpec::default());
    let Some(index) = review.index(s) else {
        let notice = s.tr("This copy is no longer available.", "这份副本已不可用。");
        return panel.child(scroll.child(line(notice, 14., 450., p.muted).role("alert").w_full().wrap().px(pad).pb(pad)));
    };
    let mut body = col().w_full().px(pad).pb(8.);
    if !review.confirming && s.doc.ws.sync.lost().len() > 1 {
        body = body.child(pager(s, review, index, p));
    }
    panel.child(scroll.child(body.child(preview(s, review, p)))).child(footer(s, review, p))
}
