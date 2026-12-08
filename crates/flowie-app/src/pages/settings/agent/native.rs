//! Desktop agent settings tab: access mode, follow-edits toggle, copyable MCP client configs.

use gpui::{div, prelude::*, px, AnyElement, ClipboardItem, Context, PathPromptOptions, SharedString};

use crate::commands::keymap;
use crate::components::{Button, CodeBlock, IconButton, Segment, Segmented, SettingRow, SettingsGroup, Switch};
use crate::config::{AgentFolder, AgentMode};
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::pages::PageEvent;
use crate::platform;

impl SettingsPage {
    pub(in crate::pages::settings) fn render_agent(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
        let claude_label = self.label("mcp-claude", claude.clone(), cx);
        let json_label = self.label("mcp-json", json_cfg.clone(), cx);
        // A code block with a copy button in its top-right corner.
        let block = |id: &'static str, label, text: String| {
            let copy = IconButton::new(SharedString::from(format!("{id}-copy")), "copy").on_click(cx.listener(move |_, _, _, cx| {
                platform::host(cx).write_clipboard(ClipboardItem::new_string(text.clone()), cx);
                cx.emit(PageEvent::Toast(t!("settings.agent.copied").to_string()));
            }));
            div()
                .relative()
                .child(CodeBlock::new().font_family(mono_font).pr(px(36.)).child(label))
                .child(div().absolute().top(px(4.)).right(px(4.)).child(copy))
        };
        let desc = match mode {
            AgentMode::Off => t!("settings.agent.desc.off").to_string(),
            AgentMode::ReadOnly => t!("settings.agent.desc.read_only").to_string(),
            AgentMode::ReadWrite => match keymap::shortcut_text("undo", &cfg) {
                Some(undo) => t!("settings.agent.desc.read_write", undo = undo),
                None => t!("settings.agent.desc.read_write_plain").to_string(),
            },
        };

        let follow = cfg.agent_follow_edits;
        let follow_toggle = Switch::new("agent-follow-edits", follow).on_click(cx.listener(move |this, _, _, cx| {
            this.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| c.agent_follow_edits = !follow);
            });
        }));

        // attach_image reads only from this folder; the App Store build keeps a bookmark so
        // the sandbox lets it back in after a relaunch.
        let folder = cfg.agent_image_folder.clone();
        let choose =
            Button::secondary("agent-image-folder", t!("settings.agent.image_folder.choose")).on_click(cx.listener(|_, _, _, cx| {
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
            }));
        let clear = folder.is_some().then(|| {
            IconButton::new("agent-image-folder-clear", "x").on_click(cx.listener(|this, _, _, cx| {
                this.config.update(cx, |store, cx| store.update_mut(cx, |c| c.agent_image_folder = None));
            }))
        });
        let folder_desc = match &folder {
            Some(f) => t!("settings.agent.image_folder.set", path = f.path.as_str()),
            None => t!("settings.agent.image_folder.none").to_string(),
        };
        let folder_row = SettingRow::new(t!("settings.agent.image_folder.label"))
            .description(folder_desc)
            .control(div().flex().items_center().gap(px(4.)).children(clear).child(choose));

        let access = SettingsGroup::new()
            .description(t!("settings.agent.intro"))
            .child(SettingRow::new(t!("settings.agent.mode.label")).description(desc).control(segmented))
            .child(
                SettingRow::new(t!("settings.agent.follow_edits.toggle"))
                    .description(t!("settings.agent.follow_edits.hint"))
                    .control(follow_toggle),
            )
            .child(folder_row);
        let clients = SettingsGroup::new()
            .title(t!("settings.agent.clients"))
            .footer(t!("settings.agent.tools"))
            .child(SettingRow::new("Claude Code").control(block("mcp-claude", claude_label, claude)).stacked())
            .child(SettingRow::new(t!("settings.agent.other_clients")).control(block("mcp-json", json_label, json_cfg)).stacked());
        self.tab_body("agent", cx, [access.into_any_element(), clients.into_any_element()])
    }
}
