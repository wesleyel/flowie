//! Desktop-only agent access. Commands are dispatched to the live
//! document on the Rune event thread, also from another process.
use crate::State;
use flowie_agent::{Reply, document::Document, mcp, selection};
use flowie_core::{NodeId, ROOT, ShortIds, markup};
use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cell::RefCell, path::PathBuf};

mod edit;
mod images;
#[cfg(test)]
mod tests;
mod transport;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Access {
    #[default]
    Off,
    ReadOnly,
    ReadWrite,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Config {
    pub(crate) access: Access,
    pub(crate) folder: Option<PathBuf>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    ids: RefCell<ShortIds>,
    server: Option<transport::Server>,
}

impl Access {
    fn check(s: &State, method: &str) -> Result<(), String> {
        let mutation = matches!(method, "write" | "attach_image");
        if s.blocked || s.prefs.agent.access == Self::Off {
            return Err("Local MCP is off for this notebook.".into());
        }
        if mutation && s.prefs.agent.access != Self::ReadWrite {
            return Err("This notebook permits read-only MCP access.".into());
        }
        if (mutation || method == "open") && (s.math.is_some() || s.fields.values().any(|edit| edit.is_composing())) {
            return Err("An edit is in progress. Wait for composition to finish and read again.".into());
        }
        Ok(())
    }
}

pub(crate) fn stop(s: &mut State) {
    s.agent.server.take();
}

pub(crate) fn start(s: &mut State) {
    stop(s);
    if s.prefs.agent.access == Access::Off || s.blocked {
        return;
    }
    let (Some(db), Some(handle)) = (s.store.database.as_deref(), s.app_handle.clone()) else { return };
    match transport::Server::start(db, handle) {
        Ok(server) => s.agent.server = Some(server),
        Err(reason) => {
            s.prefs.agent.access = Access::Off;
            s.error = Some(format!("{} {reason}", s.tr("Could not start local MCP.", "无法启动本地 MCP。")));
        }
    }
}

pub(crate) fn configure(s: &mut State, access: Access, folder: Option<PathBuf>) {
    stop(s);
    s.prefs.agent = Config { access, folder };
    start(s);
    s.save_preferences();
}

pub fn run() -> Result<(), String> {
    let db = crate::storage::desktop_path()?;
    transport::bridge(&db).map_err(|e| e.to_string())
}

impl Document for State {
    fn workspace(&self) -> &flowie_doc::Workspace {
        &self.doc.ws
    }
    fn short_ids(&self) -> &RefCell<ShortIds> {
        &self.agent.ids
    }
    fn current(&self) -> NodeId {
        self.root.as_deref().and_then(|v| v.parse().ok()).map_or(ROOT, |id| self.doc.ws.tree.resolve(id))
    }
    fn node_label(&self, id: NodeId) -> String {
        let tree = &self.doc.ws.tree;
        if id == ROOT {
            return self.tr("Home", "首页").into();
        }
        tree.record(tree.source(id))
            .and_then(|n| markup::plain_text_cow(&n.text).lines().next().filter(|v| !v.trim().is_empty()).map(str::to_string))
            .unwrap_or_else(|| self.tr("Untitled", "未命名").into())
    }
    fn parse_query(&self, raw: &str) -> flowie_core::Query {
        self.doc.parse_query(raw)
    }
    fn saved_searches(&self) -> Vec<String> {
        self.doc.saved_searches()
    }
}

fn current(s: &State) -> String {
    let tree = &s.doc.ws.tree;
    let page = s.current();
    let mut out = if page == ROOT {
        "Page: Home  [id:home]\n".to_string()
    } else {
        format!("Path: {}\nPage: {}\n", s.path_of(page), s.line_for(page))
    };
    if !s.filter.is_empty() {
        out.push_str(&format!("Search: {}\n", s.filter));
    }
    if s.trash {
        out.push_str("View: Trash\n");
    }
    let stored = |id: &str| id.parse().ok().map(|id| tree.resolve(id)).filter(|&id| id != ROOT && tree.contains(id));
    if !s.selected.is_empty() {
        out.push_str("Selected bullets:\n");
        for id in s.rows.iter().filter(|r| s.selected.contains(&r.id)).filter_map(|r| stored(&r.id)) {
            out.push_str(&format!("- {}  — in {}\n", s.line_for(id), s.path_of(id)));
        }
    } else if let Some(id) = s.editing.as_deref().and_then(stored) {
        let note = if s.note_mode { " (note)" } else { "" };
        out.push_str(&format!("Focused bullet{note}: {}  — in {}\n", s.line_for(id), s.path_of(id)));
    }
    match &s.prefs.agent.folder {
        Some(folder) => out.push_str(&format!("Images: reading from {}\n", folder.display())),
        None => out.push_str("Images: no folder set. Choose one in Flowie Rune Settings to attach images.\n"),
    }
    out
}

fn request(s: &mut State, method: &str, p: &Value, files: images::Files, tx: &mut Tx) -> Result<Reply, String> {
    Access::check(s, method)?;
    mcp::validate_call(method, p)?;
    files.check(s)?;
    let text = match method {
        "current" => current(s),
        "read" => selection::read(s, p)?,
        "open" => {
            let id = s.existing(p["id"].as_str().ok_or("Missing id.")?)?;
            let label = if id == ROOT { "Home".into() } else { format!("id:{}", s.sid(id)) };
            s.go((id != ROOT).then(|| id.to_string()), tx);
            format!("Showing {label} in Flowie")
        }
        "write" | "attach_image" => edit::apply(s, method, p, files, tx)?,
        _ => return Err("Unknown tool.".into()),
    };
    Ok(Reply::Plain(text))
}
