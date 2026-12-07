//! Deduplicated searchable catalog of all commands for the Command Palette.
//!
//! Aggregates commands from four sources in priority order:
//! 1. Named shortcuts from [`keymap::DEFAULTS`] (excluding raw character/caret motions),
//! 2. Menu-only leaf actions from [`keymap::app_menus_for`],
//! 3. Slash-only commands from [`builtin::SLASH`] (also enriching existing items with aliases/icons),
//! 4. User custom commands, macros, and script bindings from [`AppConfig::bindings`].

use std::collections::{HashMap, HashSet};

use crate::command_schema::{BindingTarget, CommandCategory};
use crate::commands::builtin::{SlashCmd, SLASH};
use crate::commands::keymap::{self, AppMenuItem};
use crate::commands::{CommandRegistry, CommandState};
use crate::config::AppConfig;
use crate::i18n::{self, t};
use crate::platform::{self, Os};

/// Raw typing / caret-motion shortcuts omitted from the command palette to keep it focused on actions.
const EXCLUDED_SHORTCUTS: &[&str] = &[
    "newline",
    "line-break",
    "backspace",
    "delete",
    "delete-word",
    "kill-line",
    "yank",
    "left",
    "right",
    "up",
    "down",
    "word-left",
    "word-right",
    "select-left",
    "select-right",
    "select-word-left",
    "select-word-right",
    "select-up",
    "select-down",
    "select-page-up",
    "select-page-down",
    "home",
    "end",
    "select-home",
    "select-end",
    "escape",
    "command-palette",
];

/// One snapshotted entry in the Command Palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandPaletteItem {
    pub target: BindingTarget,
    pub label: String,
    pub english_label: String,
    pub group_label: String,
    pub english_group_label: String,
    pub aliases: String,
    pub icon: &'static str,
    /// Primary shortcut stroke for [`crate::components::Shortcut`] keycaps (e.g. `"cmd-shift-p"`).
    pub shortcut_keys: Option<String>,
    /// All active key bindings formatted for text search (e.g. `"⇧⌘P"` / `"Ctrl+Shift+P"`).
    pub shortcut_text: String,
    pub enabled: bool,
    pub checked: bool,
}

fn target_dedup_key(target: &BindingTarget) -> String {
    serde_json::to_string(target).unwrap_or_default()
}

fn valid_icon(name: &'static str) -> Option<&'static str> {
    let target = format!("icons/{name}.svg");
    crate::ui::icons::ICONS.iter().any(|(path, _)| *path == target).then_some(name)
}

fn group_default_icon(group: &str) -> &'static str {
    match group {
        "editing" => "notebook-pen",
        "formatting" => "highlighter",
        "outline" => "list",
        "navigation" => "chevron-right",
        "search" => "search",
        "file" => "package",
        _ => "command",
    }
}

fn category_group_id(cat: CommandCategory) -> &'static str {
    match cat {
        CommandCategory::Editing => "editing",
        CommandCategory::Formatting => "formatting",
        CommandCategory::Outline => "outline",
        CommandCategory::Navigation => "navigation",
        CommandCategory::Search => "search",
        CommandCategory::File | CommandCategory::App => "app",
    }
}

fn resolve_icon(
    target: &BindingTarget,
    registry: &CommandRegistry,
    slash_meta: Option<&'static SlashCmd>,
    fallback_group: &str,
) -> &'static str {
    if let BindingTarget::Command { id, .. } = target {
        if let Some(name) = registry.get(id).and_then(|s| s.icon).and_then(valid_icon) {
            return name;
        }
    }
    if let Some(name) = slash_meta.and_then(|s| valid_icon(s.icon)) {
        return name;
    }
    group_default_icon(fallback_group)
}

fn format_shortcut_pair(os: Os, keys: &[String]) -> (Option<String>, String) {
    let primary = keys.first().cloned();
    let text = keys.iter().map(|k| platform::key_text_on(os, k)).collect::<Vec<_>>().join(" ");
    (primary, text)
}

/// Build the full, deduplicated command palette catalog with live [`CommandState`] snapshotted
/// via `evaluate` before any overlay steals focus.
pub fn build_command_catalog(
    os: Os,
    config: &AppConfig,
    registry: &CommandRegistry,
    mut evaluate: impl FnMut(&BindingTarget) -> CommandState,
) -> Vec<CommandPaletteItem> {
    let slash_by_key: HashMap<String, &'static SlashCmd> = SLASH.iter().map(|cmd| (target_dedup_key(&(cmd.target)()), cmd)).collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut items: Vec<CommandPaletteItem> = Vec::new();

    // 1. Named commands from `keymap::DEFAULTS`.
    for row in keymap::rows() {
        if EXCLUDED_SHORTCUTS.contains(&row.shortcut_id) {
            continue;
        }
        if os == Os::Web && row.shortcut_id == "quit" {
            continue;
        }
        let target = (row.target)();
        let key = target_dedup_key(&target);
        if !seen.insert(key.clone()) {
            continue;
        }
        let state = evaluate(&target);
        let slash_meta = slash_by_key.get(&key).copied();
        let keys = keymap::keys_on(os, row.shortcut_id, config);
        let (shortcut_keys, shortcut_text) = format_shortcut_pair(os, &keys);
        let icon = resolve_icon(&target, registry, slash_meta, row.group);
        let label = state.label_override.unwrap_or_else(|| row.label().to_string());
        items.push(CommandPaletteItem {
            target,
            label,
            english_label: row.english_label().to_string(),
            group_label: keymap::group_label(row.group).to_string(),
            english_group_label: i18n::english_text(&format!("group.{}", row.group)).to_string(),
            aliases: slash_meta.map(|s| s.aliases.to_string()).unwrap_or_default(),
            icon,
            shortcut_keys,
            shortcut_text,
            enabled: state.enabled,
            checked: state.checked,
        });
    }

    // 2. Menu-only leaf commands from `keymap::app_menus_for`.
    for menu in keymap::app_menus_for(os) {
        let group_label = menu.name.to_string();
        let english_group_label = menu.english_name().to_string();
        let mut actions = Vec::new();
        AppMenuItem::collect_actions(&menu.items, &mut actions);
        for (label, label_key, shortcut_id, target) in actions {
            let target = target();
            if target.simple_command_id() == Some("app.command_palette") {
                continue;
            }
            let key = target_dedup_key(&target);
            if !seen.insert(key.clone()) {
                continue;
            }
            let state = evaluate(&target);
            let slash_meta = slash_by_key.get(&key).copied();
            let keys = shortcut_id.map(|sid| keymap::keys_on(os, sid, config)).unwrap_or_default();
            let (shortcut_keys, shortcut_text) = format_shortcut_pair(os, &keys);
            let fallback_group = match &target {
                BindingTarget::Command { id, .. } => registry.get(id).map(|s| category_group_id(s.category)).unwrap_or("app"),
                _ => "app",
            };
            let icon = resolve_icon(&target, registry, slash_meta, fallback_group);
            items.push(CommandPaletteItem {
                target,
                label: state.label_override.unwrap_or_else(|| label.to_string()),
                english_label: i18n::english_text(label_key).to_string(),
                group_label: group_label.clone(),
                english_group_label: english_group_label.clone(),
                aliases: slash_meta.map(|s| s.aliases.to_string()).unwrap_or_default(),
                icon,
                shortcut_keys,
                shortcut_text,
                enabled: state.enabled,
                checked: state.checked,
            });
        }
    }

    // 3. Slash-only commands from `builtin::SLASH`.
    for cmd in SLASH {
        let target = (cmd.target)();
        let key = target_dedup_key(&target);
        if !seen.insert(key) {
            continue;
        }
        let state = evaluate(&target);
        let group_id = match &target {
            BindingTarget::Command { id, .. } => registry.get(id).map(|s| category_group_id(s.category)).unwrap_or("formatting"),
            _ => "formatting",
        };
        let icon = resolve_icon(&target, registry, Some(cmd), group_id);
        items.push(CommandPaletteItem {
            target,
            label: state.label_override.unwrap_or_else(|| cmd.label().to_string()),
            english_label: i18n::english_text(&format!("slash.{}", cmd.id)).to_string(),
            group_label: keymap::group_label(group_id).to_string(),
            english_group_label: i18n::english_text(&format!("group.{group_id}")).to_string(),
            aliases: cmd.aliases.to_string(),
            icon,
            shortcut_keys: None,
            shortcut_text: String::new(),
            enabled: state.enabled,
            checked: state.checked,
        });
    }

    // 4. User custom commands / macros / script bindings from `AppConfig.bindings`.
    for rule in &config.bindings {
        if rule.shortcut_id.is_some() {
            continue;
        }
        let Some(target) = rule.target.clone() else { continue };
        let key = target_dedup_key(&target);
        if !seen.insert(key) {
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
            BindingTarget::Command { id, .. } => match registry.get(id) {
                Some(spec) => (i18n::text(spec.title_key).to_string(), i18n::english_text(spec.title_key).to_string()),
                None => (id.as_str().to_string(), id.as_str().to_string()),
            },
        };
        let label = state.label_override.unwrap_or(fallback_label);
        let raw_chord = rule.chord.as_str();
        let (shortcut_keys, shortcut_text) =
            if raw_chord.is_empty() { (None, String::new()) } else { (Some(raw_chord.to_string()), platform::key_text_on(os, raw_chord)) };
        items.push(CommandPaletteItem {
            target,
            label,
            english_label: fallback_english,
            group_label: t!("palette.group.custom").to_string(),
            english_group_label: i18n::english_text("palette.group.custom").to_string(),
            aliases: String::new(),
            icon: "command",
            shortcut_keys,
            shortcut_text,
            enabled: state.enabled,
            checked: state.checked,
        });
    }

    // Enabled commands always sort ahead of disabled ones, preserving catalog order within each partition.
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
    use crate::commands::builtin::register_builtins;

    fn test_registry() -> CommandRegistry {
        let mut reg = CommandRegistry::new();
        register_builtins(&mut reg);
        reg
    }

    #[test]
    fn catalog_collects_and_deduplicates_all_sources() {
        let reg = test_registry();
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

        let items = build_command_catalog(Os::Mac, &cfg, &reg, |_| CommandState::default());

        // Deduplicated by canonical BindingTarget.
        let keys: HashSet<String> = items.iter().map(|it| target_dedup_key(&it.target)).collect();
        assert_eq!(keys.len(), items.len(), "catalog must not contain duplicate targets");

        // Named DEFAULTS commands present (e.g. sidebar, bold, zoom_in), raw motions excluded.
        assert!(items.iter().any(|it| it.target == BindingTarget::simple("nav.toggle_sidebar")));
        assert!(items.iter().any(|it| it.target == crate::commands::builtin::wrap_target("**", "**")));
        assert!(!items.iter().any(|it| it.target == BindingTarget::simple("edit.left")));
        assert!(!items.iter().any(|it| it.target == BindingTarget::simple("app.command_palette")));

        // Menu-only leaf commands present.
        for id in ["file.export_opml", "file.export_text", "nav.whats_new", "app.tutorial", "search.save"] {
            assert!(items.iter().any(|it| it.target == BindingTarget::simple(id)), "missing menu-only command {id}");
        }

        // Slash-only commands present.
        assert!(items.iter().any(|it| it.target == crate::commands::builtin::wrap_target("~~", "~~")));
        assert!(items.iter().any(|it| it.target == crate::commands::builtin::wrap_target("$$", "$$")));

        // Custom user macro present.
        assert!(items.iter().any(|it| it.label == "Daily Setup"));

        // Every resolved icon exists in embedded assets.
        for it in &items {
            assert!(valid_icon(it.icon).is_some(), "missing embedded icon {:?} for {:?}", it.icon, it.label);
        }
    }

    #[test]
    fn filter_matches_localized_english_group_and_shortcut_and_sorts_enabled_first() {
        let reg = test_registry();
        let cfg = AppConfig::default();

        // Simulate `nav.star` disabled and `nav.toggle_sidebar` checked.
        let items = build_command_catalog(Os::Windows, &cfg, &reg, |bt| {
            if bt.simple_command_id() == Some("nav.star") {
                CommandState { enabled: false, checked: false, label_override: None }
            } else if bt.simple_command_id() == Some("nav.toggle_sidebar") {
                CommandState { enabled: true, checked: true, label_override: None }
            } else {
                CommandState::default()
            }
        });

        // Enabled items precede disabled items.
        let first_disabled = items.iter().position(|it| !it.enabled).unwrap();
        assert!(items[..first_disabled].iter().all(|it| it.enabled));
        assert!(items[first_disabled..].iter().all(|it| !it.enabled));

        // Checked state preserved.
        let sidebar = items.iter().find(|it| it.target == BindingTarget::simple("nav.toggle_sidebar")).unwrap();
        assert!(sidebar.checked);

        // Matches English label, group label, aliases, and shortcut text.
        let opml_hits = filter_command_items(&items, "export opml");
        assert!(opml_hits.iter().any(|&ix| items[ix].target == BindingTarget::simple("file.export_opml")));

        let key_hits = filter_command_items(&items, "ctrl+\\");
        assert!(key_hits.iter().any(|&ix| items[ix].target == BindingTarget::simple("nav.toggle_sidebar")));

        let alias_hits = filter_command_items(&items, "latex");
        assert!(alias_hits.iter().any(|&ix| items[ix].target == crate::commands::builtin::wrap_target("$", "$")));

        let group_hits = filter_command_items(&items, "navigation");
        assert!(group_hits.iter().any(|&ix| items[ix].target == BindingTarget::simple("nav.zoom_home")));
    }

    #[test]
    fn filter_matches_both_chinese_and_english_fallback() {
        let items = vec![CommandPaletteItem {
            target: BindingTarget::simple("file.export_opml"),
            label: "导出为 OPML…".into(),
            english_label: "Export as OPML…".into(),
            group_label: "文件".into(),
            english_group_label: "File".into(),
            aliases: String::new(),
            icon: "package",
            shortcut_keys: None,
            shortcut_text: String::new(),
            enabled: true,
            checked: false,
        }];

        assert_eq!(filter_command_items(&items, "导出"), vec![0]);
        assert_eq!(filter_command_items(&items, "export"), vec![0]);
        assert_eq!(filter_command_items(&items, "file opml"), vec![0]);
        assert!(filter_command_items(&items, "nonexistent").is_empty());
    }
}
