//! Guards the desktop layering documented in `docs/dev/workspace.md` ("Module layering"): a
//! crate may depend only on crates of a lower layer, so each layer stays buildable and testable
//! without the ones above it, and editing a high layer never rebuilds a low one. Cargo already
//! rejects cycles; this rejects the sideways and upward edges a cycle-free graph still allows
//! (say, `flowie-outline` growing a dependency on `flowie-overlays`).

use std::fs;
use std::path::Path;

/// Layers from the bottom up. A crate may depend on crates listed before its own layer; crates
/// that share a layer must not depend on each other.
const LAYERS: &[&[&str]] = &[
    &["flowie-ui"],
    &["flowie-services", "flowie-agent", "flowie-actions"],
    &["flowie-page"],
    &["flowie-commands", "flowie-outline", "flowie-settings", "flowie-share"],
    &["flowie-overlays"],
    &["flowie-shell"],
    &["flowie-debug"],
    &["flowie-app"],
];

fn layer(name: &str) -> Option<usize> {
    LAYERS.iter().position(|l| l.contains(&name))
}

/// The `flowie-*` crates named in a manifest's `[dependencies]` and `[target.*.dependencies]`
/// tables (dev and build dependencies don't shape the shipped graph).
fn dependencies(manifest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            let table = t.trim_matches(|c| c == '[' || c == ']');
            in_deps = table == "dependencies" || (table.starts_with("target.") && table.ends_with(".dependencies"));
        } else if in_deps && t.starts_with("flowie-") {
            let name: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
            found.push(name);
        }
    }
    found
}

#[test]
fn crates_only_depend_downwards() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut violations = Vec::new();
    for (from, names) in LAYERS.iter().enumerate() {
        for name in *names {
            let manifest = fs::read_to_string(crates.join(name).join("Cargo.toml")).unwrap();
            for dep in dependencies(&manifest) {
                let Some(to) = layer(&dep) else { continue };
                if to >= from {
                    violations.push(format!("{name} (layer {from}) depends on {dep} (layer {to})"));
                }
            }
        }
    }
    assert!(violations.is_empty(), "layering violations (see docs/dev/workspace.md):\n{}", violations.join("\n"));
}

/// The scanner reads plain, target-specific and workspace-inherited entries, and skips
/// dev-dependencies.
#[test]
fn manifest_scanner_reads_dependency_tables() {
    let manifest = "[package]\nname = \"x\"\n\n[dependencies]\nflowie-ui = { path = \"../flowie-ui\" }\nflowie-editor.workspace = true\nserde = \"1\"\n\n[target.'cfg(unix)'.dependencies]\nflowie-agent = { path = \"../flowie-agent\" }\n\n[dev-dependencies]\nflowie-app = { path = \"../flowie-app\" }\n";
    assert_eq!(dependencies(manifest), ["flowie-ui", "flowie-editor", "flowie-agent"]);
}
