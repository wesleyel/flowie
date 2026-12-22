//! Shared by the GPUI and Rune headless runners. Keep these extra dependencies
//! out of the allocator-only benchmark support library.
use flowie_bench_support::Words;
use flowie_core::io;
use flowie_core::{BlockKind, Item, Node, Tree};
use flowie_doc::Workspace;

/// Start the two headless editors with the same document and undo state.
/// Loading a saved outline starts at its in-memory records (disk I/O is a
/// separate journey). Importing instead uses the real, undoable Markdown API.
pub enum Document<'a> {
    Opened(Vec<Node>),
    Imported(&'a str),
}

impl<'a> Document<'a> {
    /// Fixture generation is untimed. In particular, never hand an editor the
    /// seed tree: its pending creates would join the first typing transaction.
    pub fn prepare(mode: &str, text: &'a str) -> Result<Self, &'static str> {
        match mode {
            "opened" => {
                let mut seed = Tree::new();
                seed.insert_items(flowie_core::ROOT, 0, &io::parse_text(text));
                let mut records = Vec::with_capacity(seed.len());
                records.extend(seed.nodes().cloned());
                Ok(Self::Opened(records))
            }
            "imported" => Ok(Self::Imported(text)),
            _ => Err("expected opened, imported or legacy"),
        }
    }

    pub fn open(self) -> (Workspace, &'static str) {
        match self {
            Self::Opened(records) => (Workspace::new(Tree::from_nodes(records)), "load_snapshot"),
            Self::Imported(text) => {
                let mut doc = flowie_doc::api::Outline::in_memory();
                doc.import_text(text, None).expect("Markdown import");
                (doc.ws, "import_text")
            }
        }
    }
}

/// Untimed input metadata. The two hosts target the same item and the
/// same search, even when an article spans several screenfuls.
pub struct Scenario {
    pub articles: Option<usize>,
    pub nodes: usize,
    pub roots: usize,
    pub depth: usize,
    pub term: Option<String>,
}

impl Scenario {
    pub fn new(text: &str, articles: Option<usize>) -> Self {
        if let Some(n) = articles {
            return Self { articles, nodes: 1 + 13 * n, roots: 1, depth: 4, term: Some("journeyn".into()) };
        }
        let items = io::parse_text(text);
        let mut stack: Vec<_> = items.iter().rev().map(|i| (i, 1)).collect();
        let mut nodes = 0;
        let mut depth = 0;
        let mut term = None;
        let mut fallback = None;
        while let Some((item, level)) = stack.pop() {
            // Prefer a term below the title, since e.g. "Wikipedia" alone
            // would mostly test matching the root of the corpus.
            if term.is_none() {
                let word = item
                    .text
                    .split(|c: char| !c.is_alphanumeric())
                    .find(|w| w.chars().nth(1).is_some())
                    .map(|w| w.chars().take(8).collect());
                if nodes == 0 {
                    fallback = word;
                } else {
                    term = word;
                }
            }
            nodes += 1;
            depth = depth.max(level);
            stack.extend(item.children.iter().rev().map(|child| (child, level + 1)));
        }
        assert!(nodes > 0, "empty Markdown input");
        Self { articles, nodes, roots: items.len(), depth, term: term.or(fallback) }
    }

    pub fn edit_row(&self) -> usize {
        match self.articles {
            Some(_) => 3,
            None => 0,
        }
    }
}

fn en_words(w: &mut Words, count: usize) -> String {
    const VOCAB: [&str; 16] = [
        "whale", "ocean", "history", "article", "section", "theory", "system", "outline", "bridge", "signal", "memory", "layout", "index",
        "vector", "branch", "search",
    ];
    w.pick(&VOCAB, count, " ")
}

fn cjk_words(w: &mut Words, count: usize) -> String {
    const VOCAB: [&str; 12] = ["另外", "维基百科", "大纲", "性能", "测试", "节点", "搜索", "结构", "缓存", "算法", "索引", "渲染"];
    w.pick(&VOCAB, count, "")
}

/// Builds `1 + articles * 13` nodes: `Wikipedia` with `articles` children, each having 2 sections
/// and 10 paragraphs/bullets (~247,001 nodes when `articles = 19_000`).
pub fn build_wikipedia_items(articles: usize) -> Item {
    let mut w = Words::new(0x9E37_79B9_7F4A_7C15);
    let children = (0..articles)
        .map(|a| {
            let lead = if a % 2 == 0 { en_words(&mut w, 24) } else { cjk_words(&mut w, 18) };
            let sec1 = Item {
                text: format!("Section {a}.1"),
                kind: BlockKind::H2,
                children: (0..4)
                    .map(|k| Item {
                        text: if (a + k) % 3 == 0 { cjk_words(&mut w, 22) } else { en_words(&mut w, 28) },
                        kind: BlockKind::Paragraph,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            let sec2 = Item {
                text: format!("Section {a}.2"),
                kind: BlockKind::H2,
                children: (0..5)
                    .map(|k| Item {
                        text: if k % 2 == 0 { en_words(&mut w, 16) } else { cjk_words(&mut w, 14) },
                        kind: BlockKind::Bullet,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            Item {
                text: format!("Article {a}: {lead}"),
                kind: BlockKind::H1,
                children: vec![Item { text: lead, kind: BlockKind::Paragraph, ..Default::default() }, sec1, sec2],
                ..Default::default()
            }
        })
        .collect();
    Item { text: "Wikipedia".into(), kind: BlockKind::H1, children, ..Default::default() }
}

// Keep the super-outline shape and seed. Plain list items round-trip without Markdown kind loss.
pub fn corpus(articles: usize) -> String {
    fn bullets(item: &mut Item) {
        item.kind = BlockKind::Bullet;
        item.children.iter_mut().for_each(bullets);
    }
    let mut root = build_wikipedia_items(articles);
    bullets(&mut root);
    for article in &mut root.children {
        let leaves = &mut article.children[1].children;
        leaves[0].text.push_str(" journeynorth");
        leaves[1].text.push_str(" journeysouth");
    }
    io::to_markdown(&[root])
}
