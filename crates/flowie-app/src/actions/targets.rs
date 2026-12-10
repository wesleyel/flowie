//! Shared command argument constructors and block/color helpers.

use flowie_core::BlockKind;
use serde_json::json;

use crate::actions::actions::BLOCK_KIND_ACTIONS;
use crate::actions::icons;
use flowie_ui::command_schema::BindingTarget;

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

/// Block types in `/` and bullet-menu order: `(kind, svg_name, localized_slash_label)`.
pub fn block_kinds() -> impl Iterator<Item = (BlockKind, &'static str, &'static str)> {
    BLOCK_KIND_ACTIONS.iter().map(|&(kind, act)| (kind, icons::block_kind_svg(kind), act.slash_label()))
}
