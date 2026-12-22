//! Per-device overrides for the built-in command catalog. Only portable, known
//! action IDs can dispatch a command. The editor and the native text controls
//! retain their structural, clipboard, selection and journal shortcuts.
use super::{Action, Action::*, Chord, ChordKey, ChordMod, Key, KeyEvent, KeyPlatform, TextFormat, Tx, bindings};
use crate::format_bar::ColorCommand;
use flowie_editor::page_model::PageDepthStep;
use flowie_editor::shortcuts::{canonicalize_stroke, is_character_producing_stroke, split_stroke};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

// Stable GPUI shortcut IDs. Rune-only commands have an explicit namespace.
// UI labels are localizable and must not serve as preference keys.
pub(crate) const NAVIGATION: &[(Action, &str)] = &[
    (Search, "jump"),
    (FindHere, "find"),
    (FindNext, "next-match"),
    (FindPrevious, "prev-match"),
    (Commands, "command-palette"),
    (Back, "page-back"),
    (Forward, "page-forward"),
    (OpenRow, "zoom-in"),
    (ZoomOut, "zoom-out"),
    (MirrorSource, "mirror-source"),
    (Home, "home-page"),
    (Today, "today"),
    (Calendar, "calendar"),
    (ScrollTop, "scroll-top"),
    (ScrollBottom, "scroll-bottom"),
    (Star, "star"),
    (Trash, "trash"),
    (ToggleSidebar, "sidebar"),
    (ToggleDark, "toggle-theme"),
    (TextSize(1), "outline-text-increase"),
    (TextSize(-1), "outline-text-decrease"),
    (TextSize(0), "outline-text-reset"),
    (ContentWidth, "content-width"),
    (TypewriterMode, "typewriter-mode"),
    (ReadingMode, "reading-mode"),
    (Appearance, "settings"),
    (Help, "rune.shortcuts"),
];
pub(crate) const FORMATTING: &[(Action, &str)] = &[
    (Inline(TextFormat::Bold), "bold"),
    (Inline(TextFormat::Italic), "italic"),
    (Inline(TextFormat::Code), "code"),
    (Inline(TextFormat::Highlight), "highlight"),
    (Inline(TextFormat::Strikethrough), "rune.strike"),
    (Inline(TextFormat::Link), "link"),
    (Inline(TextFormat::Math), "math"),
    (TextColor(ColorCommand::Cycle), "color-cycle"),
    (TextColor(ColorCommand::Set(Some(0))), "color-red"),
    (TextColor(ColorCommand::Set(Some(1))), "color-orange"),
    (TextColor(ColorCommand::Set(Some(2))), "color-yellow"),
    (TextColor(ColorCommand::Set(Some(3))), "color-green"),
    (TextColor(ColorCommand::Set(Some(4))), "color-blue"),
    (TextColor(ColorCommand::Set(Some(5))), "color-purple"),
    (TextColor(ColorCommand::Set(Some(6))), "color-gray"),
    (TextColor(ColorCommand::Set(None)), "color-none"),
    (Kind("bullet"), "kind-bullet"),
    (Kind("paragraph"), "kind-text"),
    (Kind("todo"), "kind-todo"),
    (Kind("numbered"), "kind-numbered"),
    (Kind("h1"), "kind-h1"),
    (Kind("h2"), "kind-h2"),
    (Kind("h3"), "kind-h3"),
    (Kind("quote"), "kind-quote"),
    (Kind("code"), "kind-code"),
];
pub(crate) const EDITING: &[(Action, &str)] = &[
    (Create, "rune.create"),
    (QuickCapture, "quick-capture"),
    (NewPage, "rune.new-page"),
    (AddTask, "rune.add-task"),
    (MoveUp, "move-up"),
    (MoveDown, "move-down"),
    (MoveTo, "move-to"),
    (MirrorTo, "mirror"),
    (InsertTemplate, "rune.insert-template"),
    (Collapse, "collapse"),
    (Expand, "expand"),
    (Levels(1), "level-1"),
    (Levels(2), "level-2"),
    (Levels(3), "level-3"),
    (Levels(u32::MAX), "expand-all"),
    (StepDepth(PageDepthStep::More), "expand-one-level"),
    (StepDepth(PageDepthStep::Less), "collapse-one-level"),
    (Complete, "complete"),
    (HideCompleted, "toggle-completed"),
    (CopyPlain, "copy-plain"),
    (Duplicate, "duplicate"),
    (Delete, "delete-bullet"),
];
pub(crate) const FIXED: &[Action] = &[Note, Indent, Outdent, SelectAll, Copy, Cut, PasteRows, Undo, Redo, Flush];

fn actions() -> impl Iterator<Item = (Action, &'static str)> {
    NAVIGATION.iter().chain(FORMATTING).chain(EDITING).copied()
}

fn system(platform: KeyPlatform) -> &'static str {
    match platform {
        KeyPlatform::Mac => "mac",
        KeyPlatform::Windows => "windows",
        KeyPlatform::Linux => "linux",
    }
}

pub(crate) fn stroke(chord: Chord, platform: KeyPlatform) -> String {
    use ChordMod::*;
    let mut raw = String::new();
    for m in chord.mods_on(platform) {
        raw.push_str(match m {
            Primary if platform != KeyPlatform::Mac => "ctrl-",
            Primary | Super => "cmd-",
            Ctrl => "ctrl-",
            Alt => "alt-",
            Shift => "shift-",
            Hyper => "hyper-",
        });
    }
    match chord.key() {
        ChordKey::Char(' ') => raw.push_str("space"),
        ChordKey::Char(ch) => raw.push(ch),
        key => raw.push_str(&Chord::new(key).to_string()),
    }
    canonicalize_stroke(&raw)
}

fn parse(raw: &str) -> Option<Chord> {
    let canonical = canonicalize_stroke(raw);
    let (mods, key) = split_stroke(&canonical);
    let key = if key == "+" { "plus" } else { key };
    let mut chord = Chord::parse(key).ok()?;
    if chord != Chord::new(chord.key()) {
        return None;
    }
    for m in mods.split('-').filter(|m| !m.is_empty()) {
        chord = chord.with(match m {
            "cmd" => ChordMod::Super,
            "ctrl" => ChordMod::Ctrl,
            "alt" => ChordMod::Alt,
            "shift" => ChordMod::Shift,
            _ => return None,
        });
    }
    Some(chord)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rejection {
    Typing,
    Reserved,
    Occupied(Action),
    Duplicate,
}

/// Preserve OS navigation, native field editing and character entry. Browser
/// chrome may intercept shortcuts before the canvas has any chance to see them.
fn safe(chord: Chord, platform: KeyPlatform, web: bool) -> Result<(), Rejection> {
    use ChordKey::*;
    use ChordMod::*;
    let mods = chord.mods_on(platform);
    let mac = platform == KeyPlatform::Mac;
    let primary = mods.contains(&Primary);
    let ctrl = mods.contains(&Ctrl);
    let alt = mods.contains(&Alt);
    let shift = mods.contains(&Shift);
    let key = chord.key();
    if is_character_producing_stroke(&stroke(chord, platform))
        || matches!(key, Char(_)) && alt && (if mac { !primary && !ctrl } else { primary })
    {
        return Err(Rejection::Typing);
    }
    if mods.contains(&Super)
        || mods.contains(&Hyper)
        || !primary && !ctrl && !alt && !matches!(key, Function(_))
        || !matches!(key, Char(_) | Enter | Function(_) | Up | Down | Left | Right | ChordKey::Home | End | Delete | Backspace)
        || key == Char(' ')
    {
        return Err(Rejection::Reserved);
    }
    // Rune handles these natively (including Shift to extend a word
    // selection). The outline also has an explicit note and formula key.
    let text_key = key == Enter && shift && primary
        || key == Function(2) && mods.is_empty()
        || matches!(key, ChordKey::Home | End) && (mac || !primary || alt || shift)
        || matches!(key, Left | Right | Delete | Backspace) && (primary && !alt || mac && alt && !primary)
        || mac && ctrl && !primary && !alt && matches!(key, Char('a' | 'b' | 'e' | 'f' | 'p' | 'n' | 'd' | 'h' | 'k'));
    let system_key = alt && key == Function(4)
        || shift && key == Function(10)
        || mac && primary && !alt && !shift && matches!(key, Char('q' | 'w' | 'm' | 'h'));
    let browser_key = web
        && (matches!(key, Function(5 | 6 | 11 | 12))
            || primary && matches!(key, Char('t' | 'n' | 'w' | 'r' | 'l' | 'p' | 'j' | 'h' | 'u' | '1'..='9'))
            || alt && matches!(key, Left | Right));
    if text_key || system_key || browser_key {
        return Err(Rejection::Reserved);
    }
    Ok(())
}

pub(crate) fn record(e: &KeyEvent, tx: &Tx) -> Result<Chord, Rejection> {
    use ChordKey::*;
    let platform = tx.key_platform();
    let m = e.mods;
    if tx.key_modifier_state().alt_graph() || tx.key_modifier_state().hyper() {
        return Err(Rejection::Typing);
    }
    let key = match &e.key {
        Key::Enter => Enter,
        Key::Backspace => Backspace,
        Key::Delete => Delete,
        Key::Left => Left,
        Key::Right => Right,
        Key::Up => Up,
        Key::Down => Down,
        Key::Home => ChordKey::Home,
        Key::End => End,
        Key::Function(n @ 1..=24) => Function(*n),
        Key::Command(_) | Key::Text(_) => {
            let c = match &e.key {
                Key::Command(c) => *c,
                Key::Text(text) if text.chars().count() == 1 => text.chars().next().ok_or(Rejection::Typing)?,
                _ => return Err(Rejection::Typing),
            };
            // Rune already maps Command on a non-Latin layout to its US
            // shortcut character. Keep it usable after a layout switch.
            let base = match (&e.key, tx.key_base()) {
                (Key::Command(_), Some(base)) if !base.is_ascii() && c.is_ascii_alphanumeric() => c,
                (_, base) => base.unwrap_or(c),
            };
            if base.is_control() {
                return Err(Rejection::Typing);
            }
            Char(base.to_ascii_lowercase())
        }
        _ => return Err(Rejection::Reserved),
    };
    let mut chord = Chord::new(key);
    for (held, modifier) in [
        (m.ctrl, ChordMod::Ctrl),
        (m.logo, ChordMod::Super),
        (m.cmd && !m.logo && !m.ctrl, ChordMod::Primary),
        (m.alt, ChordMod::Alt),
        (m.shift, ChordMod::Shift),
    ] {
        if held {
            chord = chord.with(modifier);
        }
    }
    safe(chord, platform, cfg!(target_arch = "wasm32"))?;
    if !chord.matches_tx(e, tx) {
        return Err(Rejection::Reserved);
    }
    Ok(chord)
}

#[derive(Clone)]
struct Rule {
    platform: KeyPlatform,
    action: Action,
    keys: Vec<Chord>,
}

// Loading a preference and recording a shortcut apply the same safety rules.
// An unchanged default need not be persisted (and can evolve with the app).
fn is_override(action: Action, platform: KeyPlatform, keys: &[Chord]) -> Result<bool, Rejection> {
    let default = defaults(action, platform);
    for (i, &key) in keys.iter().enumerate() {
        if !default.iter().any(|c| c.same_keys(&key, platform)) {
            safe(key, platform, cfg!(target_arch = "wasm32"))?;
        }
        if keys[..i].iter().any(|c| c.same_keys(&key, platform)) {
            return Err(Rejection::Duplicate);
        }
    }
    Ok(default.len() != keys.len() || !default.iter().zip(keys).all(|(a, b)| a.same_keys(b, platform)))
}

#[derive(Default, Clone)]
pub(crate) struct ShortcutPrefs(Vec<Rule>);

impl ShortcutPrefs {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn customized(&self, platform: KeyPlatform) -> bool {
        self.0.iter().any(|r| r.platform == platform)
    }

    pub(crate) fn custom(&self, action: Action, platform: KeyPlatform) -> Option<&[Chord]> {
        self.0.iter().find(|r| r.platform == platform && r.action == action).map(|r| r.keys.as_slice())
    }

    pub(crate) fn keys(&self, action: Action, platform: KeyPlatform) -> Vec<Chord> {
        self.custom(action, platform).map_or_else(|| defaults(action, platform), <[Chord]>::to_vec)
    }

    pub(super) fn active(&self, platform: KeyPlatform) -> impl Iterator<Item = (Action, Chord)> + '_ {
        let defaults = bindings(platform).filter(move |&(action, _)| self.custom(action, platform).is_none());
        let custom = self.0.iter().filter(move |r| r.platform == platform).flat_map(|r| r.keys.iter().map(|&k| (r.action, k)));
        defaults.chain(custom)
    }

    fn conflict(&self, action: Action, platform: KeyPlatform, keys: &[Chord]) -> Option<Action> {
        self.active(platform)
            .find_map(|(other, other_key)| (action != other && keys.iter().any(|k| k.same_keys(&other_key, platform))).then_some(other))
    }

    pub(crate) fn replace(&mut self, action: Action, platform: KeyPlatform, keys: Vec<Chord>) -> Result<(), Rejection> {
        if !actions().any(|(a, _)| a == action) {
            return Err(Rejection::Reserved);
        }
        let changed = is_override(action, platform, &keys)?;
        if let Some(other) = self.conflict(action, platform, &keys) {
            return Err(Rejection::Occupied(other));
        }
        self.0.retain(|r| r.action != action || r.platform != platform);
        if changed {
            self.0.push(Rule { action, platform, keys });
        }
        Ok(())
    }

    pub(crate) fn reset(&mut self, platform: KeyPlatform) {
        self.0.retain(|r| r.platform != platform);
    }
}

pub(crate) fn defaults(action: Action, platform: KeyPlatform) -> Vec<Chord> {
    bindings(platform).filter_map(|(a, k)| (a == action).then_some(k)).collect()
}

impl Serialize for ShortcutPrefs {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut data = BTreeMap::<_, BTreeMap<_, Vec<String>>>::new();
        for rule in &self.0 {
            if let Some((_, id)) = actions().find(|(a, _)| *a == rule.action) {
                let keys = rule.keys.iter().map(|&k| stroke(k, rule.platform)).collect();
                data.entry(system(rule.platform)).or_default().insert(id, keys);
            }
        }
        data.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ShortcutPrefs {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A broken shortcut entry cannot invalidate the rest of the preferences.
        // Load all candidates first so a legitimate swap survives a restart.
        let data = serde_json::Value::deserialize(deserializer)?;
        let mut out = Self::default();
        for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
            let Some(table) = data.get(system(platform)) else { continue };
            for (action, id) in actions() {
                let Some(raw) = table.get(id).and_then(|v| v.as_array()) else { continue };
                let Some(keys): Option<Vec<_>> = raw.iter().map(|v| parse(v.as_str()?)).collect() else { continue };
                if is_override(action, platform, &keys) == Ok(true) {
                    out.0.push(Rule { platform, action, keys });
                }
            }
            // Returning an invalid override to its default can expose a new
            // conflict, so repeat until every effective binding is unique.
            while let Some(i) = out.0.iter().position(|r| r.platform == platform && out.conflict(r.action, platform, &r.keys).is_some()) {
                out.0.remove(i);
            }
        }
        Ok(out)
    }
}
