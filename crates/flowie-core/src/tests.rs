use crate::flatten::flatten_mapped;
use crate::io;
use crate::markup::{self, Kind};
use crate::search::{find_highlights, Query};
use crate::tree::virtual_id;
use crate::*;

fn texts(tree: &Tree, parent: NodeId) -> Vec<String> {
    tree.children(parent).iter().map(|id| tree.node(*id).text.clone()).collect()
}

fn outline(tree: &Tree, root: NodeId) -> String {
    flatten(tree, root, &ViewOptions::default())
        .iter()
        .map(|r| format!("{}{}", "  ".repeat(r.depth as usize), tree.node(r.id).text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn sample() -> (Tree, [NodeId; 4]) {
    let mut t = Tree::new();
    let a = t.create_at(ROOT, 0, "a");
    let b = t.create_after(a, "b");
    let c = t.create_after(b, "c");
    let d = t.create_at(b, 0, "d");
    t.take_journal();
    (t, [a, b, c, d])
}

#[test]
fn create_and_order() {
    let (t, _) = sample();
    assert_eq!(outline(&t, ROOT), "a\nb\n  d\nc");
}

#[test]
fn indent_outdent() {
    let (mut t, [_a, b, c, _d]) = sample();
    assert!(t.indent(c));
    assert_eq!(outline(&t, ROOT), "a\nb\n  d\n  c");
    assert!(t.outdent(c, ROOT));
    assert_eq!(outline(&t, ROOT), "a\nb\n  d\nc");
    assert!(!t.indent(t.children(ROOT)[0]), "first child cannot indent");
    let _ = b;
}

#[test]
fn to_items_where_drops_rows_it_rejects() {
    let (t, [_a, b, _c, d]) = sample();
    let all = t.to_items(&[b]);
    assert_eq!(all[0].children.len(), 1);
    let shown = t.to_items_where(&[b], &|id| id != d);
    assert_eq!((shown[0].text.as_str(), shown[0].children.len()), ("b", 0));
}

#[test]
fn enter_on_a_paragraph_continues_it() {
    let (mut t, [a, ..]) = sample();
    t.set_kind(a, BlockKind::Paragraph);
    let (new, _) = t.split(a, 1);
    assert_eq!(t.node(new).kind, BlockKind::Paragraph);
    // Enter on the empty paragraph goes back to a bullet.
    let (same, _) = t.split(new, 0);
    assert_eq!((same, t.node(new).kind), (new, BlockKind::Bullet));
    // Headings and quotes still start a bullet.
    t.set_kind(a, BlockKind::H2);
    let (next, _) = t.split(a, 1);
    assert_eq!(t.node(next).kind, BlockKind::Bullet);
}

#[test]
fn undo_and_redo_rebuild_states_from_the_tree() {
    // One step that creates a node and edits it twice: undo keeps no `after`
    // copies, so redo has to get each state back from the tree.
    let (mut t, [a, ..]) = sample();
    let mut h = History::new();
    let n = t.create_after(a, "one");
    t.set_text(n, "two");
    t.set_note(n, "note");
    t.set_text(a, "a2");
    h.commit(&mut t, HistoryKind::Structure, None, None);
    let after = outline(&t, ROOT);
    for _ in 0..2 {
        h.undo(&mut t).unwrap();
        assert_eq!(outline(&t, ROOT), "a\nb\n  d\nc");
        assert!(!t.contains(n));
        h.redo(&mut t).unwrap();
        assert_eq!(outline(&t, ROOT), after);
        assert_eq!((t.node(n).text.as_str(), t.node(n).note.as_str()), ("two", "note"));
    }
}

#[test]
fn split_and_merge() {
    let (mut t, [a, ..]) = sample();
    t.set_text(a, "hello world");
    let (new, caret) = t.split(a, 5);
    assert_eq!((t.node(a).text.as_str(), t.node(new).text.as_str(), caret), ("hello", " world", 0));
    let caret = t.merge_into(new, a).unwrap();
    assert_eq!((t.node(a).text.as_str(), caret), ("hello world", 5));
    assert!(!t.contains(new));
    // Caret at start of non-empty text inserts an empty sibling above.
    let (focus, _) = t.split(a, 0);
    assert_eq!(focus, a);
    assert_eq!(texts(&t, ROOT)[0], "");
}

#[test]
fn merge_preserves_notes_and_protects_images_and_mirrors() {
    let (mut t, [a, b, c, _]) = sample();
    t.set_note(a, "first note");
    t.set_note(b, "second note");
    assert_eq!(t.merge_into(b, a), Some(1));
    assert_eq!(t.node(a).text, "ab");
    assert_eq!(t.node(a).note, "first note\nsecond note");
    assert!(!t.contains(b));

    // Image rows must not be merged (which would drop the image).
    let mut img = t.node(c).clone();
    img.kind = BlockKind::Image;
    img.image = "0000000000000000000000000000000000000000000000000000000000000000.png".into();
    t.put(img);
    assert_eq!(t.merge_into(c, a), None);
    assert!(t.contains(c));
    assert!(!t.node(c).image.is_empty());

    // Mirror rows must not be merged away either.
    let mirror = t.create_mirror(a, ROOT, t.children(ROOT).len()).unwrap();
    assert_eq!(t.merge_into(mirror, a), None);
    assert!(t.contains(mirror));
}

#[test]
fn split_at_end_of_parent_makes_first_child() {
    let (mut t, [_, b, _, d]) = sample();
    let (child, _) = t.split(b, 1);
    assert_eq!(t.parent(child), b);
    assert_eq!(t.children(b), &[child, d]);
}

#[test]
fn split_keeps_list_kind() {
    let (mut t, [a, b, _, d]) = sample();
    t.set_kind(a, BlockKind::Todo);
    t.set_completed(a, true);
    let (new, _) = t.split(a, 1);
    assert_eq!(t.node(new).kind, BlockKind::Todo);
    assert!(!t.node(new).completed);
    // Enter on the empty to-do turns it back into a bullet.
    let (same, _) = t.split(new, 0);
    assert_eq!((same, t.node(new).kind), (new, BlockKind::Bullet));
    // A new first child follows the existing first child.
    t.set_kind(d, BlockKind::Numbered);
    let (child, _) = t.split(b, 1);
    assert_eq!(t.node(child).kind, BlockKind::Numbered);
    // Headings do not carry over.
    t.set_kind(b, BlockKind::H1);
    t.set_collapsed(b, true);
    let (next, _) = t.split(b, 1);
    assert_eq!(t.node(next).kind, BlockKind::Bullet);
}

#[test]
fn merge_moves_children() {
    let (mut t, [a, b, _, d]) = sample();
    t.merge_into(b, a).unwrap();
    assert_eq!(t.node(a).text, "ab");
    assert_eq!(t.children(a), &[d]);
}

#[test]
fn move_up_down_and_across_parents() {
    let (mut t, [a, b, c, d]) = sample();
    assert!(t.move_down(a, ROOT));
    assert_eq!(texts(&t, ROOT), ["b", "a", "c"]);
    assert!(t.move_up(a, ROOT));
    assert_eq!(texts(&t, ROOT), ["a", "b", "c"]);
    // d is b's only child: moving it up puts it at the end of a's children.
    assert!(t.move_up(d, ROOT));
    assert_eq!(t.parent(d), a);
    assert!(t.move_down(d, ROOT));
    assert_eq!(t.parent(d), b);
    assert!(!t.move_to(b, d, 0), "cannot move into own subtree");
    let _ = c;
}

#[test]
fn inserts_and_moves_never_rewrite_other_ranks() {
    let mut t = Tree::new();
    let first = t.create_at(ROOT, 0, "first");
    t.create_after(first, "last");
    t.take_journal();
    for i in 0..200 {
        t.create_at(ROOT, 1, &format!("{i}"));
        // One change per insert: the new node, nobody else.
        assert_eq!(t.take_journal().len(), 1);
    }
    let ts = texts(&t, ROOT);
    assert_eq!(ts.first().unwrap(), "first");
    assert_eq!(ts.last().unwrap(), "last");
    assert_eq!(ts[1], "199");
    assert_eq!(ts[200], "0");
    let ranks: Vec<&str> = t.children(ROOT).iter().map(|c| t.node(*c).rank.as_str()).collect();
    assert!(ranks.windows(2).all(|w| w[0] < w[1]));
    let moved = t.children(ROOT)[5];
    for _ in 0..50 {
        assert!(t.move_to(moved, ROOT, 1));
        assert!(t.move_to(moved, ROOT, 3));
    }
    let journal = t.take_journal();
    assert!(journal.iter().all(|c| c.id == moved), "only the moved node changes");
}

#[test]
fn tied_ranks_place_new_nodes_after_the_tie() {
    let key = rank::between(None, None);
    let mut nodes: Vec<Node> = (0..3).map(|_| Node::new(NodeId::random(), ROOT, key.clone())).collect();
    nodes.sort_by_key(|n| n.id);
    let mut t = Tree::from_nodes(nodes.clone());
    assert_eq!(t.children(ROOT), nodes.iter().map(|n| n.id).collect::<Vec<_>>(), "equal keys order by id");
    t.take_dirty();
    let new = t.create_at(ROOT, 1, "new");
    assert_eq!(t.children(ROOT).last(), Some(&new));
    let front = t.create_at(ROOT, 0, "front");
    assert_eq!(t.children(ROOT)[0], front);
    assert_eq!(t.take_dirty().upserts.len(), 2);
}

#[test]
fn malformed_ranks_are_repaired_on_load_keeping_order() {
    let mut a = Node::new(NodeId::random(), ROOT, String::new());
    a.text = "a".into();
    let mut b = Node::new(NodeId::random(), ROOT, "a0".into());
    b.text = "b".into();
    let mut c = Node::new(NodeId::random(), ROOT, "a1".into());
    c.text = "c".into();
    let mut t = Tree::from_nodes([c, b, a]);
    assert_eq!(texts(&t, ROOT), ["a", "b", "c"]);
    assert!(t.children(ROOT).iter().all(|id| rank::is_valid(&t.node(*id).rank)));
    assert_eq!(t.take_dirty().upserts.len(), 3);
}

#[test]
fn rollback_to_mark_keeps_earlier_changes() {
    let (mut t, [a, b, c, _d]) = sample();
    t.set_text(a, "A");
    let mark = t.journal_mark();
    t.set_text(c, "c1");
    t.set_text(c, "c2");
    t.move_to(c, b, 0);
    let e = t.create_at(ROOT, 0, "e");
    t.delete(b);
    t.rollback_to(mark);
    assert_eq!(outline(&t, ROOT), "A\nb\n  d\nc");
    assert!(!t.contains(e));
    assert_eq!(t.journal_mark(), mark);
}

#[test]
fn undo_redo_roundtrip() {
    let (mut t, [a, b, c, d]) = sample();
    let mut h = History::new();
    let before = outline(&t, ROOT);
    t.indent(c);
    t.set_text(c, "C!");
    h.commit(&mut t, HistoryKind::Structure, None, None);
    t.delete(b);
    h.commit(&mut t, HistoryKind::Structure, None, None);
    assert_eq!(outline(&t, ROOT), "a");
    h.undo(&mut t);
    assert_eq!(outline(&t, ROOT), "a\nb\n  d\n  C!");
    h.undo(&mut t);
    assert_eq!(outline(&t, ROOT), before);
    h.redo(&mut t);
    h.redo(&mut t);
    assert_eq!(outline(&t, ROOT), "a");
    let _ = (a, d);
}

#[test]
fn typing_coalesces() {
    let (mut t, [a, ..]) = sample();
    let mut h = History::new();
    for s in ["a1", "a12", "a123"] {
        t.set_text(a, s);
        h.commit(&mut t, HistoryKind::Typing(a), None, None);
    }
    h.undo(&mut t);
    assert_eq!(t.node(a).text, "a");
    assert!(!h.can_undo());
}

#[test]
fn collapsed_hides_children() {
    let (mut t, [_, b, ..]) = sample();
    t.set_collapsed(b, true);
    assert_eq!(outline(&t, ROOT), "a\nb\nc");
    assert_eq!(outline(&t, b), "d", "zooming shows children regardless");
}

#[test]
fn search_keeps_ancestors_and_ignores_collapse() {
    let (mut t, [_, b, _, d]) = sample();
    t.set_text(d, "deep #Work item");
    t.set_collapsed(b, true);
    let opts = ViewOptions { query: Some(Query::parse("#work")), ..Default::default() };
    let rows = flatten(&t, ROOT, &opts);
    let ids: Vec<_> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![b, d]);
    let q = Query::parse("-deep");
    assert!(!q.matches(t.node(d)));
    assert!(Query::parse("is:open").matches(t.node(d)));
    assert!(!Query::parse("#wor").matches(t.node(d)), "tags match whole tokens");
}

#[test]
fn hide_completed() {
    let (mut t, [a, ..]) = sample();
    t.set_completed(a, true);
    let opts = ViewOptions { hide_completed: true, ..Default::default() };
    assert_eq!(flatten(&t, ROOT, &opts).len(), 3);
}

#[test]
fn merge_leaving_keeps_position() {
    let r = |n| Row { id: NodeId(n), depth: 0, role: SearchRole::None };
    let old = [r(1), r(2), r(3), r(4)];
    let new = [r(1), r(4), r(5)];
    let merged: Vec<(u128, bool)> = merge_leaving(&old, &new).iter().map(|d| (d.row.id.0, d.leaving)).collect();
    assert_eq!(merged, vec![(1, false), (2, true), (3, true), (4, false), (5, false)]);
}

#[test]
fn highlights() {
    assert_eq!(find_highlights("Hello hello", &["hello".into()]), vec![0..5, 6..11]);
}

#[test]
fn indented_text_roundtrip() {
    let (t, [a, b, c, _]) = sample();
    let text = t.to_indented_text(&[a, b, c]);
    assert_eq!(text, "- a\n- b\n  - d\n- c\n");
    let mut t2 = Tree::new();
    let top = t2.insert_indented_text(ROOT, 0, &text);
    assert_eq!(top.len(), 3);
    assert_eq!(outline(&t2, ROOT), "a\nb\n  d\nc");
    let top = t2.insert_indented_text(ROOT, 0, "x\n  y\n    z\n  w\n");
    assert_eq!(top.len(), 1);
    assert_eq!(outline(&t2, top[0]), "y\n  z\nw");
}

fn kinds(s: &str) -> Vec<(String, Kind)> {
    markup::parse(s).into_iter().map(|r| (s[r.range.clone()].to_string(), r.kind)).collect()
}

#[test]
fn markup_math() {
    let runs = kinds("Euler $e^{i\\pi}+1=0$ ok");
    assert_eq!(runs[0].0, "Euler ");
    assert_eq!(runs[1].0, "$e^{i\\pi}+1=0$");
    assert!(matches!(runs[1].1, Kind::Math { display: false, .. }));
    assert!(kinds("costs $5 and $6 today").iter().all(|(_, k)| *k == Kind::Text));
    assert!(kinds("像 $5 和 $6 这样的价格").iter().all(|(_, k)| *k == Kind::Text));
    assert!(kinds("$ x $").iter().all(|(_, k)| *k == Kind::Text));
    let runs = kinds("$$\\int_0^1 x$$");
    assert!(matches!(runs[0].1, Kind::Math { display: true, .. }));
    assert_eq!(markup::plain_text("\\$5"), "$5");
}

#[test]
fn markup_currency_before_inline_math() {
    let cases = [
        ("Cost is $5, where $x > 0$", "Cost is $5, where ", "$x > 0$"),
        ("门票 $5，满足 $x > 0$", "门票 $5，满足 ", "$x > 0$"),
        ("门票$5，满足$x>0$", "门票$5，满足", "$x>0$"),
        ("价格$5.99到$6，公式$x=1$", "价格$5.99到$6，公式", "$x=1$"),
    ];
    for (input, prefix, math) in cases {
        let runs = kinds(input);
        assert_eq!(runs.len(), 2, "{input:?}: {runs:?}");
        assert_eq!(runs[0], (prefix.to_string(), Kind::Text), "{input:?}");
        assert_eq!(runs[1].0, math, "{input:?}");
        assert!(matches!(runs[1].1, Kind::Math { display: false, .. }), "{input:?}");
    }

    for valid in ["$0$", "$1 + 2 = 3$", "$1, 2, 3$", "$2\\pi$", "$2π$", "$2×3$", "$\\text{价格 } \\$5$"] {
        let runs = kinds(valid);
        assert_eq!(runs.len(), 1, "{valid:?}: {runs:?}");
        assert!(matches!(runs[0].1, Kind::Math { display: false, .. }), "{valid:?}");
    }
}

#[test]
fn markup_unclosed_double_markers_stay_text() {
    // `**`/`__` typed before their closing pair are literal, not an empty italic.
    for s in ["**", "__", "**bold", "see **bold end"] {
        assert!(kinds(s).iter().all(|(_, k)| *k == Kind::Text), "{s:?}");
        assert!(markup::parse_markup(s).spans.is_empty(), "{s:?}");
    }
    // A broken closing `**` leaves one literal `*` and an italic.
    let k = kinds("see **bold* end");
    assert_eq!(k[0], ("see *".to_string(), Kind::Text));
    assert!(markup::parse("see **bold* end").iter().any(|r| r.italic && r.kind == Kind::Text));
    assert!(kinds("*it*").iter().any(|(s, k)| s == "it" && *k == Kind::Text));
}

#[test]
fn markup_spans_pair_their_syntax() {
    use markup::SpanKind;
    let id = "c239e043175d4aa28788a118eaf4eb92";
    let s = format!("**b** {{red}}c{{/}} \\* `x` [w](https://x.y) [n](flowie:{id})");
    let spans = markup::parse_markup(&s).spans;
    let text = |r: &std::ops::Range<usize>| s[r.clone()].to_string();
    let found: Vec<(String, SpanKind)> = spans.iter().map(|sp| (text(&sp.range), sp.kind.clone())).collect();
    assert!(found.contains(&("**b**".into(), SpanKind::Style)));
    assert!(found.contains(&("{red}c{/}".into(), SpanKind::Style)));
    assert!(found.contains(&("\\*".into(), SpanKind::Escape)));
    assert!(found.contains(&("`x`".into(), SpanKind::Code)));
    assert!(found.iter().any(|(t, k)| t == "[w](https://x.y)" && matches!(k, SpanKind::Link { internal: false, .. })));
    assert!(found.iter().any(|(t, k)| t.starts_with("[n]") && matches!(k, SpanKind::Link { internal: true, .. })));
    // Every marker run belongs to exactly one span.
    let markers: Vec<_> = markup::parse(&s).into_iter().filter(|r| r.kind == Kind::Marker).map(|r| r.range).collect();
    let mut paired: Vec<_> = spans.iter().flat_map(|sp| sp.markers().collect::<Vec<_>>()).collect();
    paired.sort_by_key(|r| r.start);
    assert_eq!(markers, paired);
    assert!(markup::parse_markup("x ****").spans[0].is_empty());
}

#[test]
fn markup_styles_and_links() {
    let runs = markup::parse("a **bold** and *it* #tag @bob");
    let bold = runs.iter().find(|r| r.bold).unwrap();
    assert_eq!(bold.range, 4..8);
    assert!(runs.iter().any(|r| r.italic && r.kind == Kind::Text));
    assert!(runs.iter().any(|r| r.kind == Kind::Tag));
    assert!(runs.iter().any(|r| r.kind == Kind::Mention));
    assert_eq!(markup::plain_text("see [docs](https://x.y) now"), "see docs now");
    let k = kinds("go https://example.com/a, ok");
    assert!(k.iter().any(|(s, k)| s == "https://example.com/a" && matches!(k, Kind::Link { .. })));
    assert!(kinds("snake_case_name").iter().all(|(_, k)| *k == Kind::Text), "intra-word _ is not italic");
    assert!(kinds("中文 #标签").iter().any(|(s, k)| s == "#标签" && *k == Kind::Tag));
    assert!(kinds("a#b").iter().all(|(_, k)| *k == Kind::Text));
}

#[cfg(feature = "writer-thread")]
#[test]
fn store_roundtrip() {
    let dir = std::env::temp_dir().join(format!("flowie-test-{}", std::process::id()));
    let path = dir.join("t.sqlite");
    let _ = std::fs::remove_file(&path);
    let (mut t, [a, b, c, ..]) = sample();
    t.set_kind(a, BlockKind::Code);
    t.set_text(a, "{\n\tβ\n}");
    t.set_note(a, "note");
    t.set_kind(c, BlockKind::Code);
    {
        let w = store::Writer::spawn(store::open(&path).unwrap());
        w.write(t.take_dirty());
        t.delete(b);
        w.write(t.take_dirty());
        w.set_meta("zoom", "0");
        w.flush().unwrap();
    }
    let conn = store::open(&path).unwrap();
    let (nodes, meta) = store::load(&conn).unwrap();
    let t2 = Tree::from_nodes(nodes);
    assert_eq!(t2.children(ROOT), &[a, c]);
    assert_eq!((t2.node(a).kind, t2.node(a).text.as_str(), t2.node(a).note.as_str()), (BlockKind::Code, "{\n\tβ\n}", "note"));
    assert_eq!((t2.node(c).kind, t2.node(c).text.as_str()), (BlockKind::Code, "c"));
    assert!(meta.contains(&("zoom".to_string(), "0".to_string())));
    assert!(meta.contains(&("min_reader".to_string(), store::MIN_READER.to_string())));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn markdown_notes_kinds_roundtrip() {
    let md = "- # Title\n  a note\n  - [ ] task\n  - [x] done task\n  - > quoted\n  - ~~finished~~\n1. first\n";
    let items = io::parse_text(md);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].kind, BlockKind::H1);
    assert_eq!(items[0].note, "a note");
    assert_eq!(items[0].children[0].kind, BlockKind::Todo);
    assert!(items[0].children[1].completed);
    assert_eq!(items[0].children[2].kind, BlockKind::Quote);
    assert!(items[0].children[3].completed && items[0].children[3].kind == BlockKind::Bullet);
    assert_eq!(items[1].kind, BlockKind::Numbered);
    assert_eq!(io::parse_text(&io::to_markdown(&items)), items);
}

#[test]
fn markdown_headings_open_sections_and_paragraphs_stay_rows() {
    let md = "# Article\n\nIntro paragraph.\n\n## History\n\nFirst paragraph\nwraps here.\n\nSecond paragraph.\n\n\
              #### Detail\n\nDeep text.\n\n- a list\n  under the item\n- another\n\nAfter the list.\n\n## Later\n- x\n";
    let items = io::parse_text(md);
    let shape = |it: &Item| (it.kind, it.text.clone(), it.note.clone());
    assert_eq!(items.len(), 1);
    let article = &items[0];
    assert_eq!(shape(article), (BlockKind::H1, "Article".into(), String::new()));
    let [intro, history, later] = &article.children[..] else { panic!("{:#?}", article.children) };
    assert_eq!(shape(intro), (BlockKind::Paragraph, "Intro paragraph.".into(), String::new()));
    assert_eq!(history.kind, BlockKind::H2);
    // A line right after a paragraph, with no blank line, is part of it.
    let [first, second, detail] = &history.children[..] else { panic!("{:#?}", history.children) };
    assert_eq!(shape(first), (BlockKind::Paragraph, "First paragraph wraps here.".into(), String::new()));
    assert_eq!(second.text, "Second paragraph.");
    // `####` is a heading too (an H3 row) and nests under the `##` above it.
    assert_eq!((detail.kind, detail.text.as_str()), (BlockKind::H3, "Detail"));
    let texts: Vec<_> = detail.children.iter().map(shape).collect();
    assert_eq!(
        texts,
        [
            (BlockKind::Paragraph, "Deep text.".into(), String::new()),
            (BlockKind::Bullet, "a list".into(), "under the item".into()),
            (BlockKind::Bullet, "another".into(), String::new()),
            (BlockKind::Paragraph, "After the list.".into(), String::new()),
        ]
    );
    assert_eq!((later.kind, later.children[0].text.as_str()), (BlockKind::H2, "x"));
    // Not headings: no space after the hashes, or seven of them.
    assert_eq!(io::parse_text("#tag line\n####### seven")[0].text, "#tag line");
}

#[test]
fn plain_indented_lines_without_markers() {
    let items = io::parse_text("a\n    b\n    c\nd");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].children.len(), 2);
}

#[test]
fn markdown_headings_without_list_markers_parse_paragraphs() {
    let md = "# Title\n\nFirst paragraph\nwraps onto two lines.\n\nSecond paragraph.\n\n## Section\n\n\
              Section intro\nalso wraps.\n\n#### Detail\n\nDeep prose.\n";
    let items = io::parse_text(md);
    let shape = |it: &Item| (it.kind, it.text.clone(), it.note.clone());
    assert_eq!(items.len(), 1);
    let title = &items[0];
    assert_eq!(shape(title), (BlockKind::H1, "Title".into(), String::new()));
    let [first, second, section] = &title.children[..] else { panic!("{:#?}", title.children) };
    assert_eq!(shape(first), (BlockKind::Paragraph, "First paragraph wraps onto two lines.".into(), String::new()));
    assert_eq!(shape(second), (BlockKind::Paragraph, "Second paragraph.".into(), String::new()));
    assert_eq!(shape(section), (BlockKind::H2, "Section".into(), String::new()));
    let [intro, detail] = &section.children[..] else { panic!("{:#?}", section.children) };
    assert_eq!(shape(intro), (BlockKind::Paragraph, "Section intro also wraps.".into(), String::new()));
    assert_eq!(shape(detail), (BlockKind::H3, "Detail".into(), String::new()));
    assert_eq!(detail.children.iter().map(shape).collect::<Vec<_>>(), [(BlockKind::Paragraph, "Deep prose.".into(), String::new())]);
}

#[test]
fn markdown_fenced_code_blocks_stay_verbatim() {
    fn shape(it: &Item) -> (BlockKind, &str) {
        (it.kind, it.text.as_str())
    }
    let md = "\
# Guide

Intro with ```inline``` code.

```python
# comment, not a heading
- not a list item

def fib(n):
    return n
```

After code.

~~~sh
# shell comment
```
still inside tilde fence
~~~~

````markdown
```rust
fn main() {}
```
````

- step
  ```sh
  # run
    indented
  ```
- next
";
    let items = io::parse_text(md);
    assert_eq!(items.len(), 1);
    let guide = &items[0];
    assert_eq!(shape(guide), (BlockKind::H1, "Guide"));
    let kids: Vec<_> = guide.children.iter().map(shape).collect();
    assert_eq!(
        kids,
        [
            (BlockKind::Paragraph, "Intro with ```inline``` code."),
            (BlockKind::Code, "# comment, not a heading\n- not a list item\n\ndef fib(n):\n    return n"),
            (BlockKind::Paragraph, "After code."),
            (BlockKind::Code, "# shell comment\n```\nstill inside tilde fence"),
            (BlockKind::Code, "```rust\nfn main() {}\n```"),
            (BlockKind::Bullet, "step"),
            (BlockKind::Bullet, "next"),
        ]
    );
    let step = &guide.children[5];
    assert_eq!(step.children.iter().map(shape).collect::<Vec<_>>(), [(BlockKind::Code, "# run\n  indented")]);

    // An unclosed fence keeps the code through EOF.
    let unclosed = io::parse_text("# Notes\n\n```python\n# comment\n- item");
    assert_eq!(unclosed.len(), 1);
    assert_eq!(unclosed[0].children.iter().map(shape).collect::<Vec<_>>(), [(BlockKind::Code, "# comment\n- item")]);
    assert!(io::parse_text("```python").is_empty());

    // Markers and headings inside a fence do not turn plain indented text into Markdown.
    let plain = io::parse_text("parent\n  child\n  ```\n  - not a marker\n  # not a heading\n  ```\n  sibling\n");
    assert_eq!(plain.len(), 1);
    assert_eq!(shape(&plain[0]), (BlockKind::Bullet, "parent"));
    assert_eq!(
        plain[0].children.iter().map(shape).collect::<Vec<_>>(),
        [(BlockKind::Bullet, "child"), (BlockKind::Code, "- not a marker\n# not a heading"), (BlockKind::Bullet, "sibling"),]
    );
}

#[test]
fn markdown_export_fences_code_rows_and_reads_them_back() {
    let code = |text: &str| Item { text: text.into(), kind: BlockKind::Code, ..Default::default() };
    let bullet = |text: &str, children: Vec<Item>| Item { text: text.into(), children, ..Default::default() };
    let items = vec![
        bullet(
            "step",
            vec![
                code("# run\n  indented *not bold*\n\t  \n\n```\necho ````\n"),
                code("distinct adjacent row"),
                code(""),
                bullet("after", vec![]),
                code("second block"),
            ],
        ),
        code("top level"),
        bullet("end", vec![]),
    ];
    let md = io::to_markdown(&items);
    assert!(md.contains("  `````\n  # run\n"), "{md}");
    assert_eq!(io::parse_text(&md), items);

    // A code row with a note or children can't sit in a fence; it stays a list item.
    let with_note = Item { note: "why".into(), ..code("x = 1") };
    assert_eq!(io::to_markdown(&[with_note]), "- x = 1\n  why\n");

    // Plain text keeps code verbatim instead of reading markup in it.
    assert_eq!(io::to_plain_text(&[code("a *b* c")]), "a *b* c\n");
}

#[test]
fn import_opml_exported_by_rc3() {
    let items = io::parse_any(include_str!("../tests/fixtures/rc3-home.opml"));
    let mut tree = Tree::new();
    let roots = tree.insert_items(ROOT, 0, &items);
    assert_eq!(roots.len(), 2);
    use BlockKind::{Bullet, Code, Numbered, Paragraph, Quote, Todo, H1, H2, H3};
    let rc3_kinds = [Bullet, Paragraph, H1, H2, H3, Todo, Quote, Code, Numbered];
    for &root in &roots {
        assert_eq!(tree.node(root).text, "项目 & plan");
        assert_eq!(tree.node(root).mirror, ROOT);
        assert!(!tree.node(root).collapsed);
        assert!(tree.mirrors_of(root).is_empty());
        assert!(tree.backlinks(root).is_empty());
        let children = tree.children(root);
        assert_eq!(children.iter().map(|&id| tree.node(id).kind).collect::<Vec<_>>(), rc3_kinds);
        let paragraph = tree.node(children[1]);
        assert_eq!(paragraph.text, "**段落** [项目](flowie:1) [网站](https://example.org) #迁移");
        assert_eq!(paragraph.note, "参见 [项目](flowie:1)");
        let task = tree.node(children[5]);
        assert_eq!(task.note, "第一行\n第二行");
        assert!(task.completed);
        assert_eq!(tree.node(children[7]).text, "if x < y && y > 0 {}");
    }
    let source_task = tree.children(roots[0])[5];
    let mirror_copy = tree.children(roots[1])[5];
    tree.set_completed(source_task, false);
    assert!(tree.node(mirror_copy).completed);
}

#[test]
fn opml_keeps_known_type_names_but_omits_image_files() {
    let image = Item { kind: BlockKind::Image, image: format!("{}.png", "a".repeat(64)), ..Item::new("图注") };
    let xml = io::to_opml("Images", std::slice::from_ref(&image));
    assert!(!xml.contains(&image.image));
    assert_eq!(io::parse_any(&xml), [Item { kind: BlockKind::Image, ..Item::new("图注") }]);
    assert_eq!(io::parse_any(&xml.replace("flowie:kind=\"image\"", "flowie:kind=\"future-type\"")), [Item::new("图注")]);
}

#[test]
fn opml_mirrors_and_links_round_trip_and_follow_a_reimported_copy() {
    let mut original = Tree::new();
    let source = original.create_at(ROOT, 0, "项目 & <计划> \"一\"");
    let mirror = original.create_mirror(source, ROOT, 0).unwrap();
    let reference = original.create_at(ROOT, 1, &format!("[项目](flowie:{source})"));
    original.set_note(reference, &format!("[镜像](flowie:{mirror})"));
    for (index, kind) in BlockKind::ALL.into_iter().enumerate() {
        let child = original.create_at(source, index, kind.name());
        original.set_kind(child, kind);
    }
    let xml = io::to_opml("Home", &original.to_opml_items(original.children(ROOT)));
    let document = roxmltree::Document::parse(&xml).unwrap();
    let outlines: Vec<_> = document.descendants().filter(|element| element.has_tag_name("outline")).collect();
    assert!(outlines.iter().all(|element| element.attribute("text").is_some()));
    assert_eq!(outlines[0].attribute("text"), Some(original.node(source).text.as_str()));
    assert_eq!(outlines[0].children().filter(|element| element.is_element()).count(), 0);

    let renamed_prefix = xml.replace("xmlns:flowie=", "xmlns:f=").replace(" flowie:", " f:");
    let items = io::parse_any(&renamed_prefix);
    let mut imported = Tree::new();
    let first = imported.insert_items(ROOT, 0, &items);
    assert_eq!(first, [mirror, reference, source]);
    let copy = imported.insert_items(ROOT, first.len(), &items);
    for roots in [&first, &copy] {
        let (mirror, reference, source) = (roots[0], roots[1], roots[2]);
        assert_eq!(imported.source(mirror), source);
        assert_eq!(imported.mirrors_of(source), [mirror]);
        assert_eq!(imported.backlinks(source), [reference]);
        assert_eq!(imported.backlinks(mirror), [reference]);
        assert_eq!(imported.node(reference).text, format!("[项目](flowie:{source})"));
        assert_eq!(imported.node(reference).note, format!("[镜像](flowie:{mirror})"));
        let kinds: Vec<_> = imported.children(source).iter().map(|&child| imported.node(child).kind).collect();
        assert_eq!(kinds, BlockKind::ALL);
    }
    imported.set_text(copy[2], "修改副本");
    assert_eq!(imported.node(imported.source(copy[0])).text, "修改副本");
    assert_eq!(imported.node(imported.source(mirror)).text, original.node(source).text);
}

#[test]
fn opml_duplicate_ids_do_not_remap_ambiguous_links_or_mirrors() {
    let duplicate = NodeId::random();
    let reference = Item { text: format!("[ambiguous](flowie:{duplicate})"), ..Item::new("ref") };
    let mirror = Item { id: Some(NodeId::random()), mirror_of: Some(duplicate), ..Item::new("snapshot") };
    let items = [
        Item { id: Some(duplicate), ..Item::new("first") },
        Item { children: vec![reference], ..Item::new("parent") },
        Item { id: Some(duplicate), ..Item::new("second") },
        mirror,
    ];
    let mut tree = Tree::new();
    let roots = tree.insert_items(ROOT, 0, &items);
    assert_eq!(tree.node(roots[1]).text, "parent");
    let link = tree.children(roots[1])[0];
    assert_eq!(tree.node(link).text, "ambiguous");
    assert_eq!(tree.node(roots[3]).mirror, ROOT);
    assert_eq!(tree.node(roots[3]).text, "snapshot");
}

#[test]
fn opml_mirror_alone_uses_existing_source_or_snapshot() {
    let mut original = Tree::new();
    let source = original.create_at(ROOT, 0, "单独导出");
    let mirror = original.create_mirror(source, ROOT, 1).unwrap();
    let xml = io::to_opml("Selection", &original.to_opml_items(&[mirror]));
    let items = io::parse_any(&xml);
    let mut empty = Tree::new();
    let fallback = empty.insert_items(ROOT, 0, &items)[0];
    assert_eq!(empty.node(fallback).text, "单独导出");
    assert_eq!(empty.node(fallback).mirror, ROOT);
    let restored = original.insert_items(ROOT, 0, &items)[0];
    assert_eq!(original.source(restored), source);
    let foreign = io::parse_any(&xml.replace("https://github.com/wesleyel/flowie/ns/opml/1", "urn:other"));
    assert_eq!(foreign, [Item::new("单独导出")]);
}

#[test]
fn opml_roundtrip_and_workflowy_html() {
    let (mut t, [a, b, ..]) = sample();
    t.set_note(a, "line1\nline2 & <x>");
    t.set_completed(b, true);
    let items = t.to_items(t.children(ROOT));
    let xml = io::to_opml("Test", &items);
    assert_eq!(io::parse_opml(&xml), items);
    let wf = r#"<opml><body><outline text="&lt;b&gt;Bold&lt;/b&gt; and &lt;a href=&quot;https://x.y&quot;&gt;link&lt;/a&gt;" _complete="true"><outline text="kid"/></outline></body></opml>"#;
    let items = io::parse_any(wf);
    assert_eq!(items[0].text, "**Bold** and [link](https://x.y)");
    assert!(items[0].completed);
    assert_eq!(items[0].children[0].text, "kid");
}

#[test]
fn markup_dates_colors_highlight() {
    let s = "due 2026-11-17 {red}hot{/} ==mark==";
    let runs = markup::parse(s);
    assert!(runs.iter().any(|r| r.kind == Kind::Date && &s[r.range.clone()] == "2026-11-17"));
    assert!(runs.iter().any(|r| r.color == Some(0) && &s[r.range.clone()] == "hot"));
    assert!(runs.iter().any(|r| r.highlight && &s[r.range.clone()] == "mark"));
    assert_eq!(markup::plain_text(s), "due 2026-11-17 hot mark");
    assert!(markup::dates("v2026-11-17 2026-13-01").is_empty());
}

#[test]
fn markup_markers_exclude_own_span_styles() {
    let s = "**b** *i* ~~s~~ ==h== {red}c{/}";
    let runs = markup::parse(s);
    for r in runs.iter().filter(|r| r.kind == Kind::Marker) {
        assert!(
            !r.bold && !r.italic && !r.strike && !r.highlight && r.color.is_none(),
            "marker {:?} kept style: {:?}",
            &s[r.range.clone()],
            r
        );
    }
}

#[test]
fn search_operators() {
    let (mut t, [a, b, c, d]) = sample();
    t.set_text(a, "ship 2026-11-20");
    t.set_text(b, "plan 2026-12-05");
    t.set_kind(c, BlockKind::Todo);
    t.set_note(d, "has a note");
    assert!(Query::parse("date:2026-11").matches(t.node(a)));
    assert!(!Query::parse("date:2026-11").matches(t.node(b)));
    assert!(Query::parse("before:2026-12-01").matches(t.node(a)));
    assert!(Query::parse("after:2026-12-01").matches(t.node(b)));
    assert!(Query::parse("is:todo").matches(t.node(c)));
    assert!(Query::parse("has:note").matches(t.node(d)));
    assert!(Query::parse("changed:1h").matches(t.node(a)));

    // Date predicates also match ISO dates written inside `node.note`.
    t.set_note(c, "follow up on 2026-11-25 and wrap by 2026-12-10");
    assert!(Query::parse("date:2026-11-25").matches(t.node(c)));
    assert!(Query::parse("date:2026-11").matches(t.node(c)));
    assert!(Query::parse("before:2026-12-01").matches(t.node(c)));
    assert!(Query::parse("after:2026-12-01").matches(t.node(c)));
    assert!(!Query::parse("-date:2026-11-25").matches(t.node(c)));
    assert!(!Query::parse("date:2026-10").matches(t.node(c)));
}

#[test]
fn markup_and_journal_validate_real_gregorian_calendar_dates() {
    for valid in ["2000-02-29", "2024-02-29", "2025-02-28", "2026-04-30", "2026-12-31"] {
        assert_eq!(markup::date_len(valid), Some(10), "{valid}");
        assert!(journal::is_date(valid), "{valid}");
        assert_eq!(markup::dates(&format!("on {valid} ok")), vec![valid]);
    }
    for invalid in [
        "1900-02-29",
        "2025-02-29",
        "2026-02-29",
        "2026-02-30",
        "2026-02-31",
        "2026-04-31",
        "2026-06-31",
        "2026-09-31",
        "2026-11-31",
        "2026-00-10",
        "2026-13-01",
        "2026-01-00",
    ] {
        assert_eq!(markup::date_len(invalid), None, "{invalid}");
        assert!(!journal::is_date(invalid), "{invalid}");
        assert!(markup::dates(&format!("not {invalid} here")).is_empty(), "{invalid}");
    }
    // Invalid dates inside text or note never match date search predicates.
    let (mut t, [a, ..]) = sample();
    t.set_text(a, "bogus 2025-02-29");
    t.set_note(a, "also bogus 2026-04-31");
    assert!(!Query::parse("date:2025-02").matches(t.node(a)));
    assert!(!Query::parse("before:2027-01-01").matches(t.node(a)));
    assert!(!Query::parse("after:2020-01-01").matches(t.node(a)));
}

#[test]
fn expand_to_level_and_restore_and_backlinks() {
    let (mut t, [a, b, c, d]) = sample();
    let e = t.create_at(d, 0, "e");
    t.expand_to_level(ROOT, 1);
    assert!(t.node(b).collapsed && t.node(d).collapsed);
    t.expand_to_level(ROOT, usize::MAX);
    assert!(!t.node(b).collapsed && !t.node(d).collapsed);
    // trash round trip
    t.trash(b);
    assert!(!t.contains(e));
    assert!(t.untrash(b));
    assert_eq!(outline(&t, ROOT), "a\nb\n  d\n    e\nc");
    // links
    t.set_text(c, &format!("see [b](flowie:{b})"));
    assert_eq!(t.backlinks(b), vec![c]);
    // mirrors
    let m = t.create_mirror(b, ROOT, 0).unwrap();
    assert_eq!(t.source(m), b);
    assert!(t.create_mirror(b, d, 0).is_none(), "no mirror inside its own source");
    let _ = a;
}

#[test]
fn bulk_fold_updates_only_local_branch_flags() {
    let (mut t, [a, b, _c, d]) = sample();
    t.create_at(d, 0, "deep leaf");
    t.take_dirty();
    t.take_journal();
    assert!(t.expand_subtrees_to_level(&[b], 1));
    assert!(t.node(b).collapsed && t.node(d).collapsed);
    assert!(!t.node(a).collapsed);
    assert!(!t.expand_subtrees_to_level(&[b], 1));
    let dirty = t.take_dirty();
    assert!(dirty.upserts.is_empty(), "fold-only changes avoid cloning full Node upserts");
    assert_eq!(dirty.collapsed.len(), 2);
    assert!(dirty.unsent.is_empty(), "folding is local to this device");
    let changes = t.take_journal();
    assert_eq!(changes.len(), 2);
    let redo = t.revert(&changes);
    assert!(!t.node(b).collapsed && !t.node(d).collapsed);
    let undo_dirty = t.take_dirty();
    assert!(undo_dirty.upserts.is_empty() && undo_dirty.collapsed.len() == 2);
    t.revert(&redo);
    assert!(t.node(b).collapsed && t.node(d).collapsed);
}

#[test]
fn node_ids() {
    let mut t = Tree::new();
    let a = t.create_at(ROOT, 0, "a");
    assert!(!a.is_virtual() && a != ROOT);
    assert_eq!((a.0 >> 76) & 0xF, 4, "version 4 UUID");
    assert_eq!(a.to_string().len(), 32);
    assert_eq!(a.to_string().parse::<NodeId>(), Ok(a));
    let hyphenated = uuid::Uuid::from_u128(a.0).hyphenated().to_string();
    assert_eq!(hyphenated.parse::<NodeId>(), Ok(a));
    assert_eq!(a.to_string().to_ascii_uppercase().parse::<NodeId>(), Ok(a));
    assert!(format!("+{}", "a".repeat(31)).parse::<NodeId>().is_err());
    assert!(format!("{}-", "0".repeat(31)).parse::<NodeId>().is_err());
    assert!("123".parse::<NodeId>().is_err());
    assert_eq!(serde_json::to_string(&a).unwrap(), format!("\"{a}\""));
    assert_eq!(serde_json::from_str::<NodeId>(&format!("\"{a}\"")).unwrap(), a);
    let v = virtual_id(a, ROOT);
    assert!(v.is_virtual() && v != a);
    assert_eq!(virtual_id(a, ROOT), v, "stable");
}

#[test]
fn mirrors_show_and_edit_source() {
    let (mut t, [a, b, _c, d]) = sample();
    let m = t.create_mirror(b, a, 0).unwrap();
    let (rows, map) = flatten_mapped(&t, ROOT, &ViewOptions::default());
    t.add_virtuals(map);
    // a, m (mirror), d (virtual under m), b, d, c
    assert_eq!(rows.len(), 6);
    let virt_d = rows[2].id;
    assert_ne!(virt_d, d);
    assert_eq!(t.resolve(virt_d), d);
    assert_eq!(t.node(virt_d).id, d);
    // Editing through the virtual row edits the real node.
    t.set_text(virt_d, "changed");
    assert_eq!(t.node(d).text, "changed");
    // Children added under the mirror go to the source.
    let n = t.create_at(m, 0, "new");
    assert_eq!(t.parent(n), b);
    // Moving a mirror inside its own expanded source is rejected locally; if a sync write puts it
    // there anyway, flattening still breaks the cycle.
    let m2 = t.create_mirror(a, ROOT, 0).unwrap();
    assert!(!t.move_to(m2, d, 0));
    let mut synced = t.node(m2).clone();
    synced.parent = d;
    t.put(synced);
    let rows = flatten(&t, ROOT, &ViewOptions::default());
    assert!(rows.len() < 100);
}

#[test]
fn rename_default_links_preserves_uuid_spelling_aliases_and_history() {
    let target = NodeId(0xc239_e043_175d_4aa2_8788_a118_eaf4_eb92);
    let (body, note, alias) = (NodeId(10), NodeId(11), NodeId(12));
    let dashed = uuid::Uuid::from_u128(target.0).hyphenated().to_string();
    let upper = target.to_string().to_ascii_uppercase();
    let upper_dashed = dashed.to_ascii_uppercase();
    let body_text = |stem: &str, full: &str| {
        format!("[{stem}](flowie:{target}) [{full}](flowie:{dashed}) [Alias](flowie:{upper}) [Alpha](flowie:{alias})")
    };
    let note_text =
        |stem: &str, full: &str| format!("[{stem}](flowie:{upper}) [{full}](flowie:{upper_dashed}) [Alpha](https://example.org/{upper})");
    let fixed = format!("[Custom](flowie:{dashed}) `[Alpha](flowie:{upper})` [Alpha](flowie:123)");
    let (old, new) = ("Alpha: details", "Beta: revised");
    let mut root = Node::new(target, ROOT, "a0".into());
    root.text = old.into();
    let mut a = Node::new(body, ROOT, "a1".into());
    a.text = body_text("Alpha", old);
    let mut b = Node::new(note, ROOT, "a2".into());
    b.note = note_text("Alpha", old);
    let mut c = Node::new(alias, ROOT, "a3".into());
    c.text = fixed.clone();
    let mut tree = Tree::from_nodes([root, a, b, c]);
    let check = |t: &Tree, stem: &str, full: &str| {
        assert_eq!(t.backlinks(target), [body, note, alias]);
        assert_eq!(t.node(target).text, full);
        assert_eq!(t.node(body).text, body_text(stem, full));
        assert_eq!(t.node(note).note, note_text(stem, full));
        assert_eq!(t.node(alias).text, fixed);
    };
    check(&tree, "Alpha", old);
    let (old_stem, old_full) = markup::default_link_labels_for_text(old);
    let (new_stem, new_full) = markup::default_link_labels_for_text(new);
    tree.set_text(target, new);
    let changed = tree.sync_default_link_labels(target, &old_stem, &old_full, &new_stem, &new_full);
    check(&tree, "Beta", new);
    assert_eq!(changed, [body, note]);
    let changes = tree.take_journal();
    let redo = tree.revert(&changes);
    check(&tree, "Alpha", old);
    tree.revert(&redo);
    check(&tree, "Beta", new);
}

#[test]
fn link_and_mirror_index_follow_every_mutation() {
    let (mut t, [a, b, c, _d]) = sample();
    // text and note both count, once per source node; code spans don't
    t.set_text(a, &format!("[x](flowie:{b}) and [y](flowie:{b}) `[z](flowie:{c})`"));
    t.set_note(c, &format!("[n](flowie:{b})"));
    assert_eq!(t.backlinks(b), vec![a, c]);
    assert_eq!(t.link_count(c), 0);
    // editing the link away updates the index
    t.take_journal();
    t.set_text(a, "plain");
    assert_eq!(t.backlinks(b), vec![c]);
    // undo restores it
    let changes = t.take_journal();
    let inverse = t.revert(&changes);
    assert_eq!(t.backlinks(b), vec![a, c]);
    t.revert(&inverse);
    assert_eq!(t.backlinks(b), vec![c]);
    // deleting the source drops it
    t.delete(c);
    assert_eq!(t.link_count(b), 0);
    // mirrors
    let m = t.create_mirror(b, ROOT, 0).unwrap();
    assert_eq!(t.mirrors_of(b), vec![m]);
    t.delete(m);
    assert!(t.mirrors_of(b).is_empty());
    // a tree loaded from nodes is indexed too
    t.set_text(a, &format!("[x](flowie:{b})"));
    let loaded = Tree::from_nodes(t.nodes().cloned().collect::<Vec<_>>());
    assert_eq!(loaded.backlinks(b), vec![a]);
}

#[test]
fn recolor_text() {
    use markup::{colors_in, next_color, recolor};
    // Whole text.
    let r = recolor("hello", 0..5, Some(0));
    assert_eq!((r.text.as_str(), r.range.clone()), ("{red}hello{/}", 5..10));
    // Changing the color replaces the span instead of nesting it.
    let r = recolor(&r.text, 0..r.text.len(), Some(4));
    assert_eq!(r.text, "{blue}hello{/}");
    assert_eq!(colors_in(&r.text, 0..r.text.len()), [Some(4)]);
    // Part of a span splits it, and the selection follows the text.
    let r = recolor("{red}abcdef{/}", 7..9, Some(4));
    assert_eq!(r.text, "{red}ab{/}{blue}cd{/}{red}ef{/}");
    assert_eq!(&r.text[r.range.clone()], "cd");
    // None removes the color; neighbors merge back.
    let r = recolor("{red}ab{/}{blue}cd{/}{red}ef{/}", 0..31, None);
    assert_eq!(r.text, "abcdef");
    // Other markup stays intact, and offsets map across the new markers.
    let r = recolor("a **b** $x$", 0..11, Some(1));
    assert_eq!(r.text, "{orange}a **b** $x${/}");
    assert_eq!(r.map(0), 8);
    assert_eq!(r.map(11), 19);
    // Cycling goes through every color, then back to none.
    assert_eq!(next_color(None), Some(0));
    assert_eq!(next_color(Some(5)), Some(6));
    assert_eq!(next_color(Some(6)), None);
}

#[test]
fn is_new_matches_the_given_ids() {
    let (t, [a, b, ..]) = sample();
    let mut q = Query::parse("is:new");
    q.set_new([b].into_iter().collect());
    assert!(!q.matches(t.node(a)));
    assert!(q.matches(t.node(b)));
}

#[test]
fn line_breaks_in_text_keep_markdown_and_plain_text_lists_whole() {
    let bullet = |text: &str, children: Vec<Item>| Item { text: text.into(), children, ..Default::default() };
    let a = Item { note: "why".into(), ..bullet("first\nsecond", vec![bullet("child", vec![])]) };
    let md = io::to_markdown(std::slice::from_ref(&a));
    assert_eq!(md, "- first\\\n  second\n  why\n  - child\n");
    assert_eq!(io::parse_text(&md), std::slice::from_ref(&a));
    assert_eq!(io::to_plain_text(&[a]), "first\nsecond\n\tchild\n");
}

#[test]
fn multiline_display_math_quotes_and_hard_breaks_round_trip_through_markdown() {
    let math_text = "$$\n\\begin{aligned}\nf(x) &= x^2 + 1 \\\\\n\ng(x) &= - x\n\\end{aligned}\n$$";
    let items = vec![
        Item { text: math_text.into(), note: "proof sketch".into(), ..Default::default() },
        Item { text: "Quote line 1\n\nQuote line 3".into(), note: "> cited source".into(), kind: BlockKind::Quote, ..Default::default() },
        Item {
            text: "Path C:\\\nnext line\n\nlast line".into(),
            note: "note body".into(),
            kind: BlockKind::Paragraph,
            ..Default::default()
        },
    ];
    let md = io::to_markdown(&items);
    let parsed = io::parse_text(&md);
    assert_eq!(parsed[0].text, math_text);
    assert_eq!(parsed[0].note, "proof sketch");
    assert_eq!(parsed[1].kind, BlockKind::Quote);
    assert_eq!(parsed[1].text, "Quote line 1\n\nQuote line 3");
    assert_eq!(parsed[1].note, "> cited source");
    assert_eq!(parsed[2].text, "Path C:\\\nnext line\n\nlast line");
    assert_eq!(parsed[2].note, "note body");
}

#[test]
fn non_fenced_double_dollars_never_swallow_sibling_or_child_bullets() {
    let md = "\
- Wikipedia
  - Bob Costas
    - Recurring guest role on the HBO series Arli$$.
    - Another paragraph in Bob Costas.
  - Perl References
    - $foo = \\$bar; print $$foo;
    - $$var = '1';
    - }
    - print $$var;
  - $$var = 1
    - child one
    - child two$$
";
    let parsed = io::parse_text(md);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].children.len(), 3);
    assert_eq!(parsed[0].children[0].children.len(), 2);
    assert_eq!(parsed[0].children[1].children.len(), 4);
    assert_eq!(parsed[0].children[2].text, "$$var = 1");
    assert_eq!(parsed[0].children[2].children.len(), 2);
}

#[test]
fn markdown_images_round_trip() {
    let name = format!("{}.png", "ab".repeat(32));
    let items = io::parse_text("- ![A *cat*](pics/cat.png)\n  - under it");
    assert_eq!(items[0].kind, BlockKind::Image);
    assert_eq!((items[0].text.as_str(), items[0].image.as_str()), ("A *cat*", "pics/cat.png"));
    assert_eq!(items[0].children.len(), 1);
    let mut stored = items[0].clone();
    stored.image = name.clone();
    stored.children.clear();
    assert_eq!(io::to_markdown(&[stored.clone()]), format!("- ![A *cat*](images/{name})\n"));
    let mut t = Tree::new();
    let ids = t.insert_items(ROOT, 0, &[stored]);
    assert_eq!(t.node(ids[0]).image, name);
    let mut q = Query::parse("has:image");
    assert!(q.matches(t.node(ids[0])));
    q = Query::parse("-has:image");
    assert!(!q.matches(t.node(ids[0])));
}

#[test]
fn stars_keep_the_order_they_were_added_in() {
    let (mut t, [a, b, c, d]) = sample();
    for id in [c, a, d] {
        t.star_at(id, usize::MAX);
    }
    assert_eq!(t.starred().collect::<Vec<_>>(), vec![c, a, d]);
    assert!(t.is_starred(a) && !t.is_starred(b));
    // Other edits and a rebuild from the saved nodes keep the order.
    t.set_text(a, "A");
    t.move_to(c, b, 0);
    assert_eq!(t.starred().collect::<Vec<_>>(), vec![c, a, d]);
    let rebuilt = Tree::from_nodes(t.nodes().cloned().collect::<Vec<_>>());
    assert_eq!(rebuilt.starred().collect::<Vec<_>>(), vec![c, a, d]);
}

#[test]
fn star_between_two_changes_only_that_node() {
    let (mut t, [a, b, c, _d]) = sample();
    t.star_at(a, usize::MAX);
    t.star_at(b, usize::MAX);
    t.take_journal();
    t.take_dirty();
    let (sa, sb) = (t.node(a).star.clone(), t.node(b).star.clone());
    t.star_at(c, 1);
    assert_eq!(t.starred().collect::<Vec<_>>(), vec![a, c, b]);
    assert!(sa < t.node(c).star && t.node(c).star < sb);
    let changed: Vec<NodeId> = t.take_dirty().upserts.iter().map(|n| n.id).collect();
    assert_eq!(changed, vec![c]);
    assert!(t.take_journal().is_empty(), "stars aren't part of undo");
    assert_eq!((t.node(a).star.clone(), t.node(b).star.clone()), (sa, sb));
    // Moving a starred node within the list.
    t.star_at(b, 0);
    assert_eq!(t.starred().collect::<Vec<_>>(), vec![b, a, c]);
}

#[test]
fn unstar_and_deleted_nodes_leave_the_list() {
    let (mut t, [a, b, c, d]) = sample();
    for id in [a, c, d] {
        t.star_at(id, usize::MAX);
    }
    t.unstar(c);
    assert!(!t.is_starred(c) && t.node(c).star.is_empty());
    t.delete(b);
    assert_eq!(t.starred().collect::<Vec<_>>(), vec![a]);
}

#[test]
fn undo_leaves_stars_alone() {
    let (mut t, [a, ..]) = sample();
    let mut h = History::new();
    t.set_text(a, "A");
    h.commit(&mut t, HistoryKind::Structure, None, None);
    // Starring is not an undo step.
    let mark = t.journal_mark();
    t.star_at(a, usize::MAX);
    t.forget_since(mark);
    h.undo(&mut t);
    assert_eq!(t.node(a).text, "a");
    assert!(t.is_starred(a));
    h.redo(&mut t);
    assert_eq!(t.starred().collect::<Vec<_>>(), vec![a]);
    t.unstar(a);
    t.take_journal();
    h.undo(&mut t);
    assert!(!t.is_starred(a));
}

#[cfg(feature = "writer-thread")]
#[test]
fn stars_and_prefs_survive_save_and_reload() {
    let dir = std::env::temp_dir().join(format!("flowie-stars-{}", NodeId::random()));
    let path = dir.join("t.sqlite");
    let (mut t, [a, b, c, _d]) = sample();
    t.star_at(b, usize::MAX);
    t.star_at(a, usize::MAX);
    t.star_at(c, usize::MAX);
    t.unstar(a);
    {
        let w = store::Writer::spawn(store::open(&path).unwrap());
        w.write(t.take_dirty());
        w.set_pref("saved_searches", "is:todo\n#work", crate::hlc::Hlc { wall: 7, counter: 0, actor: 1 });
        w.set_meta("zoom", "0");
        w.flush().unwrap();
    }
    let conn = store::open(&path).unwrap();
    let (nodes, meta) = store::load(&conn).unwrap();
    let t2 = Tree::from_nodes(nodes);
    assert_eq!(t2.starred().collect::<Vec<_>>(), vec![b, c]);
    assert_eq!(t2.node(b).star, t.node(b).star);
    let at = crate::hlc::Hlc { wall: 7, counter: 0, actor: 1 };
    assert_eq!(store::load_prefs(&conn).unwrap(), vec![("saved_searches".to_string(), "is:todo\n#work".to_string(), at)]);
    assert!(meta.contains(&("zoom".to_string(), "0".to_string())));
    assert!(meta.contains(&("min_reader".to_string(), store::MIN_READER.to_string())));
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(feature = "store")]
#[test]
fn meta_and_prefs_keys_do_not_overlap() {
    for key in store::PREFS {
        assert!(!store::LOCAL_META.contains(key), "{key} is both a local meta key and a synced pref");
    }
    // Stars live on the nodes, not in a meta or pref list.
    assert!(!store::LOCAL_META.contains(&"starred") && !store::PREFS.contains(&"starred"));
}

/// A deleted subtree is out of every view built on the tree: rows, search, links,
/// mirrors, stars, short ids (what MCP tools resolve) and counts. Its records stay.
#[test]
fn trashed_nodes_are_out_of_every_view() {
    let (mut t, [a, b, _c, d]) = sample();
    t.set_text(d, &format!("needle inside, see [a](flowie:{a})"));
    let m = t.create_mirror(b, a, 0).unwrap();
    t.star_at(d, usize::MAX);
    let before = t.len();

    t.trash(b);
    assert!(!t.contains(b) && !t.contains(d) && t.has_record(d));
    assert_eq!(t.len(), before - 2);
    assert!(!flatten(&t, ROOT, &ViewOptions::default()).iter().any(|r| t.resolve(r.id) == d));
    // Search: the rows filter and the node scan the MCP `search` tool does.
    let q = Query::parse("needle");
    assert!(flatten(&t, ROOT, &ViewOptions { query: Some(q.clone()), ..Default::default() }).is_empty());
    assert!(!t.nodes().any(|n| q.matches(n)));
    // Backlinks from deleted bullets; a mirror of a deleted bullet shows as an empty row, as
    // one of a hard-deleted bullet did; stars.
    assert!(t.backlinks(a).is_empty() && t.link_count(a) == 0);
    assert_eq!(t.source(m), m);
    assert!(t.children(t.source(m)).is_empty());
    assert_eq!(t.starred().count(), 0);
    // Short ids (MCP `read`/`update`/`move` targets) don't resolve to it.
    let short = ShortIds::new(&t);
    assert!(short.resolve(&d.to_string()[..8]).is_err());
    // Copies and exports.
    assert!(!t.to_indented_text(&[a, b]).contains("needle"));

    // Restoring brings back exactly what was there.
    assert!(t.untrash(b));
    assert_eq!(t.len(), before);
    assert_eq!(t.backlinks(a), vec![d]);
    assert_eq!(t.starred().collect::<Vec<_>>(), [d]);
    assert_eq!(t.source(m), b);
}

#[cfg(feature = "store")]
#[test]
fn trashed_nodes_are_left_out_of_share_packages_but_count_as_imported() {
    let (mut t, [a, b, _c, d]) = sample();
    t.trash(b);
    let package = package::Package::export(&t, &[a, b], Default::default(), Default::default(), None);
    assert_eq!(package.outline.roots, [a]);
    assert!(!package.outline.nodes.iter().any(|n| n.id == d || n.id == b));
    // A package holding a bullet that is in the Trash here was imported before: importing
    // it again makes fresh ids instead of overwriting the deleted records.
    let mut sender = Tree::from_nodes(t.records().cloned());
    assert!(sender.untrash(b));
    let package = package::Package::export(&sender, &[b], Default::default(), Default::default(), None);
    assert_eq!(package.present_in(&t), [b, d]);
}

/// Makes an edit outside undo, the way a change from another device arrives.
fn elsewhere(t: &mut Tree, edit: impl FnOnce(&mut Tree)) {
    let mark = t.journal_mark();
    edit(t);
    t.forget_since(mark);
}

#[test]
fn an_edit_is_journaled_one_field_at_a_time() {
    use crate::tree::{Edit, Field};
    let (mut t, [a, b, c, _d]) = sample();
    t.set_text(a, "A");
    // The edit time is a field too; it changes unless the edit lands in the same millisecond.
    let fields: Vec<Field> = t.take_journal().iter().filter_map(|c| c.field()).collect();
    assert!(fields == [Field::Text, Field::Modified] || fields == [Field::Text], "{fields:?}");
    t.move_to(c, a, 0);
    let fields: Vec<Field> = t.take_journal().iter().filter_map(|c| c.field()).collect();
    assert_eq!(fields, [Field::Position]);
    let e = t.create_at(b, 0, "e");
    let journal = t.take_journal();
    assert!(matches!(journal.as_slice(), [c] if c.id == e && matches!(c.edit, Edit::Create { parent } if parent == b)));
}

#[test]
fn undo_leaves_a_field_that_changed_since() {
    let (mut t, [a, ..]) = sample();
    let mut h = History::new();
    t.set_text(a, "mine");
    h.commit(&mut t, HistoryKind::Structure, None, None);
    elsewhere(&mut t, |t| t.set_text(a, "theirs"));
    h.undo(&mut t);
    assert_eq!(t.node(a).text, "theirs", "undo doesn't overwrite the newer text");
    h.redo(&mut t);
    assert_eq!(t.node(a).text, "theirs", "nor does redo");
}

#[test]
fn undo_puts_back_only_the_fields_it_changed() {
    let (mut t, [a, ..]) = sample();
    let mut h = History::new();
    t.set_text(a, "mine");
    h.commit(&mut t, HistoryKind::Structure, None, None);
    elsewhere(&mut t, |t| {
        t.set_note(a, "their note");
        t.set_completed(a, true);
    });
    h.undo(&mut t);
    let node = t.node(a);
    assert_eq!(node.text, "a");
    assert_eq!((node.note.as_str(), node.completed), ("their note", true), "the other fields keep their values");
    h.redo(&mut t);
    assert_eq!(t.node(a).text, "mine");
}

#[test]
fn undoing_a_move_leaves_a_node_moved_again_since() {
    let (mut t, [a, _b, c, d]) = sample();
    let mut h = History::new();
    t.move_to(c, a, 0);
    h.commit(&mut t, HistoryKind::Structure, None, None);
    elsewhere(&mut t, |t| {
        t.move_to(c, d, 0);
    });
    h.undo(&mut t);
    assert_eq!(t.parent(c), d);
    assert_eq!(outline(&t, ROOT), "a\nb\n  d\n    c");
}

#[test]
fn undoing_a_creation_with_its_edits_and_redoing_it() {
    let (mut t, [a, ..]) = sample();
    let mut h = History::new();
    let e = t.create_at(a, 0, "e");
    t.set_text(e, "edited");
    h.commit(&mut t, HistoryKind::Structure, None, None);
    h.undo(&mut t);
    assert!(!t.has_record(e));
    h.redo(&mut t);
    assert_eq!(t.node(e).text, "edited");
    assert_eq!(t.parent(e), a);
}

#[test]
fn local_writes_stamp_only_the_fields_they_change() {
    use crate::hlc::Reg;
    let (mut t, [a, b, c, d]) = sample();
    t.set_actor(42);
    let e = t.create_at(b, 0, "e");
    let created = t.node(e).sync.clocks.created;
    assert_eq!(created.actor, 42);
    assert!(Reg::ALL.iter().all(|r| t.node(e).sync.clocks.get(*r) == created), "a new node writes every field");
    assert_eq!(t.node(e).sync.moved_from, b);

    let before = t.node(a).sync.clocks.clone();
    t.set_text(a, "A");
    let after = t.node(a).sync.clocks.clone();
    assert!(after.get(Reg::Text) > before.get(Reg::Text));
    assert!(Reg::ALL.iter().filter(|r| **r != Reg::Text).all(|r| after.get(*r) == before.get(*r)));

    // A move stamps the position and remembers where it came from.
    t.move_to(c, d, 0);
    assert!(t.node(c).sync.clocks.get(Reg::Position) > after.get(Reg::Text), "later writes sort later");
    assert_eq!(t.node(c).sync.moved_from, ROOT);

    // Stars are outside undo but still synced.
    let star = t.node(d).sync.clocks.get(Reg::Star);
    t.star_at(d, 0);
    assert!(t.node(d).sync.clocks.get(Reg::Star) > star);

    // Undoing is a new write of the fields it puts back.
    let mut h = History::new();
    t.take_journal();
    t.set_text(b, "B");
    h.commit(&mut t, HistoryKind::Structure, None, None);
    let typed = t.node(b).sync.clocks.get(Reg::Text);
    h.undo(&mut t);
    assert_eq!(t.node(b).text, "b");
    assert!(t.node(b).sync.clocks.get(Reg::Text) > typed);
}

#[test]
fn format_commands_wrap_unwrap_and_insert_links() {
    let wrap = |s: &str, sel: std::ops::Range<usize>, mark: &str| {
        let e = markup::toggle_wrap(s, sel, mark, mark);
        (e.apply(s), e.sel)
    };
    // A selection is wrapped and stays selected; wrapping it again takes the pair off.
    assert_eq!(wrap("say hi", 4..6, "**"), ("say **hi**".to_string(), 6..8));
    assert_eq!(wrap("say **hi**", 6..8, "**"), ("say hi".to_string(), 4..6));
    // At the caret, the pair with the caret between.
    assert_eq!(wrap("ab", 1..1, "=="), ("a====b".to_string(), 3..3));
    assert_eq!(wrap("a~~b", 1..1, "~~"), ("a~~~~~~b".to_string(), 3..3), "a caret is never unwrapped");
    let link = markup::insert_link("see docs", 4..8);
    assert_eq!((link.apply("see docs"), link.sel), ("see [docs](https://)".to_string(), 11..19));
    let link = markup::insert_link("x", 1..1);
    assert_eq!(link.apply("x"), "x[link](https://)");
}

#[test]
fn parse_markup_nests_triple_asterisk_bold_and_italic_spans() {
    // Bold opened before italic: closing `***` closes italic (`*`) before bold (`**`).
    let m1 = markup::parse_markup("***bold***");
    assert_eq!(
        m1.spans.iter().map(|sp| (sp.range.clone(), sp.open.clone(), sp.close.clone())).collect::<Vec<_>>(),
        vec![(2..8, 2..3, Some(7..8)), (0..10, 0..2, Some(8..10))]
    );
    let body = m1.runs.iter().find(|r| r.kind == Kind::Text).unwrap();
    assert_eq!((&"***bold***"[body.range.clone()], body.bold, body.italic), ("bold", true, true));

    let s2 = "**hello *world***";
    let m2 = markup::parse_markup(s2);
    assert_eq!(
        m2.spans.iter().map(|sp| (sp.range.clone(), sp.open.clone(), sp.close.clone())).collect::<Vec<_>>(),
        vec![(8..15, 8..9, Some(14..15)), (0..17, 0..2, Some(15..17))]
    );
    assert!(m2.runs.iter().any(|r| r.kind == Kind::Text && &s2[r.range.clone()] == "world" && r.bold && r.italic));

    // Italic opened before bold: closing `***` still closes bold (`**`) before italic (`*`).
    let s3 = "*hello **world***";
    let m3 = markup::parse_markup(s3);
    assert_eq!(
        m3.spans.iter().map(|sp| (sp.range.clone(), sp.open.clone(), sp.close.clone())).collect::<Vec<_>>(),
        vec![(7..16, 7..9, Some(14..16)), (0..17, 0..1, Some(16..17))]
    );
}

#[test]
fn toggle_wrap_handles_nested_stars_repeated_delimiters_and_code_or_math_guards() {
    let wrap = |s: &str, sel: std::ops::Range<usize>, mark: &str| {
        let e = markup::toggle_wrap(s, sel, mark, mark);
        (e.apply(s), e.sel)
    };
    let noop = |s: &str, sel: std::ops::Range<usize>, mark: &str| {
        let e = markup::toggle_wrap(s, sel.clone(), mark, mark);
        assert!(e.range.is_empty() && e.insert.is_empty(), "{s:?} {sel:?} {mark:?} -> {e:?}");
        assert_eq!(e.sel, sel);
        assert_eq!(e.apply(s), s);
    };

    // Bold + italic nesting & round-trip unwrapping.
    assert_eq!(wrap("**bold**", 2..6, "*"), ("***bold***".to_string(), 3..7));
    assert_eq!(wrap("***bold***", 3..7, "*"), ("**bold**".to_string(), 2..6));
    assert_eq!(wrap("***bold***", 3..7, "**"), ("*bold*".to_string(), 1..5));
    assert_eq!(wrap("*bold*", 1..5, "**"), ("***bold***".to_string(), 3..7));
    assert_eq!(wrap("*bold*", 1..5, "*"), ("bold".to_string(), 0..4));
    assert_eq!(wrap("**hello *world***", 9..14, "*"), ("**hello world**".to_string(), 8..13));
    assert_eq!(wrap("**hello world**", 8..13, "*"), ("**hello *world***".to_string(), 9..14));
    assert_eq!(wrap("*hello **world***", 9..14, "**"), ("*hello world*".to_string(), 7..12));

    // Exact run matching for repeated delimiters (`~~`, `==`, `` ` ``, `$`, `$$`).
    assert_eq!(wrap("~~del~~", 2..5, "~~"), ("del".to_string(), 0..3));
    assert_eq!(wrap("~~~del~~~", 3..6, "~~"), ("~~~~~del~~~~~".to_string(), 5..8));
    assert_eq!(wrap("==hi==", 2..4, "=="), ("hi".to_string(), 0..2));
    assert_eq!(wrap("====hi====", 4..6, "=="), ("======hi======".to_string(), 6..8));

    // Code spans reject other formats and partial/caret edits, allowing only exact code unwrap.
    noop("a `code` b", 3..7, "**");
    noop("a `code` b", 3..7, "*");
    noop("a `code` b", 3..7, "$");
    noop("a `code` b", 4..6, "`");
    noop("a `code` b", 5..5, "**");
    assert_eq!(wrap("a `code` b", 3..7, "`"), ("a code b".to_string(), 2..6));
    // Wrapping the whole code span including backticks is allowed.
    assert_eq!(wrap("a `code` b", 2..8, "**"), ("a **`code`** b".to_string(), 4..10));

    // Math spans reject mismatched or nested formats, allowing only exact delimiter unwrap.
    noop("a $$x^2$$ b", 4..7, "$");
    noop("a $$x^2$$ b", 4..7, "**");
    noop("a $$x^2$$ b", 5..6, "$$");
    noop("a $$x^2$$ b", 3..8, "$");
    assert_eq!(wrap("a $$x^2$$ b", 4..7, "$$"), ("a x^2 b".to_string(), 2..5));

    noop("a $x^2$ b", 3..6, "$$");
    noop("a $x^2$ b", 3..6, "**");
    noop("a $x^2$ b", 4..5, "$");
    noop("a $x^2$ b", 4..4, "*");
    assert_eq!(wrap("a $x^2$ b", 3..6, "$"), ("a x^2 b".to_string(), 2..5));
}

#[test]
fn plain_text_range_strips_enclosing_markers_even_on_partial_selections() {
    let id = NodeId::random();
    let full = format!("a **bold** {{red}}colored{{/}} [docs](https://example.com) [page](flowie:{id}) \\* `code` end");
    assert_eq!(markup::plain_text_range(&full, 0..full.len(), false), "a bold colored docs page * code end");
    // Partial selection inside `**bold**` overlapping one star:
    let b = full.find("**bold**").unwrap();
    assert_eq!(markup::plain_text_range(&full, b + 1..b + 6, false), "bold");
    assert_eq!(markup::plain_text_range(&full, b + 3..b + 5, false), "ol");
    // Partial selection inside `{red}colored{/}` overlapping both braces:
    let c = full.find("{red}").unwrap();
    assert_eq!(markup::plain_text_range(&full, c + 2..c + 10, false), "color");
    // Partial selection inside `[docs](https://example.com)` overlapping URL:
    let l = full.find("[docs]").unwrap();
    assert_eq!(markup::plain_text_range(&full, l + 2..l + 18, false), "ocs");
    // Partial selection inside internal link `[page](flowie:ID)`:
    let p = full.find("[page]").unwrap();
    assert_eq!(markup::plain_text_range(&full, p..p + 20, false), "page");
    // Code mode preserves everything verbatim:
    assert_eq!(markup::plain_text_range(&full, b..b + 8, true), "**bold**");
    assert_eq!(markup::plain_text_range(&full, 5..5, false), "");
}

#[test]
fn parse_markup_emits_foldable_spans_for_inline_and_display_math() {
    let m = markup::parse_markup("前$x^2$中$$\\frac{1}{2}$$后");
    let math_spans: Vec<_> = m
        .spans
        .iter()
        .filter_map(|sp| match &sp.kind {
            markup::SpanKind::Math { source, display } => {
                Some((sp.range.clone(), sp.open.clone(), sp.close.clone(), source.clone(), *display))
            }
            _ => None,
        })
        .collect();
    assert_eq!(math_spans, vec![(3..8, 3..4, Some(7..8), 4..7, false), (11..26, 11..13, Some(24..26), 13..24, true),]);

    for non_math in ["$$", "$$$$", "\\$x$", "$5 and $6"] {
        assert!(
            !markup::parse_markup(non_math).spans.iter().any(|s| matches!(s.kind, markup::SpanKind::Math { .. })),
            "{non_math:?} must not emit a math span"
        );
    }
    let ws = markup::parse_markup("$$   $$");
    assert_eq!(
        ws.spans,
        vec![markup::Span { range: 0..7, open: 0..2, close: Some(5..7), kind: markup::SpanKind::Math { source: 2..5, display: true } }]
    );
}

#[test]
fn duplicate_clones_subtrees_after_each_target_and_skips_invalid_ids() {
    let mut t = Tree::new();
    let a = t.create_at(ROOT, 0, "a");
    let a1 = t.create_at(a, 0, "a1");
    t.set_note(a1, "note-a1");
    let b = t.create_at(ROOT, 1, "b");
    let gone = t.create_at(ROOT, 2, "gone");
    t.trash(gone);

    let copies = t.duplicate(&[ROOT, a, gone, b]);
    assert_eq!(copies.len(), 2);
    assert_eq!(t.children(ROOT), &[a, copies[0], b, copies[1]]);
    assert_eq!(t.node(copies[0]).text, "a");
    let copy_a1 = t.children(copies[0])[0];
    assert_ne!(copy_a1, a1);
    assert_eq!(t.node(copy_a1).text, "a1");
    assert_eq!(t.node(copy_a1).note, "note-a1");
    assert_eq!(t.node(copies[1]).text, "b");
}

#[cfg(feature = "store")]
#[test]
fn package_without_notes_clears_notes_and_updates_checksum() {
    use crate::package::{ExportMeta, ExportOptions, Package};
    let mut t = Tree::new();
    let root = t.create_at(ROOT, 0, "Root");
    t.set_note(root, "secret root note");
    let child = t.create_at(root, 0, "Child");
    t.set_note(child, "secret child note");

    let pkg = Package::export(&t, &[root], ExportOptions::default(), ExportMeta::default(), None).without_notes();
    assert!(pkg.outline.nodes.iter().all(|n| n.note.is_empty()));
    let roundtrip = Package::read(&pkg.to_bytes()).expect("updated checksum validates");
    assert!(roundtrip.outline.nodes.iter().all(|n| n.note.is_empty()));
}

#[test]
fn default_link_label_extracts_concept_stems_and_breaks_cleanly() {
    assert_eq!(markup::default_link_label("Short [Title]\nSecond line"), "Short Title");
    assert_eq!(
        markup::default_link_label("资本主义经济危机：本质特征是生产相对过剩（相对于劳动人民有支付能力的需求），根源是资本主义基本矛盾"),
        "资本主义经济危机"
    );
    assert_eq!(markup::default_link_label("State Machine: transitions and invariants"), "State Machine");
    assert_eq!(
        markup::default_link_label("❌ 「经济危机通常由国家间的贸易失衡直接引发」，但根源在于资本主义制度本身的固有矛盾"),
        "❌ 「经济危机通常由国家间的贸易失衡直接引发」…"
    );
    assert_eq!(
        markup::default_link_label("Project planning milestones across four quarters without colons or commas"),
        "Project planning milestones across…"
    );
}

#[test]
fn rfind_link_trigger_handles_ascii_chinese_and_closing_pairs() {
    assert_eq!(markup::rfind_link_trigger("see [[Proj"), Some((4, 2, 4)));
    assert_eq!(markup::rfind_link_trigger("见 【【资本"), Some((4, 6, 6)));
    assert_eq!(markup::rfind_link_trigger("见 [【资本"), Some((4, 4, 6)));
    assert_eq!(markup::rfind_link_trigger("见 【[资本"), Some((4, 4, 6)));
    assert_eq!(markup::rfind_link_trigger("见 【【】"), Some((4, 6, 0)));
    assert_eq!(markup::rfind_link_trigger("见 【【】】"), Some((4, 6, 0)));
    assert_eq!(markup::rfind_link_trigger("see [[done]] after"), None);
    assert_eq!(markup::rfind_link_trigger("见 【【done】 after"), None);
    assert_eq!(markup::link_trigger_close_bytes("】】rest"), 6);
    assert_eq!(markup::link_trigger_close_bytes("]]"), 2);
    assert_eq!(markup::link_trigger_close_bytes("】】】"), 6);
}

#[test]
fn mirror_kind_follows_source_across_queries_io_and_package_export() {
    let mut t = Tree::new();
    let src = t.create_at(ROOT, 0, "{{query is:todo}}");
    let mirror = t.create_mirror(src, ROOT, 1).unwrap();
    assert!(t.is_inline_query(src));
    assert!(t.is_inline_query(mirror));

    // Changing the source to Code updates mirror behavior everywhere without rewriting the mirror row.
    t.set_kind(src, BlockKind::Code);
    assert!(!t.is_inline_query(src));
    assert!(!t.is_inline_query(mirror));
    assert_eq!(t.to_items(&[mirror])[0].kind, BlockKind::Code);
    assert_eq!(t.to_opml_items(&[mirror])[0].kind, BlockKind::Code);

    // Changing the kind via the mirror writes through to the source.
    t.set_kind(mirror, BlockKind::Todo);
    assert_eq!(t.kind(src), BlockKind::Todo);
    assert_eq!(t.kind(mirror), BlockKind::Todo);
    assert!(t.is_inline_query(mirror));

    #[cfg(feature = "store")]
    {
        use crate::package::{ExportMeta, ExportOptions, Package};
        let pkg = Package::export(&t, &[mirror], ExportOptions::default(), ExportMeta::default(), None);
        assert_eq!(pkg.outline.nodes[0].kind, BlockKind::Todo);
    }
}

#[test]
fn move_to_and_indent_into_mirror_land_in_source_and_unfold_both() {
    let mut t = Tree::new();
    let s = t.create_at(ROOT, 0, "source");
    let s_child = t.create_at(s, 0, "s_child");
    let m = t.create_mirror(s, ROOT, 1).unwrap();
    let item = t.create_at(ROOT, 2, "item");
    let other = t.create_at(ROOT, 3, "other");
    t.set_collapsed(s, true);
    t.set_collapsed(m, true);
    t.take_journal();

    // Indenting right after a collapsed mirror unfolds both the mirror and its source,
    // landing at the end of the source's children.
    assert!(t.indent(item));
    assert_eq!(t.parent(item), s);
    assert_eq!(t.children(s), &[s_child, item]);
    assert!(!t.node(m).collapsed);
    assert!(!t.node(s).collapsed);

    // Direct move_to into a mirror also resolves to the source.
    assert!(t.move_to(other, m, 0));
    assert_eq!(t.parent(other), s);
    assert_eq!(t.children(s), &[other, s_child, item]);
}

#[test]
fn can_move_to_and_move_to_reject_mirror_cycles_and_dead_or_trashed_nodes() {
    let mut t = Tree::new();
    let s = t.create_at(ROOT, 0, "s");
    let s_child = t.create_at(s, 0, "s_child");
    let holder = t.create_at(ROOT, 1, "holder");
    let m = t.create_mirror(s, holder, 0).unwrap();

    // Direct mirror <-> source cycles.
    assert!(!t.can_move_to(m, s));
    assert!(!t.move_to(m, s, 0));
    assert!(!t.can_move_to(m, s_child));
    assert!(!t.move_to(m, s_child, 0));
    assert!(!t.can_move_to(holder, s));
    assert!(!t.can_move_to(holder, s_child));
    assert!(!t.can_move_to(s, m));
    assert!(!t.move_to(s, m, 0));

    // Indent into a mirror or source that would create a cycle is rejected without unfolding.
    let mut t_indent = Tree::new();
    let src = t_indent.create_at(ROOT, 0, "src");
    let mir = t_indent.create_mirror(src, ROOT, 1).unwrap();
    t_indent.set_collapsed(src, true);
    t_indent.take_journal();
    assert!(!t_indent.indent(mir));
    assert!(t_indent.node(src).collapsed);
    assert!(t_indent.journal_is_empty());

    // Chained mirrors: a1 -> m2 (mirrors a2) -> m3 (mirrors a3).
    let a1 = t.create_at(ROOT, 2, "a1");
    let a1_wrap = t.create_at(ROOT, 3, "a1_wrap");
    t.move_to(a1, a1_wrap, 0);
    let a2 = t.create_at(ROOT, 3, "a2");
    let a3 = t.create_at(ROOT, 4, "a3");
    let a3_child = t.create_at(a3, 0, "a3_child");
    let _m2 = t.create_mirror(a2, a1, 0).unwrap();
    let m3 = t.create_mirror(a3, a2, 0).unwrap();
    assert!(!t.can_move_to(a1, a3));
    assert!(!t.can_move_to(a1, a3_child));
    assert!(!t.can_move_to(a1, m3));
    assert!(!t.can_move_to(a1_wrap, a3_child));
    assert!(!t.move_to(a1_wrap, m3, 0));
    // Unrelated move remains allowed.
    let unrelated = t.create_at(ROOT, 5, "unrelated");
    assert!(t.can_move_to(unrelated, m3));
    assert!(t.can_move_to(m3, unrelated));

    // Root, trashed, and missing/purged nodes are rejected without panicking.
    assert!(!t.can_move_to(ROOT, a3));
    assert!(!t.move_to(ROOT, a3, 0));
    let dead = NodeId::random();
    assert!(!t.can_move_to(dead, ROOT));
    assert!(!t.move_to(dead, ROOT, 0));
    assert!(!t.can_move_to(unrelated, dead));
    assert!(!t.move_to(unrelated, dead, 0));

    t.trash(unrelated);
    assert!(!t.can_move_to(unrelated, ROOT));
    assert!(!t.can_move_to(a3_child, unrelated));
    t.purge(unrelated);
    assert!(!t.move_to(unrelated, ROOT, 0));
    assert!(!t.move_to(a3_child, unrelated, 0));
}

#[test]
fn index_in_parent_binary_search_matches_positions_for_many_siblings() {
    let mut t = Tree::new();
    let parent = t.create_at(ROOT, 0, "parent");
    let mut ids = Vec::new();
    for i in 0..120 {
        // Alternate front/middle/end inserts so ranks span varied lengths.
        let at = match i % 3 {
            0 => 0,
            1 => ids.len() / 2,
            _ => ids.len(),
        };
        let id = t.create_at(parent, at, &format!("n{i}"));
        ids.push(id);
    }
    let children = t.children(parent).to_vec();
    assert_eq!(children.len(), 120);
    for (expected, &cid) in children.iter().enumerate() {
        assert_eq!(t.index_in_parent(cid), expected);
    }

    // Also verify tied-rank tiebreaking by NodeId above the >32 binary-search threshold.
    let key = rank::between(None, None);
    let tied: Vec<Node> = (0..50).map(|_| Node::new(NodeId::random(), ROOT, key.clone())).collect();
    let tied_tree = Tree::from_nodes(tied);
    let roots = tied_tree.children(ROOT);
    assert_eq!(roots.len(), 50);
    for (expected, &cid) in roots.iter().enumerate() {
        assert_eq!(tied_tree.index_in_parent(cid), expected);
    }
}

#[test]
fn rename_tag_rewrites_whole_tags_everywhere_case_insensitively() {
    let mut t = Tree::new();
    let a = t.create_at(ROOT, 0, "plan #Work and #work/sub and #work/sub/deep, not #workday or #other/work");
    let b = t.create_at(ROOT, 1, "`#work` in code stays; email a@work.com stays");
    t.set_note(b, "note #WORK");
    let c = t.create_at(ROOT, 2, "@ann meets @Ann and @ann/team");
    let d = t.create_at(ROOT, 3, "中文 #父 #父/子 #父/子/孙 不改 #父亲");
    let untouched = t.create_at(ROOT, 4, "nothing here");

    // Exact tag_ranges preserves strict equality, while tag_usage / rename_tag include `#` descendants.
    assert_eq!(crate::markup::tag_ranges(&t.node(a).text, "#work").len(), 1);
    assert_eq!(t.tag_usage("#work"), (4, 2));
    assert_eq!(t.tag_usage("@ann"), (2, 1));
    assert_eq!(t.tag_usage("#父"), (3, 1));
    assert_eq!(t.tag_usage("#父/子"), (2, 1));

    let mut changed = t.rename_tag("#work", "#job");
    changed.sort();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(changed, want);
    assert_eq!(t.node(a).text, "plan #job and #job/sub and #job/sub/deep, not #workday or #other/work");
    assert_eq!(t.node(b).text, "`#work` in code stays; email a@work.com stays");
    assert_eq!(t.node(b).note, "note #job");
    assert_eq!(t.node(untouched).text, "nothing here");

    // Mid-level rename rewrites only that subtree, leaving parent untouched.
    assert_eq!(t.rename_tag("#父/子", "#父/新子"), vec![d]);
    assert_eq!(t.node(d).text, "中文 #父 #父/新子 #父/新子/孙 不改 #父亲");
    // Root-level CJK parent rename cascades to all descendants without touching `#父亲`.
    assert_eq!(t.rename_tag("#父", "#项目"), vec![d]);
    assert_eq!(t.node(d).text, "中文 #项目 #项目/新子 #项目/新子/孙 不改 #父亲");

    // @mention remains exact-match only.
    assert_eq!(t.rename_tag("@ann", "@anna"), vec![c]);
    assert_eq!(t.node(c).text, "@anna meets @anna and @ann/team");
    assert!(t.rename_tag("#missing", "#other").is_empty());
}
