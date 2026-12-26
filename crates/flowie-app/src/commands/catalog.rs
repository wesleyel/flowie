//! Searchable Command Palette catalog projected directly from [`crate::commands::actions::ACTIONS`]
//! plus user custom commands, macros, and script bindings from [`AppConfig::bindings`].

use std::collections::HashSet;

use crate::actions::actions::{self, ActionId};
use crate::actions::{icons, keymap};
use crate::command_schema::BindingTarget;
use crate::commands::CommandState;
use crate::config::AppConfig;
use flowie_ui::i18n::{self, t};
use flowie_ui::platform::{self, Os};
use flowie_ui::ui::icons::VisualIcon;

/// One snapshotted entry in the Command Palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandPaletteItem {
    pub target: BindingTarget,
    pub label: String,
    pub english_label: String,
    pub group_label: String,
    pub english_group_label: String,
    pub aliases: String,
    pub icon: VisualIcon,
    /// Primary keyboard stroke for [`flowie_ui::components::ShortcutCaps`] keycaps (e.g. `"cmd-shift-k"`).
    pub shortcut_keys: Option<String>,
    /// All active bindings formatted for text search (e.g. `"⌘⇧K"` / `"Ctrl+Shift+K"`).
    pub shortcut_text: String,
    pub enabled: bool,
    pub checked: bool,
}

fn target_dedup_key(target: &BindingTarget) -> String {
    serde_json::to_string(target).unwrap_or_default()
}

fn format_shortcut_pair(os: Os, keys: &[String]) -> (Option<String>, String) {
    let primary = keys.iter().find(|k| !k.starts_with("mouse-")).cloned();
    let text = keys.iter().map(|k| platform::key_text_on(os, k)).collect::<Vec<_>>().join(" ");
    (primary, text)
}

/// Build the Command Palette catalog from [`actions::ACTIONS`] (`in_palette: true`) and user custom
/// bindings, with live [`CommandState`] snapshotted via `evaluate` before any overlay steals focus.
pub fn build_command_catalog(
    os: Os,
    config: &AppConfig,
    mut evaluate: impl FnMut(&BindingTarget) -> CommandState,
) -> Vec<CommandPaletteItem> {
    let mut seen: HashSet<String> = HashSet::with_capacity(actions::ACTIONS.len());
    let mut items: Vec<CommandPaletteItem> = Vec::with_capacity(actions::ACTIONS.len());

    // Use the browser keymap for lookup, but the host's modifier names for searching.
    let display_os = if os == Os::Web { platform::key_os() } else { os };

    // 1. Built-in user actions declared in `actions::ACTIONS`.
    for spec in actions::ACTIONS.iter().filter(|a| a.in_palette) {
        if os == Os::Web && spec.id == ActionId::Quit {
            continue;
        }
        let target = (spec.target)();
        seen.insert(target_dedup_key(&target));
        let state = evaluate(&target);
        let keys = keymap::keys_for_action_on(os, spec.id, config);
        let (shortcut_keys, shortcut_text) = format_shortcut_pair(display_os, &keys);
        items.push(CommandPaletteItem {
            target,
            label: state.label_override.unwrap_or_else(|| spec.label().to_string()),
            english_label: spec.english_label().to_string(),
            group_label: spec.group.label().to_string(),
            english_group_label: spec.group.english_label().to_string(),
            aliases: spec.aliases().to_string(),
            icon: spec.icon,
            shortcut_keys,
            shortcut_text,
            enabled: state.enabled,
            checked: state.checked,
        });
    }

    // 2. User custom commands / macros / script bindings from `AppConfig.bindings`.
    for rule in &config.bindings {
        if rule.shortcut_id.is_some() {
            continue;
        }
        let Some(target) = rule.target.clone() else { continue };
        if !seen.insert(target_dedup_key(&target)) {
            continue;
        }
        let state = evaluate(&target);
        let (fallback_label, fallback_english) = match &target {
            BindingTarget::Macro(spec) => {
                let name = spec
                    .name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| spec.steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(" → "));
                (name.clone(), name)
            }
            BindingTarget::Script(inv) => (inv.script_id.clone(), inv.script_id.clone()),
            BindingTarget::Command { id, .. } => match actions::by_target(&target).or_else(|| actions::by_command_id(id.as_str())) {
                Some(spec) => (spec.label().to_string(), spec.english_label().to_string()),
                None => (id.as_str().to_string(), id.as_str().to_string()),
            },
        };
        let label = state.label_override.unwrap_or(fallback_label);
        let raw_chord = rule.chord.as_str();
        let (shortcut_keys, shortcut_text) = if raw_chord.is_empty() || rule.chord.is_mouse() {
            (None, if raw_chord.is_empty() { String::new() } else { platform::key_text_on(display_os, raw_chord) })
        } else {
            (Some(raw_chord.to_string()), platform::key_text_on(display_os, raw_chord))
        };
        let icon = icons::target(&target);
        items.push(CommandPaletteItem {
            target,
            label,
            english_label: fallback_english,
            group_label: t!("palette.group.custom").to_string(),
            english_group_label: i18n::english_text("palette.group.custom").to_string(),
            aliases: String::new(),
            icon,
            shortcut_keys,
            shortcut_text,
            enabled: state.enabled,
            checked: state.checked,
        });
    }

    // Enabled commands always sort ahead of disabled ones, preserving action table order within each partition.
    items.sort_by_key(|item| !item.enabled);
    items
}

/// Filter and rank command palette items against whitespace-separated query tokens.
/// Matches case-insensitively across localized label, English fallback label, group label,
/// aliases, command id, and shortcut text.
pub fn filter_command_items(items: &[CommandPaletteItem], query: &str) -> Vec<usize> {
    let trimmed = query.trim().to_lowercase();
    if trimmed.is_empty() {
        return (0..items.len()).collect();
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let mut scored: Vec<(bool, u8, usize)> = Vec::new();

    for (ix, item) in items.iter().enumerate() {
        let label = item.label.to_lowercase();
        let en = item.english_label.to_lowercase();
        let group = item.group_label.to_lowercase();
        let en_group = item.english_group_label.to_lowercase();
        let aliases = item.aliases.to_lowercase();
        let shortcut = item.shortcut_text.to_lowercase();
        let raw_keys = item.shortcut_keys.as_deref().unwrap_or("").to_lowercase();
        let cmd_id = match &item.target {
            BindingTarget::Command { id, .. } => id.as_str().to_lowercase(),
            BindingTarget::Macro(_) | BindingTarget::Script(_) => String::new(),
        };

        let matches = tokens.iter().all(|tok| {
            label.contains(tok)
                || en.contains(tok)
                || group.contains(tok)
                || en_group.contains(tok)
                || aliases.contains(tok)
                || shortcut.contains(tok)
                || raw_keys.contains(tok)
                || cmd_id.contains(tok)
        });
        if !matches {
            continue;
        }

        let tier = if label.starts_with(&trimmed) || en.starts_with(&trimmed) {
            0
        } else if tokens.iter().all(|tok| label.contains(tok) || en.contains(tok)) {
            1
        } else {
            2
        };
        scored.push((!item.enabled, tier, ix));
    }

    scored.sort_by_key(|&(disabled, tier, ix)| (disabled, tier, ix));
    scored.into_iter().map(|(_, _, ix)| ix).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_schema::{CommandId, KeybindingRule, MacroErrorPolicy, MacroSpec, MacroStep, TriggerChord, UndoGroupPolicy};

    #[test]
    fn catalog_projects_all_palette_actions_and_merges_custom_bindings() {
        let mut cfg = AppConfig::default();
        cfg.bindings.push(KeybindingRule {
            shortcut_id: None,
            chord: TriggerChord::Keys("cmd-alt-9".into()),
            when: None,
            target: Some(BindingTarget::Macro(MacroSpec {
                name: Some("Daily Setup".into()),
                steps: vec![MacroStep { id: CommandId::new("nav.today"), args: serde_json::Value::Null, bind_output: None }],
                on_error: MacroErrorPolicy::RollbackAll,
                undo_group: UndoGroupPolicy::SingleStep,
            })),
        });

        let items = build_command_catalog(Os::Mac, &cfg, |_| CommandState::default());

        let keys: HashSet<String> = items.iter().map(|it| target_dedup_key(&it.target)).collect();
        assert_eq!(keys.len(), items.len(), "catalog must not contain duplicate targets");

        assert!(items.iter().any(|it| it.target == BindingTarget::simple("nav.toggle_sidebar")));
        assert!(items.iter().any(|it| it.target == crate::actions::targets::wrap_target("**", "**")));
        assert!(!items.iter().any(|it| it.target == BindingTarget::simple("edit.left")));
        assert!(!items.iter().any(|it| it.target == BindingTarget::simple("app.command_palette")));

        for id in ["file.export_opml", "file.export_text", "nav.whats_new", "app.tutorial", "search.save"] {
            assert!(items.iter().any(|it| it.target == BindingTarget::simple(id)), "missing command {id}");
        }

        assert!(items.iter().any(|it| it.target == crate::actions::targets::wrap_target("~~", "~~")));
        assert!(items.iter().any(|it| it.target == crate::actions::targets::wrap_target("$$", "$$")));
        assert!(items.iter().any(|it| it.label == "Daily Setup"));

        for it in &items {
            if let VisualIcon::Svg(name) = it.icon {
                assert!(flowie_ui::ui::icons::has_icon(name), "missing embedded icon {:?} for {:?}", name, it.label);
            }
        }
        let red = items.iter().find(|it| it.target == crate::actions::targets::color_target("red")).unwrap();
        assert_eq!(red.icon, VisualIcon::ColorDot(0));
    }

    #[test]
    fn web_history_commands_show_only_custom_keyboard_shortcuts() {
        let history = [(ActionId::PageBack, "ctrl-shift-f8"), (ActionId::PageForward, "ctrl-shift-f9")];
        let mut custom = AppConfig::default();
        for (action, chord) in history {
            custom.set_shortcut_override(action.shortcut_id().unwrap(), vec![chord.into()]);
        }

        for (cfg, customized) in [(AppConfig::default(), false), (custom, true)] {
            let catalog = build_command_catalog(Os::Web, &cfg, |_| CommandState::default());
            for (action, chord) in history {
                let item = catalog.iter().find(|it| it.target == action.target()).expect("missing Web history command");
                assert_eq!(item.shortcut_keys.as_deref(), customized.then_some(chord));
            }
        }
    }

    #[test]
    fn filter_matches_localized_english_group_and_shortcut_and_sorts_enabled_first() {
        let cfg = AppConfig::default();

        let items = build_command_catalog(Os::Windows, &cfg, |bt| {
            if bt.simple_command_id() == Some("nav.star") {
                CommandState { enabled: false, checked: false, label_override: None }
            } else if bt.simple_command_id() == Some("nav.toggle_sidebar") {
                CommandState { enabled: true, checked: true, label_override: None }
            } else {
                CommandState::default()
            }
        });

        let first_disabled = items.iter().position(|it| !it.enabled).unwrap();
        assert!(items[..first_disabled].iter().all(|it| it.enabled));
        assert!(items[first_disabled..].iter().all(|it| !it.enabled));

        let sidebar = items.iter().find(|it| it.target == BindingTarget::simple("nav.toggle_sidebar")).unwrap();
        assert!(sidebar.checked);

        let opml_hits = filter_command_items(&items, "export opml");
        assert!(opml_hits.iter().any(|&ix| items[ix].target == BindingTarget::simple("file.export_opml")));

        let key_hits = filter_command_items(&items, "ctrl+\\");
        assert!(key_hits.iter().any(|&ix| items[ix].target == BindingTarget::simple("nav.toggle_sidebar")));

        let alias_hits = filter_command_items(&items, "latex");
        assert!(alias_hits.iter().any(|&ix| items[ix].target == crate::actions::targets::wrap_target("$", "$")));

        let group_hits = filter_command_items(&items, "navigation");
        assert!(group_hits.iter().any(|&ix| items[ix].target == BindingTarget::simple("nav.zoom_home")));
    }

    #[test]
    fn filter_matches_both_chinese_and_english_fallback() {
        let items = vec![CommandPaletteItem {
            target: BindingTarget::simple("file.export_opml"),
            label: "导出为 OPML…".into(),
            english_label: "Export as OPML…".into(),
            group_label: "应用".into(),
            english_group_label: "App".into(),
            aliases: String::new(),
            icon: VisualIcon::Svg("file-code"),
            shortcut_keys: None,
            shortcut_text: String::new(),
            enabled: true,
            checked: false,
        }];

        assert_eq!(filter_command_items(&items, "导出"), vec![0]);
        assert_eq!(filter_command_items(&items, "export"), vec![0]);
        assert_eq!(filter_command_items(&items, "app opml"), vec![0]);
        assert!(filter_command_items(&items, "nonexistent").is_empty());
    }

    #[test]
    fn toggle_theme_is_searchable_by_theme_light_dark_and_chinese_keywords() {
        let cfg = AppConfig::default();
        let items = build_command_catalog(Os::Mac, &cfg, |_| CommandState::default());
        let target = BindingTarget::simple("app.toggle_theme");
        let entry = items.iter().find(|it| it.target == target).expect("toggle_theme missing from catalog");
        assert_eq!(entry.shortcut_keys.as_deref(), Some("cmd-shift-l"));
        assert_eq!(entry.icon, VisualIcon::Svg("sun-moon"));

        for query in [
            "主题",
            "切换主题",
            "明暗",
            "明暗切换",
            "黑白",
            "浅色",
            "浅色模式",
            "深色",
            "深色模式",
            "夜间",
            "夜间模式",
            "theme",
            "light",
            "dark",
            "appearance",
            "cmd-shift-l",
        ] {
            let hits = filter_command_items(&items, query);
            assert!(hits.iter().any(|&ix| items[ix].target == target), "query {query:?} did not match app.toggle_theme");
        }
    }
}
