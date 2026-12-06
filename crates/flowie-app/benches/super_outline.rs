//! Super-outline benchmark reproducing the ~250k-node scenarios from Discussion #34:
//!
//! 1. Startup DB load + initial height/scrollbar build (Problem 4)
//! 2. Zoom-in / Zoom-out between Home, Wikipedia (19k direct children, 247k subtree), and an article (Problem 5)
//! 3. Expand / Collapse on the full 247k outline (Problem 1)
//! 4. Search (`Ctrl+F` `set_query` and `Ctrl+P` `quick_find`) per keystroke (Problem 2)
//! 5. Editing inside search results (typing vs structural edit) (Problem 3)
//! 6. Create / Move / Delete nodes on the 247k outline (Problem 6)
//!
//! Run in release mode:
//! ```text
//! cargo bench -p flowie-app --bench super_outline
//! FLOWIE_BENCH_ARTICLES=19000 cargo bench -p flowie-app --bench super_outline
//! ```

#[path = "wikipedia/fixture.rs"]
mod fixture;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use flowie_app::config::{AppConfig, ConfigStore};
use flowie_app::overlays::palette::{PaletteChoice, PaletteModal, PaletteMode};
use flowie_app::pages::node_page::{NodePage, Target};
use flowie_app::services::session::DocumentSession;
use flowie_core::{images::ImageDir, store, BlockKind, Item, NodeId, Tree, ROOT};
use flowie_doc::{find, Workspace};
use gpui::{px, size, AppContext as _, Entity, TestAppContext, TestDispatcher, WindowBounds, WindowOptions};

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            LIVE.fetch_add(new_size, Ordering::Relaxed);
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        p
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

fn live() -> usize {
    LIVE.load(Ordering::Relaxed)
}

fn mb(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

struct Words(u64);

impl Words {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn en(&mut self, count: usize) -> String {
        const VOCAB: [&str; 16] = [
            "whale", "ocean", "history", "article", "section", "theory", "system", "outline", "bridge", "signal", "memory", "layout",
            "index", "vector", "branch", "search",
        ];
        (0..count).map(|_| VOCAB[(self.next() % 16) as usize]).collect::<Vec<_>>().join(" ")
    }
    fn cjk(&mut self, count: usize) -> String {
        const VOCAB: [&str; 12] = ["另外", "维基百科", "大纲", "性能", "测试", "节点", "搜索", "结构", "缓存", "算法", "索引", "渲染"];
        (0..count).map(|_| VOCAB[(self.next() % 12) as usize]).collect::<String>()
    }
}

/// Builds `1 + articles * 13` nodes: `Wikipedia` with `articles` children, each having 2 sections
/// and 10 paragraphs/bullets (~247,001 nodes when `articles = 19_000`).
fn build_wikipedia_items(articles: usize) -> Item {
    let mut w = Words(0x9E37_79B9_7F4A_7C15);
    let children = (0..articles)
        .map(|a| {
            let lead = if a % 2 == 0 { w.en(24) } else { w.cjk(18) };
            let sec1 = Item {
                text: format!("Section {a}.1"),
                kind: BlockKind::H2,
                children: (0..4)
                    .map(|k| Item {
                        text: if (a + k) % 3 == 0 { w.cjk(22) } else { w.en(28) },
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
                    .map(|k| Item { text: if k % 2 == 0 { w.en(16) } else { w.cjk(14) }, kind: BlockKind::Bullet, ..Default::default() })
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

struct Report(Vec<(String, Duration, String)>);

impl Report {
    fn step<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let out = f();
        self.0.push((name.to_string(), start.elapsed(), mb(live())));
        out
    }
    fn note(&mut self, name: &str, value: String) {
        self.0.push((name.to_string(), Duration::ZERO, value));
    }
    fn print(&self) {
        println!("| step | time | live heap / value |\n|---|---:|---:|");
        for (name, time, value) in &self.0 {
            let time = if time.is_zero() { String::new() } else { format!("{:.1} ms", time.as_secs_f64() * 1e3) };
            println!("| {name} | {time} | {value} |");
        }
    }
}

fn test_session(ws: Workspace) -> (TestAppContext, Entity<DocumentSession>) {
    let text_system = gpui_platform::current_platform(false).text_system();
    let mut cx = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text_system);
    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    (cx, session)
}

fn open_outline(cx: &mut TestAppContext, session: &Entity<DocumentSession>) -> (gpui::WindowHandle<NodePage>, Entity<NodePage>) {
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let window = cx.update(|cx| {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.), px(0.)), size(px(1280.), px(800.))))),
                ..Default::default()
            },
            |_, cx| cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx)),
        )
        .unwrap()
    });
    let page = cx.update(|cx| window.entity(cx).unwrap());
    (window, page)
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("wikipedia")) {
        fixture::run().expect("Wikipedia corpus benchmark");
        return;
    }
    let default_articles = if cfg!(debug_assertions) { 500 } else { 19_000 };
    let articles: usize = std::env::var("FLOWIE_BENCH_ARTICLES").ok().and_then(|s| s.parse().ok()).unwrap_or(default_articles);
    assert!(articles > 0, "FLOWIE_BENCH_ARTICLES must be positive");
    let mut r = Report(Vec::new());
    r.note("articles / expected nodes", format!("{articles} / {}", 1 + articles * 13));

    // Build and persist SQLite database.
    let db_path = std::env::temp_dir().join(format!("flowie_super_outline_{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let (wiki_id, mid_article, mid_leaf) = {
        let item = r.step("generate corpus items", || build_wikipedia_items(articles));
        let mut tree = Tree::new();
        let inserted = r.step("insert items into Tree", || tree.insert_items(ROOT, 0, &[item]));
        let wiki_id = inserted[0];
        let mid_article = tree.children(wiki_id)[articles / 2];
        let mid_leaf = tree.children(mid_article)[0];
        let mut conn = store::open(&db_path).unwrap();
        let dirty = tree.take_dirty();
        r.step("save 250k tree to SQLite", || store::write_batch(&mut conn, &dirty, &[]).unwrap());
        (wiki_id, mid_article, mid_leaf)
    };
    r.note("SQLite file size", mb(std::fs::metadata(&db_path).map(|m| m.len() as usize).unwrap_or(0)));

    // 1. Startup: load DB from disk + build NodePage + first render (heights + scrollbar).
    let (ws, _) = r.step("Workspace::open (load from SQLite)", || Workspace::open(&db_path, ImageDir::beside(&db_path), |_| {}).unwrap());
    r.note("loaded node count", ws.tree.len().to_string());

    let (mut cx, session) = test_session(ws);
    let (window_handle, page) = r.step("NodePage::new (flatten + list reset)", || open_outline(&mut cx, &session));
    let window: gpui::AnyWindowHandle = window_handle.into();
    let draw_frame = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();
    };

    r.step("startup first render (sync_heights + HeightMap + List)", || {
        draw_frame(&mut cx);
    });

    r.step("warm render (no dirty heights)", || {
        page.update(&mut cx, |_, cx| cx.notify());
        draw_frame(&mut cx);
    });

    // 2. Zoom-in & Zoom-out (Problem 5).
    r.step("zoom_in to Wikipedia: open_zoom only", || {
        cx.update_window(window, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.prepare_zoom(wiki_id, cx);
                p.open_zoom(wiki_id, true, window, cx);
            });
        })
        .unwrap();
    });
    r.step("zoom_in to Wikipedia: render (sync_heights + List)", || draw_frame(&mut cx));

    r.step("zoom_out back to Home: open_zoom only", || {
        cx.update_window(window, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.prepare_zoom(ROOT, cx);
                p.open_zoom(ROOT, true, window, cx);
            });
        })
        .unwrap();
    });
    r.step("zoom_out back to Home: render (sync_heights + List)", || draw_frame(&mut cx));

    r.step("zoom_in to 1 article (13 rows) + render", || {
        cx.update_window(window, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.prepare_zoom(mid_article, cx);
                p.open_zoom(mid_article, true, window, cx);
            });
        })
        .unwrap();
        draw_frame(&mut cx);
    });

    r.step("zoom_out back to Wikipedia: open_zoom only", || {
        cx.update_window(window, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.prepare_zoom(wiki_id, cx);
                p.open_zoom(wiki_id, true, window, cx);
            });
        })
        .unwrap();
    });
    r.step("zoom_out back to Wikipedia: render (sync_heights + List)", || draw_frame(&mut cx));

    // Return to Home for expand/collapse/edit tests.
    cx.update_window(window, |_, window, cx| {
        page.update(cx, |p, cx| {
            p.prepare_zoom(ROOT, cx);
            p.open_zoom(ROOT, true, window, cx);
        });
    })
    .unwrap();
    draw_frame(&mut cx);

    // 3. Expand / Collapse (Problem 1).
    r.step("collapse mid_article: set_fold", || {
        page.update(&mut cx, |p, cx| {
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(mid_article), 0)), cx);
            p.set_fold(true, cx);
        });
    });
    r.step("collapse mid_article: render (sync_heights + List)", || draw_frame(&mut cx));

    r.step("expand mid_article: set_fold", || {
        page.update(&mut cx, |p, cx| {
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(mid_article), 0)), cx);
            p.set_fold(false, cx);
        });
    });
    r.step("expand mid_article: render (sync_heights + List)", || draw_frame(&mut cx));

    r.step("collapse Wikipedia (247k -> 1 row): set_fold", || {
        page.update(&mut cx, |p, cx| {
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(wiki_id), 0)), cx);
            p.set_fold(true, cx);
        });
    });
    r.step("collapse Wikipedia: render (sync_heights + List)", || draw_frame(&mut cx));

    r.step("expand Wikipedia (1 -> 247k rows): set_fold", || {
        page.update(&mut cx, |p, cx| {
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(wiki_id), 0)), cx);
            p.set_fold(false, cx);
        });
    });
    r.step("expand Wikipedia: render (sync_heights + List)", || draw_frame(&mut cx));

    // The page-wide commands change the saved fold state of every branch, including hidden ones.
    for (name, levels) in [("collapse all", 1), ("expand all", usize::MAX)] {
        let first_draw = r.step(&format!("{name}: show_levels + render"), || {
            let start = Instant::now();
            let first_draw = cx
                .update_window(window, |_, window, cx| {
                    page.update(cx, |p, cx| p.show_levels(levels, cx));
                    window.refresh();
                    let _ = window.draw(cx);
                    start.elapsed()
                })
                .unwrap();
            draw_frame(&mut cx);
            first_draw
        });
        r.note(&format!("  {name}: through first draw"), format!("{:.1} ms", first_draw.as_secs_f64() * 1e3));
        let expected = if levels == 1 { 1 } else { 1 + articles * 13 };
        assert_eq!(page.read_with(&cx, |p, _| p.rows.len()), expected);
    }

    // 4. Search (Problem 2): Ctrl+F incremental typing + Ctrl+P quick_find.
    for q in ["l", "li", "另外", "w", "wh", "whale"] {
        r.step(&format!("Ctrl+F set_query(\"{q}\") only"), || {
            page.update(&mut cx, |p, cx| p.set_query(q.to_string(), cx));
        });
        r.step(&format!("Ctrl+F set_query(\"{q}\") render"), || draw_frame(&mut cx));
    }
    let matched_hits = page.read_with(&cx, |p, _| p.rows.len());
    r.note("  Ctrl+F hits for \"whale\"", matched_hits.to_string());

    let (modal, vcx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session.clone(), window, cx));
    for q in ["另", "另外", "wh", "whale"] {
        let expected = r.step(&format!("Ctrl+P quick_find(\"{q}\", limit=40)"), || {
            session.read_with(vcx, |s, _| find::quick_find(&s.ws.tree, q, 40, &[]))
        });
        r.step(&format!("Ctrl+P input(\"{q}\")"), || modal.update(vcx, |m, cx| m.set_query(q.to_owned(), cx)));
        r.step(&format!("Ctrl+P results(\"{q}\")"), || vcx.run_until_parked());
        modal.read_with(vcx, |m, _| {
            let nodes: Vec<_> = m
                .entries
                .iter()
                .filter_map(|e| match e.choice {
                    PaletteChoice::Node(id) => Some(id),
                    _ => None,
                })
                .collect();
            assert_eq!(nodes, expected);
        });
    }

    // 5. Editing inside search results (Problem 3).
    let first_hit: NodeId = page.read_with(&cx, |p, _| p.rows.last().map(|r| r.id).unwrap_or(mid_leaf));
    r.step("edit typing inside search results + render", || {
        page.update(&mut cx, |p, cx| {
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(first_hit), 0)), cx);
            p.replace_edit_text(0..0, "x", false, cx);
        });
        draw_frame(&mut cx);
    });

    r.step("structural edit (create_after) inside search results + render", || {
        page.update(&mut cx, |p, cx| {
            let new_id = p.session.update(cx, |s, _| s.ws.tree.create_after(first_hit, "whale extra"));
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(new_id), 0)), cx);
            p.commit_structure(None, false, cx);
        });
        draw_frame(&mut cx);
    });

    r.step("clear search -> 247k rows + render", || {
        page.update(&mut cx, |p, cx| p.set_query(String::new(), cx));
        draw_frame(&mut cx);
    });

    // 6. Create / Move / Delete on 247k outline (Problem 6).
    let created = r.step("create node: commit_structure", || {
        page.update(&mut cx, |p, cx| {
            let id = p.session.update(cx, |s, _| s.ws.tree.create_after(mid_leaf, "new item"));
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(id), 0)), cx);
            p.commit_structure(None, false, cx);
            id
        })
    });
    r.step("create node: render (sync_heights + List)", || draw_frame(&mut cx));

    r.step("move_down node: move + commit_structure", || {
        page.update(&mut cx, |p, cx| {
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(created), 0)), cx);
            p.move_down(cx);
        });
    });
    r.step("move_down node: render (sync_heights + List)", || draw_frame(&mut cx));

    r.step("delete node: delete + commit_structure", || {
        page.update(&mut cx, |p, cx| {
            p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(created), 0)), cx);
            p.delete_node(cx);
        });
    });
    r.step("delete node: render (sync_heights + List)", || draw_frame(&mut cx));

    let targets = session.read_with(&cx, |s, _| {
        let children = s.ws.tree.children(wiki_id);
        children.iter().skip(100.min(children.len().saturating_sub(5))).take(5).copied().collect::<Vec<_>>()
    });
    r.step("5 consecutive deletes + renders", || {
        for id in targets {
            page.update(&mut cx, |p, cx| {
                p.set_edit_only(Some(flowie_app::pages::node_page::Edit::new(Target::Text(id), 0)), cx);
                p.delete_node(cx);
            });
            draw_frame(&mut cx);
        }
    });

    r.print();
    let _ = std::fs::remove_file(&db_path);
}
