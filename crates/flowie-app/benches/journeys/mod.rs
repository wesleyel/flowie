//! Local, opt-in action traces. Keep the release snapshot labels and paths independent.
//! An optional final argument, opened or imported, matches Rune's
//! FLOWIE_BENCH_STATE. Omit it to retain the historical fixture and trace.
mod structure;
use super::journey_fixture::{self, Scenario};
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use flowie_app::outline::node_page::{Edit, NodePage, Target};
use flowie_core::{io, store, SearchRole, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{AppContext as _, TestAppContext, WindowHandle};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// Mark boundaries in one monotonic trace. Do not allocate, validate or print between marks.
struct Trace {
    start: Instant,
    marks: Vec<(&'static str, Instant)>,
}

impl Trace {
    fn start() -> Self {
        let marks = Vec::with_capacity(8);
        Self { start: Instant::now(), marks }
    }

    fn mark(&mut self, phase: &'static str) {
        self.marks.push((phase, Instant::now()));
    }

    fn finish(self, action: &str) -> Value {
        let mut prev = self.start;
        let mut phases = json!({});
        for (key, end) in self.marks {
            phases[key] = json!((end - prev).as_nanos());
            prev = end;
        }
        json!({"action": action, "total_ns": (prev - self.start).as_nanos(), "phases_ns": phases})
    }
}

fn draw(cx: &mut TestAppContext, window: WindowHandle<NodePage>) {
    cx.update_window(window.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })
    .unwrap();
}

fn transfer(input: &Path, scenario: &Scenario) -> Result<(Vec<Value>, String)> {
    let expected = scenario.nodes;
    let scratch = tempfile::tempdir()?;
    let db = scratch.path().join("import.sqlite");
    let export = scratch.path().join("export.md");
    let mut t = Trace::start();
    let text = fs::read_to_string(input)?;
    t.mark("read");
    let items = io::parse_text(&text);
    t.mark("parse");
    let mut tree = Tree::new();
    tree.insert_items(ROOT, 0, &items);
    t.mark("map_apply");
    let mut conn = store::open(&db)?;
    t.mark("open_db");
    store::write_batch(&mut conn, &tree.take_dirty(), &[])?;
    t.mark("commit");
    let (mut cx, session) = super::test_session(Workspace::new(tree));
    let (window, page) = super::open_outline(&mut cx, &session);
    t.mark("open_view");
    draw(&mut cx, window);
    t.mark("draw");
    let import = t.finish("import");
    assert_eq!(page.read_with(&cx, |p, _| p.model.rows.len()), expected);
    drop(items);
    cx.run_until_parked();

    let mut t = Trace::start();
    let snapshot = session.read_with(&cx, |s, _| s.ws.tree.to_items(s.ws.tree.children(ROOT)));
    t.mark("snapshot");
    let md = io::to_markdown(&snapshot);
    t.mark("serialize");
    let mut out = BufWriter::new(File::create_new(&export)?);
    t.mark("create");
    out.write_all(md.as_bytes())?;
    t.mark("write");
    out.flush()?;
    t.mark("flush");
    let exported = t.finish("export");
    drop(out);
    assert!(fs::read(&export)? == md.as_bytes());
    if scenario.articles.is_some() {
        assert!(md == text, "Markdown bytes changed during the round trip");
    }
    drop(conn);
    let (nodes, _) = store::load(&store::open(&db)?)?;
    assert_eq!(Tree::from_nodes(nodes).len(), expected);
    cx.quit();
    Ok((vec![import, exported], format!("{:x}", Sha256::digest(md.as_bytes()))))
}

fn edit(cx: &mut TestAppContext, window: WindowHandle<NodePage>, page: &gpui::Entity<NodePage>, scenario: &Scenario) -> Vec<Value> {
    // Selection and restoration are untimed.
    let leaf = page.read_with(cx, |p, _| p.model.rows[scenario.edit_row()].id);
    page.update(cx, |p, cx| p.set_edit_only(Some(Edit::new(Target::Text(leaf), 0)), cx));
    cx.run_until_parked();
    draw(cx, window);
    let before = page.read_with(cx, |p, cx| {
        assert!(p.row_on_screen(leaf));
        p.edit_text(cx)
    });
    let mut t = Trace::start();
    page.update(cx, |p, cx| p.replace_edit_text(0..0, "字", false, cx));
    t.mark("apply");
    draw(cx, window);
    t.mark("draw");
    let mut results = vec![t.finish("type")];
    assert_eq!(page.read_with(cx, |p, cx| p.edit_text(cx)), format!("字{before}"));
    page.update(cx, |p, cx| {
        p.replace_edit_text(0.."字".len(), "", false, cx);
        p.set_edit_only(None, cx);
    });
    assert_eq!(page.read_with(cx, |p, cx| p.session.read(cx).ws.tree.node(leaf).text.clone()), before);

    if scenario.nodes == scenario.roots {
        return results;
    }
    for (action, level, expected) in [("fold", 1, scenario.roots), ("unfold", usize::MAX, scenario.nodes)] {
        cx.run_until_parked();
        draw(cx, window);
        let mut t = Trace::start();
        page.update(cx, |p, cx| p.show_levels(level, cx));
        t.mark("apply");
        draw(cx, window);
        t.mark("draw");
        results.push(t.finish(action));
        assert_eq!(page.read_with(cx, |p, _| p.model.rows.len()), expected);
    }
    results
}

fn query(
    cx: &mut TestAppContext,
    window: WindowHandle<NodePage>,
    page: &gpui::Entity<NodePage>,
    scenario: &Scenario,
) -> (Vec<Value>, Vec<usize>) {
    let mut results = Vec::new();
    let mut counts = Vec::new();
    let word = scenario.term.as_deref().expect("no searchable token in Markdown");
    let prefix = &word[..word.char_indices().next_back().unwrap().0];
    for (action, term, multiplier) in [("find", prefix, 2), ("narrow", word, 1)] {
        let q = term.to_owned();
        let mut t = Trace::start();
        page.update(cx, |p, cx| p.set_query(q, cx));
        t.mark("dispatch");
        // Page find publishes a complete batch, not a stream. Include idle work, scan and apply.
        cx.run_until_parked();
        t.mark("settle");
        draw(cx, window);
        t.mark("draw");
        results.push(t.finish(action));

        page.read_with(cx, |p, cx| {
            let tree = &p.session.read(cx).ws.tree;
            assert_eq!(p.model.query, term);
            let mut matched = p.model.rows.iter().filter(|r| r.role == SearchRole::Match);
            let first = matched.next().expect("missing search results");
            assert!(p.row_on_screen(first.id), "first hit must be in the viewport");
            let hits = 1 + matched.clone().count();
            if let Some(articles) = scenario.articles {
                assert_eq!(std::iter::once(first).chain(matched).filter(|r| tree.node(r.id).text.contains(term)).count(), hits);
                assert_eq!(hits, articles * multiplier);
            }
            counts.push(hits);
        });
    }
    page.update(cx, |p, cx| p.set_query(String::new(), cx));
    cx.run_until_parked();
    draw(cx, window);
    assert_eq!(page.read_with(cx, |p, _| p.model.rows.len()), scenario.nodes);
    (results, counts)
}

pub(super) fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(2).collect();
    let (focus, count, rounds, mode, markdown) = match &args[..] {
        [focus, count, rounds] => (focus, Some(count), rounds, "legacy", None),
        [focus, count, rounds, mode] if focus != "io" => (focus, Some(count), rounds, mode.as_str(), None),
        [focus, flag, path, rounds, mode] if flag == "--markdown" => (focus, None, rounds, mode.as_str(), Some(Path::new(path))),
        _ => {
            return Err(
                "expected journeys edit|query|io ARTICLES ROUNDS [opened|imported] or journeys GROUP --markdown PATH ROUNDS STATE".into()
            )
        }
    };
    let articles = count.map(|s| s.parse::<usize>()).transpose()?;
    let rounds = rounds.parse::<usize>()?;
    assert!(rounds > 0 && articles.is_none_or(|n| (315..=100_000).contains(&n)));
    if !matches!(mode, "opened" | "imported" | "legacy") || markdown.is_some() && mode == "legacy" {
        return Err("invalid document state".into());
    }
    let text = match markdown {
        Some(path) => fs::read_to_string(path)?,
        None => journey_fixture::corpus(articles.unwrap()),
    };
    let scenario = Scenario::new(&text, articles);
    let mut header = json!({
        "fixture": {"articles":articles, "nodes":scenario.nodes, "depth":scenario.depth, "utf8_bytes":text.len(),
                    "codepoints":text.chars().count(), "sha256":format!("{:x}", Sha256::digest(text.as_bytes()))},
        "focus": focus, "debug_assertions": cfg!(debug_assertions)
    });
    if mode == "legacy" {
        println!("{header}");
    }
    if focus == "io" {
        let tmp = tempfile::tempdir()?;
        let input = tmp.path().join("outline.md");
        if markdown.is_none() {
            fs::write(&input, text)?;
        }
        for i in 0..rounds {
            let (batch, digest) = transfer(markdown.unwrap_or(&input), &scenario)?;
            if markdown.is_some() {
                if i == 0 {
                    header["export_sha256"] = json!(digest);
                    println!("{header}");
                }
                assert_eq!(header["export_sha256"], digest);
            }
            println!("{}", json!(batch));
        }
        return Ok(());
    }
    let baseline = flowie_bench_support::live_bytes();
    let mut startup = None;
    let ws = if mode == "legacy" {
        let mut tree = Tree::new();
        tree.insert_items(ROOT, 0, &io::parse_text(&text));
        Workspace::new(tree)
    } else {
        let prepared = journey_fixture::Document::prepare(mode, &text)?;
        let mut trace = Trace::start();
        let (ws, phase) = prepared.open();
        trace.mark(phase);
        startup = Some(trace);
        ws
    };
    let (mut cx, session) = super::test_session(ws);
    let (window, page) = super::open_outline(&mut cx, &session);
    if let Some(trace) = &mut startup {
        trace.mark("open_view");
    }
    cx.run_until_parked();
    draw(&mut cx, window);
    if let Some(mut trace) = startup {
        trace.mark("draw");
        header["document_state"] = json!(mode);
        header["open"] = trace.finish("open");
        header["heap_after_open"] = json!(flowie_bench_support::live_bytes().saturating_sub(baseline));
        session.read_with(&cx, |s, _| {
            assert!(s.ws.tree.journal_is_empty(), "fixture edits leaked into first input");
            assert_eq!(s.ws.history.can_undo(), mode == "imported");
            header["pending_changes"] = json!(s.ws.tree.journal_mark());
        });
        header["edit_row"] = json!(scenario.edit_row());
    }
    page.read_with(&cx, |p, _| {
        assert_eq!(p.model.rows.len(), scenario.nodes);
        assert_eq!(p.model.rows.iter().map(|r| r.depth as usize + 1).max(), Some(scenario.depth));
    });
    if matches!(focus.as_str(), "structure" | "article") {
        if mode == "legacy" || articles.is_none() {
            return Err("structure and article require the seeded outline and opened or imported state".into());
        }
        let target = structure::TargetRow::prepare(&mut cx, window, &page, focus == "article", &mut header);
        println!("{header}");
        for _ in 0..rounds {
            println!("{}", json!(target.round(&mut cx, window, &page)));
        }
        cx.quit();
        return Ok(());
    }
    for i in 0..rounds {
        let result = match focus.as_str() {
            "edit" => edit(&mut cx, window, &page, &scenario),
            "query" => {
                let (batch, counts) = query(&mut cx, window, &page, &scenario);
                if i == 0 {
                    header["text_matches"] = json!(counts);
                }
                assert_eq!(header["text_matches"], json!(counts));
                batch
            }
            _ => return Err("expected edit, query, io, structure or article".into()),
        };
        if i == 0 && mode != "legacy" {
            println!("{header}");
        }
        println!("{}", json!(result));
    }
    cx.quit();
    Ok(())
}
