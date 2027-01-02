//! Unified keymap engine: projections over [`crate::actions::actions`], user
//! `KeybindingRule` overlays (including multi-key sequences, macros, and script bindings),
//! layered `WhenExpr` precedence, conflict detection, and shared application menu trees.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{App, KeyBinding, KeyBindingContextPredicate, Menu, MenuItem, SharedString};

use crate::actions::actions::{self, ActionId, ActionSpec};
use crate::command_schema::{BindingTarget, CommandState, ContextLayer, ContextSnapshot, MouseNavButton, TriggerChord, WhenExpr};
use crate::config::AppConfig;
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, Os};

/// Customizable shortcut actions in Settings → Shortcuts table order.
pub fn rows() -> Vec<&'static ActionSpec> {
    actions::shortcut_actions().collect()
}

/// Keep the gesture in the outline and its Settings hint on the same hosts.
pub(crate) fn supports_outline_ctrl_wheel(platform: gpui::PlatformInfo) -> bool {
    use gpui::{OperatingSystem, PlatformTarget};
    platform.target == PlatformTarget::Native && matches!(platform.os, OperatingSystem::Windows | OperatingSystem::Linux)
}

pub fn keys_for(shortcut_id: &str, config: &AppConfig) -> Vec<String> {
    keys_on(platform::OS, shortcut_id, config)
}

pub fn keys_on(os: Os, shortcut_id: &str, config: &AppConfig) -> Vec<String> {
    if let Some(overridden) = config.override_keys_for(shortcut_id) {
        return overridden;
    }
    let Some(spec) = actions::by_shortcut_id(shortcut_id) else {
        return Vec::new();
    };
    let mut out: Vec<String> = spec.chords.iter().map(|c| c.keys_on(os)).filter(|k| !k.is_empty()).map(str::to_string).collect();
    out.dedup();
    out
}

/// Effective bindings for `action` on `os`, checking its `shortcut_id` first and falling back
/// to custom target rules in `AppConfig::bindings`.
pub fn keys_for_action_on(os: Os, action: ActionId, config: &AppConfig) -> Vec<String> {
    if let Some(sid) = action.shortcut_id() {
        let keys = keys_on(os, sid, config);
        if !keys.is_empty() || config.override_keys_for(sid).is_some() {
            return keys;
        }
    }
    let target = action.target();
    config
        .bindings
        .iter()
        .filter(|r| r.shortcut_id.is_none() && r.target.as_ref() == Some(&target) && !r.chord.as_str().is_empty())
        .map(|r| r.chord.as_str().to_string())
        .collect()
}

/// Primary non-mouse keyboard stroke for `action` on `os`.
pub fn primary_key_for_action_on(os: Os, action: ActionId, config: &AppConfig) -> Option<String> {
    keys_for_action_on(os, action, config).into_iter().find(|k| !k.starts_with("mouse-"))
}

/// Primary non-mouse keyboard stroke for `action` on the current platform.
pub fn primary_key_for_action(action: ActionId, config: &AppConfig) -> Option<String> {
    primary_key_for_action_on(platform::OS, action, config)
}

/// Primary active keyboard stroke for `target` on the current platform (respecting user overrides), if any.
pub fn primary_key_for_target(target: &BindingTarget, config: &AppConfig) -> Option<String> {
    if let Some(spec) = actions::by_target(target) {
        if let Some(first) = primary_key_for_action(spec.id, config) {
            return Some(first);
        }
        if spec.shortcut_id.and_then(|sid| config.override_keys_for(sid)).is_some() {
            return None;
        }
    }
    for rule in &config.bindings {
        if rule.shortcut_id.is_none() && rule.target.as_ref() == Some(target) && !rule.chord.is_mouse() && !rule.chord.as_str().is_empty() {
            return Some(rule.chord.as_str().to_string());
        }
    }
    None
}

/// A binding's first non-mouse keyboard stroke formatted as prose ("⌘K", "Ctrl+K") on `os`,
/// or `None` when unbound.
pub fn shortcut_text_on(os: Os, shortcut_id: &str, config: &AppConfig) -> Option<String> {
    let display_os = if os == Os::Web { platform::key_os() } else { os };
    keys_on(os, shortcut_id, config).into_iter().find(|k| !k.starts_with("mouse-")).map(|k| platform::key_text_on(display_os, &k))
}

/// A binding's first non-mouse keyboard stroke formatted as prose on the current platform,
/// or `None` when unbound.
pub fn shortcut_text(shortcut_id: &str, config: &AppConfig) -> Option<String> {
    shortcut_text_on(platform::OS, shortcut_id, config)
}

/// A binding's first key as prose ("⌘K", "Ctrl+K") for hints/toasts, else its localized label.
pub fn hint(shortcut_id: &str, config: &AppConfig) -> String {
    shortcut_text(shortcut_id, config)
        .unwrap_or_else(|| actions::by_shortcut_id(shortcut_id).map(|a| a.label().to_string()).unwrap_or_default())
}

#[derive(Clone, Debug)]
struct EffectiveEntry {
    rule_id: String,
    shortcut_id: Option<&'static str>,
    in_text_field: bool,
    chord: TriggerChord,
    when: Option<String>,
    target: BindingTarget,
}

fn effective_entries(os: Os, config: &AppConfig) -> Vec<EffectiveEntry> {
    let mut entries = Vec::new();

    for spec in actions::shortcut_actions() {
        let Some(sid) = spec.shortcut_id else { continue };
        if let Some(custom_keys) = config.override_keys_for(sid) {
            let mut seen_ctx: HashSet<Option<&'static str>> = HashSet::new();
            let contexts: Vec<Option<&'static str>> = if spec.chords.is_empty() {
                vec![spec.default_when]
            } else {
                spec.chords.iter().map(|c| c.when).filter(|w| seen_ctx.insert(*w)).collect()
            };
            for ctx in contexts {
                for raw in &custom_keys {
                    if let Some(chord) = TriggerChord::parse_str(raw) {
                        entries.push(EffectiveEntry {
                            rule_id: sid.to_string(),
                            shortcut_id: Some(sid),
                            in_text_field: spec.in_text_field,
                            chord,
                            when: ctx.map(str::to_string),
                            target: (spec.target)(),
                        });
                    }
                }
            }
        } else {
            for c in spec.chords {
                if let Some(chord) = TriggerChord::parse_str(c.keys_on(os)) {
                    entries.push(EffectiveEntry {
                        rule_id: sid.to_string(),
                        shortcut_id: Some(sid),
                        in_text_field: spec.in_text_field,
                        chord,
                        when: c.when.map(str::to_string),
                        target: (spec.target)(),
                    });
                }
            }
        }
    }

    // Custom user rules (macros, script bindings, extra triggers without a built-in `shortcut_id`).
    for (idx, rule) in config.bindings.iter().enumerate() {
        if rule.shortcut_id.is_some() {
            continue;
        }
        let Some(target) = &rule.target else { continue };
        if rule.chord.as_str().is_empty() {
            continue;
        }
        entries.push(EffectiveEntry {
            rule_id: format!("custom:{idx}"),
            shortcut_id: None,
            in_text_field: false,
            chord: rule.chord.clone(),
            when: rule.when.as_ref().map(|w| w.as_str().to_string()),
            target: target.clone(),
        });
    }

    entries
}

fn contexts_overlap(a: Option<&str>, b: Option<&str>) -> bool {
    !matches!((a, b), (Some("editing"), Some("selecting")) | (Some("selecting"), Some("editing")))
}

/// Returns true if two chords are equal or one is a proper multi-keystroke prefix of the other.
fn chords_collide(a: &TriggerChord, b: &TriggerChord) -> bool {
    match (a, b) {
        (TriggerChord::MouseNav(ma), TriggerChord::MouseNav(mb)) => ma == mb,
        (TriggerChord::Keys(ka), TriggerChord::Keys(kb)) => {
            if ka == kb {
                return true;
            }
            let sa: Vec<&str> = ka.split_whitespace().collect();
            let sb: Vec<&str> = kb.split_whitespace().collect();
            !sa.is_empty() && !sb.is_empty() && (sa.starts_with(&sb) || sb.starts_with(&sa))
        }
        _ => false,
    }
}

/// Shortcut IDs whose effective trigger collides (exact match or sequence prefix)
/// with another binding in an overlapping context.
pub fn conflicts(config: &AppConfig) -> HashSet<&'static str> {
    conflicts_on(platform::OS, config)
}

pub fn conflicts_on(os: Os, config: &AppConfig) -> HashSet<&'static str> {
    binding_conflicts_on(os, config).into_keys().collect()
}

/// One row may have several triggers, and the same trigger can be active in
/// more than one context. Only expose peers that are themselves Settings rows.
#[derive(Default)]
pub(crate) struct BindingConflicts {
    pub chords: HashSet<TriggerChord>,
    /// Peer id plus its gesture only when it differs (sequence prefix).
    pub peers: Vec<(&'static str, Option<TriggerChord>)>,
}

pub(crate) fn binding_conflicts_on(os: Os, config: &AppConfig) -> HashMap<&'static str, BindingConflicts> {
    let entries = effective_entries(os, config);
    let mut out: HashMap<_, BindingConflicts> = HashMap::new();
    for (i, a) in entries.iter().enumerate() {
        for b in &entries[i + 1..] {
            if a.rule_id != b.rule_id && chords_collide(&a.chord, &b.chord) && contexts_overlap(a.when.as_deref(), b.when.as_deref()) {
                for (own, other) in [(a, b), (b, a)] {
                    let Some(id) = own.shortcut_id else { continue };
                    let row = out.entry(id).or_default();
                    row.chords.insert(own.chord.clone());
                    let Some(peer) = other.shortcut_id else { continue };
                    let prefix = (own.chord != other.chord).then(|| other.chord.clone());
                    let detail = (peer, prefix);
                    if !row.peers.contains(&detail) {
                        row.peers.push(detail);
                    }
                }
            }
        }
    }
    out
}

pub fn resolve_mouse_target(button: MouseNavButton, config: &AppConfig, snapshot: &ContextSnapshot) -> Option<BindingTarget> {
    let chord = TriggerChord::MouseNav(button);
    let entries = effective_entries(platform::OS, config);
    let mut best: Option<(ContextLayer, BindingTarget)> = None;
    for entry in entries {
        if entry.chord != chord {
            continue;
        }
        let parsed = entry.when.as_deref().map(|s| WhenExpr(s.to_string()));
        if !snapshot.matches(parsed.as_ref()) {
            continue;
        }
        let layer = parsed.as_ref().map_or(ContextLayer::Shell, WhenExpr::layer);
        if best.as_ref().is_none_or(|(best_layer, _)| layer >= *best_layer) {
            best = Some((layer, entry.target));
        }
    }
    best.map(|(_, target)| target)
}

/// Snapshot of the evaluated native menus, used to skip redundant `set_menus` calls.
///
/// Enabled state is left out: macOS validates every item live when a menu opens, so it
/// never needs a rebuild. Checkmarks are kept apart from the layout because they can be
/// updated in place, while a layout change (a menu or label) needs the whole menu bar
/// rebuilt, which makes it flash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeMenuSignature {
    layout: Vec<(SharedString, Vec<Option<SharedString>>)>,
    checked: Vec<bool>,
}

impl NativeMenuSignature {
    /// Same menus and labels; at most the checkmarks differ.
    pub fn same_layout(&self, other: &Self) -> bool {
        self.layout == other.layout
    }
}

pub struct KeymapEngine;

impl KeymapEngine {
    pub fn install(config: &AppConfig, host_platform: &dyn platform::PlatformHost, cx: &mut App) {
        Self::install_for_os(config, host_platform.capabilities().os, host_platform, cx);
    }

    pub fn install_for_os(config: &AppConfig, os: Os, host_platform: &dyn platform::PlatformHost, cx: &mut App) {
        cx.clear_key_bindings();
        let entries = effective_entries(os, config);
        let mut out = Vec::with_capacity(entries.len() + 8);

        for entry in entries {
            let TriggerChord::Keys(ref keys) = entry.chord else { continue };
            if keys.is_empty() {
                continue;
            }
            let base_ctx = entry.shortcut_id.and_then(|id| host_platform.binding_context(id, entry.when.as_deref()));
            let gpui_ctx = expand_gpui_context(os, &entry, base_ctx.as_deref().or(entry.when.as_deref()));
            let predicate = gpui_ctx.and_then(|expr| {
                KeyBindingContextPredicate::parse(&expr)
                    .map_err(|e| eprintln!("flowie: invalid key context {expr:?}: {e}"))
                    .ok()
                    .map(Rc::new)
            });
            let action = Box::new(entry.target.into_dispatch());
            match KeyBinding::load(keys, action, predicate, false, None, cx) {
                Ok(kb) => out.push(kb),
                Err(e) => eprintln!("flowie: skipping shortcut {keys:?} for {}: {e}", entry.rule_id),
            }
        }

        // Read-only `Selectable` labels (About and Agent panels).
        if let Ok(sel_pred) = KeyBindingContextPredicate::parse("Selectable") {
            let sel_ctx = Some(Rc::new(sel_pred));
            let (copy_key, all_key) = if platform::is_mac_like() { ("cmd-c", "cmd-a") } else { ("ctrl-c", "ctrl-a") };
            out.extend(
                KeyBinding::load(copy_key, Box::new(ActionId::Copy.target().into_dispatch()), sel_ctx.clone(), false, None, cx).ok(),
            );
            out.extend(KeyBinding::load(all_key, Box::new(ActionId::SelectAll.target().into_dispatch()), sel_ctx, false, None, cx).ok());
        }

        // Quick Capture panel chords override embedded outline actions (e.g. `outline.complete`
        // and Windows/Linux `edit.delete_word` on `ctrl-backspace`) at the panel root.
        if let Ok(qc_pred) = KeyBindingContextPredicate::parse("QuickCapture") {
            let qc_ctx = Some(Rc::new(qc_pred));
            let mac_keys = match os {
                Os::Mac => true,
                Os::Windows | Os::Linux => false,
                Os::Web => platform::is_mac_like(),
            };
            let (save_key, open_key, dest_key, clear_key) = if mac_keys {
                ("cmd-enter", "cmd-shift-enter", "cmd-l", "cmd-backspace")
            } else {
                ("ctrl-enter", "ctrl-shift-enter", "ctrl-l", "ctrl-backspace")
            };
            for (k, cmd) in [
                (save_key, "quick_capture.save"),
                (open_key, "quick_capture.save_and_open"),
                (dest_key, "quick_capture.destination"),
                (clear_key, "quick_capture.clear"),
            ] {
                out.extend(KeyBinding::load(k, Box::new(DispatchTarget::simple(cmd)), qc_ctx.clone(), false, None, cx).ok());
            }
        }

        cx.bind_keys(out);
    }

    pub fn build_native_menus_with(os: Os, mut evaluate: impl FnMut(&BindingTarget) -> CommandState) -> (Vec<Menu>, NativeMenuSignature) {
        fn build_items(
            src: Vec<AppMenuItem>,
            sig_items: &mut Vec<Option<SharedString>>,
            checks: &mut Vec<bool>,
            evaluate: &mut impl FnMut(&BindingTarget) -> CommandState,
        ) -> Vec<MenuItem> {
            let mut out = Vec::with_capacity(src.len());
            for it in src {
                match it {
                    AppMenuItem::Action(act) => {
                        let bt = act.target();
                        let state = evaluate(&bt);
                        let name: SharedString = state.label_override.unwrap_or_else(|| act.menu_label().to_string()).into();
                        let checked = state.checked;
                        let disabled = !state.enabled;
                        sig_items.push(Some(name.clone()));
                        checks.push(checked);
                        out.push(MenuItem::Action { name, action: Box::new(bt.into_dispatch()), os_action: None, checked, disabled });
                    }
                    AppMenuItem::Submenu { label, items, .. } => {
                        let sub_name: SharedString = label.into();
                        sig_items.push(Some(sub_name.clone()));
                        let sub = build_items(items, sig_items, checks, evaluate);
                        out.push(MenuItem::Submenu(Menu { disabled: false, name: sub_name, items: sub }));
                    }
                    AppMenuItem::Separator => {
                        sig_items.push(None);
                        out.push(MenuItem::separator());
                    }
                }
            }
            out
        }

        let app_menus = app_menus_for(os);
        let mut menus = Vec::with_capacity(app_menus.len());
        let mut layout = Vec::with_capacity(app_menus.len());
        let mut checks = Vec::new();
        for m in app_menus {
            let menu_name: SharedString = m.name.into();
            let mut sig_items = Vec::with_capacity(m.items.len());
            let items = build_items(m.items, &mut sig_items, &mut checks, &mut evaluate);
            layout.push((menu_name.clone(), sig_items));
            menus.push(Menu { disabled: false, name: menu_name, items });
        }
        (menus, NativeMenuSignature { layout, checked: checks })
    }
}

/// Returns `true` when a single keystroke has no non-shift modifier (`cmd`, `ctrl`, `alt`, `fn`)
/// and produces a typed character (`space` or a single printable scalar), such as `l` or `shift-l`.
pub(crate) fn is_character_producing_stroke(stroke: &str) -> bool {
    let trimmed = stroke.trim();
    if trimmed.is_empty() || trimmed.starts_with("mouse-") {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (mods_str, key) = match lower.strip_suffix('-').filter(|m| m.is_empty() || m.ends_with('-')) {
        Some(mods) => (mods, "-"),
        None => lower.rsplit_once('-').unwrap_or(("", lower.as_str())),
    };
    let has_non_shift_mod = mods_str.split('-').any(|m| {
        matches!(
            m,
            "cmd" | "command" | "super" | "win" | "platform" | "ctrl" | "control" | "secondary" | "alt" | "option" | "fn" | "function"
        )
    });
    if has_non_shift_mod {
        return false;
    }
    if key == "space" {
        return true;
    }
    let mut chars = key.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_control())
}

/// Returns `true` when a key chord or multi-key sequence begins with a character-producing keystroke
/// that would swallow typing if matched while editing text or inside a `TextField`.
pub(crate) fn is_character_producing_chord(keys: &str) -> bool {
    keys.split_whitespace().next().is_some_and(is_character_producing_stroke)
}

fn expand_gpui_context(os: Os, entry: &EffectiveEntry, base: Option<&str>) -> Option<String> {
    let base_expr = base.map(|base_str| {
        // The browser supplies clipboardData in a trusted paste event without
        // Clipboard.read permission. Keep the Web host's non-editing outline
        // binding, but not while a nested field (e.g. empty Find) has focus.
        if os == Os::Web
            && entry.shortcut_id == Some("paste")
            && ActionId::Paste.spec().chords.iter().any(|chord| chord.keys_on(os) == entry.chord.as_str())
        {
            format!("({base_str}) && !TextField")
        } else if entry.in_text_field {
            format!("({base_str}) || TextField")
        } else {
            base_str.to_string()
        }
    });

    let mut guards = Vec::with_capacity(3);
    guards.push("!ShortcutRecorder");
    if let TriggerChord::Keys(keys) = &entry.chord {
        if is_character_producing_chord(keys) {
            guards.push("!editing");
            guards.push("!TextField");
        }
    }

    let guard_expr = guards.join(" && ");
    match base_expr {
        Some(expr) => Some(format!("({expr}) && {guard_expr}")),
        None => Some(guard_expr),
    }
}

// ------------------------------------------------------------------ menus (Layer 3 layout tree)

pub enum AppMenuItem {
    Action(ActionId),
    Submenu { label: &'static str, label_key: &'static str, items: Vec<AppMenuItem> },
    Separator,
}

impl AppMenuItem {
    pub fn collect_actions(items: &[AppMenuItem], out: &mut Vec<ActionId>) {
        for item in items {
            match item {
                AppMenuItem::Action(act) => out.push(*act),
                AppMenuItem::Submenu { items, .. } => Self::collect_actions(items, out),
                AppMenuItem::Separator => {}
            }
        }
    }
}

pub struct AppMenu {
    pub name: &'static str,
    pub name_key: Option<&'static str>,
    pub items: Vec<AppMenuItem>,
}

pub fn app_menus(os: Os) -> Vec<AppMenu> {
    app_menus_for(os)
}

pub fn app_menus_for(os: Os) -> Vec<AppMenu> {
    use ActionId::*;
    use AppMenuItem::{Action as Item, Separator as Sep, Submenu};

    let app_menu = os == Os::Mac;
    let mut file_items = vec![
        Item(NewPage),
        Item(QuickCapture),
        Submenu {
            label: t!("shortcut.startup"),
            label_key: "shortcut.startup",
            items: vec![Item(StartupResume), Item(StartupHome), Item(StartupToday), Item(StartupPinned)],
        },
        Sep,
        Item(Import),
        Item(InsertImage),
        Sep,
        Item(ExportPackage),
        Sep,
        Item(ExportMarkdown),
        Item(ExportOpml),
        Item(ExportText),
        Sep,
        Item(Trash),
    ];
    if !app_menu {
        file_items.push(Sep);
        file_items.push(Item(Settings));
        if os != Os::Web {
            file_items.push(Sep);
            file_items.push(Item(Quit));
        }
    }

    let mut help_items = vec![
        Item(CommandPalette),
        Sep,
        Item(WhatsNew),
        Item(CheckUpdates),
        Item(Tutorial),
        Item(Feedback),
        Sep,
        Item(Privacy),
        Item(Terms),
    ];
    if !app_menu {
        help_items.push(Sep);
        help_items.push(Item(About));
    }

    let mut menus = Vec::new();
    if app_menu {
        menus.push(AppMenu { name: "Flowie", name_key: None, items: vec![Item(About), Sep, Item(Settings), Sep, Item(Quit)] });
    }
    menus.extend([
        AppMenu { name: t!("menu.file.title"), name_key: Some("menu.file.title"), items: file_items },
        AppMenu {
            name: t!("menu.edit.title"),
            name_key: Some("menu.edit.title"),
            items: vec![
                Item(Undo),
                Item(Redo),
                Sep,
                Item(Cut),
                Item(Copy),
                Item(CopyPlain),
                Item(Paste),
                Item(SelectAll),
                Sep,
                Item(Find),
                Item(NextMatch),
                Item(PrevMatch),
                Item(SaveSearch),
            ],
        },
        AppMenu {
            name: t!("menu.format.title"),
            name_key: Some("menu.format.title"),
            items: vec![
                Item(Bold),
                Item(Italic),
                Item(InlineCode),
                Item(Math),
                Item(Highlight),
                Item(Link),
                Item(LinkToBullet),
                Sep,
                Submenu {
                    label: t!("menu.format.color_menu"),
                    label_key: "menu.format.color_menu",
                    items: vec![
                        Item(ColorCycle),
                        Sep,
                        Item(ColorRed),
                        Item(ColorOrange),
                        Item(ColorYellow),
                        Item(ColorGreen),
                        Item(ColorBlue),
                        Item(ColorPurple),
                        Item(ColorGray),
                        Sep,
                        Item(ColorNone),
                    ],
                },
                Submenu {
                    label: t!("menu.format.block_menu"),
                    label_key: "menu.format.block_menu",
                    items: vec![
                        Item(KindBullet),
                        Item(KindH1),
                        Item(KindH2),
                        Item(KindH3),
                        Item(KindText),
                        Item(KindTodo),
                        Item(KindNumbered),
                        Item(KindQuote),
                        Item(KindCode),
                    ],
                },
            ],
        },
        AppMenu {
            name: t!("menu.outline.title"),
            name_key: Some("menu.outline.title"),
            items: vec![
                Item(Complete),
                Item(Note),
                Sep,
                Item(Indent),
                Item(Outdent),
                Item(MoveUp),
                Item(MoveDown),
                Item(DeleteBullet),
                Item(Duplicate),
                Item(MoveTo),
                Item(Mirror),
                Item(ToggleTemplate),
                Item(ManageTemplates),
                Sep,
                Item(Collapse),
                Item(Expand),
                Item(ZoomIn),
                Item(ZoomOut),
                Item(ZoomHome),
                Item(ScrollTop),
                Item(ScrollBottom),
                Item(Jump),
                Item(Star),
                Item(Today),
                Item(Calendar),
                Sep,
                Item(ExpandAll),
                Item(ExpandLevel1),
                Item(ExpandLevel2),
                Item(ExpandLevel3),
                Item(ExpandOneLevel),
                Item(CollapseOneLevel),
                Sep,
                Item(ToggleCompleted),
                Item(ContentWidth),
                Item(IncreaseOutlineText),
                Item(DecreaseOutlineText),
                Item(ResetOutlineText),
                Sep,
                Item(TypewriterMode),
                Item(ReadingMode),
                Item(ToggleSidebar),
            ],
        },
        AppMenu { name: t!("menu.help.title"), name_key: Some("menu.help.title"), items: help_items },
    ]);
    menus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_bindings_can_be_replaced_and_report_conflicts() {
        let mut cfg = AppConfig::default();
        let snap = ContextSnapshot::default();
        assert_eq!(resolve_mouse_target(MouseNavButton::MouseBack, &cfg, &snap).unwrap(), BindingTarget::simple("nav.page_back"));
        cfg.set_shortcut_override("page-back", vec!["cmd-alt-left".into()]);
        assert!(resolve_mouse_target(MouseNavButton::MouseBack, &cfg, &snap).is_none());

        cfg.set_shortcut_override("page-forward", vec!["mouse-forward".into(), "cmd-alt-left".into()]);
        let conflicts = conflicts(&cfg);
        assert!(conflicts.contains("page-back"));
        assert!(conflicts.contains("page-forward"));
    }

    const ALL_OS: [Os; 3] = [Os::Mac, Os::Windows, Os::Linux];

    #[test]
    fn default_bindings_have_no_conflicts_and_parse_on_every_platform() {
        let cfg = AppConfig::default();
        for os in ALL_OS {
            let c = conflicts_on(os, &cfg);
            assert!(c.is_empty(), "{os:?}: default bindings conflict: {c:?}");
            for spec in actions::shortcut_actions() {
                let sid = spec.shortcut_id.unwrap();
                for chord in spec.chords {
                    let keys = chord.keys_on(os);
                    if keys.starts_with("mouse-") {
                        continue;
                    }
                    for stroke in keys.split_whitespace() {
                        gpui::Keystroke::parse(stroke).unwrap_or_else(|e| panic!("{os:?}: invalid keystroke {stroke:?} for {sid}: {e}"));
                    }
                }
            }
        }
    }

    const UNBOUND_BY_DEFAULT: &[&str] = &[
        "color-cycle",
        "color-red",
        "color-orange",
        "color-yellow",
        "color-green",
        "color-blue",
        "color-purple",
        "color-gray",
        "color-none",
        "kind-bullet",
        "kind-h1",
        "kind-h2",
        "kind-h3",
        "kind-text",
        "kind-todo",
        "kind-numbered",
        "kind-quote",
        "kind-code",
        "mirror",
        "mirror-source",
        "link-to",
        "expand-one-level",
        "collapse-one-level",
        "toggle-completed",
        "content-width",
        "star",
        "calendar",
        "import",
        "insert-image",
        "export-md",
        "export-package",
        "trash",
        "quick-capture",
    ];

    #[test]
    fn page_depth_step_is_in_menus_and_palette_and_accepts_custom_outline_bindings() {
        for (sid, command) in [("expand-one-level", "outline.expand_one_level"), ("collapse-one-level", "outline.collapse_one_level")] {
            let spec = actions::by_shortcut_id(sid).expect("missing page-depth action");
            assert!(spec.in_palette && !spec.in_text_field && spec.chords.is_empty());
            let target = BindingTarget::simple(command);
            assert_eq!((spec.target)(), target);
            let mut cfg = AppConfig::default();
            cfg.set_shortcut_override(sid, vec!["ctrl-shift-f9".into()]);
            for os in [Os::Mac, Os::Windows, Os::Linux, Os::Web] {
                let mut items = Vec::new();
                for menu in app_menus_for(os) {
                    AppMenuItem::collect_actions(&menu.items, &mut items);
                }
                assert_eq!(items.iter().filter(|&&id| id == spec.id).count(), 1);
                let entry = effective_entries(os, &cfg).into_iter().find(|e| e.target == target).unwrap();
                assert_eq!(entry.when.as_deref(), actions::by_shortcut_id("level-1").unwrap().default_when);
                assert_eq!(entry.chord.as_str(), "ctrl-shift-f9");
            }
        }
    }

    #[test]
    fn core_shortcuts_have_defaults_and_low_frequency_commands_stay_unbound_by_default() {
        let cfg = AppConfig::default();
        for r in rows() {
            let sid = r.shortcut_id.unwrap();
            if UNBOUND_BY_DEFAULT.contains(&sid) {
                assert!(ALL_OS.iter().all(|&os| keys_on(os, sid, &cfg).is_empty()), "{sid} should be unbound by default");
            } else {
                assert!(ALL_OS.iter().any(|&os| !keys_on(os, sid, &cfg).is_empty()), "{sid} is unexpectedly unbound");
            }
        }
        assert_eq!(keys_on(Os::Mac, "jump", &cfg), vec!["cmd-k"]);
        assert_eq!(keys_on(Os::Mac, "command-palette", &cfg), vec!["cmd-shift-k"]);
        assert_eq!(keys_on(Os::Mac, "toggle-theme", &cfg), vec!["cmd-shift-l"]);
        assert_eq!(keys_on(Os::Windows, "toggle-theme", &cfg), vec!["ctrl-shift-l"]);
        assert_eq!(keys_on(Os::Linux, "toggle-theme", &cfg), vec!["ctrl-shift-l"]);
        assert_eq!(keys_on(Os::Mac, "reading-mode", &cfg), vec!["cmd-alt-r"]);
        assert_eq!(keys_on(Os::Mac, "typewriter-mode", &cfg), vec!["cmd-alt-t"]);
        assert_eq!(keys_on(Os::Mac, "today", &cfg), vec!["cmd-shift-t"]);
        assert_eq!(keys_on(Os::Mac, "home-page", &cfg), vec!["cmd-shift-h"]);
        assert_eq!(keys_on(Os::Mac, "code", &cfg), vec!["cmd-e"]);
        assert_eq!(keys_on(Os::Mac, "math", &cfg), vec!["cmd-shift-e"]);
        assert_eq!(keys_on(Os::Mac, "copy", &cfg), vec!["cmd-c"]);
        assert_eq!(keys_on(Os::Mac, "copy-plain", &cfg), vec!["cmd-shift-c"]);
        assert_eq!(keys_on(Os::Mac, "expand-all", &cfg), vec!["ctrl-0"]);
        assert_eq!(keys_on(Os::Mac, "level-1", &cfg), vec!["ctrl-1"]);
        assert_eq!(keys_on(Os::Mac, "level-2", &cfg), vec!["ctrl-2"]);
        assert_eq!(keys_on(Os::Mac, "level-3", &cfg), vec!["ctrl-3"]);
    }

    #[test]
    fn defaults_off_macos_avoid_cmd_and_altgr() {
        for spec in actions::shortcut_actions() {
            let sid = spec.shortcut_id.unwrap();
            for chord in spec.chords {
                for stroke in chord.other.split_whitespace() {
                    let (mods, _) = platform::split_stroke(stroke);
                    assert!(!mods.contains(&"cmd"), "{sid}: {stroke:?} uses cmd off macOS");
                    assert!(!(mods.contains(&"ctrl") && mods.contains(&"alt")), "{sid}: {stroke:?} is a Ctrl+Alt chord");
                }
            }
        }
    }

    #[test]
    fn app_menus_reference_known_shortcuts_and_keep_settings_and_quit() {
        for os in ALL_OS {
            let menus = app_menus_for(os);
            let mut menu_actions = Vec::new();
            for m in &menus {
                AppMenuItem::collect_actions(&m.items, &mut menu_actions);
            }
            let ids: Vec<&str> = menu_actions.iter().filter_map(|a| a.shortcut_id()).collect();
            for id in &ids {
                assert!(actions::by_shortcut_id(id).is_some(), "{os:?}: menu references unknown shortcut id {id:?}");
            }
            for id in ["settings", "quit"] {
                assert_eq!(ids.iter().filter(|i| **i == id).count(), 1, "{os:?}: {id} should appear once");
            }
        }
    }

    #[test]
    fn native_browser_paste_is_reserved_for_editable_controls() {
        let predicate = |os: Os, cfg: &AppConfig| {
            let paste = effective_entries(os, cfg).into_iter().find(|e| e.shortcut_id == Some("paste")).unwrap();
            let base = if os == Os::Web { "Outline && !editing" } else { "Outline" };
            let expr = expand_gpui_context(os, &paste, Some(base)).unwrap();
            KeyBindingContextPredicate::parse(&expr).unwrap()
        };
        let context = |s: &str| gpui::KeyContext::parse(s).unwrap();
        let mut cfg = AppConfig::default();
        let browser = predicate(Os::Web, &cfg);
        assert!(browser.eval(&[context("Outline selecting")]));
        assert!(!browser.eval(&[context("Outline editing")]));
        let find = [context("Outline"), context("TextField")];
        assert!(browser.depth_of(&find).is_none());
        assert!(predicate(Os::Linux, &cfg).eval(&find));
        assert!(predicate(Os::Mac, &cfg).eval(&find));
        cfg.set_shortcut_override("paste", vec!["alt-v".into()]);
        assert!(predicate(Os::Web, &cfg).eval(&find));
    }

    #[test]
    fn web_history_keeps_browser_keys_free_and_app_navigation_customizable() {
        let mut cfg = AppConfig::default();
        let bindings = [
            (ActionId::PageBack, "mouse-back", "cmd-alt-left", "alt-left", "ctrl-shift-f8"),
            (ActionId::PageForward, "mouse-forward", "cmd-alt-right", "alt-right", "ctrl-shift-f9"),
        ];
        let defaults = effective_entries(Os::Web, &cfg);
        for (action, mouse, mac, other, custom) in bindings {
            let sid = action.shortcut_id().unwrap();
            assert_eq!(keys_on(Os::Mac, sid, &cfg), [mouse, mac]);
            for os in [Os::Windows, Os::Linux] {
                assert_eq!(keys_on(os, sid, &cfg), [mouse, other]);
            }
            assert_eq!(keys_on(Os::Web, sid, &cfg), [mouse]);
            assert_eq!(shortcut_text_on(Os::Web, sid, &cfg), None);
            let active = defaults.iter().filter(|e| e.target == action.target()).map(|e| e.chord.as_str()).collect::<Vec<_>>();
            assert_eq!(active, [mouse]);

            cfg.set_shortcut_override(sid, vec![custom.into()]);
            assert_eq!(primary_key_for_action_on(Os::Web, action, &cfg).as_deref(), Some(custom));
            assert!(effective_entries(Os::Web, &cfg).iter().any(|e| e.target == action.target() && e.chord.as_str() == custom));
            cfg.clear_shortcut_override(sid);
        }
    }

    #[test]
    fn web_defaults_parse_without_conflicts_and_menus_omit_quit() {
        let config = AppConfig::default();
        assert!(conflicts_on(Os::Web, &config).is_empty());

        for row in rows() {
            let sid = row.shortcut_id.unwrap();
            for chord in row.chords {
                let keys = chord.keys_on(Os::Web);
                if keys.starts_with("mouse-") {
                    continue;
                }
                for stroke in keys.split_whitespace() {
                    gpui::Keystroke::parse(stroke).unwrap_or_else(|e| panic!("Os::Web: {sid} invalid keystroke {stroke:?}: {e}"));
                }
            }
        }

        let mut menu_actions = Vec::new();
        for m in app_menus_for(Os::Web) {
            AppMenuItem::collect_actions(&m.items, &mut menu_actions);
        }
        assert_eq!(menu_actions.iter().filter(|&&a| a == ActionId::Settings).count(), 1);
        assert!(!menu_actions.contains(&ActionId::Quit));
    }

    #[test]
    fn navigation_and_selection_keys_are_bound_on_every_platform() {
        let cfg = AppConfig::default();
        for os in ALL_OS {
            for id in ["home", "end", "select-home", "select-end", "page-up", "page-down", "select-page-up", "select-page-down"] {
                let keys = keys_on(os, id, &cfg);
                assert!(!keys.is_empty(), "{os:?}: {id} should have default keys");
            }
            assert!(keys_on(Os::Mac, "select-home", &cfg).iter().any(|k| k == "ctrl-shift-a"));
            assert!(keys_on(Os::Mac, "select-end", &cfg).iter().any(|k| k == "ctrl-shift-e"));
        }
    }

    #[test]
    fn multi_key_sequences_and_prefix_conflicts_are_detected() {
        let mut cfg = AppConfig::default();
        cfg.set_shortcut_override("jump", vec!["alt-g ctrl-j".into()]);
        cfg.set_shortcut_override("today", vec!["alt-g ctrl-t".into()]);
        let c = conflicts_on(Os::Linux, &cfg);
        assert!(!c.contains("jump") && !c.contains("today"));

        cfg.set_shortcut_override("calendar", vec!["alt-g".into()]);
        let c2 = conflicts_on(Os::Linux, &cfg);
        assert!(c2.contains("jump"));
        assert!(c2.contains("calendar"));
    }

    #[test]
    fn explicit_unbind_removes_default_shortcut() {
        let mut cfg = AppConfig::default();
        assert_eq!(shortcut_text_on(Os::Mac, "jump", &cfg).as_deref(), Some("⌘K"));
        assert_eq!(shortcut_text_on(Os::Windows, "jump", &cfg).as_deref(), Some("Ctrl+K"));
        assert_eq!(shortcut_text_on(Os::Mac, "content-width", &cfg), None);
        cfg.set_shortcut_override("jump", Vec::new());
        assert!(keys_on(Os::Mac, "jump", &cfg).is_empty());
        assert!(keys_on(Os::Linux, "jump", &cfg).is_empty());
        assert_eq!(shortcut_text_on(Os::Mac, "jump", &cfg), None);
        assert_eq!(shortcut_text_on(Os::Linux, "jump", &cfg), None);
        assert!(!hint("jump", &cfg).is_empty());
    }

    #[test]
    fn native_menu_signature_tracks_checked_and_label_changes() {
        let (_, base_a) = KeymapEngine::build_native_menus_with(Os::Mac, |_| CommandState::default());
        let (_, base_b) = KeymapEngine::build_native_menus_with(Os::Mac, |_| CommandState::default());
        assert_eq!(base_a, base_b);

        let (_, checked) = KeymapEngine::build_native_menus_with(Os::Mac, |bt| CommandState {
            checked: bt.simple_command_id() == Some("outline.toggle_completed"),
            ..CommandState::default()
        });
        assert_ne!(base_a, checked);
        assert!(base_a.same_layout(&checked));

        let (_, disabled) = KeymapEngine::build_native_menus_with(Os::Mac, |bt| CommandState {
            enabled: bt.simple_command_id() != Some("edit.undo"),
            ..CommandState::default()
        });
        assert_eq!(base_a, disabled);

        let (_, relabeled) = KeymapEngine::build_native_menus_with(Os::Mac, |bt| CommandState {
            label_override: (bt.simple_command_id() == Some("edit.undo")).then(|| "Undo Typing".to_string()),
            ..CommandState::default()
        });
        assert_ne!(base_a, relabeled);
        assert!(!base_a.same_layout(&relabeled));
    }

    #[test]
    fn character_producing_chords_are_guarded_during_editing_and_recording_without_breaking_safe_chords() {
        for chord in ["l", "shift-l", "space", "shift-space", "1", "shift-1", "/", "-", "shift--", "g g"] {
            assert!(is_character_producing_chord(chord), "{chord:?} should be treated as character-producing");
        }
        for chord in [
            "cmd-shift-l",
            "ctrl-shift-l",
            "alt-shift-l",
            "alt-v",
            "alt-1",
            "f9",
            "shift-f3",
            "enter",
            "shift-enter",
            "tab",
            "shift-tab",
            "backspace",
            "delete",
            "up",
            "escape",
            "mouse-back",
        ] {
            assert!(!is_character_producing_chord(chord), "{chord:?} should stay a safe shortcut chord");
        }
        assert!(!is_character_producing_chord("alt-g ctrl-j"));
        assert!(!is_character_producing_chord("ctrl-x l"));

        let context = |s: &str| gpui::KeyContext::parse(s).unwrap();
        let editing = [context("AppShell Outline editing Page")];
        let selecting = [context("AppShell Outline selecting Page")];
        let text_field = [context("AppShell Settings Page"), context("TextField")];
        let recorder = [context("AppShell Settings ShortcutRecorder")];

        let mut cfg = AppConfig::default();
        let default_theme = effective_entries(Os::Mac, &cfg).into_iter().find(|e| e.shortcut_id == Some("toggle-theme")).unwrap();
        let default_pred = KeyBindingContextPredicate::parse(&expand_gpui_context(Os::Mac, &default_theme, None).unwrap()).unwrap();
        assert!(default_pred.eval(&editing));
        assert!(default_pred.eval(&selecting));
        assert!(default_pred.eval(&text_field));
        assert!(!default_pred.eval(&recorder), "ShortcutRecorder must suppress global shortcuts");

        cfg.set_shortcut_override("toggle-theme", vec!["l".into(), "shift-l".into(), "alt-shift-l".into(), "f9".into()]);
        let entries: Vec<_> = effective_entries(Os::Mac, &cfg).into_iter().filter(|e| e.shortcut_id == Some("toggle-theme")).collect();
        for entry in entries {
            let expr = expand_gpui_context(Os::Mac, &entry, entry.when.as_deref()).unwrap();
            let pred = KeyBindingContextPredicate::parse(&expr).unwrap();
            assert!(!pred.eval(&recorder), "{:?} must be suppressed in ShortcutRecorder", entry.chord);
            match entry.chord.as_str() {
                "l" | "shift-l" => {
                    assert!(!pred.eval(&editing), "{:?} must not match while editing", entry.chord);
                    assert!(!pred.eval(&text_field), "{:?} must not match in TextField", entry.chord);
                    assert!(pred.eval(&selecting), "{:?} may still trigger outside text input", entry.chord);
                }
                "alt-shift-l" | "f9" => {
                    assert!(pred.eval(&editing), "{:?} should keep working while editing", entry.chord);
                    assert!(pred.eval(&text_field), "{:?} should keep working in TextField", entry.chord);
                    assert!(pred.eval(&selecting));
                }
                other => panic!("unexpected chord {other}"),
            }
        }
    }
}
