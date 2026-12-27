//! Desktop agent settings tab: projects MCP access mode, follow-edits toggle,
//! allowed image folder, and copyable client snippets into
//! [`flowie_ui::components::settings::AgentTabProps`].

use gpui::{prelude::*, AnyElement, ClipboardItem, Context, PathPromptOptions};

use crate::actions::keymap;
use crate::agent::http_server::{live_http_status, McpHttpStatus};
use crate::config::{generate_mcp_http_token, AgentFolder, AgentMode, MAX_AGENT_INSTRUCTIONS_CHARS};
use crate::page::PageEvent;
use crate::settings::SettingsPage;
use flowie_ui::components::settings::{AgentHttpProps, AgentTabIntent, AgentTabProps};
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::ui::theme::ActiveTheme;

impl SettingsPage {
    pub(crate) fn render_agent(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mono_font = cx.theme().fonts.mono;
        let cfg = self.config.read(cx).config().clone();
        let db_path = self.session.read(cx).db_path.clone();

        let mode = cfg.agent;
        let mode_options = vec![
            (AgentMode::Off.id(), t!("settings.agent.mode.off").into()),
            (AgentMode::ReadOnly.id(), t!("settings.agent.mode.read_only").into()),
            (AgentMode::ReadWrite.id(), t!("settings.agent.mode.read_write").into()),
        ];

        let setup = crate::agent::mcp::Setup::new(db_path.as_deref());
        let (claude, json_cfg) = (setup.claude_command(), setup.client_config());
        let claude_label = self.label("mcp-claude", claude.clone(), cx);
        let json_label = self.label("mcp-json", json_cfg.clone(), cx);

        let mode_description = match mode {
            AgentMode::Off => t!("settings.agent.desc.off").to_string(),
            AgentMode::ReadOnly => t!("settings.agent.desc.read_only").to_string(),
            AgentMode::ReadWrite => match keymap::shortcut_text("undo", &cfg) {
                Some(undo) => t!("settings.agent.desc.read_write", undo = undo),
                None => t!("settings.agent.desc.read_write_plain").to_string(),
            },
        };

        // attach_image reads only from this folder; the App Store build keeps a bookmark so
        // the sandbox lets it back in after a relaunch.
        let image_folder_description = match &cfg.agent_image_folder {
            Some(f) => t!("settings.agent.image_folder.set", path = f.path.as_str()),
            None => t!("settings.agent.image_folder.none").to_string(),
        };
        let used_chars = cfg.agent_instructions.chars().count();
        let instructions_description = if used_chars == 0 {
            t!("settings.agent.instructions.hint", max = MAX_AGENT_INSTRUCTIONS_CHARS)
        } else {
            t!("settings.agent.instructions.hint_count", used = used_chars, max = MAX_AGENT_INSTRUCTIONS_CHARS)
        };

        let http_endpoint = cfg.agent_http.endpoint_url();
        let http_token = cfg.agent_http.token.clone();
        let http_endpoint_label = self.label("mcp-http-endpoint", http_endpoint.clone(), cx);
        let http_token_label = self.label("mcp-http-token", http_token.clone(), cx);
        let http_status_text = match live_http_status() {
            McpHttpStatus::Listening { addr } => t!("settings.agent.http.endpoint.listening", addr = addr.to_string()),
            McpHttpStatus::Error(err) => t!("settings.agent.http.endpoint.error", error = err),
            McpHttpStatus::Stopped => t!("settings.agent.http.endpoint.stopped").to_string(),
        };

        let entity = cx.entity();
        AgentTabProps {
            access_title: t!("settings.agent.group.access").into(),
            intro: t!("settings.agent.intro").into(),
            mode_label: t!("settings.agent.mode.label").into(),
            mode_description: mode_description.into(),
            mode: mode.id(),
            mode_options,
            follow_edits_label: t!("settings.agent.follow_edits.toggle").into(),
            follow_edits_hint: t!("settings.agent.follow_edits.hint").into(),
            follow_edits: cfg.agent_follow_edits,
            image_folder_label: t!("settings.agent.image_folder.label").into(),
            image_folder_description: image_folder_description.into(),
            image_folder_choose_label: t!("settings.agent.image_folder.choose").into(),
            has_image_folder: cfg.agent_image_folder.is_some(),
            instructions_label: t!("settings.agent.instructions.label").into(),
            instructions_description: instructions_description.into(),
            instructions_field: self.agent_instructions_field.clone(),
            http: AgentHttpProps {
                title: t!("settings.agent.http.title").into(),
                description: t!("settings.agent.http.description").into(),
                enabled_label: t!("settings.agent.http.enabled.label").into(),
                enabled_hint: t!("settings.agent.http.enabled.hint").into(),
                enabled: cfg.agent_http.enabled,
                endpoint_label: t!("settings.agent.http.endpoint.label").into(),
                endpoint_status: http_status_text.into(),
                endpoint_code: http_endpoint_label.into_any_element(),
                port_label: t!("settings.agent.http.port.label").into(),
                port_hint: t!("settings.agent.http.port.hint").into(),
                port_field: self.agent_http_port_field.clone(),
                remote_label: t!("settings.agent.http.remote.label").into(),
                remote_hint: t!("settings.agent.http.remote.hint").into(),
                allow_remote: cfg.agent_http.allow_remote,
                token_label: t!("settings.agent.http.token.label").into(),
                token_hint: t!("settings.agent.http.token.hint").into(),
                token_code: http_token_label.into_any_element(),
                regenerate_token_label: t!("settings.agent.http.token.regenerate").into(),
            },
            clients_title: t!("settings.agent.clients").into(),
            tools_footer: t!("settings.agent.tools").into(),
            claude_title: "Claude Code".into(),
            claude_code: claude_label.into_any_element(),
            other_clients_title: t!("settings.agent.other_clients").into(),
            json_config: json_label.into_any_element(),
            mono_font: mono_font.into(),
            scroll: &self.scroll,
        }
        .paint(cx, move |intent, _, app| {
            let claude = claude.clone();
            let json_cfg = json_cfg.clone();
            let http_endpoint = http_endpoint.clone();
            let http_token = http_token.clone();
            entity.update(app, |this, cx| this.on_agent_intent(intent, &claude, &json_cfg, &http_endpoint, &http_token, cx));
        })
    }

    fn on_agent_intent(
        &mut self,
        intent: AgentTabIntent,
        claude: &str,
        json_cfg: &str,
        http_endpoint: &str,
        http_token: &str,
        cx: &mut Context<Self>,
    ) {
        match intent {
            AgentTabIntent::SetMode(id) => {
                if let Some(m) = AgentMode::parse_id(id) {
                    self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.agent = m));
                }
            }
            AgentTabIntent::ToggleFollowEdits => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.agent_follow_edits = !c.agent_follow_edits));
            }
            AgentTabIntent::ChooseImageFolder => {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(t!("settings.agent.image_folder.choose").into()),
                });
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(path))) = rx.await else { return };
                    let Some(path) = path.into_iter().next() else { return };
                    let bookmark = platform::desktop::folder_access::bookmark(&path);
                    let folder = AgentFolder::new(path.display().to_string(), &bookmark);
                    let _ = this.update(cx, |this, cx| {
                        this.config.update(cx, |store, cx| store.update_mut(cx, |c| c.agent_image_folder = Some(folder)));
                    });
                })
                .detach();
            }
            AgentTabIntent::ClearImageFolder => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.agent_image_folder = None));
            }
            AgentTabIntent::ToggleHttpEnabled => {
                self.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        c.agent_http.enabled = !c.agent_http.enabled;
                        if c.agent_http.enabled && c.agent_http.token.trim().is_empty() {
                            c.agent_http.token = generate_mcp_http_token();
                        }
                    });
                });
            }
            AgentTabIntent::ToggleHttpAllowRemote => {
                self.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        c.agent_http.allow_remote = !c.agent_http.allow_remote;
                        if c.agent_http.allow_remote && c.agent_http.token.trim().is_empty() {
                            c.agent_http.token = generate_mcp_http_token();
                        }
                    });
                });
            }
            AgentTabIntent::CopyHttpEndpoint => {
                platform::host(cx).write_clipboard(ClipboardItem::new_string(http_endpoint.to_string()), cx);
                cx.emit(PageEvent::Toast(t!("settings.agent.copied").to_string()));
            }
            AgentTabIntent::CopyHttpToken => {
                platform::host(cx).write_clipboard(ClipboardItem::new_string(http_token.to_string()), cx);
                cx.emit(PageEvent::Toast(t!("settings.agent.copied").to_string()));
            }
            AgentTabIntent::RegenerateHttpToken => {
                self.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.agent_http.token = generate_mcp_http_token());
                });
            }
            AgentTabIntent::CopyClaudeCommand => {
                platform::host(cx).write_clipboard(ClipboardItem::new_string(claude.to_string()), cx);
                cx.emit(PageEvent::Toast(t!("settings.agent.copied").to_string()));
            }
            AgentTabIntent::CopyJsonConfig => {
                platform::host(cx).write_clipboard(ClipboardItem::new_string(json_cfg.to_string()), cx);
                cx.emit(PageEvent::Toast(t!("settings.agent.copied").to_string()));
            }
        }
    }
}
