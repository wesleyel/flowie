//! Canonical structured icon registry shared across the `/` slash menu, bullet context menu,
//! text format menu, search / jump / command palette, and Settings panels.

use flowie_core::BlockKind;

use crate::command_schema::{BindingTarget, CommandCategory};
use crate::commands::builtin::parse_block_kind;
use crate::commands::{CommandRegistry, SettingsTabId};
use crate::ui::icons::{has_icon, VisualIcon};

pub const HOME: VisualIcon = VisualIcon::Svg("house");
pub const STAR: VisualIcon = VisualIcon::Svg("star");
pub const BULLET_PAGE: VisualIcon = VisualIcon::Svg("file-text");
pub const SAVED_SEARCH: VisualIcon = VisualIcon::Svg("bookmark");
pub const SEARCH_FILTER: VisualIcon = VisualIcon::Svg("list-filter");
pub const NEW_PAGE: VisualIcon = VisualIcon::Svg("file-plus");
pub const INTERNAL_LINK: VisualIcon = VisualIcon::Svg("file-symlink");
pub const EXTERNAL_LINK: VisualIcon = VisualIcon::Svg("link");
pub const TEMPLATE: VisualIcon = VisualIcon::Svg("layout-template");
pub const TAG: VisualIcon = VisualIcon::Svg("hash");
pub const MENTION: VisualIcon = VisualIcon::Svg("at-sign");
pub const MOVE_TO: VisualIcon = VisualIcon::Svg("folder-input");
pub const MIRROR: VisualIcon = VisualIcon::Svg("layers-2");
pub const IMPORT_TO: VisualIcon = VisualIcon::Svg("file-up");
pub const MARK_SEEN: VisualIcon = VisualIcon::Svg("eye");
pub const SUBTREE_EXPAND: VisualIcon = VisualIcon::Svg("list-chevrons-up-down");
pub const SUBTREE_COLLAPSE: VisualIcon = VisualIcon::Svg("list-chevrons-down-up");

pub const fn block_kind_svg(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Bullet => "list",
        BlockKind::Paragraph => "pilcrow",
        BlockKind::H1 => "heading-1",
        BlockKind::H2 => "heading-2",
        BlockKind::H3 => "heading-3",
        BlockKind::Todo => "square-check",
        BlockKind::Numbered => "list-ordered",
        BlockKind::Quote => "quote",
        BlockKind::Code => "square-code",
        BlockKind::Image => "image",
    }
}

pub const fn block_kind(kind: BlockKind) -> VisualIcon {
    VisualIcon::Svg(block_kind_svg(kind))
}

pub fn color(color_name: &str) -> VisualIcon {
    if let Some(idx) = flowie_core::markup::COLORS.iter().position(|&c| c == color_name) {
        VisualIcon::ColorDot(idx)
    } else {
        VisualIcon::Svg("eraser")
    }
}

pub const fn settings_tab_svg(tab: SettingsTabId) -> &'static str {
    match tab {
        SettingsTabId::About => "info",
        SettingsTabId::General => "sliders-horizontal",
        SettingsTabId::Appearance => "palette",
        SettingsTabId::Editor => "notebook-pen",
        SettingsTabId::Shortcuts => "keyboard",
        SettingsTabId::Agent => "bot",
        SettingsTabId::Sync => "cloud",
    }
}

pub const fn category_fallback(category: CommandCategory) -> VisualIcon {
    VisualIcon::Svg(match category {
        CommandCategory::Editing => "notebook-pen",
        CommandCategory::Formatting => "highlighter",
        CommandCategory::Outline => "list",
        CommandCategory::Navigation => "compass",
        CommandCategory::Search => "search",
        CommandCategory::File => "package",
        CommandCategory::App => "command",
    })
}

pub fn command_id(id: &str) -> Option<VisualIcon> {
    let svg = match id {
        // Editing & clipboard
        "edit.newline" | "edit.line_break" => "corner-down-left",
        "edit.note" => "sticky-note",
        "edit.indent" => "list-indent-increase",
        "edit.outdent" => "list-indent-decrease",
        "edit.backspace" | "edit.delete" | "edit.delete_word" | "edit.kill_line" => "delete",
        "edit.yank" | "edit.paste" => "clipboard-paste",
        "edit.cut" => "scissors",
        "edit.copy" => "copy",
        "edit.copy_plain" => "clipboard-type",
        "edit.select_all" => "check-check",
        "edit.undo" => "undo-2",
        "edit.redo" => "redo-2",
        "edit.left" | "edit.word_left" | "edit.select_left" | "edit.select_word_left" => "arrow-left",
        "edit.right" | "edit.word_right" | "edit.select_right" | "edit.select_word_right" => "arrow-right",
        "edit.up" | "edit.select_up" => "arrow-up",
        "edit.down" | "edit.select_down" => "arrow-down",
        "edit.home" | "edit.select_home" => "arrow-left-to-line",
        "edit.end" | "edit.select_end" => "arrow-right-to-line",
        "edit.select_page_up" => "chevrons-up",
        "edit.select_page_down" => "chevrons-down",
        // Formatting
        "format.color_cycle" => "palette",
        "format.link" => "link",
        "format.link_to_bullet" => "file-symlink",
        // Outline
        "outline.complete" => "check",
        "outline.collapse" => "chevron-right",
        "outline.expand" => "chevron-down",
        "outline.expand_all" => "list-chevrons-up-down",
        "outline.expand_level" => "list-tree",
        "outline.move_up" => "arrow-up",
        "outline.move_down" => "arrow-down",
        "outline.move_to" => "folder-input",
        "outline.mirror" => "layers-2",
        "outline.delete" => "trash-2",
        "outline.duplicate" => "copy-plus",
        "outline.toggle_template" => "layout-template",
        "outline.toggle_completed" => "list-checks",
        "outline.content_width" => "move-horizontal",
        "outline.typewriter_mode" => "align-vertical-space-around",
        "outline.reading_mode" => "book-open",
        // Navigation
        "nav.page_back" => "arrow-left",
        "nav.page_forward" => "arrow-right",
        "nav.zoom_in" => "corner-down-right",
        "nav.zoom_out" => "corner-left-up",
        "nav.zoom_home" => "house",
        "nav.today" => "calendar-days",
        "nav.calendar" => "calendar",
        "nav.star" => "star",
        "nav.jump" => "compass",
        "nav.toggle_sidebar" => "panel-left",
        "nav.scroll_top" => "arrow-up-to-line",
        "nav.scroll_bottom" => "arrow-down-to-line",
        "nav.page_up" => "chevrons-up",
        "nav.page_down" => "chevrons-down",
        "nav.trash" => "trash-2",
        "nav.settings" => "settings",
        "nav.whats_new" => "sparkles",
        // Search
        "search.find" => "search",
        "search.next_match" => "chevron-down",
        "search.prev_match" => "chevron-up",
        "search.save" => "bookmark",
        "search.escape" => "x",
        // File & App
        "file.import" => "file-up",
        "file.insert_image" => "image",
        "file.export_package" => "package",
        "file.export_markdown" => "file-down",
        "file.export_opml" => "file-code",
        "file.export_text" => "file-text",
        "app.command_palette" => "command",
        "app.tutorial" => "graduation-cap",
        "app.feedback" => "message-square-plus",
        "app.privacy" => "shield-check",
        "app.terms" => "scroll-text",
        "app.quit" => "log-out",
        _ => return None,
    };
    Some(VisualIcon::Svg(svg))
}

/// Canonical [`VisualIcon`] for any [`BindingTarget`], including parameterized formatting,
/// color dots, block kinds, and custom macros/scripts.
pub fn target(bt: &BindingTarget, registry: Option<&CommandRegistry>) -> VisualIcon {
    match bt {
        BindingTarget::Command { id, args } => {
            match id.as_str() {
                "format.color" => {
                    let name = args.get("color").and_then(|v| v.as_str()).unwrap_or("none");
                    return color(name);
                }
                "format.block_kind" => {
                    if let Some(kind) = args.get("kind").and_then(|v| v.as_str()).and_then(parse_block_kind) {
                        return block_kind(kind);
                    }
                }
                "format.wrap" => {
                    let open = args.get("open").and_then(|v| v.as_str()).unwrap_or("");
                    let svg = match open {
                        "**" => "bold",
                        "*" => "italic",
                        "~~" => "strikethrough",
                        "==" => "highlighter",
                        "`" => "code",
                        "$" => "sigma",
                        "$$" => "square-sigma",
                        "{{query " => "list-filter",
                        _ => "highlighter",
                    };
                    return VisualIcon::Svg(svg);
                }
                "nav.settings" if args.get("tab").and_then(|v| v.as_str()) == Some("about") => {
                    return VisualIcon::Svg("info");
                }
                _ => {}
            }
            if let Some(icon) = command_id(id.as_str()) {
                return icon;
            }
            if let Some(reg) = registry {
                if let Some(spec) = reg.get(id) {
                    if let Some(name) = spec.icon.filter(|n| has_icon(n)) {
                        return VisualIcon::Svg(name);
                    }
                    return category_fallback(spec.category);
                }
            }
            VisualIcon::Svg("command")
        }
        BindingTarget::Macro(_) => VisualIcon::Svg("command"),
        BindingTarget::Script(_) => VisualIcon::Svg("code"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::builtin::{register_builtins, SLASH};
    use crate::commands::keymap::{app_menus_for, AppMenuItem, DEFAULTS};
    use crate::platform::Os;

    fn assert_valid(icon: VisualIcon, context: &str) {
        if let VisualIcon::Svg(name) = icon {
            assert!(has_icon(name), "{context}: missing bundled SVG icon {name:?}");
        }
    }

    #[test]
    fn every_command_menu_slash_and_settings_icon_is_bundled_and_colors_use_dots() {
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);

        for b in DEFAULTS {
            let bt = (b.target)();
            let icon = target(&bt, Some(&reg));
            assert_valid(icon, b.shortcut_id);
        }

        for os in [Os::Mac, Os::Windows, Os::Linux, Os::Web] {
            let mut actions = Vec::new();
            for m in app_menus_for(os) {
                AppMenuItem::collect_actions(&m.items, &mut actions);
            }
            for (label_key, _, _, make_target) in actions {
                let bt = make_target();
                assert_valid(target(&bt, Some(&reg)), label_key);
            }
        }

        for s in SLASH {
            let bt = (s.target)();
            let icon = target(&bt, Some(&reg));
            assert_valid(icon, s.id);
        }

        for tab in SettingsTabId::ALL {
            assert!(has_icon(settings_tab_svg(tab)), "missing Settings tab icon for {tab:?}");
        }

        for item in [
            HOME,
            STAR,
            BULLET_PAGE,
            SAVED_SEARCH,
            SEARCH_FILTER,
            NEW_PAGE,
            INTERNAL_LINK,
            EXTERNAL_LINK,
            TEMPLATE,
            TAG,
            MENTION,
            MOVE_TO,
            MIRROR,
            IMPORT_TO,
            MARK_SEEN,
            SUBTREE_EXPAND,
            SUBTREE_COLLAPSE,
        ] {
            assert_valid(item, "semantic constant");
        }

        // Verify the 7 colors resolve to real ColorDot(0..7), and "none" resolves to eraser!
        for (idx, &c) in flowie_core::markup::COLORS.iter().enumerate() {
            assert_eq!(target(&crate::commands::builtin::color_target(c), Some(&reg)), VisualIcon::ColorDot(idx));
        }
        assert_eq!(target(&crate::commands::builtin::color_target("none"), Some(&reg)), VisualIcon::Svg("eraser"));
    }
}
