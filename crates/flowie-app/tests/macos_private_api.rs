//! Guards against reintroducing the private AppKit titlebar selector (and sibling private APIs)
//! removed by `third_party/gpui_platform_macos`.

use std::fs;
use std::path::Path;

const FORBIDDEN_SYMBOLS: &[&str] = &[
    "_opaqueRectForWindowMoveWhenInTitlebar",
    "_windowRestorationOptions",
    "_zoomFill:",
    "_windowResizeNorthWestSouthEastCursor",
    "_windowResizeNorthEastSouthWestCursor",
    "CAChameleonLayer",
];

fn walk_rs(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_rs(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push((path.display().to_string(), fs::read_to_string(&path).unwrap()));
        }
    }
}

#[test]
fn gpui_platform_macos_patch_strips_private_selectors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(
        cargo_toml.contains("gpui_platform_macos = { path = \"third_party/gpui_platform_macos\" }"),
        "root Cargo.toml must wire third_party/gpui_platform_macos via [patch.crates-io]"
    );

    let mut files = Vec::new();
    walk_rs(&root.join("third_party/gpui_platform_macos/src"), &mut files);
    assert!(!files.is_empty(), "expected vendored gpui_platform_macos sources");

    let mut hits = Vec::new();
    for (path, source) in &files {
        for (lineno, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for sym in FORBIDDEN_SYMBOLS {
                if code.contains(sym) {
                    hits.push(format!("{path}:{}: `{sym}`", lineno + 1));
                }
            }
        }
    }
    assert!(hits.is_empty(), "forbidden private macOS API reference(s) found:\n{}", hits.join("\n"));
}
