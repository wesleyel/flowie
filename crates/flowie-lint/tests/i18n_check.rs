//! Cross-crate checks on UI text: the code of the desktop crates (every desktop crate from `flowie-ui` up to `flowie-app`) together must use
//! exactly the keys `flowie-ui/locales/en.json` defines, and keep raw English out of the UI.

use std::collections::BTreeSet;
use std::path::PathBuf;

use flowie_ui::i18n::catalogs;

/// The source trees whose `t!(…)` calls and literals are checked.
fn source_dirs() -> Vec<PathBuf> {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    [
        "flowie-app",
        "flowie-shell",
        "flowie-settings",
        "flowie-overlays",
        "flowie-share",
        "flowie-outline",
        "flowie-commands",
        "flowie-actions",
        "flowie-page",
        "flowie-agent",
        "flowie-ui",
        "flowie-services",
    ]
    .iter()
    .map(|c| crates.join(c).join("src"))
    .collect()
}

/// Every key the code asks for is in en.json, and every English key is used.
#[test]
fn keys_used_by_code_exist_and_none_are_unused() {
    let mut used = BTreeSet::new();
    let mut dirs = source_dirs();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let src = std::fs::read_to_string(path).unwrap();
                // Whole-word `t!` calls only, not the tail of `format!`.
                // rustfmt may break the line after `t!(`, so skip whitespace before the key.
                // (Pattern spelled in two halves so this scanner doesn't read itself.)
                for (i, _) in src.match_indices(concat!("t", "!(")) {
                    if i > 0 && src[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let Some(rest) = src[i + 3..].trim_start().strip_prefix('"') else { continue };
                    used.insert(rest[..rest.find('"').unwrap()].to_string());
                }
            }
        }
    }
    // Keys built from tables.
    for spec in flowie_actions::actions::ACTIONS {
        used.insert(spec.label_key.to_string());
        if let Some(mk) = spec.menu_label_key {
            used.insert(mk.to_string());
        }
        if let Some(sid) = spec.shortcut_id {
            used.insert(format!("shortcut.{sid}"));
        }
        if let Some(slash) = spec.slash {
            used.insert(slash.label_key.to_string());
        }
    }
    used.extend(flowie_actions::actions::ActionGroup::ALL.iter().map(|g| g.label_key().to_string()));
    used.extend(flowie_ui::ui::theme::ACCENTS.iter().map(|(name, ..)| format!("settings.appearance.accent.{}", name.to_lowercase())));
    let en = &catalogs()[0];
    let missing: Vec<_> = used.iter().filter(|k| !en.messages.contains_key(*k)).collect();
    let mut unused: Vec<_> = en.messages.keys().filter(|k| !used.contains(*k)).collect();
    unused.sort();
    assert!(missing.is_empty(), "keys missing from en.json: {missing:?}");
    assert!(unused.is_empty(), "unused keys in en.json: {unused:?}");
}

/// Looked up without arguments, a message is shown as written, so a message with a
/// `{name}` placeholder (in any language) must be called with that argument.
#[test]
fn messages_with_placeholders_get_arguments() {
    use flowie_ui::i18n::Message;
    fn has_placeholder(s: &str) -> bool {
        let mut rest = s.replace("{{", "").replace("}}", "");
        while let Some(i) = rest.find('{') {
            let tail = &rest[i + 1..];
            match tail.find('}') {
                Some(end) if end > 0 && tail[..end].chars().all(|c| c.is_alphanumeric() || c == '_') => return true,
                _ => rest = tail.to_string(),
            }
        }
        false
    }
    let mut bare = BTreeSet::new();
    let mut dirs = source_dirs();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let src = std::fs::read_to_string(path).unwrap();
                for (i, _) in src.match_indices(concat!("t", "!(")) {
                    if i > 0 && src[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let Some(rest) = src[i + 3..].trim_start().strip_prefix('"') else { continue };
                    let end = rest.find('"').unwrap();
                    if rest[end + 1..].trim_start().starts_with(')') {
                        bare.insert(rest[..end].to_string());
                    }
                }
            }
        }
    }
    let mut unfilled = Vec::new();
    for catalog in catalogs() {
        for key in &bare {
            let forms: Vec<&str> = match catalog.messages.get(key) {
                Some(Message::Text(s)) => vec![s],
                Some(Message::Plural { one, other }) => one.iter().map(String::as_str).chain([other.as_str()]).collect(),
                None => continue,
            };
            if forms.iter().any(|f| has_placeholder(f)) {
                unfilled.push(format!("{}: {key}", catalog.code));
            }
        }
    }
    assert!(unfilled.is_empty(), "t!(…) without arguments for a message with placeholders: {unfilled:?}");
}

/// UI text must go through `t!`: flag English literals handed straight to
/// `.child(…)`, toasts or key labels. Names and key symbols are allowed.
#[test]
fn no_raw_ui_text() {
    const ALLOWED: &[&str] = &["Flowie", "Claude Code", "#tag", "fn", "esc"];
    const CALLS: &[&str] = &[".child(\"", "toast(\"", "Text(\"", ".tooltip(\""];
    let mut found = Vec::new();
    let mut dirs = source_dirs();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            // The agent protocol (MCP tool descriptions) is for models, not the UI.
            let agent = path.components().any(|c| c.as_os_str() == "flowie-agent");
            for (n, line) in src.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                for call in CALLS {
                    for (i, _) in line.match_indices(call) {
                        let rest = &line[i + call.len()..];
                        let Some(end) = rest.find('"') else { continue };
                        let text = &rest[..end];
                        if text.chars().any(|c| c.is_alphabetic()) && !ALLOWED.contains(&text) {
                            found.push(format!("{}:{}: {text:?}", path.file_name().unwrap().to_string_lossy(), n + 1));
                        }
                    }
                }
                // A literal alone on its line, e.g. an `if` arm feeding `.child(…)`.
                let t = line.trim().trim_end_matches(',');
                let inner = t.get(1..t.len().saturating_sub(1)).unwrap_or("");
                let plain = !inner.contains('"') && !inner.contains('{');
                if !agent
                    && t.len() > 2
                    && t.starts_with('"')
                    && t.ends_with('"')
                    && plain
                    && inner.contains(' ')
                    && !ALLOWED.contains(&inner)
                {
                    found.push(format!("{}:{}: {t}", path.file_name().unwrap().to_string_lossy(), n + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "untranslated UI text (use t!):\n{}", found.join("\n"));
}
