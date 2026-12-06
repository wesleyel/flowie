//! Shared metadata specs: block kinds, colors, and slash-menu items.

use flowie_core::BlockKind;
use serde_json::json;

use crate::command_schema::BindingTarget;
use crate::i18n;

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
    SlashCmd { id: "query", aliases: "search filter embed dynamic", icon: "search", target: || wrap_target("{{query ", "}}") },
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
