//! Unified keymap engine: default platform shortcuts, user `KeybindingRule` overlays
//! (including multi-key sequences, macros, and script bindings), layered `WhenExpr`
//! precedence, conflict detection, and shared application menu tables.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{App, KeyBinding, KeyBindingContextPredicate, Menu, MenuItem, SharedString};

use crate::command_schema::{BindingTarget, ContextSnapshot, DispatchTarget, MouseNavButton, TriggerChord, WhenExpr};
use crate::commands::builtin::{color_target, expand_level_target, kind_target, wrap_target};
use crate::commands::{CommandHost, CommandRegistry, CommandState};
use crate::config::AppConfig;
use crate::i18n::{self, t};
use crate::platform::{self, Os};
use flowie_core::BlockKind;

pub struct DefaultBinding {
    /// Stable id used for overrides, Settings rows, `shortcut.<id>`, and `{{key:<id>}}`.
    pub shortcut_id: &'static str,
    /// Group id (`group.<id>`).
    pub group: &'static str,
    /// Default keys on macOS and on Windows/Linux (`""`: unbound there).
    pub mac: &'static str,
    pub other: &'static str,
    pub when: Option<&'static str>,
    pub target: fn() -> BindingTarget,
}

macro_rules! b {
    ($sid:literal, $group:literal, primary $keys:literal, $ctx:expr, $target:expr) => {
        b!(@ $sid, $group, concat!("cmd-", $keys), concat!("ctrl-", $keys), $ctx, $target)
    };
    ($sid:literal, $group:literal, mac $mac:literal, other $other:literal, $ctx:expr, $target:expr) => {
        b!(@ $sid, $group, $mac, $other, $ctx, $target)
    };
    ($sid:literal, $group:literal, $keys:literal, $ctx:expr, $target:expr) => {
        b!(@ $sid, $group, $keys, $keys, $ctx, $target)
    };
    (@ $sid:literal, $group:literal, $mac:expr, $other:expr, $ctx:expr, $target:expr) => {
        DefaultBinding {
            shortcut_id: $sid,
            group: $group,
            mac: $mac,
            other: $other,
            when: $ctx,
            target: $target,
        }
    };
}

const E: Option<&str> = Some("editing");
const S: Option<&str> = Some("selecting");
const O: Option<&str> = Some("Outline");

pub const GROUPS: [&str; 6] = ["editing", "formatting", "outline", "navigation", "search", "app"];

pub static DEFAULTS: &[DefaultBinding] = &[
    // Editing
    b!("newline", "editing", "enter", E, || BindingTarget::simple("edit.newline")),
    b!("newline", "editing", "enter", S, || BindingTarget::simple("edit.newline")),
    // Shift-Enter is a line break everywhere, as in most editors, so the note moves to ⌥Enter.
    b!("line-break", "editing", "shift-enter", E, || BindingTarget::simple("edit.line_break")),
    b!("note", "editing", "alt-enter", E, || BindingTarget::simple("edit.note")),
    b!("indent", "editing", "tab", O, || BindingTarget::simple("edit.indent")),
    b!("outdent", "editing", "shift-tab", O, || BindingTarget::simple("edit.outdent")),
    b!("backspace", "editing", "backspace", O, || BindingTarget::simple("edit.backspace")),
    b!("delete", "editing", "delete", O, || BindingTarget::simple("edit.delete")),
    b!("delete-word", "editing", mac "alt-backspace", other "ctrl-backspace", E, || BindingTarget::simple("edit.delete_word")),
    b!("backspace", "editing", mac "ctrl-h", other "", E, || BindingTarget::simple("edit.backspace")),
    b!("delete", "editing", mac "ctrl-d", other "", E, || BindingTarget::simple("edit.delete")),
    b!("kill-line", "editing", mac "ctrl-k", other "", E, || BindingTarget::simple("edit.kill_line")),
    b!("yank", "editing", mac "ctrl-y", other "", E, || BindingTarget::simple("edit.yank")),
    b!("left", "editing", "left", E, || BindingTarget::simple("edit.left")),
    b!("right", "editing", "right", E, || BindingTarget::simple("edit.right")),
    b!("left", "editing", mac "ctrl-b", other "", E, || BindingTarget::simple("edit.left")),
    b!("right", "editing", mac "ctrl-f", other "", E, || BindingTarget::simple("edit.right")),
    b!("up", "editing", "up", O, || BindingTarget::simple("edit.up")),
    b!("down", "editing", "down", O, || BindingTarget::simple("edit.down")),
    b!("up", "editing", mac "ctrl-p", other "", E, || BindingTarget::simple("edit.up")),
    b!("down", "editing", mac "ctrl-n", other "", E, || BindingTarget::simple("edit.down")),
    b!("word-left", "editing", mac "alt-left", other "ctrl-left", E, || BindingTarget::simple("edit.word_left")),
    b!("word-right", "editing", mac "alt-right", other "ctrl-right", E, || BindingTarget::simple("edit.word_right")),
    b!("select-left", "editing", "shift-left", E, || BindingTarget::simple("edit.select_left")),
    b!("select-right", "editing", "shift-right", E, || BindingTarget::simple("edit.select_right")),
    b!("select-word-left", "editing", mac "alt-shift-left", other "ctrl-shift-left", E, || BindingTarget::simple("edit.select_word_left")),
    b!("select-word-right", "editing", mac "alt-shift-right", other "ctrl-shift-right", E, || BindingTarget::simple("edit.select_word_right")),
    b!("select-up", "editing", "shift-up", O, || BindingTarget::simple("edit.select_up")),
    b!("select-down", "editing", "shift-down", O, || BindingTarget::simple("edit.select_down")),
    b!("select-page-up", "editing", "shift-pageup", O, || BindingTarget::simple("edit.select_page_up")),
    b!("select-page-down", "editing", "shift-pagedown", O, || BindingTarget::simple("edit.select_page_down")),
    b!("home", "editing", mac "cmd-left", other "", O, || BindingTarget::simple("edit.home")),
    b!("home", "editing", "home", O, || BindingTarget::simple("edit.home")),
    b!("end", "editing", mac "cmd-right", other "", O, || BindingTarget::simple("edit.end")),
    b!("end", "editing", "end", O, || BindingTarget::simple("edit.end")),
    b!("home", "editing", mac "ctrl-a", other "", O, || BindingTarget::simple("edit.home")),
    b!("end", "editing", mac "ctrl-e", other "", O, || BindingTarget::simple("edit.end")),
    b!("select-home", "editing", mac "cmd-shift-left", other "", O, || BindingTarget::simple("edit.select_home")),
    b!("select-home", "editing", "shift-home", O, || BindingTarget::simple("edit.select_home")),
    b!("select-home", "editing", mac "ctrl-shift-a", other "", O, || BindingTarget::simple("edit.select_home")),
    b!("select-end", "editing", mac "cmd-shift-right", other "", O, || BindingTarget::simple("edit.select_end")),
    b!("select-end", "editing", "shift-end", O, || BindingTarget::simple("edit.select_end")),
    b!("select-end", "editing", mac "ctrl-shift-e", other "", O, || BindingTarget::simple("edit.select_end")),
    b!("select-all", "editing", primary "a", O, || BindingTarget::simple("edit.select_all")),
    b!("copy", "editing", primary "c", O, || BindingTarget::simple("edit.copy")),
    b!("copy-plain", "editing", primary "shift-c", O, || BindingTarget::simple("edit.copy_plain")),
    b!("cut", "editing", primary "x", O, || BindingTarget::simple("edit.cut")),
    b!("paste", "editing", primary "v", O, || BindingTarget::simple("edit.paste")),
    b!("undo", "editing", primary "z", O, || BindingTarget::simple("edit.undo")),
    b!("redo", "editing", primary "shift-z", O, || BindingTarget::simple("edit.redo")),
    b!("redo", "editing", mac "", other "ctrl-y", O, || BindingTarget::simple("edit.redo")),
    // Formatting (symmetric pairs: ⌘B/⌘I emphasis, ⌘E/⌘⇧E code & math, ⌘⌥K external link; colors & block kinds via `/` or Format submenus)
    b!("bold", "formatting", primary "b", E, || wrap_target("**", "**")),
    b!("italic", "formatting", primary "i", E, || wrap_target("*", "*")),
    b!("code", "formatting", primary "e", E, || wrap_target("`", "`")),
    b!("math", "formatting", primary "shift-e", E, || wrap_target("$", "$")),
    b!("link", "formatting", mac "cmd-alt-k", other "alt-k", E, || BindingTarget::simple("format.link")),
    b!("highlight", "formatting", "", E, || wrap_target("==", "==")),
    b!("color-cycle", "formatting", "", O, || BindingTarget::simple("format.color_cycle")),
    b!("color-red", "formatting", "", O, || color_target("red")),
    b!("color-orange", "formatting", "", O, || color_target("orange")),
    b!("color-yellow", "formatting", "", O, || color_target("yellow")),
    b!("color-green", "formatting", "", O, || color_target("green")),
    b!("color-blue", "formatting", "", O, || color_target("blue")),
    b!("color-purple", "formatting", "", O, || color_target("purple")),
    b!("color-gray", "formatting", "", O, || color_target("gray")),
    b!("color-none", "formatting", "", O, || color_target("none")),
    b!("kind-bullet", "formatting", "", O, || kind_target(BlockKind::Bullet)),
    b!("kind-h1", "formatting", "", O, || kind_target(BlockKind::H1)),
    b!("kind-h2", "formatting", "", O, || kind_target(BlockKind::H2)),
    b!("kind-h3", "formatting", "", O, || kind_target(BlockKind::H3)),
    b!("kind-text", "formatting", "", O, || kind_target(BlockKind::Paragraph)),
    b!("kind-todo", "formatting", "", O, || kind_target(BlockKind::Todo)),
    b!("kind-numbered", "formatting", "", O, || kind_target(BlockKind::Numbered)),
    b!("kind-quote", "formatting", "", O, || kind_target(BlockKind::Quote)),
    b!("kind-code", "formatting", "", O, || kind_target(BlockKind::Code)),
    // Outline (⌘↑/↓ fold vs ⌘⇧↑/↓ move; ⌘⌥1–3/0 whole-page fold levels; ⌘⌥R/⌘⌥T focus modes)
    b!("complete", "outline", primary "enter", O, || BindingTarget::simple("outline.complete")),
    b!("collapse", "outline", primary "up", O, || BindingTarget::simple("outline.collapse")),
    b!("expand", "outline", primary "down", O, || BindingTarget::simple("outline.expand")),
    b!("expand-all", "outline", mac "cmd-alt-0", other "alt-0", O, || BindingTarget::simple("outline.expand_all")),
    b!("level-1", "outline", mac "cmd-alt-1", other "alt-1", O, || expand_level_target(1)),
    b!("level-2", "outline", mac "cmd-alt-2", other "alt-2", O, || expand_level_target(2)),
    b!("level-3", "outline", mac "cmd-alt-3", other "alt-3", O, || expand_level_target(3)),
    b!("move-up", "outline", primary "shift-up", O, || BindingTarget::simple("outline.move_up")),
    b!("move-down", "outline", primary "shift-down", O, || BindingTarget::simple("outline.move_down")),
    b!("move-to", "outline", primary "shift-m", O, || BindingTarget::simple("outline.move_to")),
    b!("mirror", "outline", "", O, || BindingTarget::simple("outline.mirror")),
    b!("link-to", "outline", "", E, || BindingTarget::simple("format.link_to_bullet")),
    b!("delete-bullet", "outline", primary "shift-backspace", O, || BindingTarget::simple("outline.delete")),
    b!("duplicate", "outline", primary "d", O, || BindingTarget::simple("outline.duplicate")),
    b!("toggle-completed", "outline", "", O, || BindingTarget::simple("outline.toggle_completed")),
    b!("content-width", "outline", "", O, || BindingTarget::simple("outline.content_width")),
    b!("reading-mode", "outline", mac "cmd-alt-r", other "alt-shift-r", O, || BindingTarget::simple("outline.reading_mode")),
    b!("typewriter-mode", "outline", mac "cmd-alt-t", other "alt-shift-t", O, || BindingTarget::simple("outline.typewriter_mode")),
    // Navigation (⌘K jump ↔ ⌘⇧K commands; ⌘] zoom in ↔ ⌘[ zoom out; ⌘⌥←/→ history; ⌘⇧T today ↔ ⌘⇧H home)
    b!("page-back", "navigation", "mouse-back", None, || BindingTarget::simple("nav.page_back")),
    b!("page-back", "navigation", mac "cmd-alt-left", other "alt-left", O, || BindingTarget::simple("nav.page_back")),
    b!("page-forward", "navigation", "mouse-forward", None, || BindingTarget::simple("nav.page_forward")),
    b!("page-forward", "navigation", mac "cmd-alt-right", other "alt-right", O, || BindingTarget::simple("nav.page_forward")),
    b!("zoom-in", "navigation", primary "]", O, || BindingTarget::simple("nav.zoom_in")),
    b!("zoom-in", "navigation", mac "alt-right", other "", S, || BindingTarget::simple("nav.zoom_in")),
    b!("zoom-out", "navigation", primary "[", O, || BindingTarget::simple("nav.zoom_out")),
    b!("zoom-out", "navigation", mac "alt-left", other "", S, || BindingTarget::simple("nav.zoom_out")),
    b!("home-page", "navigation", primary "shift-h", None, || BindingTarget::simple("nav.zoom_home")),
    b!("today", "navigation", primary "shift-t", None, || BindingTarget::simple("nav.today")),
    b!("scroll-top", "navigation", mac "cmd-alt-up", other "ctrl-home", O, || BindingTarget::simple("nav.scroll_top")),
    b!("scroll-bottom", "navigation", mac "cmd-alt-down", other "ctrl-end", O, || BindingTarget::simple("nav.scroll_bottom")),
    b!("page-up", "navigation", "pageup", O, || BindingTarget::simple("nav.page_up")),
    b!("page-down", "navigation", "pagedown", O, || BindingTarget::simple("nav.page_down")),
    b!("jump", "navigation", primary "k", None, || BindingTarget::simple("nav.jump")),
    b!("star", "navigation", "", O, || BindingTarget::simple("nav.star")),
    b!("calendar", "navigation", "", O, || BindingTarget::simple("nav.calendar")),
    b!("sidebar", "navigation", primary "\\", O, || BindingTarget::simple("nav.toggle_sidebar")),
    // Search
    b!("find", "search", primary "f", O, || BindingTarget::simple("search.find")),
    b!("next-match", "search", primary "g", O, || BindingTarget::simple("search.next_match")),
    b!("next-match", "search", mac "", other "f3", O, || BindingTarget::simple("search.next_match")),
    b!("prev-match", "search", primary "shift-g", O, || BindingTarget::simple("search.prev_match")),
    b!("prev-match", "search", mac "", other "shift-f3", O, || BindingTarget::simple("search.prev_match")),
    b!("escape", "search", "escape", None, || BindingTarget::simple("search.escape")),
    // App
    b!("import", "app", "", O, || BindingTarget::simple("file.import")),
    b!("insert-image", "app", "", O, || BindingTarget::simple("file.insert_image")),
    b!("export-md", "app", "", O, || BindingTarget::simple("file.export_markdown")),
    b!("export-package", "app", "", O, || BindingTarget::simple("file.export_package")),
    b!("trash", "app", "", O, || BindingTarget::simple("nav.trash")),
    b!("settings", "app", primary ",", None, || BindingTarget::simple("nav.settings")),
    b!("command-palette", "app", primary "shift-k", None, || BindingTarget::simple("app.command_palette")),
    b!("quit", "app", primary "q", None, || BindingTarget::simple("app.quit")),
];

/// Basic text editing shortcuts also active when focus is inside a standalone `TextField`.
const TEXT_FIELD_SHORTCUTS: &[&str] = &[
    "newline",
    "backspace",
    "delete",
    "delete-word",
    "kill-line",
    "yank",
    "left",
    "right",
    "word-left",
    "word-right",
    "select-left",
    "select-right",
    "select-word-left",
    "select-word-right",
    "home",
    "end",
    "select-home",
    "select-end",
    "select-all",
    "copy",
    "cut",
    "paste",
];

impl DefaultBinding {
    pub fn keys_on(&self, os: Os) -> &'static str {
        match os {
            Os::Mac => self.mac,
            Os::Windows | Os::Linux => self.other,
            Os::Web => {
                if platform::is_mac_like() {
                    self.mac
                } else {
                    self.other
                }
            }
        }
    }

    pub fn label(&self) -> &'static str {
        i18n::text(&format!("shortcut.{}", self.shortcut_id))
    }

    pub fn english_label(&self) -> &'static str {
        i18n::english_text(&format!("shortcut.{}", self.shortcut_id))
    }
}

pub fn group_label(group: &str) -> &'static str {
    i18n::text(&format!("group.{group}"))
}

/// Unique shortcut rows for Settings UI, in table order.
pub fn rows() -> Vec<&'static DefaultBinding> {
    let mut seen = HashSet::new();
    DEFAULTS.iter().filter(|b| seen.insert(b.shortcut_id)).collect()
}

pub fn keys_for(shortcut_id: &str, config: &AppConfig) -> Vec<String> {
    keys_on(platform::OS, shortcut_id, config)
}

pub fn keys_on(os: Os, shortcut_id: &str, config: &AppConfig) -> Vec<String> {
    if let Some(overridden) = config.override_keys_for(shortcut_id) {
        return overridden;
    }
    let mut out: Vec<String> = DEFAULTS
        .iter()
        .filter(|b| b.shortcut_id == shortcut_id)
        .map(|b| b.keys_on(os))
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .collect();
    out.dedup();
    out
}

/// Primary active keyboard stroke for `target` on the current platform (respecting user overrides), if any.
pub fn primary_key_for_target(target: &BindingTarget, config: &AppConfig) -> Option<String> {
    let os = platform::OS;
    for b in DEFAULTS {
        if &(b.target)() == target {
            if let Some(first) = keys_on(os, b.shortcut_id, config).into_iter().find(|k| !k.starts_with("mouse-")) {
                return Some(first);
            }
        }
    }
    for rule in &config.bindings {
        if rule.shortcut_id.is_none() && rule.target.as_ref() == Some(target) && !rule.chord.is_mouse() && !rule.chord.as_str().is_empty() {
            return Some(rule.chord.as_str().to_string());
        }
    }
    None
}

/// A binding's first key as prose ("⌘P", "Ctrl+P") for hints/toasts, else its localized label.
pub fn hint(shortcut_id: &str, config: &AppConfig) -> String {
    match keys_for(shortcut_id, config).first() {
        Some(k) => platform::key_text(k),
        None => DEFAULTS.iter().find(|b| b.shortcut_id == shortcut_id).map(|b| b.label().to_string()).unwrap_or_default(),
    }
}

#[derive(Clone, Debug)]
struct EffectiveEntry {
    rule_id: String,
    shortcut_id: Option<&'static str>,
    chord: TriggerChord,
    when: Option<String>,
    target: BindingTarget,
}

fn effective_entries(os: Os, config: &AppConfig) -> Vec<EffectiveEntry> {
    let mut entries = Vec::new();
    let mut seen_override_ctx: HashSet<(&'static str, Option<&'static str>)> = HashSet::new();

    for b in DEFAULTS {
        if let Some(custom_keys) = config.override_keys_for(b.shortcut_id) {
            if seen_override_ctx.insert((b.shortcut_id, b.when)) {
                for raw in custom_keys {
                    if let Some(chord) = TriggerChord::parse_str(&raw) {
                        entries.push(EffectiveEntry {
                            rule_id: b.shortcut_id.to_string(),
                            shortcut_id: Some(b.shortcut_id),
                            chord,
                            when: b.when.map(str::to_string),
                            target: (b.target)(),
                        });
                    }
                }
            }
        } else {
            let key = b.keys_on(os);
            if let Some(chord) = TriggerChord::parse_str(key) {
                entries.push(EffectiveEntry {
                    rule_id: b.shortcut_id.to_string(),
                    shortcut_id: Some(b.shortcut_id),
                    chord,
                    when: b.when.map(str::to_string),
                    target: (b.target)(),
                });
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
    let entries = effective_entries(os, config);
    let mut out = HashSet::new();
    for (i, a) in entries.iter().enumerate() {
        for b in &entries[i + 1..] {
            if a.rule_id != b.rule_id && chords_collide(&a.chord, &b.chord) && contexts_overlap(a.when.as_deref(), b.when.as_deref()) {
                if let Some(id) = a.shortcut_id {
                    out.insert(id);
                }
                if let Some(id) = b.shortcut_id {
                    out.insert(id);
                }
            }
        }
    }
    out
}

pub fn resolve_mouse_target(button: MouseNavButton, config: &AppConfig, snapshot: &ContextSnapshot) -> Option<BindingTarget> {
    let chord = TriggerChord::MouseNav(button);
    let entries = effective_entries(platform::OS, config);
    let mut best: Option<(crate::command_schema::ContextLayer, BindingTarget)> = None;
    for entry in entries {
        if entry.chord != chord {
            continue;
        }
        let parsed = entry.when.as_deref().map(|s| WhenExpr(s.to_string()));
        if !snapshot.matches(parsed.as_ref()) {
            continue;
        }
        let layer = parsed.as_ref().map_or(crate::command_schema::ContextLayer::Shell, WhenExpr::layer);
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
        cx.clear_key_bindings();
        let entries = effective_entries(host_platform.capabilities().os, config);
        let mut out = Vec::with_capacity(entries.len() + 8);

        for entry in entries {
            let TriggerChord::Keys(ref keys) = entry.chord else { continue };
            if keys.is_empty() {
                continue;
            }
            let entry_when = entry.when;
            let base_ctx = entry
                .shortcut_id
                .and_then(|id| host_platform.binding_context(id, entry_when.as_deref()))
                .or_else(|| entry_when.map(std::borrow::Cow::Owned));
            let gpui_ctx = expand_gpui_context(entry.shortcut_id, base_ctx.as_deref());
            let predicate = gpui_ctx.and_then(|expr| {
                KeyBindingContextPredicate::parse(&expr)
                    .map_err(|e| eprintln!("flowie: invalid key context {expr:?}: {e}"))
                    .ok()
                    .map(Rc::new)
            });
            let action = Box::new(DispatchTarget::new(entry.target));
            match KeyBinding::load(keys, action, predicate, false, None, cx) {
                Ok(kb) => out.push(kb),
                Err(e) => eprintln!("flowie: skipping shortcut {keys:?} for {}: {e}", entry.rule_id),
            }
        }

        // Read-only `Selectable` labels (About and Agent panels).
        if let Ok(sel_pred) = KeyBindingContextPredicate::parse("Selectable") {
            let sel_ctx = Some(Rc::new(sel_pred));
            let (copy_key, all_key) = if platform::is_mac_like() { ("cmd-c", "cmd-a") } else { ("ctrl-c", "ctrl-a") };
            out.extend(KeyBinding::load(copy_key, Box::new(DispatchTarget::simple("edit.copy")), sel_ctx.clone(), false, None, cx).ok());
            out.extend(KeyBinding::load(all_key, Box::new(DispatchTarget::simple("edit.select_all")), sel_ctx, false, None, cx).ok());
        }

        cx.bind_keys(out);
    }

    pub fn build_native_menus(
        host_platform: &dyn platform::PlatformHost,
        registry: &CommandRegistry,
        cmd_host: Option<&dyn CommandHost>,
        cx: &App,
    ) -> (Vec<Menu>, NativeMenuSignature) {
        Self::build_native_menus_with(host_platform.capabilities().os, |bt| {
            cmd_host.map(|h| registry.evaluate(bt, h, cx)).unwrap_or_default()
        })
    }

    fn build_native_menus_with(os: Os, mut evaluate: impl FnMut(&BindingTarget) -> CommandState) -> (Vec<Menu>, NativeMenuSignature) {
        fn build_items(
            src: Vec<AppMenuItem>,
            sig_items: &mut Vec<Option<SharedString>>,
            checks: &mut Vec<bool>,
            evaluate: &mut impl FnMut(&BindingTarget) -> CommandState,
        ) -> Vec<MenuItem> {
            let mut out = Vec::with_capacity(src.len());
            for it in src {
                match it {
                    AppMenuItem::Action { label, target, .. } => {
                        let bt = target();
                        let state = evaluate(&bt);
                        let name: SharedString = state.label_override.unwrap_or_else(|| label.to_string()).into();
                        let checked = state.checked;
                        let disabled = !state.enabled;
                        sig_items.push(Some(name.clone()));
                        checks.push(checked);
                        out.push(MenuItem::Action { name, action: Box::new(DispatchTarget::new(bt)), os_action: None, checked, disabled });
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

fn expand_gpui_context(shortcut_id: Option<&'static str>, base: Option<&str>) -> Option<String> {
    let base_str = base?;
    if shortcut_id.is_some_and(|id| TEXT_FIELD_SHORTCUTS.contains(&id)) {
        Some(format!("({base_str}) || TextField"))
    } else {
        Some(base_str.to_string())
    }
}

// ------------------------------------------------------------------ menus

pub enum AppMenuItem {
    Action { label: &'static str, label_key: &'static str, shortcut_id: Option<&'static str>, target: fn() -> BindingTarget },
    Submenu { label: &'static str, label_key: &'static str, items: Vec<AppMenuItem> },
    Separator,
}

impl AppMenuItem {
    pub fn collect_actions(
        items: &[AppMenuItem],
        out: &mut Vec<(&'static str, &'static str, Option<&'static str>, fn() -> BindingTarget)>,
    ) {
        for item in items {
            match item {
                AppMenuItem::Action { label, label_key, shortcut_id, target } => out.push((label, label_key, *shortcut_id, *target)),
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

impl AppMenu {
    pub fn english_name(&self) -> &'static str {
        self.name_key.map(i18n::english_text).unwrap_or(self.name)
    }
}

fn menu_item(
    label_key: &'static str,
    label: &'static str,
    shortcut_id: Option<&'static str>,
    target: fn() -> BindingTarget,
) -> AppMenuItem {
    AppMenuItem::Action { label, label_key, shortcut_id, target }
}

pub fn app_menus(os: Os) -> Vec<AppMenu> {
    app_menus_for(os)
}

pub(crate) fn app_menus_for(os: Os) -> Vec<AppMenu> {
    let app_menu = os == Os::Mac;
    let mut file_items = vec![
        menu_item("menu.file.import", t!("menu.file.import"), Some("import"), || BindingTarget::simple("file.import")),
        menu_item("menu.file.insert_image", t!("menu.file.insert_image"), Some("insert-image"), || {
            BindingTarget::simple("file.insert_image")
        }),
        AppMenuItem::Separator,
        menu_item("menu.file.export_package", t!("menu.file.export_package"), Some("export-package"), || {
            BindingTarget::simple("file.export_package")
        }),
        AppMenuItem::Separator,
        menu_item("menu.file.export_markdown", t!("menu.file.export_markdown"), Some("export-md"), || {
            BindingTarget::simple("file.export_markdown")
        }),
        menu_item("menu.file.export_opml", t!("menu.file.export_opml"), None, || BindingTarget::simple("file.export_opml")),
        menu_item("menu.file.export_text", t!("menu.file.export_text"), None, || BindingTarget::simple("file.export_text")),
        AppMenuItem::Separator,
        menu_item("menu.file.trash", t!("menu.file.trash"), Some("trash"), || BindingTarget::simple("nav.trash")),
    ];
    if !app_menu {
        file_items.push(AppMenuItem::Separator);
        file_items
            .push(menu_item("menu.app.settings", t!("menu.app.settings"), Some("settings"), || BindingTarget::simple("nav.settings")));
        if os != Os::Web {
            file_items.push(AppMenuItem::Separator);
            file_items.push(menu_item("menu.app.quit", t!("menu.app.quit"), Some("quit"), || BindingTarget::simple("app.quit")));
        }
    }

    let mut help_items = vec![
        menu_item("menu.help.command_palette", t!("menu.help.command_palette"), Some("command-palette"), || {
            BindingTarget::simple("app.command_palette")
        }),
        AppMenuItem::Separator,
        menu_item("menu.help.whats_new", t!("menu.help.whats_new"), None, || BindingTarget::simple("nav.whats_new")),
        menu_item("menu.help.tutorial", t!("menu.help.tutorial"), None, || BindingTarget::simple("app.tutorial")),
        menu_item("menu.help.feedback", t!("menu.help.feedback"), None, || BindingTarget::simple("app.feedback")),
        AppMenuItem::Separator,
        menu_item("menu.help.privacy", t!("menu.help.privacy"), None, || BindingTarget::simple("app.privacy")),
        menu_item("menu.help.terms", t!("menu.help.terms"), None, || BindingTarget::simple("app.terms")),
    ];
    if !app_menu {
        help_items.push(AppMenuItem::Separator);
        help_items.push(menu_item("menu.app.about", t!("menu.app.about"), None, || {
            BindingTarget::command("nav.settings", serde_json::json!({ "tab": "about" }))
        }));
    }

    let mut menus = Vec::new();
    if app_menu {
        menus.push(AppMenu {
            name: "Flowie",
            name_key: None,
            items: vec![
                menu_item("menu.app.about", t!("menu.app.about"), None, || {
                    BindingTarget::command("nav.settings", serde_json::json!({ "tab": "about" }))
                }),
                AppMenuItem::Separator,
                menu_item("menu.app.settings", t!("menu.app.settings"), Some("settings"), || BindingTarget::simple("nav.settings")),
                AppMenuItem::Separator,
                menu_item("menu.app.quit", t!("menu.app.quit"), Some("quit"), || BindingTarget::simple("app.quit")),
            ],
        });
    }
    menus.extend([
        AppMenu { name: t!("menu.file.title"), name_key: Some("menu.file.title"), items: file_items },
        AppMenu {
            name: t!("menu.edit.title"),
            name_key: Some("menu.edit.title"),
            items: vec![
                menu_item("menu.edit.undo", t!("menu.edit.undo"), Some("undo"), || BindingTarget::simple("edit.undo")),
                menu_item("menu.edit.redo", t!("menu.edit.redo"), Some("redo"), || BindingTarget::simple("edit.redo")),
                AppMenuItem::Separator,
                menu_item("menu.edit.cut", t!("menu.edit.cut"), Some("cut"), || BindingTarget::simple("edit.cut")),
                menu_item("menu.edit.copy", t!("menu.edit.copy"), Some("copy"), || BindingTarget::simple("edit.copy")),
                menu_item("menu.edit.copy_plain", t!("menu.edit.copy_plain"), Some("copy-plain"), || {
                    BindingTarget::simple("edit.copy_plain")
                }),
                menu_item("menu.edit.paste", t!("menu.edit.paste"), Some("paste"), || BindingTarget::simple("edit.paste")),
                menu_item("menu.edit.select_all", t!("menu.edit.select_all"), Some("select-all"), || {
                    BindingTarget::simple("edit.select_all")
                }),
                AppMenuItem::Separator,
                menu_item("menu.edit.find", t!("menu.edit.find"), Some("find"), || BindingTarget::simple("search.find")),
                menu_item("menu.edit.find_next", t!("menu.edit.find_next"), Some("next-match"), || {
                    BindingTarget::simple("search.next_match")
                }),
                menu_item("menu.edit.find_previous", t!("menu.edit.find_previous"), Some("prev-match"), || {
                    BindingTarget::simple("search.prev_match")
                }),
                menu_item("menu.edit.save_search", t!("menu.edit.save_search"), None, || BindingTarget::simple("search.save")),
            ],
        },
        AppMenu {
            name: t!("menu.format.title"),
            name_key: Some("menu.format.title"),
            items: vec![
                menu_item("menu.format.bold", t!("menu.format.bold"), Some("bold"), || wrap_target("**", "**")),
                menu_item("menu.format.italic", t!("menu.format.italic"), Some("italic"), || wrap_target("*", "*")),
                menu_item("menu.format.code", t!("menu.format.code"), Some("code"), || wrap_target("`", "`")),
                menu_item("menu.format.math", t!("menu.format.math"), Some("math"), || wrap_target("$", "$")),
                menu_item("menu.format.highlight", t!("menu.format.highlight"), Some("highlight"), || wrap_target("==", "==")),
                menu_item("menu.format.link", t!("menu.format.link"), Some("link"), || BindingTarget::simple("format.link")),
                menu_item("menu.format.link_to_bullet", t!("menu.format.link_to_bullet"), Some("link-to"), || {
                    BindingTarget::simple("format.link_to_bullet")
                }),
                AppMenuItem::Separator,
                AppMenuItem::Submenu {
                    label: t!("menu.format.color_menu"),
                    label_key: "menu.format.color_menu",
                    items: vec![
                        menu_item("menu.format.color_cycle", t!("menu.format.color_cycle"), Some("color-cycle"), || {
                            BindingTarget::simple("format.color_cycle")
                        }),
                        AppMenuItem::Separator,
                        menu_item("menu.format.color_red", t!("menu.format.color_red"), Some("color-red"), || color_target("red")),
                        menu_item("menu.format.color_orange", t!("menu.format.color_orange"), Some("color-orange"), || {
                            color_target("orange")
                        }),
                        menu_item("menu.format.color_yellow", t!("menu.format.color_yellow"), Some("color-yellow"), || {
                            color_target("yellow")
                        }),
                        menu_item("menu.format.color_green", t!("menu.format.color_green"), Some("color-green"), || color_target("green")),
                        menu_item("menu.format.color_blue", t!("menu.format.color_blue"), Some("color-blue"), || color_target("blue")),
                        menu_item("menu.format.color_purple", t!("menu.format.color_purple"), Some("color-purple"), || {
                            color_target("purple")
                        }),
                        menu_item("menu.format.color_gray", t!("menu.format.color_gray"), Some("color-gray"), || color_target("gray")),
                        AppMenuItem::Separator,
                        menu_item("menu.format.color_none", t!("menu.format.color_none"), Some("color-none"), || color_target("none")),
                    ],
                },
                AppMenuItem::Submenu {
                    label: t!("menu.format.block_menu"),
                    label_key: "menu.format.block_menu",
                    items: vec![
                        menu_item("menu.format.bullet", t!("menu.format.bullet"), Some("kind-bullet"), || kind_target(BlockKind::Bullet)),
                        menu_item("menu.format.h1", t!("menu.format.h1"), Some("kind-h1"), || kind_target(BlockKind::H1)),
                        menu_item("menu.format.h2", t!("menu.format.h2"), Some("kind-h2"), || kind_target(BlockKind::H2)),
                        menu_item("menu.format.h3", t!("menu.format.h3"), Some("kind-h3"), || kind_target(BlockKind::H3)),
                        menu_item("menu.format.text", t!("menu.format.text"), Some("kind-text"), || kind_target(BlockKind::Paragraph)),
                        menu_item("menu.format.todo", t!("menu.format.todo"), Some("kind-todo"), || kind_target(BlockKind::Todo)),
                        menu_item("menu.format.numbered", t!("menu.format.numbered"), Some("kind-numbered"), || {
                            kind_target(BlockKind::Numbered)
                        }),
                        menu_item("menu.format.quote", t!("menu.format.quote"), Some("kind-quote"), || kind_target(BlockKind::Quote)),
                        menu_item("menu.format.code_block", t!("menu.format.code_block"), Some("kind-code"), || {
                            kind_target(BlockKind::Code)
                        }),
                    ],
                },
            ],
        },
        AppMenu {
            name: t!("menu.outline.title"),
            name_key: Some("menu.outline.title"),
            items: vec![
                menu_item("menu.outline.complete", t!("menu.outline.complete"), Some("complete"), || {
                    BindingTarget::simple("outline.complete")
                }),
                menu_item("menu.outline.note", t!("menu.outline.note"), Some("note"), || BindingTarget::simple("edit.note")),
                AppMenuItem::Separator,
                menu_item("menu.outline.indent", t!("menu.outline.indent"), Some("indent"), || BindingTarget::simple("edit.indent")),
                menu_item("menu.outline.outdent", t!("menu.outline.outdent"), Some("outdent"), || BindingTarget::simple("edit.outdent")),
                menu_item("menu.outline.move_up", t!("menu.outline.move_up"), Some("move-up"), || BindingTarget::simple("outline.move_up")),
                menu_item("menu.outline.move_down", t!("menu.outline.move_down"), Some("move-down"), || {
                    BindingTarget::simple("outline.move_down")
                }),
                menu_item("menu.outline.delete", t!("menu.outline.delete"), Some("delete-bullet"), || {
                    BindingTarget::simple("outline.delete")
                }),
                menu_item("menu.outline.duplicate", t!("menu.outline.duplicate"), Some("duplicate"), || {
                    BindingTarget::simple("outline.duplicate")
                }),
                menu_item("menu.outline.move_to", t!("menu.outline.move_to"), Some("move-to"), || BindingTarget::simple("outline.move_to")),
                menu_item("menu.outline.mirror", t!("menu.outline.mirror"), Some("mirror"), || BindingTarget::simple("outline.mirror")),
                menu_item("bullet_menu.save_template", t!("bullet_menu.save_template"), None, || {
                    BindingTarget::simple("outline.toggle_template")
                }),
                AppMenuItem::Separator,
                menu_item("menu.outline.collapse", t!("menu.outline.collapse"), Some("collapse"), || {
                    BindingTarget::simple("outline.collapse")
                }),
                menu_item("menu.outline.expand", t!("menu.outline.expand"), Some("expand"), || BindingTarget::simple("outline.expand")),
                menu_item("menu.outline.zoom_in", t!("menu.outline.zoom_in"), Some("zoom-in"), || BindingTarget::simple("nav.zoom_in")),
                menu_item("menu.outline.zoom_out", t!("menu.outline.zoom_out"), Some("zoom-out"), || BindingTarget::simple("nav.zoom_out")),
                menu_item("menu.outline.home", t!("menu.outline.home"), Some("home-page"), || BindingTarget::simple("nav.zoom_home")),
                menu_item("menu.outline.scroll_top", t!("menu.outline.scroll_top"), Some("scroll-top"), || {
                    BindingTarget::simple("nav.scroll_top")
                }),
                menu_item("menu.outline.scroll_bottom", t!("menu.outline.scroll_bottom"), Some("scroll-bottom"), || {
                    BindingTarget::simple("nav.scroll_bottom")
                }),
                menu_item("menu.outline.jump", t!("menu.outline.jump"), Some("jump"), || BindingTarget::simple("nav.jump")),
                menu_item("menu.outline.star", t!("menu.outline.star"), Some("star"), || BindingTarget::simple("nav.star")),
                menu_item("menu.outline.today", t!("menu.outline.today"), Some("today"), || BindingTarget::simple("nav.today")),
                menu_item("menu.outline.calendar", t!("menu.outline.calendar"), Some("calendar"), || BindingTarget::simple("nav.calendar")),
                AppMenuItem::Separator,
                menu_item("menu.outline.expand_all", t!("menu.outline.expand_all"), Some("expand-all"), || {
                    BindingTarget::simple("outline.expand_all")
                }),
                menu_item("menu.outline.level_1", t!("menu.outline.level_1"), Some("level-1"), || expand_level_target(1)),
                menu_item("menu.outline.level_2", t!("menu.outline.level_2"), Some("level-2"), || expand_level_target(2)),
                menu_item("menu.outline.level_3", t!("menu.outline.level_3"), Some("level-3"), || expand_level_target(3)),
                AppMenuItem::Separator,
                menu_item("menu.outline.toggle_completed", t!("menu.outline.toggle_completed"), Some("toggle-completed"), || {
                    BindingTarget::simple("outline.toggle_completed")
                }),
                menu_item("menu.outline.content_width", t!("menu.outline.content_width"), Some("content-width"), || {
                    BindingTarget::simple("outline.content_width")
                }),
                menu_item("menu.outline.typewriter_mode", t!("menu.outline.typewriter_mode"), Some("typewriter-mode"), || {
                    BindingTarget::simple("outline.typewriter_mode")
                }),
                menu_item("menu.outline.reading_mode", t!("menu.outline.reading_mode"), Some("reading-mode"), || {
                    BindingTarget::simple("outline.reading_mode")
                }),
                menu_item("menu.outline.sidebar", t!("menu.outline.sidebar"), Some("sidebar"), || {
                    BindingTarget::simple("nav.toggle_sidebar")
                }),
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
            for b in DEFAULTS {
                let keys = b.keys_on(os);
                if keys.starts_with("mouse-") {
                    continue;
                }
                for stroke in keys.split_whitespace() {
                    gpui::Keystroke::parse(stroke)
                        .unwrap_or_else(|e| panic!("{os:?}: invalid keystroke {stroke:?} for {}: {e}", b.shortcut_id));
                }
            }
        }
    }

    const UNBOUND_BY_DEFAULT: &[&str] = &[
        "highlight",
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
        "link-to",
        "toggle-completed",
        "content-width",
        "star",
        "calendar",
        "import",
        "insert-image",
        "export-md",
        "export-package",
        "trash",
    ];

    #[test]
    fn core_shortcuts_have_defaults_and_low_frequency_commands_stay_unbound_by_default() {
        let cfg = AppConfig::default();
        for r in rows() {
            if UNBOUND_BY_DEFAULT.contains(&r.shortcut_id) {
                assert!(
                    ALL_OS.iter().all(|&os| keys_on(os, r.shortcut_id, &cfg).is_empty()),
                    "{} should be unbound by default",
                    r.shortcut_id
                );
            } else {
                assert!(ALL_OS.iter().any(|&os| !keys_on(os, r.shortcut_id, &cfg).is_empty()), "{} is unexpectedly unbound", r.shortcut_id);
            }
        }
        assert_eq!(keys_on(Os::Mac, "jump", &cfg), vec!["cmd-k"]);
        assert_eq!(keys_on(Os::Mac, "command-palette", &cfg), vec!["cmd-shift-k"]);
        assert_eq!(keys_on(Os::Mac, "reading-mode", &cfg), vec!["cmd-alt-r"]);
        assert_eq!(keys_on(Os::Mac, "typewriter-mode", &cfg), vec!["cmd-alt-t"]);
        assert_eq!(keys_on(Os::Mac, "today", &cfg), vec!["cmd-shift-t"]);
        assert_eq!(keys_on(Os::Mac, "home-page", &cfg), vec!["cmd-shift-h"]);
        assert_eq!(keys_on(Os::Mac, "code", &cfg), vec!["cmd-e"]);
        assert_eq!(keys_on(Os::Mac, "math", &cfg), vec!["cmd-shift-e"]);
        assert_eq!(keys_on(Os::Mac, "copy", &cfg), vec!["cmd-c"]);
        assert_eq!(keys_on(Os::Mac, "copy-plain", &cfg), vec!["cmd-shift-c"]);
        assert_eq!(keys_on(Os::Mac, "expand-all", &cfg), vec!["cmd-alt-0"]);
        assert_eq!(keys_on(Os::Mac, "level-1", &cfg), vec!["cmd-alt-1"]);
        assert_eq!(keys_on(Os::Mac, "level-2", &cfg), vec!["cmd-alt-2"]);
        assert_eq!(keys_on(Os::Mac, "level-3", &cfg), vec!["cmd-alt-3"]);
    }

    #[test]
    fn defaults_off_macos_avoid_cmd_and_altgr() {
        for b in DEFAULTS {
            for stroke in b.other.split_whitespace() {
                let (mods, _) = platform::split_stroke(stroke);
                assert!(!mods.contains(&"cmd"), "{}: {stroke:?} uses cmd off macOS", b.shortcut_id);
                assert!(!(mods.contains(&"ctrl") && mods.contains(&"alt")), "{}: {stroke:?} is a Ctrl+Alt chord", b.shortcut_id);
            }
        }
    }

    #[test]
    fn app_menus_reference_known_shortcuts_and_keep_settings_and_quit() {
        for os in ALL_OS {
            let menus = app_menus_for(os);
            let mut actions = Vec::new();
            for m in &menus {
                AppMenuItem::collect_actions(&m.items, &mut actions);
            }
            let ids: Vec<&str> = actions.iter().filter_map(|(_, _, sid, _)| *sid).collect();
            for id in &ids {
                assert!(DEFAULTS.iter().any(|b| b.shortcut_id == *id), "{os:?}: menu references unknown shortcut id {id:?}");
            }
            for id in ["settings", "quit"] {
                assert_eq!(ids.iter().filter(|i| **i == id).count(), 1, "{os:?}: {id} should appear once");
            }
        }
    }

    #[test]
    fn web_defaults_parse_without_conflicts_and_menus_omit_quit() {
        let config = AppConfig::default();
        assert!(conflicts_on(Os::Web, &config).is_empty());

        for row in rows() {
            let keys = row.keys_on(Os::Web);
            if keys.starts_with("mouse-") {
                continue;
            }
            for stroke in keys.split_whitespace() {
                gpui::Keystroke::parse(stroke).unwrap_or_else(|e| panic!("Os::Web: {} invalid keystroke {stroke:?}: {e}", row.shortcut_id));
            }
        }

        let mut actions = Vec::new();
        for m in app_menus_for(Os::Web) {
            AppMenuItem::collect_actions(&m.items, &mut actions);
        }
        let ids: Vec<&str> = actions.into_iter().filter_map(|(_, _, sid, _)| sid).collect();
        assert_eq!(ids.iter().filter(|id| **id == "settings").count(), 1);
        assert!(!ids.contains(&"quit"));
        for id in ids {
            assert!(DEFAULTS.iter().any(|b| b.shortcut_id == id), "Os::Web menu references unknown shortcut {id:?}");
        }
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

        // Prefix collision with "alt-g ctrl-j".
        cfg.set_shortcut_override("calendar", vec!["alt-g".into()]);
        let c2 = conflicts_on(Os::Linux, &cfg);
        assert!(c2.contains("jump"));
        assert!(c2.contains("calendar"));
    }

    #[test]
    fn explicit_unbind_removes_default_shortcut() {
        let mut cfg = AppConfig::default();
        cfg.set_shortcut_override("jump", Vec::new());
        assert!(keys_on(Os::Mac, "jump", &cfg).is_empty());
        assert!(keys_on(Os::Linux, "jump", &cfg).is_empty());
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

        // Enabled state is validated live by macOS, so it must not force a rebuild.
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
}
