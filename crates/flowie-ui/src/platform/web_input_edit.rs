//! Pure UTF-16 DOM edit diffing and macOS Option physical-key resolution for the browser host.
//!
//! Kept free of `web-sys` bindings so unit tests run natively as well as on `wasm32`.
#![cfg_attr(not(target_family = "wasm"), allow(dead_code))]

use gpui::Modifiers;

/// Infers a contiguous DOM `<textarea>` edit relative to its pre-edit selection.
///
/// Returns `(removed_before_selection, removed_after_selection, inserted_text)`, where the
/// counts are UTF-16 code units outside `selection`. Neither the matched prefix nor the
/// matched suffix may consume any part of `selection`: GPUI replaces that entire range even
/// when the replacement shares a prefix or suffix with the selected text, and comparisons run
/// on whole Unicode scalar values so surrogate pairs sharing one UTF-16 unit are never split.
pub fn diff<'a>(old: &str, new: &'a str, selection: (u32, u32), caret: Option<u32>) -> (usize, usize, &'a str) {
    let start = selection.0.min(selection.1) as usize;
    let end = selection.0.max(selection.1) as usize;
    let tail = old.encode_utf16().count().saturating_sub(end);

    // The post-edit caret anchors the unchanged suffix, disambiguating edits inside repeated
    // runs (e.g. Backspace vs. Delete in "aaaa" or inserting "pactor " before "pact").
    let limit = match caret {
        Some(pos) => tail.min(new.encode_utf16().count().saturating_sub(pos as usize)),
        None => tail,
    };
    let (suffix_bytes, suffix_units) = common_span(old.chars().rev(), new.chars().rev(), limit);
    let before_suffix = &new[..new.len() - suffix_bytes];
    let (prefix_bytes, prefix_units) = common_span(old.chars(), before_suffix.chars(), start);
    (start - prefix_units, tail - suffix_units, &before_suffix[prefix_bytes..])
}

fn common_span(old: impl Iterator<Item = char>, new: impl Iterator<Item = char>, limit: usize) -> (usize, usize) {
    let (mut bytes, mut units) = (0, 0);
    for (a, b) in old.zip(new) {
        if a != b || units + a.len_utf16() > limit {
            break;
        }
        units += a.len_utf16();
        bytes += a.len_utf8();
    }
    (bytes, units)
}

/// Maps a DOM `KeyboardEvent.key` string to GPUI's normalized key name.
pub fn dom_key_to_gpui_key(key: &str) -> String {
    match key {
        "Enter" => "enter".to_string(),
        "Backspace" => "backspace".to_string(),
        "Tab" => "tab".to_string(),
        "Escape" => "escape".to_string(),
        "Delete" => "delete".to_string(),
        " " => "space".to_string(),
        "ArrowLeft" => "left".to_string(),
        "ArrowRight" => "right".to_string(),
        "ArrowUp" => "up".to_string(),
        "ArrowDown" => "down".to_string(),
        "Home" => "home".to_string(),
        "End" => "end".to_string(),
        "PageUp" => "pageup".to_string(),
        "PageDown" => "pagedown".to_string(),
        "Insert" => "insert".to_string(),
        "Control" => "control".to_string(),
        "Alt" => "alt".to_string(),
        "Shift" => "shift".to_string(),
        "Meta" => "platform".to_string(),
        "CapsLock" => "capslock".to_string(),
        other => {
            if let Some(rest) = other.strip_prefix('F') {
                if let Ok(number) = rest.parse::<u8>() {
                    if (1..=35).contains(&number) {
                        return format!("f{number}");
                    }
                }
            }
            other.to_lowercase()
        }
    }
}

pub fn is_modifier_only_key(key: &str) -> bool {
    matches!(key, "control" | "alt" | "shift" | "platform" | "capslock" | "compose" | "process")
}

/// Resolves the unmodified ASCII letter or digit from a physical `Digit*` / `Key*` code on
/// macOS when Option composes a non-alphanumeric symbol (`⌥1` -> `¡`, `⌥R` -> `®`, `⌥E` -> `Dead`).
pub fn option_base_key(gpui_key: &str, code: &str) -> Option<String> {
    if gpui_key.len() == 1 && gpui_key.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let base = code.strip_prefix("Digit").or_else(|| code.strip_prefix("Key"))?;
    let single = base.len() == 1 && base.bytes().all(|b| b.is_ascii_alphanumeric());
    single.then(|| base.to_ascii_lowercase())
}

/// Reapplies GPUI's symbol-Shift normalization after rewriting an Option-composed key to its
/// physical base key so `Shift` is preserved on letters (`⇧⌥R`) and dropped on digits/symbols.
pub fn normalize_keystroke_modifiers(key: &str, mut modifiers: Modifiers, raw_shift: bool) -> Modifiers {
    modifiers.shift = raw_shift;
    if modifiers.shift && key.chars().count() == 1 && key.to_lowercase() == key.to_uppercase() {
        modifiers.shift = false;
    }
    modifiers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_prefix_is_still_part_of_the_replacement() {
        let old = "Field notes · 纸上的风景";
        let end = old.encode_utf16().count() as u32;
        assert_eq!(diff(old, "Field notes", (0, end), Some(11)), (0, 0, "Field notes"));
        assert_eq!(diff("abbc", "abc", (1, 3), None), (0, 0, "b"));
        assert_eq!(diff("abbc", "ac", (1, 3), Some(1)), (0, 0, ""));
        assert_eq!(diff("字🦀旧!", "字🦀新!", (4, 1), Some(4)), (0, 0, "🦀新"));
    }

    #[test]
    fn collapsed_edits_still_follow_the_browser_caret() {
        assert_eq!(diff("pact", "pactor pact", (0, 0), Some(7)), (0, 0, "pactor "));
        assert_eq!(diff("aaaa", "aaa", (2, 2), Some(1)), (1, 0, ""));
        assert_eq!(diff("aaaa", "aaa", (2, 2), Some(2)), (0, 1, ""));
        assert_eq!(diff("a-old-b", "a+new+b", (2, 5), Some(6)), (1, 1, "+new+"));
    }

    #[test]
    fn adjacent_scalars_sharing_only_one_surrogate_stay_whole() {
        assert_eq!(diff("a🙂b", "a🙃b", (3, 3), Some(3)), (2, 0, "🙃"));
        let new = "a\u{1fa00}b";
        assert_eq!(diff("a😀b", new, (1, 1), None), (0, 2, "\u{1fa00}"));
    }

    #[test]
    fn macos_option_resolves_physical_letter_and_digit_keys() {
        assert_eq!(option_base_key("®", "KeyR"), Some("r".to_string()));
        assert_eq!(option_base_key("¡", "Digit1"), Some("1".to_string()));
        assert_eq!(option_base_key("dead", "KeyE"), Some("e".to_string()));
        assert_eq!(option_base_key("r", "KeyR"), None);
        assert_eq!(option_base_key("–", "Minus"), None);

        let mods = Modifiers { platform: true, alt: true, shift: false, control: false, function: false };
        assert!(normalize_keystroke_modifiers("r", mods, true).shift);
        assert!(!normalize_keystroke_modifiers("1", mods, true).shift);
    }
}
