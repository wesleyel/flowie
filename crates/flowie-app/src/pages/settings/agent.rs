//! Agent settings tab: access mode, follow-edits toggle, copyable MCP client configs.

use gpui::{div, prelude::*, AnyElement, Context};
#[cfg(not(target_family = "wasm"))]
use gpui::{px, FontWeight};

#[cfg(not(target_family = "wasm"))]
use crate::commands::keymap;
#[cfg(not(target_family = "wasm"))]
use crate::components::{CheckboxRow, CodeBlock, PageTitle, Segment, Segmented};
#[cfg(not(target_family = "wasm"))]
use crate::config::AgentMode;
#[cfg(not(target_family = "wasm"))]
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
#[cfg(not(target_family = "wasm"))]
use crate::platform;
#[cfg(not(target_family = "wasm"))]
use crate::ui::styled::{v_flex, StyledExt};
#[cfg(not(target_family = "wasm"))]
use crate::ui::theme::{ActiveTheme, TEXT_CAPTION};

impl SettingsPage {
    #[cfg(target_family = "wasm")]
    pub(super) fn render_agent(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        div().into_any_element()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn render_agent(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let mono_font = platform::host(cx).capabilities().mono_font;
        let cfg = self.config.read(cx).config().clone();
        let db_path = self.session.read(cx).db_path.clone();

        let mode = cfg.agent;
        let modes = [
            (AgentMode::Off, "off", t!("settings.agent.mode.off")),
            (AgentMode::ReadOnly, "read-only", t!("settings.agent.mode.read_only")),
            (AgentMode::ReadWrite, "read-write", t!("settings.agent.mode.read_write")),
        ];
        let segmented = Segmented::new().children(modes.into_iter().map(|(m, id, label)| {
            Segment::new(id, m == mode).label(label).on_click(cx.listener(move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.agent = m);
                });
            }))
        }));

        let setup = crate::agent::mcp::Setup::new(db_path.as_deref());
        let (claude, json_cfg) = (setup.claude_command(), setup.client_config());
        let claude_label = self.label("mcp-claude", claude, cx);
        let json_label = self.label("mcp-json", json_cfg, cx);
        let block = |label| CodeBlock::new().font_family(mono_font).child(label);
        let desc = match mode {
            AgentMode::Off => t!("settings.agent.desc.off").to_string(),
            AgentMode::ReadOnly => t!("settings.agent.desc.read_only").to_string(),
            AgentMode::ReadWrite => t!("settings.agent.desc.read_write", undo = keymap::hint("undo", &cfg)),
        };

        let follow = cfg.agent_follow_edits;
        let follow_toggle = CheckboxRow::new("agent-follow-edits", follow, t!("settings.agent.follow_edits.toggle")).on_click(cx.listener(
            move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.agent_follow_edits = !follow);
                });
            },
        ));

        div()
            .id("agent")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(PageTitle::new(t!("settings.agent.title")).pb_1())
            .child(div().text_size(px(TEXT_CAPTION)).text_color(theme.muted).pb_3().child(t!("settings.agent.intro")))
            .child(
                v_flex()
                    .gap_2()
                    .pb_3()
                    .divider_b(&theme)
                    .child(segmented)
                    .child(div().text_size(px(TEXT_CAPTION)).text_color(theme.muted).child(desc)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .py_3()
                    .divider_b(&theme)
                    .child(follow_toggle)
                    .child(div().text_size(px(TEXT_CAPTION)).text_color(theme.muted).child(t!("settings.agent.follow_edits.hint"))),
            )
            .child(div().pt_3().pb_1().font_weight(FontWeight::SEMIBOLD).child("Claude Code"))
            .child(block(claude_label))
            .child(div().pt_3().pb_1().font_weight(FontWeight::SEMIBOLD).child(t!("settings.agent.other_clients")))
            .child(block(json_label))
            .child(div().pt_3().text_size(px(TEXT_CAPTION)).text_color(theme.muted).child(t!("settings.agent.tools")))
            .into_any_element()
    }
}
