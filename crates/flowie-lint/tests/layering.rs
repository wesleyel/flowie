//! Guards the module layering documented in `docs/dev/workspace.md` ("Module layering"):
//! a module may import only modules on its own layer or below, so each can later move
//! into a crate of its own. The bottom layers already are: `flowie-ui` (`i18n`, `platform`,
//! `command_schema`, `image`, `ui`, `text`, `components`, `config`), `flowie-services`
//! (`services`), and `flowie-commands` / `flowie-agent` (`commands`, `tutorial`, `agent`), `flowie-outline` (`node_page`),
//! whose crate boundaries keep them from importing anything above them. This scans the layers
//! that remain in `flowie-app`, textually, skipping comments and test code.

use std::fs;
use std::path::Path;

/// Layers from the bottom up; a module imports its own layer and the ones before it (and,
/// below them all, the modules of `flowie-services`, `flowie-ui`, `flowie-commands` and
/// `flowie-agent`, re-exported at `flowie-app`'s root).
const LAYERS: &[&[&str]] = &[
    &["commands", "agent", "tutorial"],
    &["pages", "overlays"],
    &["share"],
    &["shell"],
    // Headless/live debug & screenshot tooling drives the whole app and is wired in by the shell.
    &["debug_api"],
];

fn layer(module: &str) -> Option<usize> {
    LAYERS.iter().position(|l| l.contains(&module))
}

/// The top-level modules a file imports through `crate::`.
fn imports(source: &str) -> Vec<String> {
    let mut code = String::new();
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        let t = line.trim_start();
        if t.starts_with("//") {
            continue;
        }
        if t == "#[cfg(test)]" && lines.peek().is_some_and(|n| n.trim_start().starts_with("mod ")) {
            break; // the unit tests close the file
        }
        code.push_str(line);
        code.push('\n');
    }
    let mut found = Vec::new();
    let mut rest = code.as_str();
    while let Some(i) = rest.find("crate::") {
        rest = &rest[i + "crate::".len()..];
        if let Some(group) = rest.strip_prefix('{') {
            // `use crate::{a::X, b::{Y, Z}};`: the first segment of each top-level entry.
            let (mut depth, mut start) = (0, 0);
            let end = group.find(';').unwrap_or(group.len());
            for (j, c) in group[..end].char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' if depth == 0 => break,
                    '}' => depth -= 1,
                    ',' if depth == 0 => {
                        found.push(first_segment(&group[start..j]));
                        start = j + 1;
                    }
                    _ => {}
                }
            }
            found.push(first_segment(&group[start..end]));
        } else {
            found.push(first_segment(rest));
        }
    }
    found
}

fn first_segment(s: &str) -> String {
    s.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

fn visit(dir: &Path, top: Option<&str>, violations: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap().to_string();
        if path.is_dir() {
            visit(&path, Some(top.unwrap_or(&name)), violations);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let module = top.unwrap_or(&name);
            let Some(from) = layer(module) else { continue };
            if name == "tests" {
                continue;
            }
            for target in imports(&fs::read_to_string(&path).unwrap()) {
                let Some(to) = layer(&target) else { continue };
                let wired_in = (module == "shell" || module == "agent") && target == "debug_api";
                if to > from && !wired_in {
                    violations.push(format!("{} imports crate::{target} ({module} is below {target})", path.display()));
                }
            }
        }
    }
}

#[test]
fn modules_only_import_downwards() {
    let mut violations = Vec::new();
    visit(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../flowie-app/src"), None, &mut violations);
    assert!(violations.is_empty(), "layering violations (see docs/dev/workspace.md):\n{}", violations.join("\n"));
}

#[test]
fn import_scanner_reads_groups_and_skips_comments_and_tests() {
    let src = "//! `crate::shell` is not an import\nuse crate::{a, platform::{Os, X}, ui::theme::Y};\nuse crate::config::Z;\n#[cfg(test)]\nmod tests {\n    use crate::pages::P;\n}\n";
    assert_eq!(imports(src), ["a", "platform", "ui", "config"]);
}
