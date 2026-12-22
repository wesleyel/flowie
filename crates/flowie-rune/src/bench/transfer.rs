//! Same file/SQLite boundaries as flowie-app/benches/journeys. The UI phase
//! includes the Rune State and headless window, through its first frame.
use super::{
    report::{Sample, Trace},
    runtime::{draw, open},
};
use flowie_core::{ROOT, Tree, io, store};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

pub(super) fn run(input: &Path, nodes: usize, synthetic: bool) -> (Vec<Sample>, String) {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("import.sqlite");
    let target = tmp.path().join("export.md");
    let mut trace = Trace::start();
    let text = fs::read_to_string(input).unwrap();
    trace.mark("read");
    let items = io::parse_text(&text);
    trace.mark("parse");
    let mut tree = Tree::new();
    tree.insert_items(ROOT, 0, &items);
    trace.mark("map_apply");
    let mut db_conn = store::open(&db).unwrap();
    trace.mark("open_db");
    store::write_batch(&mut db_conn, &tree.take_dirty(), &[]).unwrap();
    trace.mark("commit");
    let mut rt = open(flowie_doc::Workspace::new(tree));
    trace.mark("open_view");
    draw(&mut rt);
    trace.mark("frame");
    let import = trace.finish("import");
    assert_eq!(rt.state.doc.ws.tree.len(), nodes);
    drop(items);

    let tree = &rt.state.doc.ws.tree;
    let mut trace = Trace::start();
    let snapshot = tree.to_items(tree.children(ROOT));
    trace.mark("snapshot");
    let markdown = io::to_markdown(&snapshot);
    trace.mark("serialize");
    let mut writer = BufWriter::new(File::create_new(&target).unwrap());
    trace.mark("create");
    writer.write_all(markdown.as_bytes()).unwrap();
    trace.mark("write");
    writer.flush().unwrap();
    trace.mark("flush");
    let export = trace.finish("export");
    drop(writer);
    assert!(fs::read(&target).unwrap() == markdown.as_bytes());
    if synthetic {
        assert!(text == markdown, "synthetic fixture changed during Markdown round trip");
    }
    drop(db_conn);
    drop(rt);
    let (loaded, _) = store::load(&store::open(&db).unwrap()).unwrap();
    assert_eq!(Tree::from_nodes(loaded).len(), nodes);
    (vec![import, export], format!("{:x}", Sha256::digest(markdown.as_bytes())))
}
