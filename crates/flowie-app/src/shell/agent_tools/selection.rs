//! Attach the shared MCP document operations to the active GPUI session.
use super::{App, AppShell, Context, NodeId, ShortIds, Value, ROOT};
use crate::services::session::DocumentSession;
use flowie_agent::document::Document;
use std::cell::RefCell;

pub(super) struct View<'a>(&'a DocumentSession, NodeId);

impl Document for View<'_> {
    fn workspace(&self) -> &flowie_doc::Workspace {
        &self.0.ws
    }
    fn short_ids(&self) -> &RefCell<ShortIds> {
        &self.0.short_ids
    }
    fn current(&self) -> NodeId {
        self.1
    }
    fn node_label(&self, id: NodeId) -> String {
        self.0.node_label(id)
    }
    fn parse_query(&self, query: &str) -> flowie_core::Query {
        self.0.parse_query(query)
    }
    fn saved_searches(&self) -> Vec<String> {
        self.0.saved_searches.clone()
    }
}

impl AppShell {
    pub(super) fn agent_view<'a>(&self, cx: &'a App) -> View<'a> {
        View(self.session.read(cx), ROOT)
    }

    #[cfg(test)]
    pub(super) fn compact_id(&self, id: NodeId, cx: &App) -> String {
        self.agent_view(cx).compact_id(id)
    }
}

pub(super) fn read(shell: &AppShell, p: &Value, cx: &Context<AppShell>) -> Result<String, String> {
    let current = shell.page_host.read(cx).current_zoom(cx);
    flowie_agent::selection::read(&View(shell.session.read(cx), current), p)
}
