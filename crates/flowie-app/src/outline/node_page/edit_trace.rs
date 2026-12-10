//! Caret diagnostics: a short history of the moments the page dropped its caret or put it on a
//! bullet it does not show (both look like "lost focus" to the user), with the call site that did
//! it, plus a snapshot of the current caret, rows and focus. Recorded only when the `flowie-debug`
//! binary has turned it on (and in tests), and read from a running app through its
//! `flowie_debug_edit` MCP tool.

use std::collections::VecDeque;

use flowie_core::{NodeId, ROOT};
use gpui::{App, Window};
use serde_json::{json, Value};

use super::{NodePage, Target};

const TRAIL_LEN: usize = 32;

static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Starts tracing carets. The `flowie-debug` binary turns this on at startup; regular builds
/// leave it off, since each entry captures a backtrace.
pub fn enable() {
    ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn enabled() -> bool {
    cfg!(test) || ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}
const NEAR_ROWS: usize = 3;
const EXCERPT_CHARS: usize = 40;

/// Why the caret was recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    /// The edit went from a bullet to nothing.
    Dropped,
    /// The edit names a bullet that has no row on the page.
    Unshown,
    /// A structural edit put the caret on a real node and the page moved it to the row showing it.
    Remapped,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct TraceEntry {
    pub kind: TraceKind,
    pub from: Option<String>,
    pub to: Option<String>,
    pub zoom: String,
    /// Innermost Flowie frames of the call that changed the edit.
    pub site: Vec<String>,
}

#[derive(Default)]
pub struct EditTrace {
    entries: VecDeque<TraceEntry>,
}

impl EditTrace {
    pub fn record(&mut self, kind: TraceKind, from: Option<NodeId>, to: Option<NodeId>, zoom: NodeId) {
        if self.entries.len() == TRAIL_LEN {
            self.entries.pop_front();
        }
        self.entries.push_back(TraceEntry {
            kind,
            from: from.map(|id| id.to_string()),
            to: to.map(|id| id.to_string()),
            zoom: zoom.to_string(),
            site: call_site(),
        });
    }
}

/// The first few `flowie` frames of the current stack, outside this module.
fn call_site() -> Vec<String> {
    let bt = std::backtrace::Backtrace::force_capture().to_string();
    bt.lines()
        .map(str::trim)
        .filter_map(|l| l.split_once(": ").map(|(_, f)| f))
        .filter(|f| f.starts_with("flowie_app::") && !f.contains("edit_trace"))
        .take(6)
        .map(str::to_string)
        .collect()
}

impl NodePage {
    /// Records the caret after a change: dropped (`from` set, no edit), or on a bullet without a row.
    pub(super) fn trace_edit(&mut self, from: Option<NodeId>, cx: &App) {
        if !enabled() {
            return;
        }
        let to = self.edit.as_ref().map(|e| e.target.node());
        let kind = match to {
            None if from.is_some() => TraceKind::Dropped,
            Some(id) if id != self.model.zoom && self.model.row_index(id).is_none() && self.session.read(cx).ws.tree.contains(id) => {
                TraceKind::Unshown
            }
            _ => return,
        };
        self.edit_trace.record(kind, from, to, self.model.zoom);
    }

    pub(super) fn trace_remap(&mut self, from: NodeId, to: NodeId) {
        if !enabled() {
            return;
        }
        self.edit_trace.record(TraceKind::Remapped, Some(from), Some(to), self.model.zoom);
    }

    /// The caret, the rows around it, keyboard focus and the recent trace, as JSON.
    pub fn debug_edit_snapshot(&self, window: &Window, cx: &App) -> Value {
        let tree = &self.session.read(cx).ws.tree;
        let describe = |id: NodeId| {
            let known = tree.contains(id);
            let real = tree.resolve(id);
            let text: String = if known { tree.content(id).text.chars().take(EXCERPT_CHARS).collect() } else { String::new() };
            json!({
                "id": id.to_string(),
                "virtual": id.is_virtual(),
                "real": (real != id).then(|| real.to_string()),
                "mirror_of": (known && tree.node(id).mirror != ROOT).then(|| tree.node(id).mirror.to_string()),
                "in_tree": known,
                "row": self.model.row_index(id),
                "text": text,
            })
        };
        let edit = self.edit.as_ref().map(|e| {
            let id = e.target.node();
            json!({
                "target": describe(id),
                "note": matches!(e.target, Target::Note(_)),
                "sel": [e.sel.start, e.sel.end],
                "shown": id == self.model.zoom || self.model.row_index(id).is_some(),
            })
        });
        let near: Vec<Value> = self
            .editing_node()
            .and_then(|id| self.model.row_index(id))
            .map(|ix| {
                let lo = ix.saturating_sub(NEAR_ROWS);
                let hi = (ix + NEAR_ROWS + 1).min(self.model.rows.len());
                self.model.rows[lo..hi].iter().map(|r| describe(r.id)).collect()
            })
            .unwrap_or_default();
        json!({
            "zoom": describe(self.model.zoom),
            "edit": edit,
            "page_focused": self.focus.is_focused(window),
            "window_has_focus": window.focused(cx).is_some(),
            "rows": self.model.rows.len(),
            "rows_near_caret": near,
            "trace": self.edit_trace.entries,
        })
    }
}
