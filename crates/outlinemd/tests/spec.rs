//! Conformance runner for [Outline MD v1](../SPEC.md).
//!
//! Cases live in `spec_test/cases.txt`: `=== name`, optional `mode: insert|patch`, then an
//! `--- in` block and an optional `--- out` block (defaults to the input). Each case parses the
//! input, checks the document mode, and compares `to_markdown` with the expected output.

use outlinemd::{parse_document, to_markdown, Mode};

struct Case {
    name: String,
    mode: Mode,
    input: String,
    output: String,
}

fn cases(source: &str) -> Vec<Case> {
    let mut out: Vec<Case> = Vec::new();
    let mut section = "";
    for line in source.lines() {
        if let Some(name) = line.strip_prefix("=== ") {
            out.push(Case { name: name.trim().to_string(), mode: Mode::Insert, input: String::new(), output: String::new() });
            section = "head";
            continue;
        }
        let Some(case) = out.last_mut() else { continue };
        match line.trim() {
            "" if section == "head" => {}
            "--- in" => section = "in",
            "--- out" => section = "out",
            s if s.starts_with("mode:") && section == "head" => {
                case.mode = if s.trim() == "mode: patch" { Mode::Patch } else { Mode::Insert };
            }
            s if s.starts_with('#') => {}
            _ => match section {
                "in" => case.input.push_str(&format!("{line}\n")),
                "out" => case.output.push_str(&format!("{line}\n")),
                _ => {}
            },
        }
    }
    for case in &mut out {
        if case.output.is_empty() {
            case.output = case.input.clone();
        }
        case.input = case.input.trim_end().to_string() + "\n";
    }
    out
}

#[test]
fn outline_md_spec_cases_hold() {
    let source = include_str!("../spec_test/cases.txt");
    let cases = cases(source);
    assert!(cases.len() >= 15, "the suite should keep growing; found {} cases", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let doc = parse_document::<String>(&case.input);
        if doc.mode != case.mode {
            failures.push(format!("{}: expected mode {:?}, parsed {:?}", case.name, case.mode, doc.mode));
            continue;
        }
        if doc.items.is_empty() {
            failures.push(format!("{}: parsed no items", case.name));
            continue;
        }
        let rendered = to_markdown(&doc.items);
        if rendered.trim_end() != case.output.trim_end() {
            failures.push(format!(
                "{}: round trip differs\n  expected:\n{}\n  parsed:\n{}",
                case.name,
                indent(&case.output),
                indent(&rendered)
            ));
            continue;
        }
        // Re-reading the canonical form must reproduce it exactly.
        let again = to_markdown(&parse_document::<String>(&rendered).items);
        if again.trim_end() != rendered.trim_end() {
            failures.push(format!(
                "{}: canonical form is not idempotent\n  first:\n{}\n  second:\n{}",
                case.name,
                indent(&rendered),
                indent(&again)
            ));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

#[test]
fn spec_documents_every_tag_entry() {
    let spec = include_str!("../SPEC.md");
    for entry in [
        "id:",
        "at:",
        "after:",
        "parent:",
        "index:",
        "mirror:",
        "unmirror",
        "star",
        "unstar",
        "collapsed",
        "expanded",
        "done",
        "open",
        "kind:",
        "image:",
        "delete",
    ] {
        assert!(spec.contains(entry), "SPEC.md must document `{entry}`");
    }
}
