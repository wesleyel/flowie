//! Built-in commands, shared metadata specs (block kinds, colors, slash items),
//! capability gating, live `evaluate` state predicates, and execution handlers.

use flowie_core::{BlockKind, ROOT};
use gpui::App;
use serde_json::json;

use crate::commands::schema::{BindingTarget, CommandArgs, CommandCapability, CommandCategory, CommandId, CommandUndoPolicy};
use crate::commands::{
    ActiveRouteKind, CommandHost, CommandOutput, CommandRegistry, CommandSpec, CommandState, ExportKind, OverlayRequest, PaletteRequest,
    SettingsTabId, ShellRoute,
};
use crate::i18n;
use crate::platform;

const WEBSITE_URL: &str = "https://wesleyel.github.io/flowie";
const FEEDBACK_EMAIL: &str = "wesleyel@icloud.com";

pub const COLORS: &[(&str, &str)] = &[
    ("red", "menu.format.color_red"),
    ("orange", "menu.format.color_orange"),
    ("yellow", "menu.format.color_yellow"),
    ("green", "menu.format.color_green"),
    ("blue", "menu.format.color_blue"),
    ("purple", "menu.format.color_purple"),
    ("gray", "menu.format.color_gray"),
];

pub fn parse_block_kind(s: &str) -> Option<BlockKind> {
    match s {
        "bullet" => Some(BlockKind::Bullet),
        "paragraph" | "text" => Some(BlockKind::Paragraph),
        "h1" => Some(BlockKind::H1),
        "h2" => Some(BlockKind::H2),
        "h3" => Some(BlockKind::H3),
        "todo" => Some(BlockKind::Todo),
        "numbered" => Some(BlockKind::Numbered),
        "quote" => Some(BlockKind::Quote),
        "code" => Some(BlockKind::Code),
        "image" => Some(BlockKind::Image),
        _ => None,
    }
}

pub fn block_kind_arg(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Bullet => "bullet",
        BlockKind::Paragraph => "paragraph",
        BlockKind::H1 => "h1",
        BlockKind::H2 => "h2",
        BlockKind::H3 => "h3",
        BlockKind::Todo => "todo",
        BlockKind::Numbered => "numbered",
        BlockKind::Quote => "quote",
        BlockKind::Code => "code",
        BlockKind::Image => "image",
    }
}

pub struct SlashCmd {
    /// Label key: `slash.<id>` in locale files.
    pub id: &'static str,
    pub aliases: &'static str,
    pub icon: &'static str,
    pub target: fn() -> BindingTarget,
}

impl SlashCmd {
    pub fn label(&self) -> &'static str {
        i18n::text(&format!("slash.{}", self.id))
    }

    pub fn block_kind(&self) -> Option<BlockKind> {
        match (self.target)() {
            BindingTarget::Command { id, args } if id.as_str() == "format.block_kind" => {
                args.get("kind").and_then(|v| v.as_str()).and_then(parse_block_kind)
            }
            _ => None,
        }
    }
}

pub fn wrap_target(open: &str, close: &str) -> BindingTarget {
    BindingTarget::command("format.wrap", json!({ "open": open, "close": close }))
}

pub fn color_target(color: &str) -> BindingTarget {
    BindingTarget::command("format.color", json!({ "color": color }))
}

pub fn kind_target(kind: BlockKind) -> BindingTarget {
    BindingTarget::command("format.block_kind", json!({ "kind": block_kind_arg(kind) }))
}

pub fn expand_level_target(level: usize) -> BindingTarget {
    BindingTarget::command("outline.expand_level", json!({ "level": level }))
}

/// Block types in `/` and bullet-menu order.
pub fn block_kinds() -> impl Iterator<Item = (BlockKind, &'static str, &'static str)> {
    SLASH.iter().filter_map(|c| Some((c.block_kind()?, c.icon, c.label())))
}

pub static SLASH: &[SlashCmd] = &[
    SlashCmd { id: "bullet", aliases: "list item normal", icon: "list", target: || kind_target(BlockKind::Bullet) },
    SlashCmd { id: "text", aliases: "paragraph plain", icon: "pilcrow", target: || kind_target(BlockKind::Paragraph) },
    SlashCmd { id: "h1", aliases: "h1 title", icon: "heading-1", target: || kind_target(BlockKind::H1) },
    SlashCmd { id: "h2", aliases: "h2", icon: "heading-2", target: || kind_target(BlockKind::H2) },
    SlashCmd { id: "h3", aliases: "h3", icon: "heading-3", target: || kind_target(BlockKind::H3) },
    SlashCmd { id: "todo", aliases: "todo checkbox task", icon: "square-check", target: || kind_target(BlockKind::Todo) },
    SlashCmd { id: "numbered", aliases: "ordered list number", icon: "list-ordered", target: || kind_target(BlockKind::Numbered) },
    SlashCmd { id: "quote", aliases: "blockquote", icon: "quote", target: || kind_target(BlockKind::Quote) },
    SlashCmd { id: "code_block", aliases: "pre monospace", icon: "square-code", target: || kind_target(BlockKind::Code) },
    SlashCmd { id: "highlight", aliases: "mark", icon: "highlighter", target: || wrap_target("==", "==") },
    SlashCmd { id: "bold", aliases: "strong", icon: "bold", target: || wrap_target("**", "**") },
    SlashCmd { id: "italic", aliases: "emphasis", icon: "italic", target: || wrap_target("*", "*") },
    SlashCmd { id: "strikethrough", aliases: "strike", icon: "strikethrough", target: || wrap_target("~~", "~~") },
    SlashCmd { id: "inline_code", aliases: "code", icon: "code", target: || wrap_target("`", "`") },
    SlashCmd { id: "math", aliases: "latex formula equation katex", icon: "sigma", target: || wrap_target("$", "$") },
    SlashCmd { id: "display_math", aliases: "latex block equation", icon: "square-sigma", target: || wrap_target("$$", "$$") },
    SlashCmd { id: "red", aliases: "color", icon: "circle", target: || color_target("red") },
    SlashCmd { id: "orange", aliases: "color", icon: "circle", target: || color_target("orange") },
    SlashCmd { id: "yellow", aliases: "color", icon: "circle", target: || color_target("yellow") },
    SlashCmd { id: "green", aliases: "color", icon: "circle", target: || color_target("green") },
    SlashCmd { id: "blue", aliases: "color", icon: "circle", target: || color_target("blue") },
    SlashCmd { id: "purple", aliases: "color", icon: "circle", target: || color_target("purple") },
    SlashCmd { id: "gray", aliases: "color grey", icon: "circle", target: || color_target("gray") },
    SlashCmd { id: "today", aliases: "date now", icon: "calendar-days", target: || BindingTarget::simple("nav.today") },
    SlashCmd { id: "complete", aliases: "done check finish", icon: "check", target: || BindingTarget::simple("outline.complete") },
    SlashCmd { id: "note", aliases: "comment description", icon: "sticky-note", target: || BindingTarget::simple("edit.note") },
    SlashCmd { id: "link", aliases: "internal reference", icon: "link", target: || BindingTarget::simple("format.link") },
    SlashCmd { id: "mirror", aliases: "clone live copy", icon: "copy", target: || BindingTarget::simple("outline.mirror") },
    SlashCmd { id: "move", aliases: "relocate", icon: "corner-down-right", target: || BindingTarget::simple("outline.move_to") },
    SlashCmd {
        id: "whats_new",
        aliases: "changelog release notes update version",
        icon: "info",
        target: || BindingTarget::simple("nav.whats_new"),
    },
    SlashCmd { id: "image", aliases: "picture photo insert", icon: "image", target: || BindingTarget::simple("file.insert_image") },
    SlashCmd { id: "export_package", aliases: "share send file", icon: "package", target: || BindingTarget::simple("file.export_package") },
];

macro_rules! page_cmd {
    ($reg:expr, $id:literal, $cat:expr, $cap:expr, $undo:expr, $title:literal, $when:expr, $icon:expr) => {
        $reg.register(CommandSpec {
            id: CommandId::new($id),
            category: $cat,
            capability: $cap,
            undo: $undo,
            title_key: $title,
            default_when: $when,
            icon: $icon,
            evaluate: |host, args, cx| host.page_command_state(&CommandId::new($id), args, cx),
            run: |host, args, window, cx| {
                let handled = host.run_page_command(&CommandId::new($id), args, window, cx)?;
                Ok(CommandOutput::Bool(handled))
            },
        });
    };
}

macro_rules! page_edit_cmds {
    ($reg:expr, $cap:expr, $undo:expr, [$($id:literal),* $(,)?]) => {
        $(
            page_cmd!(
                $reg,
                $id,
                CommandCategory::Editing,
                $cap,
                $undo,
                "menu.edit.title",
                Some("Outline"),
                None
            );
        )*
    };
}

fn eval_node_only(host: &dyn CommandHost, _: &CommandArgs, _: &App) -> CommandState {
    CommandState { enabled: host.route_kind().is_outline(), ..CommandState::default() }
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

pub fn register_builtins(reg: &mut CommandRegistry) {
    let edit_cap = CommandCapability::TREE_MUTATING | CommandCapability::SCRIPT_SAFE;
    let nav_cap = CommandCapability::NAVIGATION | CommandCapability::READ_ONLY | CommandCapability::SCRIPT_SAFE;
    let ui_cap = CommandCapability::UI_ONLY;

    // ------------------------------------------------------------------ editing
    page_edit_cmds!(
        reg,
        edit_cap,
        CommandUndoPolicy::TypingCoalesced,
        [
            "edit.newline",
            "edit.note",
            "edit.indent",
            "edit.outdent",
            "edit.backspace",
            "edit.delete",
            "edit.delete_word",
            "edit.kill_line",
            "edit.yank",
            "edit.cut",
            "edit.paste",
        ]
    );

    page_edit_cmds!(
        reg,
        CommandCapability::READ_ONLY,
        CommandUndoPolicy::None,
        [
            "edit.left",
            "edit.right",
            "edit.up",
            "edit.down",
            "edit.word_left",
            "edit.word_right",
            "edit.select_left",
            "edit.select_right",
            "edit.select_word_left",
            "edit.select_word_right",
            "edit.select_up",
            "edit.select_down",
            "edit.select_page_up",
            "edit.select_page_down",
            "edit.home",
            "edit.end",
            "edit.select_home",
            "edit.select_end",
            "edit.select_all",
            "edit.copy",
        ]
    );

    reg.register(CommandSpec {
        id: CommandId::new("edit.undo"),
        category: CommandCategory::Editing,
        capability: CommandCapability::TREE_MUTATING,
        undo: CommandUndoPolicy::None,
        title_key: "menu.edit.undo",
        default_when: Some("Outline"),
        icon: Some("undo-2"),
        evaluate: |host, _, cx| CommandState {
            enabled: host.route_kind().is_outline() && host.active_session(cx).read(cx).ws.history.can_undo(),
            ..CommandState::default()
        },
        run: |host, args, window, cx| {
            let handled = host.run_page_command(&CommandId::new("edit.undo"), args, window, cx)?;
            if !handled {
                let changed = host.active_session(cx).update(cx, |s, cx| s.undo(cx)).is_some();
                return Ok(CommandOutput::Bool(changed));
            }
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("edit.redo"),
        category: CommandCategory::Editing,
        capability: CommandCapability::TREE_MUTATING,
        undo: CommandUndoPolicy::None,
        title_key: "menu.edit.redo",
        default_when: Some("Outline"),
        icon: Some("redo-2"),
        evaluate: |host, _, cx| CommandState {
            enabled: host.route_kind().is_outline() && host.active_session(cx).read(cx).ws.history.can_redo(),
            ..CommandState::default()
        },
        run: |host, args, window, cx| {
            let handled = host.run_page_command(&CommandId::new("edit.redo"), args, window, cx)?;
            if !handled {
                let changed = host.active_session(cx).update(cx, |s, cx| s.redo(cx)).is_some();
                return Ok(CommandOutput::Bool(changed));
            }
            Ok(CommandOutput::Bool(true))
        },
    });

    // ------------------------------------------------------------------ formatting
    page_cmd!(
        reg,
        "format.wrap",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.title",
        Some("editing"),
        None
    );
    page_cmd!(
        reg,
        "format.color_cycle",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.color_cycle",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "format.color",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.title",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "format.block_kind",
        CommandCategory::Formatting,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.format.title",
        Some("Outline"),
        None
    );

    reg.register(CommandSpec {
        id: CommandId::new("format.link"),
        category: CommandCategory::Formatting,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.format.link",
        default_when: Some("editing"),
        icon: Some("link"),
        evaluate: |host, _, cx| CommandState {
            enabled: host.route_kind().is_outline() && host.editing_node(cx).is_some(),
            ..CommandState::default()
        },
        run: |host, _, window, cx| {
            let editing = host.editing_node(cx);
            if editing.is_none() {
                return Ok(CommandOutput::Bool(false));
            }
            host.open_palette(PaletteRequest::Link { editing_node: editing }, window, cx);
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("format.link_to_bullet"),
        category: CommandCategory::Formatting,
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.format.link_to_bullet",
        default_when: Some("editing"),
        icon: Some("link"),
        evaluate: |host, _, cx| CommandState {
            enabled: host.route_kind().is_outline() && host.editing_node(cx).is_some(),
            ..CommandState::default()
        },
        run: |host, _, window, cx| {
            if host.editing_node(cx).is_none() {
                return Ok(CommandOutput::Bool(false));
            }
            host.open_palette(PaletteRequest::LinkToBullet, window, cx);
            Ok(CommandOutput::Bool(true))
        },
    });

    // ------------------------------------------------------------------ outline
    page_cmd!(
        reg,
        "outline.complete",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.complete",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.collapse",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.collapse",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.expand",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.expand",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.expand_all",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.expand_all",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.expand_level",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::None,
        "menu.outline.expand_all",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.move_up",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.move_up",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.move_down",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.move_down",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "outline.delete",
        CommandCategory::Outline,
        edit_cap,
        CommandUndoPolicy::SingleAction,
        "menu.outline.delete",
        Some("Outline"),
        Some("trash-2")
    );

    reg.register(CommandSpec {
        id: CommandId::new("outline.move_to"),
        category: CommandCategory::Outline,
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.outline.move_to",
        default_when: Some("Outline"),
        icon: Some("corner-down-right"),
        evaluate: eval_node_only,
        run: |host, _, window, cx| {
            host.open_palette(PaletteRequest::Move, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.mirror"),
        category: CommandCategory::Outline,
        capability: edit_cap,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.outline.mirror",
        default_when: Some("Outline"),
        icon: Some("copy"),
        evaluate: eval_node_only,
        run: |host, _, window, cx| {
            host.open_palette(PaletteRequest::Mirror, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.toggle_completed"),
        category: CommandCategory::Outline,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.toggle_completed",
        default_when: Some("Outline"),
        icon: None,
        evaluate: |host, _, cx| CommandState {
            enabled: true,
            checked: host.active_session(cx).read(cx).hide_completed,
            label_override: None,
        },
        run: |host, _, window, cx| {
            host.toggle_completed_visibility(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("outline.content_width"),
        category: CommandCategory::Outline,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.content_width",
        default_when: Some("Outline"),
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.cycle_content_width(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    // ------------------------------------------------------------------ navigation
    reg.register(CommandSpec {
        id: CommandId::new("nav.page_back"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "shortcut.page-back",
        default_when: None,
        icon: Some("chevron-left"),
        evaluate: |host, _, _| CommandState { enabled: host.can_go_back(), ..CommandState::default() },
        run: |host, _, window, cx| Ok(CommandOutput::Bool(host.go_back(window, cx))),
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.page_forward"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "shortcut.page-forward",
        default_when: None,
        icon: Some("chevron-right"),
        evaluate: |host, _, _| CommandState { enabled: host.can_go_forward(), ..CommandState::default() },
        run: |host, _, window, cx| Ok(CommandOutput::Bool(host.go_forward(window, cx))),
    });

    page_cmd!(
        reg,
        "nav.zoom_in",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.zoom_in",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "nav.zoom_out",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.zoom_out",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "nav.scroll_top",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.scroll_top",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "nav.scroll_bottom",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "menu.outline.scroll_bottom",
        Some("Outline"),
        None
    );
    page_cmd!(reg, "nav.page_up", CommandCategory::Navigation, nav_cap, CommandUndoPolicy::None, "shortcut.page-up", Some("Outline"), None);
    page_cmd!(
        reg,
        "nav.page_down",
        CommandCategory::Navigation,
        nav_cap,
        CommandUndoPolicy::None,
        "shortcut.page-down",
        Some("Outline"),
        None
    );

    reg.register(CommandSpec {
        id: CommandId::new("nav.zoom_home"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.home",
        default_when: None,
        icon: Some("house"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.navigate(ShellRoute::Node(ROOT), window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.jump"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.jump",
        default_when: None,
        icon: Some("search"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_palette(PaletteRequest::Jump, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.star"),
        category: CommandCategory::Navigation,
        capability: edit_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.star",
        default_when: Some("Outline"),
        icon: Some("star"),
        evaluate: |host, _, cx| {
            let zoom = host.current_zoom();
            let session = host.session().read(cx);
            let starred = zoom != ROOT && session.ws.tree.is_starred(zoom);
            CommandState { enabled: host.route_kind() == ActiveRouteKind::Node && zoom != ROOT, checked: starred, label_override: None }
        },
        run: |host, _, _, cx| {
            let zoom = host.current_zoom();
            if host.route_kind() != ActiveRouteKind::Node || zoom == ROOT {
                return Ok(CommandOutput::Bool(false));
            }
            let shortcut = crate::commands::keymap::hint("jump", host.config().read(cx).config());
            host.session().update(cx, |session, cx| {
                let next = !session.ws.tree.is_starred(zoom);
                session.set_starred(zoom, next, &shortcut, cx);
            });
            Ok(CommandOutput::Bool(true))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.today"),
        category: CommandCategory::Navigation,
        capability: nav_cap | CommandCapability::TREE_MUTATING,
        undo: CommandUndoPolicy::SingleAction,
        title_key: "menu.outline.today",
        default_when: None,
        icon: Some("calendar-days"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_today_journal(window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.calendar"),
        category: CommandCategory::Navigation,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.outline.calendar",
        default_when: None,
        icon: Some("calendar"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, _, window, cx| {
            host.open_overlay(OverlayRequest::Calendar, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.trash"),
        category: CommandCategory::Navigation,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.file.trash",
        default_when: None,
        icon: Some("trash-2"),
        evaluate: |host, _, _| CommandState { enabled: true, checked: host.route_kind() == ActiveRouteKind::Trash, label_override: None },
        run: |host, _, window, cx| {
            if host.route_kind() == ActiveRouteKind::Trash {
                host.go_back(window, cx);
            } else {
                host.navigate(ShellRoute::Trash, window, cx);
            }
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.settings"),
        category: CommandCategory::App,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.app.settings",
        default_when: None,
        icon: Some("settings"),
        evaluate: |_, _, _| CommandState::default(),
        run: |host, args, window, cx| {
            let tab = args.get("tab").and_then(|v| v.as_str()).and_then(SettingsTabId::parse).unwrap_or(SettingsTabId::General);
            if host.route_kind() == ActiveRouteKind::Settings && args.is_null() {
                host.go_back(window, cx);
            } else {
                host.navigate(ShellRoute::Settings(tab), window, cx);
            }
            Ok(CommandOutput::Void)
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("nav.whats_new"),
        category: CommandCategory::App,
        capability: nav_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.help.whats_new",
        default_when: None,
        icon: Some("info"),
        evaluate: |host, _, _| CommandState {
            enabled: true,
            checked: host.route_kind() == ActiveRouteKind::WhatsNew,
            label_override: None,
        },
        run: |host, _, window, cx| {
            host.navigate(ShellRoute::WhatsNew, window, cx);
            Ok(CommandOutput::Void)
        },
    });

    // ------------------------------------------------------------------ search
    page_cmd!(
        reg,
        "search.find",
        CommandCategory::Search,
        ui_cap,
        CommandUndoPolicy::None,
        "menu.edit.find",
        Some("Outline"),
        Some("search")
    );
    page_cmd!(
        reg,
        "search.next_match",
        CommandCategory::Search,
        ui_cap,
        CommandUndoPolicy::None,
        "menu.edit.find_next",
        Some("Outline"),
        None
    );
    page_cmd!(
        reg,
        "search.prev_match",
        CommandCategory::Search,
        ui_cap,
        CommandUndoPolicy::None,
        "menu.edit.find_previous",
        Some("Outline"),
        None
    );

    reg.register(CommandSpec {
        id: CommandId::new("search.escape"),
        category: CommandCategory::Search,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "shortcut.escape",
        default_when: None,
        icon: None,
        evaluate: |_, _, _| CommandState::default(),
        run: |host, args, window, cx| {
            if host.close_overlays_or_escape(window, cx) {
                return Ok(CommandOutput::Bool(true));
            }
            let handled = host.run_page_command(&CommandId::new("search.escape"), args, window, cx)?;
            Ok(CommandOutput::Bool(handled))
        },
    });

    reg.register(CommandSpec {
        id: CommandId::new("search.save"),
        category: CommandCategory::Search,
        capability: ui_cap,
        undo: CommandUndoPolicy::None,
        title_key: "menu.edit.save_search",
        default_when: Some("Outline"),
        icon: Some("bookmark"),
        evaluate: |host, args, cx| host.page_command_state(&CommandId::new("search.save"), args, cx),
        run: |host, _, window, cx| {
            host.save_current_search(window, cx);
            Ok(CommandOutput::Void)
        },
    });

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
