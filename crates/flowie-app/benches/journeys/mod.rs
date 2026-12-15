//! Local, opt-in action traces. Keep the release snapshot labels and paths independent.
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use flowie_app::outline::node_page::{Edit, NodePage, Target};
use flowie_core::{io, store, BlockKind, Item, SearchRole, Tree, ROOT};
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

// Keep the super-outline shape and seed. Plain list items round-trip without Markdown kind loss.
fn corpus(articles: usize) -> String {
    fn bullets(item: &mut Item) {
        item.kind = BlockKind::Bullet;
        item.children.iter_mut().for_each(bullets);
    }
    let mut root = super::build_wikipedia_items(articles);
    bullets(&mut root);
    for article in &mut root.children {
        let leaves = &mut article.children[1].children;
        leaves[0].text.push_str(" journeynorth");
        leaves[1].text.push_str(" journeysouth");
    }
    io::to_markdown(&[root])
}

fn draw(cx: &mut TestAppContext, window: WindowHandle<NodePage>) {
    cx.update_window(window.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })
    .unwrap();
}

fn transfer(input: &Path, expected: usize) -> Result<Vec<Value>> {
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
    assert!(fs::read(&export)? == text.as_bytes(), "Markdown bytes changed during the round trip");
    drop(conn);
    let (nodes, _) = store::load(&store::open(&db)?)?;
    assert_eq!(Tree::from_nodes(nodes).len(), expected);
    cx.quit();
    Ok(vec![import, exported])
}

fn edit(cx: &mut TestAppContext, window: WindowHandle<NodePage>, page: &gpui::Entity<NodePage>, nodes: usize) -> Vec<Value> {
    // Target a real visible leaf, not the document heading. Selection and restoration are untimed.
    let leaf = page.read_with(cx, |p, _| p.model.rows[3].id);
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

    for (action, level, expected) in [("fold", 1, 1), ("unfold", usize::MAX, nodes)] {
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

fn query(cx: &mut TestAppContext, window: WindowHandle<NodePage>, page: &gpui::Entity<NodePage>, articles: usize) -> Vec<Value> {
    let mut results = Vec::new();
    for (action, term, hits) in [("find", "journey", articles * 2), ("narrow", "journeyn", articles)] {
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
            assert_eq!(std::iter::once(first).chain(matched).filter(|r| tree.node(r.id).text.contains(term)).count(), hits);
            assert_eq!(p.model.rows.iter().filter(|r| r.role == SearchRole::Match).count(), hits);
        });
    }
    page.update(cx, |p, cx| p.set_query(String::new(), cx));
    cx.run_until_parked();
    draw(cx, window);
    assert_eq!(page.read_with(cx, |p, _| p.model.rows.len()), 1 + 13 * articles);
    results
}

pub(super) fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(2).collect();
    let [focus, articles, rounds] = &args[..] else { return Err("expected journeys edit|query|io ARTICLES ROUNDS".into()) };
    let articles = articles.parse::<usize>()?;
    let rounds = rounds.parse::<usize>()?;
    assert!((315..=100_000).contains(&articles) && rounds > 0);
    let nodes = 1 + 13 * articles;
    let text = corpus(articles);
    println!(
        "{}",
        json!({
            "fixture": {"articles":articles, "nodes":nodes, "depth":4, "utf8_bytes":text.len(),
                        "codepoints":text.chars().count(), "sha256":format!("{:x}", Sha256::digest(text.as_bytes()))},
            "focus": focus, "debug_assertions": cfg!(debug_assertions)
        })
    );
    if focus == "io" {
        let tmp = tempfile::tempdir()?;
        let input = tmp.path().join("outline.md");
        fs::write(&input, text)?;
        for _ in 0..rounds {
            println!("{}", json!(transfer(&input, nodes)?));
        }
    } else {
        let mut tree = Tree::new();
        tree.insert_items(ROOT, 0, &io::parse_text(&text));
        let (mut cx, session) = super::test_session(Workspace::new(tree));
        let (window, page) = super::open_outline(&mut cx, &session);
        cx.run_until_parked();
        draw(&mut cx, window);
        page.read_with(&cx, |p, _| {
            assert_eq!(p.model.rows.len(), nodes);
            assert_eq!(p.model.rows.iter().map(|r| r.depth).max(), Some(3));
        });
        for _ in 0..rounds {
            let result = match focus.as_str() {
                "edit" => edit(&mut cx, window, &page, nodes),
                "query" => query(&mut cx, window, &page, articles),
                _ => return Err("expected edit, query or io".into()),
            };
            println!("{}", json!(result));
        }
        cx.quit();
    }
    Ok(())
}
