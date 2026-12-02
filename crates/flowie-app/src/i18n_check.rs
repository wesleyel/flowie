//! Cross-crate checks on UI text: the code of `flowie-app`, `flowie-ui` and `flowie-services` together must use
//! exactly the keys `flowie-ui/locales/en.json` defines, and keep raw English out of the UI.

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::i18n::catalogs;

/// The source trees whose `t!(…)` calls and literals are checked.
fn source_dirs() -> Vec<PathBuf> {
    let app = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    vec![app.join("src"), app.join("../flowie-ui/src"), app.join("../flowie-services/src")]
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
    used.extend(crate::commands::keymap::DEFAULTS.iter().map(|b| format!("shortcut.{}", b.shortcut_id)));
    used.extend(crate::commands::keymap::GROUPS.iter().map(|g| format!("group.{g}")));
    used.extend(crate::commands::builtin::SLASH.iter().map(|c| format!("slash.{}", c.id)));
    used.extend(crate::ui::theme::ACCENTS.iter().map(|(name, ..)| format!("settings.appearance.accent.{}", name.to_lowercase())));
    let en = &catalogs()[0];
    let missing: Vec<_> = used.iter().filter(|k| !en.messages.contains_key(*k)).collect();
    let mut unused: Vec<_> = en.messages.keys().filter(|k| !used.contains(*k)).collect();
    unused.sort();
    assert!(missing.is_empty(), "keys missing from en.json: {missing:?}");
    assert!(unused.is_empty(), "unused keys in en.json: {unused:?}");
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
            let agent = path.components().any(|c| c.as_os_str() == "agent");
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
