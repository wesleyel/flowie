//! File and app commands: import/export, settings, help and window commands.

use gpui::App;

use crate::command_schema::{CommandCapability, CommandCategory, CommandId, CommandUndoPolicy};
use crate::commands::{CommandOutput, CommandRegistry, CommandSpec, CommandState, ExportKind, PaletteRequest};
use crate::platform;

use super::eval_node_only;

const WEBSITE_URL: &str = "https://wesleyel.github.io/flowie";
const FEEDBACK_EMAIL: &str = "wesleyel@icloud.com";

pub(super) fn register(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let _nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    // ------------------------------------------------------------------ file & app
    reg.register(CommandSpec {
        id: CommandId::new("file.import"),
        category: CommandCategory::File,
        capability: CommandCapability::FILE_IO,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.file.import",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.trigger_import(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("file.insert_image"),
        category: CommandCategory::File,
        capability: CommandCapability::FILE_IO | edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.file.insert_image",
        default_when: Some("Outline"),
        icon: Some("image"),
        evaluate: eval_node_only,
        run: |host, _, window, cx| {
            host.trigger_insert_image(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("file.export_package"),
        category: CommandCategory::File,
        capability: CommandCapability::FILE_IO,
        undo: CommandUndoPolicy::None,
        title_key: "menu.file.export_package",
        default_when: None,
        icon: Some("package"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.trigger_export_package(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("file.export_markdown"),
        category: CommandCategory::File,
        capability: CommandCapability::FILE_IO,
        undo: CommandUndoPolicy::None,
        title_key: "menu.file.export_markdown",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.trigger_export(ExportKind::Markdown, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("file.export_opml"),
        category: CommandCategory::File,
        capability: CommandCapability::FILE_IO,
        undo: CommandUndoPolicy::None,
        title_key: "menu.file.export_opml",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.trigger_export(ExportKind::Opml, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("file.export_text"),
        category: CommandCategory::File,
        capability: CommandCapability::FILE_IO,
        undo: CommandUndoPolicy::None,
        title_key: "menu.file.export_text",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.trigger_export(ExportKind::Text, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("app.tutorial"),
        category: CommandCategory::App,
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.help.tutorial",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_tutorial(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("app.feedback"),
        category: CommandCategory::App,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.help.feedback",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, _, cx| {
            host.open_url(&feedback_url(cx), cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("app.privacy"),
        category: CommandCategory::App,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.help.privacy",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, _, cx| {
            host.open_url(&format!("{WEBSITE_URL}/privacy.html"), cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("app.terms"),
        category: CommandCategory::App,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.help.terms",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, _, cx| {
            host.open_url(&format!("{WEBSITE_URL}/terms.html"), cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("app.command_palette"),
        category: CommandCategory::App,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.help.command_palette",
        default_when: None,
        icon: Some("command"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_palette(PaletteRequest::Commands, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("app.quit"),
        category: CommandCategory::App,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.app.quit",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.quit(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("window.close"),
        category: CommandCategory::App,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.app.quit",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |_, _, window, _| {
            window.remove_window();
            Ok(CommandOutput::Void)
        },
    });
}

fn feedback_url(cx: &App) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let commit = option_env!("FLOWIE_COMMIT").unwrap_or("dev");
    let os = platform::host(cx).os_version();
    let subject = format!("Flowie {version} feedback");
    let body = format!("\n\n\n--\nFlowie {version} ({commit}), {os}\n");
    format!("mailto:{FEEDBACK_EMAIL}?subject={}&body={}", percent(&subject), percent(&body))
}

fn percent(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}
