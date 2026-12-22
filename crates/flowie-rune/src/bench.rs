//! Headless Rune editor journeys. Run explicitly in release mode.
//!
//! cargo test -p flowie-rune --release --lib bench::journeys -- --ignored --exact --nocapture --test-threads=1
//! FLOWIE_BENCH_MARKDOWN accepts a UTF-8 Markdown path in place of the seeded
//! corpus. FLOWIE_BENCH_OUTPUT writes summary and raw rounds to a new JSON file.
//! FLOWIE_BENCH_STATE=opened (default) starts with saved records, imported
//! measures a fresh Markdown import, and legacy reproduces the pending seed.
#[path = "../../flowie-bench-support/fixtures/journeys.rs"]
mod fixture;
mod report;
mod runtime;
mod structure;
mod transfer;

use crate::tests::Window;
use flowie_core::{ROOT, Tree, io};
use flowie_doc::Workspace;
use report::{Sample, Trace, summary};
use runtime::{draw, levels, open, query, scroll, settle, type_char, wide_edit, wide_page};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

// Use the same allocator as super_outline for both timings and retained heap.
#[global_allocator]
static ALLOC: flowie_bench_support::CountingAllocator = flowie_bench_support::CountingAllocator::new();

fn count(name: &str, default: usize, bounds: std::ops::RangeInclusive<usize>) -> usize {
    let n = env::var(name).map_or(default, |s| s.parse().unwrap_or_else(|_| panic!("invalid {name}")));
    assert!(bounds.contains(&n), "{name} must be in {bounds:?}");
    n
}

fn open_page(source: &str, mode: &str) -> (Window, Sample) {
    let prepared = (mode != "legacy").then(|| fixture::Document::prepare(mode, source).expect("document state"));
    let mut trace = Trace::start();
    let items;
    let ws = if let Some(prepared) = prepared {
        let (ws, phase) = prepared.open();
        trace.mark(phase);
        ws
    } else {
        items = io::parse_text(source);
        trace.mark("parse");
        let mut tree = Tree::new();
        tree.insert_items(ROOT, 0, &items);
        trace.mark("map_apply");
        Workspace::new(tree)
    };
    let mut rt = open(ws);
    trace.mark("open_view");
    draw(&mut rt);
    trace.mark("frame");
    let cold = trace.finish("open");
    settle(&mut rt);
    if mode != "legacy" {
        assert!(rt.state.doc.ws.tree.journal_is_empty(), "fixture edits leaked into first input");
        assert_eq!(rt.state.doc.ws.history.can_undo(), mode == "imported");
    }
    (rt, cold)
}

/// The default fixture and deterministic actions mirror the GPUI journeys.
/// Real documents may have no branches, no query token, or only one viewport.
/// Omit those actions instead of timing a no-op.
#[test]
#[ignore = "explicit large-outline measurements"]
fn journeys() {
    let group = env::var("FLOWIE_BENCH_GROUP").unwrap_or_else(|_| "editor".into());
    let structural = matches!(&*group, "structure" | "article");
    assert!(structural || matches!(&*group, "editor" | "edit" | "query" | "scroll" | "wide" | "io" | "all"));
    let include = |name: &str| group == name || group == "all" || group == "editor" && name != "io";
    let warmup = count("FLOWIE_BENCH_WARMUP", 1, 0..=100);
    let samples = count("FLOWIE_BENCH_SAMPLES", 5, 1..=1000);
    let steps = count("FLOWIE_BENCH_SCROLL_STEPS", 32, 1..=1000);
    let path = env::var_os("FLOWIE_BENCH_MARKDOWN").map(PathBuf::from);
    let articles = path.is_none().then(|| count("FLOWIE_BENCH_ARTICLES", 19_000, 315..=100_000));
    let source = match &path {
        Some(path) => fs::read_to_string(path).expect("UTF-8 Markdown input"),
        None => fixture::corpus(articles.unwrap()),
    };
    let mode = env::var("FLOWIE_BENCH_STATE").unwrap_or_else(|_| "opened".into());
    let scenario = fixture::Scenario::new(&source, articles);
    let (nodes, roots, depth) = (scenario.nodes, scenario.roots, scenario.depth);
    let fixture = json!({
        "articles":articles, "nodes":nodes, "visible_rows":nodes, "depth":depth, "utf8_bytes":source.len(),
        "codepoints":source.chars().count(), "sha256":format!("{:x}", Sha256::digest(source.as_bytes()))
    });
    println!("RUNE_FIXTURE {fixture}");
    let mut report = json!({
        "schema":"flowie.rune.journeys.v1", "fixture":fixture, "group":group,
        "document_state":mode, "edit_row":scenario.edit_row(),
        "debug_assertions":cfg!(debug_assertions), "target_os":env::consts::OS, "arch":env::consts::ARCH,
        "window":[1280,800], "scale":1., "font_size":15., "warmup":warmup, "samples":samples, "scroll_steps":steps,
        "timing":"Rune dispatch through first headless frame, excluding GPU presentation"
    });

    let total = 1 + warmup + samples;
    let mut rounds: Vec<Vec<Sample>> = Vec::with_capacity(total);
    if group != "io" {
        let baseline = flowie_bench_support::live_bytes();
        let (mut rt, cold) = open_page(&source, &mode);
        report["heap_after_open"] = json!(flowie_bench_support::live_bytes().saturating_sub(baseline));
        let rows = rt.state.rows.len();
        assert_eq!(rt.state.doc.ws.tree.len(), nodes);
        assert_eq!(rows, nodes);
        assert_eq!(rt.state.rows.iter().filter(|r| r.depth == 0).count(), roots);
        assert_eq!(rt.state.rows.iter().map(|r| r.depth as usize + 1).max(), Some(depth));
        report["open"] = json!(cold);
        report["pending_changes"] = json!(rt.state.doc.ws.tree.journal_mark());
        println!("RUNE_OPEN {}", report["open"]);
        if structural {
            assert!(articles.is_some() && mode != "legacy", "structural traces require an opened or imported seeded outline");
            rounds = structure::paired(&mut rt, group == "article", &mut report, total);
        }
        if include("edit") || include("query") || include("scroll") {
            let term = scenario.term.as_deref();
            let can_scroll = scrollable(&rt);
            let edit_row = scenario.edit_row();
            for _ in 0..total {
                let mut batch = Vec::new();
                if include("edit") {
                    batch.push(type_char(&mut rt, "type", edit_row));
                    if roots < rows {
                        batch.push(levels(&mut rt, "fold", 1, roots));
                        batch.push(levels(&mut rt, "unfold", u32::MAX, rows));
                    }
                }
                if include("scroll") && can_scroll {
                    batch.extend(scroll(&mut rt, false, steps));
                }
                if include("query")
                    && let Some(term) = term
                {
                    let (results, counts) = query(&mut rt, term, articles);
                    batch.extend(results);
                    if !report["text_matches"].is_null() {
                        assert_eq!(report["text_matches"], json!(counts));
                    }
                    report["text_matches"] = json!(counts);
                }
                rounds.push(batch);
            }
        }
        if include("wide") {
            let siblings = wide_page(&mut rt, articles);
            report["wide_siblings"] = json!(siblings);
            let can_scroll = scrollable(&rt);
            rounds.resize_with(total, Vec::new);
            for batch in &mut rounds {
                batch.extend(wide_edit(&mut rt));
                if can_scroll {
                    batch.extend(scroll(&mut rt, true, steps));
                }
            }
        }
        report["heap_after_rounds"] = json!(flowie_bench_support::live_bytes().saturating_sub(baseline));
    }
    if include("io") {
        let scratch = tempfile::tempdir().unwrap();
        let input = path.unwrap_or_else(|| {
            let path = scratch.path().join("outline.md");
            fs::write(&path, source).unwrap();
            path
        });
        rounds.resize_with(total, Vec::new);
        for batch in &mut rounds {
            let (actions, digest) = transfer::run(&input, nodes, articles.is_some());
            if !report["export_sha256"].is_null() {
                assert_eq!(report["export_sha256"], digest);
            }
            report["export_sha256"] = json!(digest);
            batch.extend(actions);
        }
    }
    assert!(!rounds[0].is_empty(), "selected Markdown file has no applicable actions in this group");
    report["summary"] = summary(&rounds, warmup);
    println!("RUNE_SUMMARY {}", report["summary"]);
    if let Some(path) = env::var_os("FLOWIE_BENCH_OUTPUT") {
        report["rounds"] = json!(rounds);
        let file = fs::File::create_new(path).expect("choose a new JSON report path");
        serde_json::to_writer_pretty(file, &report).unwrap();
    }
}

fn scrollable(rt: &Window) -> bool {
    rt.state.heights.page_target(0, true).is_some_and(|i| i + 1 < rt.state.rows.len())
}

#[test]
fn first_ime_commit_only_rebuilds_the_page_with_an_uncommitted_fixture() {
    let source = fixture::corpus(2);
    for mode in ["legacy", "opened", "imported"] {
        let (mut rt, _) = open_page(&source, mode);
        let count = rt.state.rows.len();
        let before = rt.state.layout_revision;
        assert_eq!(rt.state.doc.ws.tree.journal_mark(), if mode == "legacy" { count } else { 0 });
        type_char(&mut rt, "type", 3);
        assert_eq!(rt.state.layout_revision != before, mode == "legacy", "{mode}");
        assert!(rt.state.doc.ws.tree.journal_is_empty());
        assert_eq!(rt.state.rows.len(), count);
    }
}

#[test]
fn undoing_first_input_preserves_the_saved_or_imported_outline() {
    for mode in ["opened", "imported"] {
        let mut doc = flowie_doc::api::Outline::in_memory();
        doc.ws = fixture::Document::prepare(mode, "- Page\n  - Original").unwrap().open().0;
        let before = doc.page(None).unwrap();
        let edit = doc.set_text(&before[1].id, "字Original").unwrap();
        assert!(!edit.structure_changed);
        doc.undo();
        assert_eq!(doc.page(None).unwrap(), before);
        assert_eq!(doc.ws.history.can_undo(), mode == "imported");
    }
}
