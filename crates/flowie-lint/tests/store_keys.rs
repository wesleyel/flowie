//! Every key passed to `set_meta` / `set_pref` in the app's source trees is classified in
//! `flowie_core::store` (local or synced), so no key is persisted by accident.

#[test]
fn meta_and_pref_keys_are_classified() {
    use flowie_core::store::{LOCAL_META, PREFS};
    fn keys(source: &str, call: &str) -> Vec<String> {
        source.match_indices(call).filter_map(|(at, _)| source[at + call.len()..].split('"').next().map(String::from)).collect()
    }
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let mut files = Vec::new();
    for dir in [
        "../flowie-app/src",
        "../flowie-shell/src",
        "../flowie-debug/src",
        "../flowie-settings/src",
        "../flowie-overlays/src",
        "../flowie-share/src",
        "../flowie-outline/src",
        "../flowie-commands/src",
        "../flowie-actions/src",
        "../flowie-page/src",
        "../flowie-agent/src",
        "../flowie-ui/src",
        "../flowie-services/src",
    ] {
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dir), &mut files);
    }
    let (mut metas, mut prefs) = (0, 0);
    for (path, source) in &files {
        for key in keys(source, "set_meta(\"") {
            assert!(LOCAL_META.contains(&key.as_str()), "{path}: meta key {key:?} is not in store::LOCAL_META");
            metas += 1;
        }
        for key in keys(source, "set_pref(\"") {
            assert!(PREFS.contains(&key.as_str()), "{path}: pref key {key:?} is not in store::PREFS");
            prefs += 1;
        }
    }
    assert!(metas > 0 && prefs > 0, "found no set_meta/set_pref calls to check");
    assert!(LOCAL_META.contains(&flowie_commands::tutorial::TUTORIAL_META));
}
