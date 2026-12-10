//! Real Markdown fixtures for the repeated-process benchmark in scripts/bench/wikipedia.py.

use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::time::Instant;

use flowie_core::{io, store, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::AppContext as _;
use serde_json::json;

pub(super) fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    match args.as_slice() {
        [action, input, db] if action == OsStr::new("prepare") => {
            let text = fs::read_to_string(input)?;
            let items = io::parse_text(text.trim_start_matches('\u{feff}'));
            let mut tree = Tree::new();
            tree.insert_items(ROOT, 0, &items);
            if tree.len() == tree.children(ROOT).len() {
                return Err("expected an outline with at least one branch to expand and collapse".into());
            }
            tree.expand_to_level(ROOT, usize::MAX);
            // Create a new fixture. A mistyped command must not open an existing user database for writing.
            fs::File::create_new(db)?;
            let mut conn = store::open(Path::new(db))?;
            store::write_batch(&mut conn, &tree.take_dirty(), &[])?;
            println!("{}", json!({"nodes": tree.len(), "root_rows": tree.children(ROOT).len()}));
        }
        [action, db, samples] if action == OsStr::new("run") => {
            let start = Instant::now();
            if !Path::new(db).is_file() {
                return Err("missing prepared benchmark database".into());
            }
            let (records, _) = store::load(&store::open(Path::new(db))?)?;
            // Each process edits its own in-memory copy. Every sample starts fully expanded.
            let tree = Tree::from_nodes(records);
            let (total, roots) = (tree.len(), tree.children(ROOT).len());
            let (mut cx, session) = super::test_session(Workspace::new(tree));
            let (window, page) = super::open_outline(&mut cx, &session);
            cx.update_window(window.into(), |_, w, cx| {
                let _ = w.draw(cx);
            })
            .unwrap();
            let open_ms = start.elapsed().as_secs_f64() * 1e3;
            assert_eq!(page.read_with(&cx, |p, _| p.model.rows.len()), total);
            let mut fold = |levels, expected| {
                let start = Instant::now();
                cx.update_window(window.into(), |_, w, cx| {
                    page.update(cx, |p, cx| p.show_levels(levels, cx));
                    w.refresh();
                    let _ = w.draw(cx);
                })
                .unwrap();
                let ms = start.elapsed().as_secs_f64() * 1e3;
                assert_eq!(page.read_with(&cx, |p, _| p.model.rows.len()), expected);
                ms
            };
            let collapse_ms = fold(1, roots);
            let expand_ms = fold(usize::MAX, total);
            let mut out = fs::OpenOptions::new().create(true).append(true).open(samples)?;
            writeln!(out, "{}", json!({"open_ms": open_ms, "collapse_ms": collapse_ms, "expand_ms": expand_ms}))?;
        }
        _ => return Err("expected wikipedia prepare INPUT.md NEW.sqlite or wikipedia run FIXTURE.sqlite SAMPLES.jsonl".into()),
    }
    Ok(())
}
