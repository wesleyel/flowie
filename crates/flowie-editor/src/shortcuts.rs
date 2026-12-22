//! The portable, hyphen-separated single strokes used in Flowie preferences.
//! Hosts decide which physical keys, layouts and contexts are available.

const CANONICAL_MODS: [&str; 5] = ["cmd", "ctrl", "alt", "shift", "fn"];

/// The last key may itself be a hyphen, as in `ctrl--`.
pub fn split_stroke(stroke: &str) -> (&str, &str) {
    match stroke.strip_suffix('-').filter(|m| m.is_empty() || m.ends_with('-')) {
        Some(mods) => (mods, "-"),
        None => stroke.rsplit_once('-').unwrap_or(("", stroke)),
    }
}

/// Keep unknown modifiers for round trips through older versions of the app.
pub fn canonicalize_stroke(stroke: &str) -> String {
    let (mods, key) = split_stroke(stroke);
    if mods.is_empty() {
        return key.to_string();
    }
    let mut mapped: Vec<&str> = Vec::new();
    let mut extras: Vec<&str> = Vec::new();
    for raw in mods.split('-').filter(|m| !m.is_empty()) {
        let norm = match raw {
            "super" | "win" | "platform" => "cmd",
            m => m,
        };
        if CANONICAL_MODS.contains(&norm) {
            if !mapped.contains(&norm) {
                mapped.push(norm);
            }
        } else if !extras.contains(&norm) {
            extras.push(norm);
        }
    }
    let mut out: Vec<&str> = CANONICAL_MODS.into_iter().filter(|m| mapped.contains(m)).collect();
    out.extend(extras);
    out.push(key);
    out.join("-")
}

/// Returns `true` when a single keystroke has no non-shift modifier (`cmd`, `ctrl`, `alt`, `fn`)
/// and produces a typed character (`space` or a single printable scalar), such as `l` or `shift-l`.
pub fn is_character_producing_stroke(stroke: &str) -> bool {
    let trimmed = stroke.trim();
    if trimmed.is_empty() || trimmed.starts_with("mouse-") {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (mods_str, key) = split_stroke(&lower);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_preserves_aliases_unknown_modifiers_and_the_minus_key() {
        for (raw, expected) in [
            ("-", "-"),
            ("shift-ctrl--", "ctrl-shift--"),
            ("shift-win-alt-super-ctrl-fn-ctrl-k", "cmd-ctrl-alt-shift-fn-k"),
            ("extra-platform-extra-b", "cmd-extra-b"),
        ] {
            assert_eq!(canonicalize_stroke(raw), expected);
            assert_eq!(canonicalize_stroke(expected), expected);
        }
    }

    #[test]
    fn printable_input_includes_unicode_space_and_shifted_punctuation() {
        for raw in ["a", "中", "🌲", "SHIFT-1", "space", "shift--"] {
            assert!(is_character_producing_stroke(raw), "{raw}");
        }
        for raw in ["", "ctrl--", "cmd-中", "option-k", "fn-z", "shift-f3", "mouse-back"] {
            assert!(!is_character_producing_stroke(raw), "{raw}");
        }
    }
}
