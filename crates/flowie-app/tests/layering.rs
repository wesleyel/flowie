//! Guards the desktop 4-crate layering and `flowie-app` internal module layering documented in
//! `docs/dev/workspace.md`:
//! - Crate level: `flowie-editor` stays UI/DB/sync-free; `flowie-ui` stays a pure UI crate
//!   (no domain, persistence, sync, or `app-host` feature); `flowie-ui` -> `flowie-app` -> `flowie-debug`.
//! - Module level inside `flowie-app`: modules only depend downwards (`command_schema`
//!   -> `config` -> `services`/`agent`/`actions` -> `page` -> `commands`/`outline`/
//!   `settings`/`share` -> `overlays` -> `shell`/`debug_hooks`).

use std::fs;
use std::path::Path;

/// Desktop GPUI crates from the bottom up.
const CRATE_LAYERS: &[&[&str]] = &[&["flowie-ui"], &["flowie-app"], &["flowie-debug"]];

/// Internal modules of `flowie-app` from the bottom up.
const MOD_LAYERS: &[&[&str]] = &[
    &["command_schema"],
    &["config"],
    &["services", "agent", "actions"],
    &["page"],
    &["commands", "outline", "settings", "share"],
    &["overlays"],
    &["shell", "debug_hooks"],
];

fn crate_layer(name: &str) -> Option<usize> {
    CRATE_LAYERS.iter().position(|l| l.contains(&name))
}

fn mod_layer(name: &str) -> Option<usize> {
    MOD_LAYERS.iter().position(|l| l.contains(&name))
}

/// The crate dependencies named in a manifest's `[dependencies]` and `[target.*.dependencies]`
/// tables (dev and build dependencies don't shape the shipped graph).
fn dependencies(manifest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            let table = t.trim_matches(|c| c == '[' || c == ']');
            in_deps = table == "dependencies" || (table.starts_with("target.") && table.ends_with(".dependencies"));
        } else if in_deps && !t.starts_with('#') && t.contains('=') {
            let name: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
            if !name.is_empty() {
                found.push(name);
            }
        }
    }
    found
}

/// All dependency entries (`name`, `raw_line`) across normal, dev, and build dependency tables.
fn all_dependency_entries(manifest: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            let table = t.trim_matches(|c| c == '[' || c == ']');
            in_deps = matches!(table, "dependencies" | "dev-dependencies" | "build-dependencies")
                || (table.starts_with("target.")
                    && (table.ends_with(".dependencies")
                        || table.ends_with(".dev-dependencies")
                        || table.ends_with(".build-dependencies")));
        } else if in_deps && !t.starts_with('#') && t.contains('=') {
            let name: String = t.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
            if !name.is_empty() {
                found.push((name, t.to_owned()));
            }
        }
    }
    found
}

#[test]
fn crates_only_depend_downwards() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut violations = Vec::new();
    for (from, names) in CRATE_LAYERS.iter().enumerate() {
        for name in *names {
            let manifest = fs::read_to_string(crates.join(name).join("Cargo.toml")).unwrap();
            for dep in dependencies(&manifest) {
                let Some(to) = crate_layer(&dep) else { continue };
                if to >= from {
                    violations.push(format!("{name} (layer {from}) depends on {dep} (layer {to})"));
                }
            }
        }
    }

    let ui_manifest = fs::read_to_string(crates.join("flowie-ui/Cargo.toml")).unwrap();
    if ui_manifest.contains("app-host") {
        violations.push("flowie-ui must not define or reference `app-host`".to_owned());
    }
    for (dep, _) in all_dependency_entries(&ui_manifest) {
        if matches!(
            dep.as_str(),
            "flowie-core"
                | "flowie-doc"
                | "flowie-sync"
                | "sqlite-wasm-rs"
                | "rusqlite"
                | "libsqlite3-sys"
                | "midrank"
                | "treeloom"
                | "flowie-app"
                | "flowie-debug"
                | "flowie-editor"
                | "flowie-cloudkit"
                | "flowie-server"
                | "flowie-ffi"
                | "flowie-wasm"
                | "flowie-bench-support"
                | "gpui_platform"
                | "gpui_web"
        ) {
            violations.push(format!("flowie-ui must stay pure UI without domain/DB/sync/host dependency `{dep}`"));
        }
    }

    let editor_manifest = fs::read_to_string(crates.join("flowie-editor/Cargo.toml")).unwrap();
    for (dep, raw_line) in all_dependency_entries(&editor_manifest) {
        if matches!(
            dep.as_str(),
            "gpui"
                | "gpui_platform"
                | "gpui_web"
                | "flowie-ui"
                | "flowie-app"
                | "flowie-debug"
                | "mathglyph"
                | "rusqlite"
                | "libsqlite3-sys"
                | "sqlite-wasm-rs"
                | "flowie-doc"
                | "flowie-sync"
                | "treeloom"
        ) {
            violations.push(format!("flowie-editor must remain UI/DB/sync-free, found dependency `{dep}`"));
        }
        if dep == "flowie-core"
            && (!raw_line.contains("default-features = false") || raw_line.contains("store") || raw_line.contains("writer-thread"))
        {
            violations.push(format!("flowie-editor must keep `flowie-core` free of DB/store features: {raw_line}"));
        }
        if dep == "scrollmap" && raw_line.contains("gpui") {
            violations.push(format!("flowie-editor must keep `scrollmap` free of `gpui`: {raw_line}"));
        }
    }

    assert!(violations.is_empty(), "crate layering violations (see docs/dev/workspace.md):\n{}", violations.join("\n"));
}

#[test]
fn app_modules_only_depend_downwards() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src.clone()];
    let mut violations = Vec::new();
    let all_mods: Vec<&str> = MOD_LAYERS.iter().flat_map(|l| l.iter().copied()).collect();

    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let rel = path.strip_prefix(&src).unwrap();
            let owner = rel.iter().next().unwrap().to_string_lossy();
            let owner = owner.strip_suffix(".rs").unwrap_or(&owner);
            let Some(from) = mod_layer(owner) else { continue };

            let content = fs::read_to_string(&path).unwrap();
            for (lineno, line) in content.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                let mut rest = line;
                while let Some(idx) = rest.find("crate::") {
                    let after = &rest[idx + "crate::".len()..];
                    let target: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    if target != owner && all_mods.contains(&target.as_str()) {
                        if let Some(to) = mod_layer(&target) {
                            let shell_hook_pair = matches!((owner, target.as_str()), ("shell", "debug_hooks") | ("debug_hooks", "shell"));
                            if to >= from && !shell_hook_pair {
                                violations.push(format!(
                                    "{}:{}: `{owner}` (layer {from}) references `crate::{target}` (layer {to})",
                                    rel.display(),
                                    lineno + 1
                                ));
                            }
                        }
                    }
                    rest = after;
                }
            }
        }
    }
    assert!(violations.is_empty(), "module layering violations (see docs/dev/workspace.md):\n{}", violations.join("\n"));
}

/// The scanner reads plain, target-specific and workspace-inherited entries, and skips
/// dev-dependencies.
#[test]
fn manifest_scanner_reads_dependency_tables() {
    let manifest = "[package]\nname = \"x\"\n\n[dependencies]\nflowie-ui = { path = \"../flowie-ui\" }\nflowie-editor.workspace = true\nserde = \"1\"\n\n[target.'cfg(unix)'.dependencies]\nflowie-app = { path = \"../flowie-app\" }\n\n[dev-dependencies]\nflowie-debug = { path = \"../flowie-debug\" }\n";
    assert_eq!(dependencies(manifest), ["flowie-ui", "flowie-editor", "serde", "flowie-app"]);
}
