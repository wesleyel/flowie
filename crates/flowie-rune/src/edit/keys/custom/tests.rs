use super::*;
use crate::state::Prefs;

const PLATFORMS: [KeyPlatform; 3] = [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux];

fn chord(raw: &str) -> Chord {
    Chord::parse(raw).unwrap()
}

#[test]
fn every_default_has_one_setting_or_an_explicit_fixed_key_and_round_trips() {
    let all: Vec<_> = actions().collect();
    for (i, &(action, id)) in all.iter().enumerate() {
        assert!(all[..i].iter().all(|(a, other)| *a != action && *other != id), "{id}");
        assert!(!FIXED.contains(&action));
    }
    for platform in PLATFORMS {
        for (a, key) in bindings(platform) {
            assert!(all.iter().any(|(action, _)| *action == a) || FIXED.contains(&a), "{a:?}");
            let raw = stroke(key, platform);
            assert!(parse(&raw).is_some_and(|c| c.same_keys(&key, platform)), "{raw:?} on {platform:?}");
        }
    }
    assert_eq!(stroke(chord("mod+shift+k"), KeyPlatform::Mac), "cmd-shift-k");
    assert_eq!(stroke(chord("mod+shift+k"), KeyPlatform::Windows), "ctrl-shift-k");
    assert_eq!(stroke(chord("mod+-"), KeyPlatform::Linux), "ctrl--");
}

#[test]
fn platform_equivalents_and_native_editor_bindings_cannot_be_shadowed() {
    for platform in PLATFORMS {
        let mut prefs = ShortcutPrefs::default();
        let control = if platform == KeyPlatform::Mac { "cmd" } else { "ctrl" };
        assert_eq!(prefs.replace(Today, platform, vec![chord(&format!("{control}+k"))]), Err(Rejection::Occupied(Search)));
        assert_eq!(prefs.replace(Today, platform, vec![chord("mod+v")]), Err(Rejection::Occupied(PasteRows)));
        assert_eq!(prefs.replace(Today, platform, vec![chord("mod+z")]), Err(Rejection::Occupied(Undo)));
        assert_eq!(prefs.replace(Undo, platform, Vec::new()), Err(Rejection::Reserved));
        assert_eq!(prefs.replace(Today, platform, vec![chord("f8"), chord("f8")]), Err(Rejection::Duplicate));
        assert!(prefs.is_empty());
    }
    let mut prefs = ShortcutPrefs::default();
    prefs.replace(Today, KeyPlatform::Mac, vec![chord("ctrl+g")]).unwrap();
    assert_eq!(prefs.keys(Today, KeyPlatform::Mac)[0].label_on(KeyPlatform::Mac), "⌃G");
    assert!(!prefs.customized(KeyPlatform::Linux));
}

#[test]
fn protect_typing_input_methods_platform_and_browser_chords() {
    for platform in PLATFORMS {
        for raw in ["a", "shift+1", "shift+-", "space", "🌲"] {
            assert_eq!(safe(chord(raw), platform, false), Err(Rejection::Typing));
        }
        for raw in ["enter", "shift+enter", "tab", "escape", "backspace", "f2", "alt+f4", "shift+f10", "mod+shift+left", "mod+shift+enter"]
        {
            assert_eq!(safe(chord(raw), platform, false), Err(Rejection::Reserved), "{raw}");
        }
        for raw in ["mod+w", "mod+t", "mod+r", "mod+1", "f5", "f12", "alt+left"] {
            assert_eq!(safe(chord(raw), platform, true), Err(Rejection::Reserved), "{raw}");
        }
        assert!(safe(chord("f8"), platform, true).is_ok());
    }
    assert_eq!(safe(chord("alt+e"), KeyPlatform::Mac, false), Err(Rejection::Typing));
    for raw in ["ctrl+k", "ctrl+shift+e", "alt+shift+left"] {
        assert_eq!(safe(chord(raw), KeyPlatform::Mac, false), Err(Rejection::Reserved));
    }
    assert_eq!(safe(chord("ctrl+alt+q"), KeyPlatform::Windows, false), Err(Rejection::Typing));
    assert!(safe(chord("cmd+alt+k"), KeyPlatform::Mac, false).is_ok());
}

#[test]
fn preferences_round_trip_swapped_shortcuts_unbinding_and_reset_by_platform() {
    let p = KeyPlatform::Windows;
    let mut prefs = ShortcutPrefs::default();
    prefs.replace(Search, p, vec![]).unwrap();
    prefs.replace(Commands, p, vec![chord("ctrl+k")]).unwrap();
    assert_eq!(prefs.replace(Search, p, defaults(Search, p)), Err(Rejection::Occupied(Commands)));
    prefs.replace(Search, p, vec![chord("ctrl+shift+k"), chord("f8")]).unwrap();
    prefs.replace(Search, KeyPlatform::Mac, vec![]).unwrap();
    let data = serde_json::to_value(&prefs).unwrap();
    assert_eq!(data["windows"]["jump"][0], "ctrl-shift-k");
    assert_eq!(data["mac"]["jump"], serde_json::json!([]));
    let mut back: ShortcutPrefs = serde_json::from_value(data).unwrap();
    assert_eq!(back.keys(Search, p).len(), 2);
    assert_eq!(back.keys(Commands, p), [chord("ctrl+k")]);
    assert!(back.keys(Search, KeyPlatform::Mac).is_empty());
    back.reset(p);
    assert_eq!(back.keys(Search, p), defaults(Search, p));
    assert!(back.keys(Search, KeyPlatform::Mac).is_empty());
    back.replace(Search, KeyPlatform::Mac, defaults(Search, KeyPlatform::Mac)).unwrap();
    assert!(back.is_empty());
}

#[test]
fn malformed_or_conflicting_overrides_never_discard_the_other_preferences() {
    let p = KeyPlatform::Linux;
    let prefs: Prefs = serde_json::from_str(
        r#"{"dark":true,"font_size":18,"shortcuts":{"linux":{
        "jump":["ctrl-c"],"today":["f8"],"bold":["shift-a"],"italic":["ctrl-j ctrl-f"],"paste":[],
        "command-palette":"f9","future-action":["f8"]}}}"#,
    )
    .unwrap();
    assert!(prefs.dark);
    assert_eq!(prefs.font_size, 18.);
    for a in [Search, Commands, Inline(TextFormat::Bold), Inline(TextFormat::Italic), PasteRows] {
        assert_eq!(prefs.shortcuts.keys(a, p), defaults(a, p));
    }
    assert_eq!(prefs.shortcuts.keys(Today, p), [chord("f8")]);
    let old: Prefs = serde_json::from_str(r#"{"dark":false}"#).unwrap();
    assert!(old.shortcuts.is_empty());
    assert!(serde_json::to_value(&old).unwrap().get("shortcuts").is_none());
}
