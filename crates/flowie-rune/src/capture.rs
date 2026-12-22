//! Quick Capture keeps a small, independent outline for the lifetime of a
//! notebook. Neither typing nor cancelling a draft touches the real journal.
//! Only submission transfers its detached subtrees into the live workspace.
use chrono::Datelike;
use flowie_core::{
    BlockKind, ROOT,
    template::{self, TemplateVars},
};
use flowie_doc::{
    api::Outline,
    capture::{CaptureOutcome, CaptureTarget},
};
use rune::{TextEdit, Tx};

use crate::{State, overlays::Panel};

mod editor;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) mod global;
mod images;
mod sheet;
#[cfg(test)]
mod tests;

pub(crate) use sheet::view;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Mode {
    #[default]
    Write,
    Pick(CaptureTarget),
    Clear,
}

#[derive(Default)]
pub(crate) struct Capture {
    // No writer, network session or AppHandle is attached to this state.
    draft: Option<Box<State>>,
    document: u64,
    epoch: u64,
    target: CaptureTarget,
    mode: Mode,
    notice: Option<String>,
    image: Option<std::sync::Arc<()>>,
    // The journal already contains these items. If the storage barrier fails,
    // retry only the barrier, never append a second copy.
    recorded: Option<CaptureOutcome>,
}

impl Capture {
    fn change(&mut self, mode: Mode) {
        self.epoch = self.epoch.wrapping_add(1);
        self.mode = mode;
        self.notice = None;
        self.image = None;
    }

    fn has_items(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| {
            let tree = &d.doc.ws.tree;
            tree.children(ROOT).iter().any(|&id| {
                let item = tree.node(id);
                !item.text.trim().is_empty()
                    || !item.note.trim().is_empty()
                    || tree.has_children(id)
                    || item.kind == BlockKind::Image
                    || !item.image.is_empty()
            })
        })
    }

    fn composing(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.fields.values().any(TextEdit::is_composing))
    }

    fn busy(&self) -> bool {
        self.image.is_some() || self.composing()
    }
}

fn active(s: &State, epoch: u64) -> bool {
    s.overlay.capture_open() && epoch == s.capture.epoch && s.capture.document == s.doc.ws.tree.instance_id()
}

fn writable(s: &State, epoch: u64) -> bool {
    active(s, epoch) && s.capture.mode == Mode::Write && s.capture.recorded.is_none()
}

fn clean(s: &State) -> bool {
    !s.blocked
        && !s.reading_mode
        && !s.sync.visible()
        && s.math.is_none()
        && s.lifting.is_none()
        && s.find.is_none()
        && s.sidebar.calendar.is_none()
        && !s.doc.ws.in_transaction()
        && !s.fields.values().any(TextEdit::is_composing)
        && s.editing.as_deref().is_none_or(|id| {
            s.field_key.as_ref().and_then(|key| s.fields.get(key)).is_some_and(|edit| s.raw(id, s.note_mode) == Some(edit.text.as_str()))
        })
}

fn new_draft(s: &State) -> Box<State> {
    let mut doc = Outline::in_memory();
    doc.ws.tree.create_at(ROOT, 0, "");
    doc.ws.tree.take_journal();
    doc.ws.image_dir.clone_from(&s.doc.ws.image_dir);
    let mut draft = Box::new(State::new(Default::default(), doc, false));
    draft.prefs.zh = s.prefs.zh;
    draft.prefs.font_size = s.prefs.font_size;
    draft.prefs.paragraph_enter = s.prefs.paragraph_enter;
    draft
}

fn write(s: &mut State, tx: &mut Tx) {
    tx.instant();
    s.capture.change(Mode::Write);
    if s.capture.recorded.is_some() {
        tx.focus("capture-save", true);
        return;
    }
    if s.capture.draft.is_none() {
        s.capture.draft = Some(new_draft(s));
    }
    let Some(draft) = s.capture.draft.as_deref_mut() else { return };
    draft.prefs.zh = s.prefs.zh;
    draft.prefs.font_size = s.prefs.font_size;
    draft.prefs.paragraph_enter = s.prefs.paragraph_enter;
    if let Some(key) = &draft.field_key {
        tx.focus(key.clone(), false);
        tx.scroll_into_view(key.clone());
    } else if let Some(first) = draft.rows.first().map(|r| r.id.clone()) {
        draft.focus(&first, false, None, tx);
    } else {
        draft.create(tx);
    }
}

pub(crate) fn available(s: &State) -> bool {
    s.overlay.allows_capture() && clean(s)
}

pub(crate) fn can_close(s: &State) -> bool {
    // A recorded draft is already part of the journal. Its final write is
    // guarded by the normal document flush, including retries on failure.
    s.capture.document != s.doc.ws.tree.instance_id() || s.capture.recorded.is_some() || !s.capture.busy() && !s.capture.has_items()
}

pub(crate) fn review_on_close(s: &mut State, tx: &mut Tx) {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    s.capture_global.cancel_request();
    if can_close(s) {
        return;
    }
    // Never evict a formula, another modal, or a live composition. A hidden
    // draft can be reviewed once the editor becomes available again.
    if !s.overlay.visible() && available(s) {
        present(s, tx);
    }
    let warning = s.tr("Save or clear the Quick Capture draft before closing.", "请先保存或清空快捷录入草稿，再关闭窗口。");
    if s.overlay.capture_open() {
        s.capture.notice.get_or_insert_with(|| warning.to_owned());
    } else {
        s.hint(warning);
    }
}

pub(crate) fn open(s: &mut State, tx: &mut Tx) {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    if !global::local(s) {
        return;
    }
    present(s, tx);
}

fn present(s: &mut State, tx: &mut Tx) {
    if s.overlay.capture_open() {
        dismiss(s, tx);
        return;
    }
    if !available(s) {
        return;
    }
    let document = s.doc.ws.tree.instance_id();
    if s.capture.document != document {
        // A replaced workspace must not inherit text or destinations from
        // the previous notebook, even if the node ids happen to match.
        s.capture = Capture { document, ..Default::default() };
    }
    s.open(Panel::Capture, tx);
    write(s, tx);
}

fn dismiss(s: &mut State, tx: &mut Tx) {
    if !s.overlay.capture_open() || s.capture.document == s.doc.ws.tree.instance_id() && s.capture.composing() {
        return;
    }
    if s.capture.mode == Mode::Write || s.capture.document != s.doc.ws.tree.instance_id() {
        s.capture.image = None;
        s.close_panel(tx);
    } else {
        write(s, tx);
    }
}

fn clear(s: &mut State, epoch: u64, tx: &mut Tx) {
    if !active(s, epoch) || s.capture.busy() || s.capture.recorded.is_some() {
        return;
    }
    if s.capture.mode == Mode::Clear {
        s.capture.draft = None;
        write(s, tx);
    } else if s.capture.mode == Mode::Write {
        s.capture.change(Mode::Clear);
        tx.instant();
        tx.focus("capture-cancel-clear", true);
    }
}

fn valid(s: &State, target: CaptureTarget) -> bool {
    let tree = &s.doc.ws.tree;
    match target {
        CaptureTarget::TodayJournal | CaptureTarget::Parent(ROOT) => true,
        CaptureTarget::Parent(id) => tree.contains(id) && tree.source(id) == id,
    }
}

fn pick(s: &mut State, epoch: u64, tx: &mut Tx) {
    if !active(s, epoch) || s.capture.busy() || s.capture.recorded.is_some() {
        return;
    }
    if matches!(s.capture.mode, Mode::Pick(_)) {
        return write(s, tx);
    }
    if s.capture.mode == Mode::Write {
        let current = if valid(s, s.capture.target) { s.capture.target } else { CaptureTarget::TodayJournal };
        s.capture.change(Mode::Pick(current));
        tx.instant();
        sheet::focus_choice(current, tx);
    }
}

fn choose(s: &mut State, epoch: u64, target: CaptureTarget, tx: &mut Tx) {
    if active(s, epoch) && matches!(s.capture.mode, Mode::Pick(_)) && valid(s, target) {
        s.capture.target = target;
        write(s, tx);
    }
}

fn items(s: &State) -> Vec<flowie_core::io::Item> {
    let Some(draft) = &s.capture.draft else { return Vec::new() };
    let tree = &draft.doc.ws.tree;
    let mut items = tree.to_items(tree.children(ROOT));
    items.retain(|item| {
        !item.text.trim().is_empty()
            || !item.note.trim().is_empty()
            || !item.children.is_empty()
            || item.kind == BlockKind::Image
            || !item.image.is_empty()
    });
    let now = chrono::Local::now();
    let weekday = s.prefs.zh.then(|| {
        ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"][now.weekday().num_days_from_monday() as usize].to_string()
    });
    let vars = TemplateVars::from_local(now, weekday);
    for item in &mut items {
        template::detach_item(item);
        template::apply_vars(item, &vars);
    }
    items
}

fn submit(s: &mut State, epoch: u64, open_after: bool, tx: &mut Tx) {
    if !active(s, epoch) || s.capture.mode != Mode::Write || s.capture.busy() {
        return;
    }
    if !clean(s) || s.capture.draft.as_deref().is_none_or(|d| !clean(d)) {
        s.capture.notice = Some(s.tr("Finish the current edit before saving.", "请先完成当前编辑，再保存。").into());
        return;
    }
    if let Some(previous) = s.capture.recorded {
        let tree = &s.doc.ws.tree;
        if !tree.contains(previous.first) || !tree.contains(previous.last) {
            s.capture.recorded = None;
            write(s, tx);
            s.capture.notice = Some(
                s.tr("The previous capture changed. Review the draft before saving.", "上次录入的条目已变更，请核对草稿后再保存。").into(),
            );
            return;
        }
    } else {
        if !s.capture.has_items() {
            return;
        }
        // A remote edit to the active item may have been held while the
        // overlay was open. Resolve a pending move/deletion before appending
        // children, without releasing an unrelated editor on ordinary Save.
        if let Some(id) = s.doc.ws.editing()
            && (open_after
                || matches!(s.capture.target, CaptureTarget::Parent(target)
                if id == target || s.doc.ws.tree.is_ancestor(id, target)))
        {
            let changed = !s.doc.ws.end_edit().is_empty();
            if s.doc.ws.tree.contains(id) {
                s.doc.ws.begin_edit(id);
            }
            if changed {
                s.refresh(true);
            }
        }
        if !valid(s, s.capture.target) {
            pick(s, epoch, tx);
            s.capture.notice = Some(s.tr("The destination was deleted. Choose another.", "原位置已删除，请重新选择。").into());
            return;
        }
        if let Err(error) = s.doc.flush() {
            s.capture.notice = Some(error.to_string());
            return;
        }
        let items = items(s);
        let ws = &mut s.doc.ws;
        if let Some(draft) = &s.capture.draft {
            for n in draft.doc.ws.tree.nodes() {
                if !n.image.is_empty()
                    && let Some(info) = draft.doc.ws.blobs.get(&n.image)
                {
                    ws.record_blob(info.clone());
                }
            }
        }
        ws.history.seal();
        match ws.capture_into(s.capture.target, &items) {
            Ok(Some(outcome)) => s.capture.recorded = Some(outcome),
            Ok(None) => return,
            Err(error) => {
                s.capture.notice = Some(error);
                return;
            }
        }
        s.refresh(true);
    }
    let Some(outcome) = s.capture.recorded else { return };
    if let Err(error) = s.doc.flush().map_err(|e| e.to_string()).and_then(|()| s.store.changed()) {
        s.capture.notice = Some(format!("{} {error}", s.tr("Couldn’t save. Retry to finish.", "保存失败，请重试。")));
        tx.focus("capture-save", true);
        return;
    }
    crate::sync::pump(s);
    s.capture.recorded = None;
    s.capture.draft = None;
    s.capture.change(Mode::Write);
    s.close_panel(tx);
    if open_after {
        let parent = (outcome.parent != ROOT).then(|| outcome.parent.to_string());
        s.go(parent, tx);
        s.focus(&outcome.last.to_string(), false, None, tx);
    }
    s.undo_notice(s.tr("Captured", "已录入"));
}
