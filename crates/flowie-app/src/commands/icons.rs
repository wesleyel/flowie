//! Canonical structured icon helpers shared across the `/` slash menu, bullet context menu,
//! text format menu, search / jump / command palette, and Settings panels.
//!
//! Action icons live directly on [`crate::commands::actions::ActionSpec`]; this module holds
//! non-action semantic UI icons (pages, tags, searches) and resolves arbitrary [`BindingTarget`]s.

use flowie_core::BlockKind;

use crate::command_schema::BindingTarget;
use crate::commands::actions;
use crate::commands::builtin::parse_block_kind;
use crate::commands::SettingsTabId;
use crate::ui::icons::VisualIcon;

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

/// Canonical [`VisualIcon`] for any [`BindingTarget`], resolving built-in actions via
/// [`actions::by_target`] and falling back cleanly for parameterized custom bindings, macros, and scripts.
pub fn target(bt: &BindingTarget) -> VisualIcon {
    if let Some(spec) = actions::by_target(bt) {
        return spec.icon;
    }
    match bt {
        BindingTarget::Command { id, args } => match id.as_str() {
            "format.color" => color(args.get("color").and_then(|v| v.as_str()).unwrap_or("none")),
            "format.block_kind" => {
                args.get("kind").and_then(|v| v.as_str()).and_then(parse_block_kind).map_or(VisualIcon::Svg("list"), block_kind)
            }
            _ => actions::by_command_id(id.as_str()).map_or(VisualIcon::Svg("command"), |a| a.icon),
        },
        BindingTarget::Macro(_) => VisualIcon::Svg("command"),
        BindingTarget::Script(_) => VisualIcon::Svg("code"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::actions::{ACTIONS, SLASH_ACTIONS};
    use crate::commands::keymap::{app_menus_for, AppMenuItem};
    use crate::platform::Os;
    use crate::ui::icons::has_icon;

    fn assert_valid(icon: VisualIcon, context: &str) {
        if let VisualIcon::Svg(name) = icon {
            assert!(has_icon(name), "{context}: missing bundled SVG icon {name:?}");
        }
    }

    #[test]
    fn every_action_menu_slash_and_settings_icon_is_bundled_and_colors_use_dots() {
        for spec in ACTIONS {
            assert_valid(target(&(spec.target)()), spec.label_key);
        }

        for os in [Os::Mac, Os::Windows, Os::Linux, Os::Web] {
            let mut menu_actions = Vec::new();
            for m in app_menus_for(os) {
                AppMenuItem::collect_actions(&m.items, &mut menu_actions);
            }
            for act in menu_actions {
                assert_valid(act.icon(), act.menu_label_key());
            }
        }

        for &act in SLASH_ACTIONS {
            assert_valid(act.icon(), act.spec().label_key);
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

        for (idx, &c) in flowie_core::markup::COLORS.iter().enumerate() {
            assert_eq!(target(&crate::commands::builtin::color_target(c)), VisualIcon::ColorDot(idx));
        }
        assert_eq!(target(&crate::commands::builtin::color_target("none")), VisualIcon::Svg("eraser"));
    }
}
