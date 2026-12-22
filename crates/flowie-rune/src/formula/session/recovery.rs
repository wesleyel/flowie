//! Local crash recovery for hosts where a close request cannot veto teardown.
//! The document is untouched until the user confirms the recovered source.
use super::{Draft, Issue, Origin, State, field, initial};
use flowie_core::NodeId;
use rune::TextEdit;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[derive(Default)]
pub(crate) struct Recovery {
    saved: Option<String>,
    // Never overwrite an older or unreadable recovery file with a new draft.
    locked: bool,
    warning: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u8,
    node: NodeId,
    source: NodeId,
    note: bool,
    original: String,
    range: Range<usize>,
    origin: Origin,
    initial_display: bool,
    display: bool,
    text: String,
    anchor: usize,
    focus: usize,
    preedit: Option<String>,
}

impl Snapshot {
    fn capture(d: &Draft) -> Self {
        Self {
            version: 1,
            node: d.node,
            source: d.source,
            note: d.note,
            original: d.original.clone(),
            range: d.range.clone(),
            origin: d.origin,
            initial_display: d.initial_display,
            display: d.display,
            text: d.edit.text.clone(),
            anchor: d.edit.anchor,
            focus: d.edit.focus,
            preedit: d.edit.preedit().map(|(text, _)| text.to_owned()).filter(|text| !text.is_empty()),
        }
    }

    fn reopen(self, instance: u64) -> Option<Draft> {
        if self.version != 1 || !self.text.is_char_boundary(self.anchor) || !self.text.is_char_boundary(self.focus) {
            return None;
        }
        let initial = initial(&self.original, self.range.clone(), self.origin, self.initial_display)?;
        // Preserve a single local undo back to the source, without creating a
        // journal entry. A previous OS composition cannot be reattached to a
        // new keyboard. Keep its text selected as a separate, undoable edit.
        let mut edit = TextEdit::new(&initial);
        if self.text != initial {
            edit.set_selection(0, initial.len());
            edit.insert(&self.text);
        }
        edit.set_selection(self.anchor, self.focus);
        if let Some(text) = &self.preedit {
            let start = self.anchor.min(self.focus);
            edit.break_history_group();
            edit.insert(text);
            edit.set_selection(start, edit.focus);
        }
        let mut draft = Draft {
            id: self.node.to_string(),
            note: self.note,
            instance,
            node: self.node,
            source: self.source,
            original: self.original,
            range: self.range,
            origin: self.origin,
            initial,
            initial_display: self.initial_display,
            display: self.display,
            edit,
            last_valid: None,
            issue: None,
            menu: false,
        };
        draft.refresh();
        Some(draft)
    }
}

fn warn(s: &mut State, message: String) {
    if s.error.is_none() || s.error == s.recovery.warning {
        s.error = Some(message.clone());
    }
    s.recovery.warning = Some(message);
}

pub(crate) fn restore(s: &mut State) {
    if s.blocked || s.math.is_some() {
        return;
    }
    let json = match s.store.read_formula() {
        Ok(Some(json)) => json,
        Ok(None) => return,
        Err(e) => {
            s.recovery.locked = true;
            let msg = s.tr("Cannot read the local formula draft.", "无法读取本机公式草稿。");
            warn(s, format!("{msg} {e}"));
            return;
        }
    };
    let snapshot = serde_json::from_str::<Snapshot>(&json).ok();
    let interrupted = snapshot.as_ref().is_some_and(|r| r.preedit.is_some());
    let Some(mut d) = snapshot.and_then(|r| r.reopen(s.doc.ws.tree.instance_id())) else {
        s.recovery.locked = true;
        let msg = s.tr("Cannot restore the formula. The local draft was kept.", "无法恢复公式，已保留本机草稿。");
        warn(s, msg.to_owned());
        return;
    };
    s.recovery.saved = Some(json);
    // matches() also verifies occurrence, mirror source and exact original
    // text. A changed or missing target must still allow copying the LaTeX.
    if d.matches(s) {
        s.activate(&d.id, d.note);
        if let Some(body) = s.fields.get_mut(&field(&d.id, d.note)) {
            body.set_caret(d.range.end);
        }
        if interrupted {
            d.issue = Some(Issue::Interrupted);
        } else {
            s.hint(s.tr("Formula draft restored", "已恢复公式草稿"));
        }
    } else {
        d.menu = true;
    }
    s.math = Some(d);
}

fn replace(s: &mut State, json: Option<String>) -> bool {
    if s.recovery.locked {
        if json.is_some() {
            let msg =
                s.tr("An unreadable local draft was kept. Copy this formula before leaving.", "本机旧草稿无法读取，离开前请复制当前公式。");
            warn(s, msg.to_owned());
        }
        return json.is_none();
    }
    if s.recovery.saved != json {
        if let Err(e) = s.store.save_formula(json.as_deref()) {
            let msg = if json.is_some() {
                s.tr("Cannot save the formula draft. Copy it before leaving.", "公式草稿保存失败，离开前请先复制。")
            } else {
                s.tr("Cannot clear the formula draft. Retry saving.", "无法清除公式草稿，请重试保存。")
            };
            warn(s, format!("{msg} {e}"));
            return false;
        }
        s.recovery.saved = json;
    }
    if s.error == s.recovery.warning.take() {
        s.error = None;
    }
    true
}

pub(super) fn discard(s: &mut State) -> bool {
    replace(s, None)
}

// A saved draft is removed after the SQLite barrier, never just because the
// editor disappeared. A failed barrier leaves the last recoverable copy intact.
pub(crate) fn checkpoint(s: &mut State, document_saved: bool) {
    if s.blocked {
        return;
    }
    let Some(d) = s.math.as_ref().filter(|d| d.dirty()) else {
        if document_saved || s.math.is_some() {
            discard(s);
        }
        return;
    };
    // Keep the original selection and the separate preedit across restarts
    // until the user edits or explicitly accepts the recovered candidate.
    if d.issue == Some(Issue::Interrupted) && !d.edit.is_composing() {
        return;
    }
    match serde_json::to_string(&Snapshot::capture(d)) {
        Ok(json) => {
            replace(s, Some(json));
        }
        Err(e) => {
            let msg = s.tr("Cannot save the formula draft. Copy it before leaving.", "公式草稿保存失败，离开前请先复制。");
            warn(s, format!("{msg} {e}"));
        }
    }
}

pub(super) fn changed(s: &mut State) {
    // A browser may kill a page without pagehide. Write on actual edits so a
    // storage quota error is visible while the source can still be copied.
    // Phone file writes wait for focus loss, suspension or shutdown.
    if let Some(d) = &s.math
        && (cfg!(target_arch = "wasm32") || !d.dirty())
    {
        checkpoint(s, false);
    }
}

pub(super) fn finish(s: &mut State) -> bool {
    if s.recovery.saved.is_some() {
        s.flush();
    }
    s.recovery.saved.is_none()
}
