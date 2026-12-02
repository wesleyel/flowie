//! Browser agent settings tab: there is no local MCP server, and the tab is hidden
//! (`PlatformCapabilities::supports_local_mcp`). `native.rs` renders the real one.

use gpui::{div, prelude::*, AnyElement, Context};

use crate::pages::settings::SettingsPage;

impl SettingsPage {
    pub(in crate::pages::settings) fn render_agent(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        div().into_any_element()
    }
}
