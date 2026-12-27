//! `NodePage` + `DocumentSession` together in a headless `TestAppContext`: the page must stay
//! consistent with the tree when it changes underneath it (undo/redo, sync, an agent), including
//! in the window between the change and the session event reaching the page.

use flowie_core::{NodeId, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window};
use serde_json::json;

use super::{BlockSel, Edit, NodePage, Target};
use crate::command_schema::CommandId;
use crate::config::AppConfig;
use crate::page::Page;
use crate::services::config_store::ConfigStore;
use crate::services::session::DocumentSession;

struct Root;

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

struct Harness {
    session: Entity<DocumentSession>,
    page: Entity<NodePage>,
    window: gpui::WindowHandle<Root>,
    /// Home > `zoomed` > [`a`, `b`], created by one undo step.
    zoomed: NodeId,
    a: NodeId,
    b: NodeId,
}

impl Harness {
    fn new(cx: &mut TestAppContext) -> Self {
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (zoomed, a, b) = session.update(cx, |s, cx| {
            let zoomed = s.ws.tree.create_at(ROOT, 0, "page");
            let a = s.ws.tree.create_at(zoomed, 0, "héllo wörld");
            let b = s.ws.tree.create_at(zoomed, 1, "second");
            s.commit_structure(None, None, None, false, false, cx);
            (zoomed, a, b)
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.new(|cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
        let window = cx.add_window(|_, _| Root);
        cx.run_until_parked();
        Self { session, page, window, zoomed, a, b }
    }

    fn command(&self, cx: &mut TestAppContext, id: &str) {
        let page = self.page.clone();
        self.window
            .update(cx, |_, window, cx| page.update(cx, |p, cx| p.handle_command(&CommandId::new(id), &json!({}), window, cx)))
            .unwrap()
            .unwrap();
    }

    fn edit(&self, cx: &mut TestAppContext, target: Target, sel: std::ops::Range<usize>) {
        self.page.update(cx, |p, cx| p.set_edit_only(Some(Edit { sel, ..Edit::new(target, 0) }), cx));
    }

    /// Everything native menus and the window title read after a command, before events arrive.
    fn query_like_menus(page: &NodePage, session: &DocumentSession, cx: &gpui::App) {
        for (id, args) in [
            ("format.color", json!({ "color": "red" })),
            ("format.block_kind", json!({ "kind": "h1" })),
            ("edit.copy", json!({})),
            ("search.save", json!({})),
        ] {
            page.command_state(&CommandId::new(id), &args, cx);
        }
        page.title(session);
        page.targets(cx);
    }
}

#[gpui::test]
fn search_latest_input_and_submit_share_the_same_results(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(crate::outline::search_work::large_test_tree()), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    page.update(cx, |p, cx| {
        p.set_query("item 1".into(), cx);
        p.submit_search(cx);
        p.set_query("item 4096".into(), cx);
        assert!(p.search_task.is_some());
        assert!(p.pending_find.is_none());
        p.submit_search(cx);
    });
    // A mutation between dispatch and completion invalidates even a partially scanned subtree.
    session.update(cx, |s, _| s.ws.tree.set_text(NodeId(10), "item 4096 updated"));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [NodeId(10), NodeId(4096)]);
        assert_eq!(p.editing_node(), Some(NodeId(10)));
        assert!(p.search_task.is_none());
    });
}

#[gpui::test]
fn page_find_refinement_discards_stale_results_before_submitting(cx: &mut TestAppContext) {
    use crate::outline::search_work::{large_test_tree, LARGE_OUTLINE};
    use flowie_core::{flatten, SearchRole};

    for change in ["revision", "tree", "rows"] {
        let mut tree = large_test_tree();
        tree.set_text(NodeId(1), "unrelated");
        let last = NodeId(LARGE_OUTLINE as u128);
        tree.set_text(last, "item needle");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        page.update(cx, |p, cx| p.set_query("item".into(), cx));
        cx.run_until_parked();
        page.update(cx, |p, cx| {
            assert_eq!(p.model.rows.len(), LARGE_OUTLINE - 1);
            assert!(p.last_completed_search.is_some());
            p.set_query("item missing".into(), cx);
            p.submit_search(cx);
            p.set_query("item needle".into(), cx);
            assert!(p.pending_find.is_none());
            p.submit_search(cx);
            assert!(p.search_task.is_some() && p.pending_find.is_some());
            assert_eq!(p.editing_node(), None);
            assert_eq!(p.model.rows.len(), LARGE_OUTLINE - 1);

            // No session event: the scheduled worker itself must spot the invalidation.
            match change {
                "revision" => session.update(cx, |s, _| {
                    s.ws.tree.set_text(NodeId(1), "item needle");
                }),
                "tree" => session.update(cx, |s, _| {
                    let mut replacement = large_test_tree();
                    replacement.set_text(NodeId(1), "item needle");
                    replacement.set_text(last, "item needle");
                    assert_eq!(replacement.revision(), s.ws.tree.revision());
                    assert_ne!(replacement.instance_id(), s.ws.tree.instance_id());
                    s.ws.tree = replacement;
                }),
                _ => {
                    let mut rows = p.model.rows.clone();
                    rows.last_mut().unwrap().role = SearchRole::Ancestor;
                    p.apply_rows(rows, false, false, cx);
                }
            }
        });
        cx.run_until_parked();
        page.read_with(cx, |p, cx| {
            let expected = flatten(&session.read(cx).ws.tree, ROOT, &p.view_options(cx));
            assert_eq!(p.model.rows, expected, "{change}");
            assert_eq!(p.editing_node(), Some(if change == "rows" { last } else { NodeId(1) }), "{change}");
            assert!(p.search_task.is_none() && p.pending_find.is_none());
        });
    }
}

fn active_find_window(cx: &mut TestAppContext) -> gpui::WindowHandle<Root> {
    // Focus in a headless GPUI field does not imply OS window activation.
    let window = cx.add_window(|_, _| Root);
    window.update(cx, |_, window, _| window.activate_window()).unwrap();
    cx.run_until_parked();
    assert!(window.update(cx, |_, window, _| window.is_window_active()).unwrap());
    window
}

// Opt into a 65,536-row sample with FLOWIE_MEASURE_FIND=1 and --nocapture.
#[gpui::test]
fn page_find_broad_refinement_and_early_next_match_use_current_results(cx: &mut TestAppContext) {
    use flowie_core::flatten::{flatten, refine_filtered_rows};
    use flowie_core::search::Query;
    use flowie_core::{Node, ViewOptions};
    use flowie_ui::platform::Instant;

    let measure = std::env::var_os("FLOWIE_MEASURE_FIND").is_some();
    let count = if measure { 65_536 } else { crate::outline::search_work::LARGE_OUTLINE };
    let tree = Tree::from_nodes((1..=count).map(|i| {
        let mut node = Node::new(NodeId(i as u128), ROOT, format!("{i:05}"));
        node.text = format!("复习计划 {i}");
        if i % 4 == 0 {
            node.note = "归纳章节常见题型，复述条件，检查解法的适用范围。专项附记。".into();
        }
        if i % 1024 == 0 {
            node.text.push_str(" 独有");
        }
        node
    }));
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    let window = active_find_window(cx);

    page.update(cx, |p, cx| p.set_query("计划".into(), cx));
    cx.run_until_parked();
    let refined = page.read_with(cx, |p, cx| {
        assert_eq!(p.model.rows.len(), count);
        assert!(p.last_completed_search.is_some());
        let tree = &p.session.read(cx).ws.tree;
        let prev = Query::parse("计划");
        let query = Query::parse("计划 附记");
        let hide_completed = p.session.read(cx).hide_completed;
        assert!(query.is_refinement_of(&prev, hide_completed));
        let started = Instant::now();
        let refined = refine_filtered_rows(tree, &p.model.rows, &query, &prev, None);
        let elapsed = started.elapsed();
        if measure {
            eprintln!("page find refinement: {count} retained rows, {} matches, {elapsed:?} in a single call", refined.len());
        }
        assert_eq!(refined, flatten(tree, ROOT, &ViewOptions { hide_completed, query: Some(query), ..Default::default() }));
        refined
    });

    page.update(cx, |p, cx| p.set_query("计划 附记".into(), cx));
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert_eq!(p.model.rows, refined));

    window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.find(window, cx);
                p.set_query("独有".into(), cx);
                assert!(p.search_task.is_some(), "next-match must race an outstanding query");
                let before = p.full_refreshes;
                let started = Instant::now();
                p.jump_match(1, window, cx);
                let elapsed = started.elapsed();
                if measure {
                    eprintln!(
                        "page find early next-match: {count} outline rows, {elapsed:?} in key handler, {} full refreshes",
                        p.full_refreshes - before
                    );
                }
                assert_eq!(p.full_refreshes, before, "next must not force a synchronous scan");
                assert!(p.search_task.is_some() && p.editing_node().is_none());
                assert!(p.search_field.read(cx).is_focused(window));
            })
        })
        .unwrap();
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert!(p.search_task.is_none());
        assert_eq!(p.model.rows.len(), count / 1024);
        assert!(p.model.rows.iter().enumerate().all(|(i, r)| r.id == NodeId(((i + 1) * 1024) as u128)));
        let first = NodeId(1024);
        let len = p.session.read(cx).ws.tree.node(first).text.len();
        assert_eq!(p.editing_node(), Some(first));
        assert_eq!(p.edit.as_ref().unwrap().sel, len..len);
    });
}

#[gpui::test]
fn page_find_editing_jumps_use_live_sources_and_query_state(cx: &mut TestAppContext) {
    use crate::outline::search_work::LARGE_OUTLINE;
    use flowie_core::{Node, SearchRole, TemplateEntry};
    use flowie_ui::i18n::t;

    fn plans(first_has_note: bool) -> Tree {
        Tree::from_nodes((1..=LARGE_OUTLINE).map(|i| {
            let mut node = Node::new(NodeId(i as u128), ROOT, format!("{i:05}"));
            node.text = format!("复习计划 {i}");
            if i % 4 == 0 {
                node.note = "专项附记".into();
            } else if i == 2 || (first_has_note && i == 1) {
                node.note = "时效".into();
                node.modified = if i == 1 { 0 } else { flowie_core::tree::now_millis() };
            }
            node
        }))
    }

    let session = cx.new(|_| DocumentSession::new(Workspace::new(plans(true)), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    let window = active_find_window(cx);
    let toast = std::rc::Rc::new(std::cell::Cell::new(None));
    let observed = toast.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&page, move |_, event: &crate::page::PageEvent, _| {
            if let crate::page::PageEvent::Toast(text) = event {
                observed.set(Some(text.clone()));
            }
        })
    });
    let search = |cx: &mut TestAppContext, query: &str, edited: Option<NodeId>| {
        page.update(cx, |p, cx| {
            p.set_edit_only(edited.map(|id| Edit::new(Target::Text(id), 0)), cx);
            p.set_query(query.into(), cx);
            assert!(p.search_task.is_some());
        });
        cx.run_until_parked();
    };
    let jump = |cx: &mut TestAppContext, early: bool, id: u128, index: usize, total: usize| {
        let revision = session.read_with(cx, |s, _| s.ws.tree.revision());
        window
            .update(cx, |_, window, cx| {
                page.update(cx, |p, cx| {
                    if early {
                        p.search_for("计划", window, cx);
                    }
                    assert_eq!(p.search_task.is_some(), early);
                    assert!(p.handle_command(&CommandId::new("search.next_match"), &json!({}), window, cx).unwrap());
                    if early {
                        assert!(p.edit.is_none() && p.search_task.is_some());
                    }
                });
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(toast.take(), Some(t!("toast.match", index = index, total = total)));
        page.read_with(cx, |p, cx| {
            assert_eq!(p.editing_node(), Some(NodeId(id)));
            let ws = &p.session.read(cx).ws;
            assert_eq!(ws.tree.revision(), revision);
            assert!(!ws.history.can_undo() && !ws.history.can_redo());
        });
    };

    jump(cx, true, 1, 1, LARGE_OUTLINE);
    jump(cx, false, 2, 2, LARGE_OUTLINE);
    search(cx, "计划 附记", None);
    jump(cx, false, 4, 1, LARGE_OUTLINE / 4);
    search(cx, "时效 changed:1w", None);
    jump(cx, false, 2, 1, 1);
    search(cx, "时效 -changed:1w", None);
    jump(cx, false, 1, 1, 1);

    // Between a mutation and its session event, the installed roles can be stale.
    search(cx, "时效", None);
    session.update(cx, |s, _| {
        let replacement = plans(false);
        assert_eq!(replacement.content_rev(), s.ws.tree.content_rev());
        assert_eq!(replacement.revision(), s.ws.tree.revision());
        assert_ne!(replacement.instance_id(), s.ws.tree.instance_id());
        s.ws.tree = replacement;
    });
    jump(cx, false, 2, 1, 1);
    search(cx, "计划 附记", None);
    session.update(cx, |s, _| {
        s.ws.tree.set_note(NodeId(4), "");
        s.ws.tree.take_journal();
    });
    jump(cx, false, 8, 1, LARGE_OUTLINE / 4 - 1);

    // Preferences can change the parsed query without touching the tree.
    session.update(cx, |s, _| s.templates = vec![TemplateEntry::new(NodeId(3)), TemplateEntry::new(NodeId(9))]);
    search(cx, "is:template", None);
    session.update(cx, |s, _| s.templates.retain(|t| t.id != NodeId(3)));
    jump(cx, false, 9, 1, 1);

    // The mirror's own empty text matches the exclusion; its source does not.
    session.update(cx, |s, _| {
        assert!(s.ws.tree.set_mirror(NodeId(7), NodeId(1)));
        s.ws.tree.set_text(NodeId(9), "目标");
        s.ws.tree.take_journal();
    });
    search(cx, "-计划", None);
    page.read_with(cx, |p, _| assert_eq!(p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [NodeId(7), NodeId(9)]));
    jump(cx, false, 9, 1, 1);

    // A kept editor may match even when the filter hides completed rows.
    session.update(cx, |s, _| {
        s.hide_completed = true;
        s.ws.tree.set_text(NodeId(3), "目标");
        s.ws.tree.set_completed(NodeId(3), true);
        s.ws.tree.take_journal();
    });
    search(cx, "目标", Some(NodeId(3)));
    page.read_with(cx, |p, _| assert_eq!(p.model.rows[0].role, SearchRole::None));
    jump(cx, false, 9, 2, 2);
}

#[gpui::test]
fn page_find_reading_previous_paints_the_far_last_match_and_escape_restores_the_anchor(cx: &mut TestAppContext) {
    use crate::outline::search_work::{large_test_tree, LARGE_OUTLINE};
    use flowie_ui::ui::theme::ActiveTheme;
    use gpui::{px, size, Background, ListOffset};

    let mut tree = large_test_tree();
    let long = "item 这是一行在窗口中换行的大纲条目。".repeat(16);
    for i in (1..LARGE_OUTLINE).step_by(5) {
        tree.set_text(NodeId(i as u128), &long);
    }
    tree.take_journal();
    let last = NodeId(LARGE_OUTLINE as u128);
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.update(|_, app| app.set_reduce_motion(true));
    cx.simulate_resize(size(px(960.), px(640.)));
    cx.run_until_parked();
    page.update(cx, |p, cx| {
        p.set_reading_mode(true, cx);
        p.list.scroll_to(ListOffset { item_ix: super::HEAD + 177, offset_in_item: px(7.) });
        cx.notify();
    });
    cx.run_until_parked();
    let before = page.read_with(cx, |p, _| p.scroll_anchor());
    assert_eq!(before.offset, px(7.));
    page.update_in(cx, |p, window, cx| p.search_for("item", window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert_eq!(p.model.rows.len(), LARGE_OUTLINE);
        assert!(!p.row_on_screen(last));
        assert!(p.handle_command(&CommandId::new("search.prev_match"), &json!({}), window, cx).unwrap());
    });
    // Headless windows only draw when notified. Allow the same settling budget as followed rows.
    for _ in 0..8 {
        page.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    cx.update(|window, app| {
        window.draw(app).clear(app);
        let p = page.read(app);
        assert!(p.edit.is_none() && p.model.block.is_none());
        assert!(p.follow_row.is_none(), "following stops once the row is visible");
        let row = p.row_bounds(last, app).expect("the last match must be laid out");
        let view = p.list.viewport_bounds();
        assert!(row.top() >= view.top() && row.bottom() <= view.bottom(), "last match: {row:?}, viewport: {view:?}");
        let scale = window.scale_factor();
        let y = row.center().y.scale(scale);
        let wash = Background::from(app.theme().colors.editing_bg);
        assert!(window.painted_quads().iter().any(|q| {
            q.background == wash
                && q.bounds.top() <= y
                && q.bounds.bottom() > y
                && q.bounds.size.width >= (row.size.width * 0.9).scale(scale)
        }));
    });
    page.update_in(cx, |p, window, cx| {
        p.jump_match(1, window, cx);
        p.on_user_scroll();
        assert!(p.follow_row.is_none());
        p.jump_match(-1, window, cx);
        p.on_deactivate(window, cx);
        assert!(p.follow_row.is_none());
        p.jump_match(1, window, cx);
        assert!(p.handle_command(&CommandId::new("search.escape"), &json!({}), window, cx).unwrap());
    });
    cx.run_until_parked();
    page.read_with(cx, |p, app| {
        assert!(p.model.query.is_empty() && p.edit.is_none() && p.model.block.is_none());
        assert_eq!(p.scroll_anchor(), before);
        assert!(!session.read(app).ws.history.can_undo());
    });
}

fn page_find_fixture(cx: &mut TestAppContext) -> (Entity<NodePage>, gpui::WindowHandle<Root>) {
    let mut tree = crate::outline::search_work::large_test_tree();
    for id in [3, 7, 9] {
        tree.set_text(NodeId(id), &format!("item needle {id}"));
    }
    tree.take_journal();
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session, config, ROOT, Default::default(), cx));
    let window = active_find_window(cx);
    (page, window)
}

#[gpui::test]
fn page_find_pending_steps_do_not_resume_when_the_window_reactivates(cx: &mut TestAppContext) {
    let tree = crate::outline::search_work::large_test_tree();
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx));
    page.update_in(cx, |_, window, _| window.activate_window());
    cx.run_until_parked();

    page.update_in(cx, |p, window, cx| {
        assert!(window.is_window_active());
        p.search_for("item 3", window, cx);
        p.jump_match(1, window, cx);
        // Simulate a discarded scan. Deactivating a test window can itself
        // drain idle work; retry the same query only after focus comes back.
        drop(p.search_task.take().unwrap());
        assert!(p.pending_find.is_some());
    });
    cx.deactivate_window();
    cx.run_until_parked();
    page.update_in(cx, |p, window, _| {
        assert!(!window.is_window_active() && p.pending_find.is_none());
        window.activate_window();
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(window.is_window_active() && p.search_field.read(cx).is_focused(window));
        p.filter_rows(cx);
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(!p.model.rows.is_empty() && p.edit.is_none() && p.search_field.read(cx).is_focused(window));
        // A fresh key in this same window must still work.
        p.search_for("item 3000", window, cx);
        p.jump_match(1, window, cx);
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, _| {
        assert_eq!(p.editing_node(), Some(NodeId(3000)));
        assert!(p.focus.is_focused(window));
    });
}

#[gpui::test]
fn page_find_pending_shortcuts_preserve_order_in_full_and_narrowed_results(cx: &mut TestAppContext) {
    let (page, window) = page_find_fixture(cx);
    // With no current match, the first direction chooses an endpoint. A net step count is not enough.
    for (base, keys, expected) in
        [("item", "+-", 9), ("absent", "-+", 3), ("item", "++", 7), ("absent", "E+", 7), ("item", "E-", 9), ("absent", "++E", 3)]
    {
        page.update(cx, |p, cx| {
            p.set_edit_only(None, cx);
            p.set_query(base.into(), cx);
        });
        cx.run_until_parked();
        window
            .update(cx, |_, window, cx| {
                page.update(cx, |p, cx| {
                    p.find(window, cx);
                    p.set_query("item needle".into(), cx);
                    assert!(p.search_task.is_some());
                    for key in keys.chars() {
                        if key == 'E' {
                            // TextField's on_submit focuses the page before emitting Submitted.
                            window.focus(&p.focus, cx);
                            p.submit_search(cx);
                        } else {
                            let cmd = if key == '+' { "search.next_match" } else { "search.prev_match" };
                            assert!(p.handle_command(&CommandId::new(cmd), &json!({}), window, cx).unwrap());
                        }
                    }
                    assert_eq!(p.editing_node(), None, "do not act on partial results: {keys}");
                })
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |_, window, cx| {
                let p = page.read(cx);
                assert_eq!(p.editing_node(), Some(NodeId(expected)), "{keys}");
                assert!(p.focus.is_focused(window), "{keys}");
                assert!(!p.session.read(cx).ws.history.can_undo());
            })
            .unwrap();
    }
}

#[gpui::test]
fn page_find_pending_shortcuts_cannot_take_focus_or_edit_after_cancellation(cx: &mut TestAppContext) {
    let (page, window) = page_find_fixture(cx);
    let modal = cx.update(|cx| cx.focus_handle());
    for (change, count) in [("no results", 0), ("new query", 1), ("focus", 3)] {
        window
            .update(cx, |_, window, cx| {
                page.update(cx, |p, cx| {
                    p.find(window, cx);
                    p.set_query(if change == "no results" { "absent" } else { "needle" }.into(), cx);
                    assert!(p.search_task.is_some());
                    p.jump_match(1, window, cx);
                    match change {
                        "new query" => p.set_query("needle 3".into(), cx),
                        "focus" => window.focus(&modal, cx),
                        _ => {}
                    }
                })
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |_, window, cx| {
                let p = page.read(cx);
                assert_eq!(p.model.rows.len(), count, "{change}");
                assert_eq!(p.editing_node(), None, "{change}");
                let retained = if change == "focus" { modal.is_focused(window) } else { p.search_field.read(cx).is_focused(window) };
                assert!(retained, "{change}");
            })
            .unwrap();
    }
}

#[gpui::test]
fn page_find_pending_next_does_not_cross_a_tree_replacement_with_the_same_revision(cx: &mut TestAppContext) {
    let (page, window) = page_find_fixture(cx);
    let mut replacement = crate::outline::search_work::large_test_tree();
    for id in [4, 6, 8] {
        replacement.set_text(NodeId(id), "item needle");
    }
    window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.find(window, cx);
                p.set_query("needle".into(), cx);
                p.jump_match(1, window, cx);
                // No WorkspaceChanged event. Rescan as for Enter, but don't carry a relative step into a different tree.
                p.session.update(cx, |s, _| {
                    assert_eq!(replacement.revision(), s.ws.tree.revision());
                    assert_ne!(replacement.instance_id(), s.ws.tree.instance_id());
                    s.ws.tree = replacement;
                });
            })
        })
        .unwrap();
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [NodeId(4), NodeId(6), NodeId(8)]);
        assert_eq!(p.editing_node(), None);
    });
}

#[gpui::test]
fn page_find_pending_reading_next_twice_visits_only_the_second_match(cx: &mut TestAppContext) {
    use flowie_ui::ui::anim::Channel;

    let (page, window) = page_find_fixture(cx);
    window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.set_reading_mode(true, cx);
                p.search_for("needle", window, cx);
                let before = p.full_refreshes;
                for _ in 0..2 {
                    assert!(p.handle_command(&CommandId::new("search.next_match"), &json!({}), window, cx).unwrap());
                }
                assert_eq!(p.full_refreshes, before);
                assert!(p.search_task.is_some() && p.search_field.read(cx).is_focused(window));
            })
        })
        .unwrap();
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert!(p.edit.is_none() && p.model.block.is_none());
        let flashes = [3, 7, 9].map(|id| p.anims.t(NodeId(id), Channel::Flash).is_some());
        assert_eq!(flashes, [false, true, false]);
    });
}

#[gpui::test]
fn page_find_pending_steps_do_not_override_a_new_selection_or_page(cx: &mut TestAppContext) {
    let (page, window) = page_find_fixture(cx);
    for change in ["field", "editor", "reading", "leave", "repeat query", "zoom"] {
        window
            .update(cx, |_, window, cx| {
                page.update(cx, |p, cx| {
                    p.set_edit_only(None, cx);
                    p.set_query(String::new(), cx);
                    p.search_for("needle", window, cx);
                    assert!(p.search_task.is_some());
                    p.jump_match(1, window, cx);
                    match change {
                        "field" => p.search_field.update(cx, |f, cx| f.select_all_text(cx)),
                        "editor" => {
                            window.focus(&p.focus, cx);
                            p.submit_search(cx);
                            p.jump_match(1, window, cx);
                            p.begin_edit(Target::Text(NodeId(9)), 1, false, cx);
                        }
                        "reading" => {
                            p.set_reading_mode(true, cx);
                            p.set_reading_mode(false, cx);
                        }
                        "leave" => p.on_deactivate(window, cx),
                        "repeat query" => {
                            p.set_query("needle 7".into(), cx);
                            p.set_query("needle".into(), cx);
                        }
                        _ => p.prepare_zoom(NodeId(7), cx),
                    }
                })
            })
            .unwrap();
        cx.run_until_parked();
        page.read_with(cx, |p, cx| {
            if change == "editor" {
                assert_eq!(p.editing_node(), Some(NodeId(9)));
                assert_eq!(p.edit.as_ref().unwrap().sel, 1..1);
            } else {
                assert_eq!(p.editing_node(), None, "{change}");
            }
            if change == "field" {
                assert_eq!(p.search_field.read(cx).selection(), 0..6);
            }
            assert!(!p.session.read(cx).ws.history.can_undo());
        });
    }
}

#[test]
fn page_find_pending_compression_agrees_with_each_key_even_when_enter_has_no_target() {
    use super::navigation::FindKeys;

    let id = |index: usize| NodeId(index as u128);
    // A cursor equal to n is present but outside the live set. The displayed
    // first Match and the editor's live source-text matches can differ.
    for len in 1..=4 {
        for word in 0..3_usize.pow(len) {
            let keys: Vec<_> = (0..len).map(|i| b"+-E"[word / 3_usize.pow(i) % 3]).collect();
            let mut pending = FindKeys::default();
            for &key in &keys {
                if key == b'E' {
                    pending.submit();
                } else {
                    pending.step(key == b'+');
                }
            }
            for n in 0..=8 {
                let cases = std::iter::once(None).chain((0..=n).map(Some));
                for current in cases.clone() {
                    for enter in cases.clone() {
                        let mut expected = current;
                        let mut position = None;
                        for &key in &keys {
                            expected = match key {
                                b'E' => enter.or(expected),
                                _ if n == 0 => expected,
                                b'+' => Some(expected.filter(|&i| i < n).map_or(0, |i| (i + 1) % n)),
                                _ => Some(expected.filter(|&i| i < n).map_or(n - 1, |i| (i + n - 1) % n)),
                            };
                            if key == b'E' && enter.is_some() {
                                position = None;
                            } else if key != b'E' && n > 0 {
                                position = expected.map(|i| (i + 1, n));
                            }
                        }
                        let target = pending.resolve(current.map(id), enter.map(id), || (0..n).map(id));
                        let got = target.as_ref().map(|hit| hit.id.0 as usize).or(current);
                        assert_eq!(target.and_then(|hit| hit.position), position);
                        assert_eq!(got, expected, "keys={keys:?} n={n} current={current:?} enter={enter:?}");
                    }
                }
            }
        }
    }
}

/// The 1.1.5 crash: undo the step that created the page you are zoomed into and editing in.
#[gpui::test]
fn undoing_the_zoomed_page_returns_home_without_crashing(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.edit(cx, Target::Text(h.a), 2..5);

    h.command(cx, "edit.undo");
    cx.update(|cx| Harness::query_like_menus(h.page.read(cx), h.session.read(cx), cx));
    cx.run_until_parked();

    h.page.read_with(cx, |p, cx| {
        assert_eq!(p.model.zoom, ROOT);
        assert!(p.edit.is_none());
        assert_eq!(h.session.read(cx).editing_node(), None);
        assert!(p.model.rows.iter().all(|r| r.id != h.a), "rows no longer list removed bullets");
    });

    h.command(cx, "edit.redo");
    cx.run_until_parked();
    assert!(h.session.read_with(cx, |s, _| s.ws.tree.contains(h.zoomed)));
}

/// Menus and the title are read in the same update as the undo, before the page has heard
/// about it: queries must tolerate the stale ids rather than panic. Covers the edit-only and the
/// block-selection paths of `targets()`.
#[gpui::test]
fn queries_between_an_undo_and_its_event_do_not_panic(cx: &mut TestAppContext) {
    for with_block in [false, true] {
        let h = Harness::new(cx);
        h.edit(cx, Target::Text(h.a), 0..0);
        if with_block {
            h.page.update(cx, |p, _| p.model.block = Some(BlockSel { anchor: h.a, head: h.b }));
        }

        cx.update(|cx| {
            h.session.update(cx, |s, cx| s.undo(cx));
            Harness::query_like_menus(h.page.read(cx), h.session.read(cx), cx);
        });
        cx.run_until_parked();
        h.page.read_with(cx, |p, _| {
            assert_eq!(p.model.zoom, ROOT);
            assert!(p.model.block.is_none() && p.edit.is_none());
        });
    }
}

/// An outside change (an agent, sync) removing selected bullets and then the zoomed page.
#[gpui::test]
fn outside_removals_clear_the_selection_and_then_the_zoom(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.page.update(cx, |p, _| p.model.block = Some(BlockSel { anchor: h.a, head: h.b }));

    h.session.update(cx, |s, cx| {
        s.ws.tree.trash(h.b);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, _| {
        assert!(p.model.block.is_none());
        assert_eq!(p.model.zoom, h.zoomed);
    });

    h.edit(cx, Target::Text(h.a), 1..1);
    h.session.update(cx, |s, cx| {
        s.ws.tree.trash(h.zoomed);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, cx| {
        assert_eq!(p.model.zoom, ROOT);
        assert!(p.edit.is_none());
        assert_eq!(h.session.read(cx).editing_node(), None);
    });
}

/// Shortening the edited text elsewhere keeps the caret inside it, on a char boundary.
#[gpui::test]
fn an_outside_edit_clamps_the_caret(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.edit(cx, Target::Text(h.a), 9..13);
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, "hé");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, _| assert_eq!(p.edit.as_ref().map(|e| e.sel.clone()), Some(3..3)));
}

/// The page applies its own undo at once and skips the session's event for it; an undo the
/// page did not run (another caller) still reaches it.
#[gpui::test]
fn history_events_apply_once_each(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.command(cx, "edit.undo");
    cx.run_until_parked();
    let seen = h.page.read_with(cx, |p, _| p.history_seen);
    assert_eq!(seen, h.session.read_with(cx, |s, _| s.history_seq()));

    h.session.update(cx, |s, cx| s.redo(cx));
    cx.run_until_parked();
    h.page.read_with(cx, |p, cx| {
        assert_eq!(p.history_seen, h.session.read(cx).history_seq());
        assert_eq!(p.history_seen, seen + 1);
    });
}

const MORE_DEPTH: &str = "outline.expand_one_level";
const LESS_DEPTH: &str = "outline.collapse_one_level";

#[gpui::test]
fn page_depth_step_walks_ragged_branches_without_a_depth_cap_or_hidden_undo(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (child, grandchild, leaf, side, outside) = h.session.update(cx, |s, cx| {
        let t = &mut s.ws.tree;
        let child = t.create_at(h.a, 0, "child");
        let grandchild = t.create_at(child, 0, "grandchild");
        let leaf = t.create_at(grandchild, 0, "leaf");
        let side = t.create_at(h.b, 0, "shallow sibling");
        let outside = t.create_at(ROOT, 1, "other page");
        t.create_at(outside, 0, "out of scope");
        // Stale open flags under a manually folded branch must not reveal three levels at once.
        t.set_collapsed(h.a, true);
        t.set_collapsed(outside, true);
        s.commit_structure(None, None, None, false, false, cx);
        (child, grandchild, leaf, side, outside)
    });
    cx.run_until_parked();
    let rows = |cx: &mut TestAppContext| h.page.read_with(cx, |p, _| p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>());
    let rev = |cx: &mut TestAppContext| h.session.read_with(cx, |s, _| s.ws.tree.revision());
    h.edit(cx, Target::Text(h.b), 1..4);
    h.page.update(cx, |p, _| p.edit.as_mut().unwrap().reversed = true);
    h.command(cx, MORE_DEPTH);
    assert_eq!(rows(cx), [h.a, child, h.b, side]);
    h.command(cx, MORE_DEPTH);
    assert_eq!(rows(cx), [h.a, child, grandchild, h.b, side]);
    h.command(cx, MORE_DEPTH);
    assert_eq!(rows(cx), [h.a, child, grandchild, leaf, h.b, side]);
    let full = rev(cx);
    h.command(cx, MORE_DEPTH);
    assert_eq!(rev(cx), full);
    h.command(cx, LESS_DEPTH);
    assert_eq!(rows(cx), [h.a, child, grandchild, h.b, side]);
    h.page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().unwrap();
        assert_eq!((e.target, e.sel.clone(), e.reversed), (Target::Text(h.b), 1..4, true));
    });
    h.command(cx, LESS_DEPTH);
    h.command(cx, LESS_DEPTH);
    assert_eq!(rows(cx), [h.a, h.b]);
    let folded = rev(cx);
    h.command(cx, LESS_DEPTH);
    assert_eq!(rev(cx), folded);
    h.command(cx, "edit.undo");
    assert_eq!(rows(cx), [h.a, child, h.b, side], "one undo restores both branches");
    h.command(cx, "edit.redo");
    assert_eq!(rows(cx), [h.a, h.b]);
    h.session.read_with(cx, |s, _| assert!(s.ws.tree.node(outside).collapsed));
}

#[gpui::test]
fn page_depth_step_excludes_filtered_and_hidden_branches_and_does_not_write_through_mirrors(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (source, child, mirror, hidden) = h.session.update(cx, |s, cx| {
        s.hide_completed = true;
        let t = &mut s.ws.tree;
        let source = t.create_at(ROOT, 1, "external source");
        let child = t.create_at(source, 0, "source child");
        t.create_at(child, 0, "source grandchild");
        let mirror = t.create_mirror(source, h.zoomed, 2).unwrap();
        t.set_collapsed(mirror, true);
        let hidden = t.create_at(h.a, 0, "completed branch");
        t.create_at(hidden, 0, "not shown");
        t.set_completed(hidden, true);
        t.set_collapsed(h.a, true);
        t.set_completed(h.b, true);
        t.create_at(h.b, 0, "more hidden work");
        s.commit_structure(None, None, None, false, false, cx);
        (source, child, mirror, hidden)
    });
    cx.run_until_parked();
    h.command(cx, MORE_DEPTH);
    h.page.read_with(cx, |p, _| assert_eq!(p.model.virtual_rows.len(), 2));
    h.command(cx, LESS_DEPTH);
    h.session.read_with(cx, |s, _| {
        let tree = &s.ws.tree;
        assert!(tree.node(mirror).collapsed && tree.node(h.a).collapsed);
        for id in [source, child, hidden, h.b] {
            assert!(!tree.node(id).collapsed, "must not rewrite {id}");
        }
    });
    h.page.update(cx, |p, cx| p.set_query("external".into(), cx));
    cx.run_until_parked();
    let rev = h.session.read_with(cx, |s, _| s.ws.tree.revision());
    for command in [MORE_DEPTH, LESS_DEPTH] {
        h.page.read_with(cx, |p, cx| assert!(!p.command_state(&CommandId::new(command), &json!({}), cx).enabled));
        h.command(cx, command);
    }
    h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.revision(), rev));
}

#[gpui::test]
fn page_depth_step_keeps_the_edit_on_a_visible_parent_and_never_cancels_a_draft(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let child = h.session.update(cx, |s, cx| {
        let child = s.ws.tree.create_at(h.a, 0, "ab $x$");
        s.commit_structure(None, None, None, false, false, cx);
        child
    });
    cx.run_until_parked();
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                let target = Target::Text(child);
                p.start_edit(target, 0, window, cx);
                p.replace_and_mark_text_in_range(None, "zhong", None, window, cx);
                let less = CommandId::new(LESS_DEPTH);
                assert!(!p.command_state(&less, &json!({}), cx).enabled);
                p.handle_command(&less, &json!({}), window, cx).unwrap();
                assert!(p.is_composing());
                assert_eq!(p.edit_text(cx), "zhongab $x$");
                p.cancel_composition(Some(window), cx);
                p.start_edit(target, 3, window, cx);
                p.open_math_bar(p.capsule_for_raw(target, 3, cx).unwrap(), window, cx);
                p.math_bar.as_ref().unwrap().field.clone().update(cx, |f, cx| f.select_all_text(cx));
                p.replace_text_in_range(None, "y", window, cx);
                assert!(!p.command_state(&less, &json!({}), cx).enabled);
                p.handle_command(&less, &json!({}), window, cx).unwrap();
                assert_eq!(p.math_bar.as_ref().unwrap().field.read(cx).text(), "y");
                assert!(p.model.row_index(child).is_some());
                assert!(p.cancel_math_bar(window, cx));
                p.start_edit(target, 1, window, cx);
            });
        })
        .unwrap();
    h.command(cx, LESS_DEPTH);
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.editing_node(), Some(h.a));
        assert!(p.model.row_index(child).is_none());
    });
    h.command(cx, "edit.undo");
    h.page.read_with(cx, |p, _| assert_eq!(p.editing_node(), Some(child)));
    h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.content(child).text, "ab $x$"));
}

#[gpui::test]
fn page_depth_step_reads_the_live_page_in_reading_mode_not_a_stale_snapshot(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.command(cx, "outline.reading_mode");
    h.window
        .update(cx, |_, window, cx| {
            let moved = h.session.update(cx, |s, cx| {
                let t = &mut s.ws.tree;
                let moved = t.create_at(h.zoomed, 0, "just added");
                t.create_at(moved, 0, "child");
                t.set_collapsed(moved, true);
                s.commit_structure(None, None, None, false, false, cx);
                moved
            });
            h.page.update(cx, |p, cx| {
                let more = CommandId::new(MORE_DEPTH);
                assert!(p.command_state(&more, &json!({}), cx).enabled);
                p.handle_command(&more, &json!({}), window, cx).unwrap();
                assert!(!h.session.read(cx).ws.tree.node(moved).collapsed);
                assert!(p.edit.is_none());
            });
        })
        .unwrap();
    cx.run_until_parked();
    h.page.read_with(cx, |p, _| assert_eq!(p.model.rows.len(), 4));
}

#[gpui::test]
fn page_depth_step_undo_recovers_the_right_mirror_occurrence_not_its_source_page(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (source, child, second) = h.session.update(cx, |s, cx| {
        let source = s.ws.tree.create_at(ROOT, 1, "external source");
        let child = s.ws.tree.create_at(source, 0, "shared");
        s.ws.tree.set_note(child, "abc");
        s.ws.tree.create_mirror(source, h.zoomed, 2).unwrap();
        let second = s.ws.tree.create_mirror(source, h.zoomed, 3).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (source, child, second)
    });
    cx.run_until_parked();
    let occurrence = flowie_core::tree::virtual_id(second, child);
    h.edit(cx, Target::Note(occurrence), 2..2);
    for (command, expected) in [
        (LESS_DEPTH, flowie_core::Caret::text(second, "external source".len())),
        ("edit.undo", flowie_core::Caret::note(occurrence, 2)),
        ("edit.redo", flowie_core::Caret::text(second, "external source".len())),
    ] {
        h.command(cx, command);
        cx.run_until_parked();
        h.page.read_with(cx, |p, cx| {
            assert_eq!(p.model.zoom, h.zoomed, "{command} jumped to the source");
            assert_eq!(p.caret(), Some(expected), "{command} lost the selected occurrence");
            assert!(p.model.row_index(expected.node).is_some());
            assert!(!h.session.read(cx).ws.tree.node(source).collapsed);
        });
    }
}

#[gpui::test]
fn page_depth_step_keeps_block_direction_and_does_not_fall_back_to_home_on_a_stale_zoom(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (child, outside) = h.session.update(cx, |s, cx| {
        let child = s.ws.tree.create_at(h.a, 0, "inside");
        let outside = s.ws.tree.create_at(ROOT, 1, "another page");
        s.ws.tree.create_at(outside, 0, "outside");
        s.commit_structure(None, None, None, false, false, cx);
        (child, outside)
    });
    cx.run_until_parked();
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: h.b, head: child }), cx));
    h.command(cx, LESS_DEPTH);
    h.page.read_with(cx, |p, _| {
        let block = p.model.block.expect("preserve the range on visible rows");
        assert_eq!((block.anchor, block.head), (h.b, h.a));
    });
    h.window
        .update(cx, |_, window, cx| {
            h.session.update(cx, |s, cx| {
                s.ws.tree.trash(h.zoomed);
                s.commit_structure(None, None, None, false, false, cx);
            });
            h.page.update(cx, |p, cx| {
                let less = CommandId::new(LESS_DEPTH);
                assert!(!p.command_state(&less, &json!({}), cx).enabled);
                p.handle_command(&less, &json!({}), window, cx).unwrap();
            });
        })
        .unwrap();
    cx.run_until_parked();
    h.session.read_with(cx, |s, _| assert!(!s.ws.tree.node(outside).collapsed));
}

#[gpui::test]
fn page_depth_step_follows_the_selected_occurrence_when_the_source_is_on_the_same_page(cx: &mut TestAppContext) {
    use flowie_core::tree::virtual_id;
    let h = Harness::new(cx);
    let (middle, leaf, second) = h.session.update(cx, |s, cx| {
        let middle = s.ws.tree.create_at(h.a, 0, "middle");
        let leaf = s.ws.tree.create_at(middle, 0, "leaf");
        s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
        let second = s.ws.tree.create_mirror(h.a, h.zoomed, 3).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (middle, leaf, second)
    });
    cx.run_until_parked();
    let middle_row = virtual_id(second, middle);
    let leaf_row = virtual_id(middle_row, leaf);
    h.edit(cx, Target::Text(leaf_row), 1..1);
    for (command, expected) in [(LESS_DEPTH, middle_row), ("edit.undo", leaf_row), ("edit.redo", middle_row)] {
        h.command(cx, command);
        cx.run_until_parked();
        h.page.read_with(cx, |p, _| {
            assert_eq!(p.editing_node(), Some(expected), "{command} must keep the second occurrence");
            assert!(p.model.row_index(expected).is_some());
        });
    }
}

#[gpui::test]
fn page_depth_step_opening_a_source_does_not_hide_an_already_visible_mirrored_edit(cx: &mut TestAppContext) {
    use flowie_core::tree::virtual_id;
    let h = Harness::new(cx);
    let occurrence = h.session.update(cx, |s, cx| {
        let middle = s.ws.tree.create_at(h.a, 0, "middle");
        let leaf = s.ws.tree.create_at(middle, 0, "leaf");
        let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
        s.ws.tree.set_collapsed(h.a, true);
        s.commit_structure(None, None, None, false, false, cx);
        virtual_id(virtual_id(mirror, middle), leaf)
    });
    cx.run_until_parked();
    h.edit(cx, Target::Text(occurrence), 1..3);
    h.command(cx, MORE_DEPTH);
    h.page.read_with(cx, |p, cx| {
        assert!(!h.session.read(cx).ws.tree.node(h.a).collapsed);
        assert!(p.model.row_index(occurrence).is_some(), "opening the source hid its projected leaf");
        assert_eq!(p.editing_node(), Some(occurrence));
        assert_eq!(p.edit.as_ref().unwrap().sel, 1..3);
    });
}

#[gpui::test]
fn folding_selected_subtrees_refreshes_each_page_once(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let other = cx.new(|cx| NodePage::new(h.session.clone(), h.page.read(cx).config.clone(), h.zoomed, Default::default(), cx));
    let kids = h.session.update(cx, |s, cx| {
        let kids = [h.a, h.b].map(|id| s.ws.tree.create_at(id, 0, "child"));
        s.commit_structure(None, None, None, false, false, cx);
        kids
    });
    cx.run_until_parked();
    let before = [h.page.clone(), other.clone()].map(|p| p.read_with(cx, |p, _| p.model.rows_gen));
    h.page.update(cx, |p, cx| p.show_subtree_levels(&[h.a], 1, cx));
    cx.run_until_parked();
    for (p, old) in [h.page.clone(), other].into_iter().zip(before) {
        p.read_with(cx, |p, _| {
            assert_eq!(p.model.rows_gen, old + 1);
            assert!(p.model.row_index(kids[0]).is_none() && p.model.row_index(kids[1]).is_some());
        });
    }
    h.command(cx, "edit.undo");
    assert!(h.page.read_with(cx, |p, _| p.model.row_index(kids[0]).is_some()));
}

/// Rows that only change depth or keep their place are not drawn as new, and stay selected.
#[gpui::test]
fn indenting_or_folding_several_rows_keeps_them_in_place(cx: &mut TestAppContext) {
    use flowie_ui::ui::anim::Channel;

    let h = Harness::new(cx);
    let kids: Vec<NodeId> = h.session.update(cx, |s, cx| {
        let kids = (2..6).map(|at| s.ws.tree.create_at(h.zoomed, at, "row")).collect();
        s.commit_structure(None, None, None, false, false, cx);
        kids
    });
    cx.run_until_parked();
    h.page.update(cx, |p, _| p.anims = Default::default());
    let entering = |cx: &mut TestAppContext| {
        h.page.read_with(cx, |p, _| p.model.rows.iter().filter(|r| p.anims.t(r.id, Channel::Enter).is_some()).count())
    };
    let parents = |cx: &mut TestAppContext| h.session.read_with(cx, |s, _| kids.iter().map(|&k| s.ws.tree.parent(k)).collect::<Vec<_>>());

    let block = BlockSel { anchor: kids[0], head: kids[3] };
    h.page.update(cx, |p, cx| {
        p.set_edit_only(None, cx);
        p.model.block = Some(block);
    });
    for (command, parent) in [("edit.indent", h.b), ("edit.outdent", h.zoomed)] {
        h.command(cx, command);
        assert_eq!(parents(cx), [parent; 4], "{command}");
        assert_eq!(entering(cx), 0, "{command} drew moved rows as new");
        h.page.read_with(cx, |p, _| {
            assert!(p.model.block.is_some_and(|b| (b.anchor, b.head) == (kids[0], kids[3])), "{command} lost the selection")
        });
    }

    // Each row holds a child: fold and open them all at once.
    let leaves: Vec<NodeId> = h.session.update(cx, |s, cx| {
        let leaves = kids.iter().map(|&k| s.ws.tree.create_at(k, 0, "leaf")).collect();
        s.commit_structure(None, None, None, false, false, cx);
        leaves
    });
    cx.run_until_parked();
    h.page.update(cx, |p, cx| {
        p.anims = Default::default();
        p.show_levels(1, cx);
        assert!(p.model.row_index(leaves[0]).is_none());
    });
    assert_eq!(entering(cx), 0, "folding drew the parents as new");
    h.page.update(cx, |p, cx| p.show_levels(2, cx));
    h.page.read_with(cx, |p, _| {
        for (&kid, &leaf) in kids.iter().zip(&leaves) {
            assert!(p.anims.t(kid, Channel::Enter).is_none() && p.anims.t(leaf, Channel::Enter).is_some());
        }
    });
}

#[gpui::test]
fn showing_fewer_levels_moves_a_hidden_caret_or_selection_to_the_visible_parent(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (middle, leaf) = h.session.update(cx, |s, cx| {
        let middle = s.ws.tree.create_at(h.a, 0, "middle");
        let leaf = s.ws.tree.create_at(middle, 0, "leaf");
        s.commit_structure(None, None, None, false, false, cx);
        (middle, leaf)
    });
    cx.run_until_parked();
    h.edit(cx, Target::Text(leaf), 1..1);
    h.page.update(cx, |p, cx| p.show_levels(1, cx));
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.editing_node(), Some(h.a), "two levels up, not the middle row that is hidden too");
        assert_eq!(p.edit.as_ref().unwrap().sel, 13..13);
    });
    h.command(cx, "edit.undo");
    assert_eq!(h.page.read_with(cx, |p, _| p.editing_node()), Some(leaf));

    h.page.update(cx, |p, cx| {
        p.set_edit_only(None, cx);
        p.model.block = Some(BlockSel { anchor: middle, head: h.b });
        p.show_levels(1, cx);
        assert!(p.model.block.is_some_and(|b| (b.anchor, b.head) == (h.a, h.b)));
    });
}

#[gpui::test]
fn a_tall_page_title_stays_visible_until_its_last_line(cx: &mut TestAppContext) {
    use gpui::{px, size, ListOffset};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let zoomed = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, &"a long bullet ".repeat(200));
        for i in 0..80 {
            s.ws.tree.create_at(zoomed, i, "row");
        }
        s.commit_structure(None, None, None, false, false, cx);
        zoomed
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, zoomed, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();
    let mut fade_at = |top: f32| {
        page.update(cx, |p, cx| {
            p.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(top) });
            cx.notify();
        });
        cx.run_until_parked();
        cx.background_executor.advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        page.read_with(cx, |p, cx| (p.title_collapse(cx), p.scroll_px(cx), p.heights.item_span(0).unwrap().1))
    };
    let (fade, at, height) = fade_at(30.);
    assert!(height > 600., "the title wraps: {height}");
    assert_eq!((fade, at), (0., 30.), "a small scroll neither fades nor snaps it");
    assert_eq!(fade_at(height - 120.).0, 0.);
    assert_eq!(fade_at(height - 2.).0, 1.);
}

/// "Move to → new page" creates the page only when something moves into it, and the page plus
/// the move are one undo step.
#[gpui::test]
fn move_to_a_new_page_is_one_step_or_nothing(cx: &mut TestAppContext) {
    use super::structure::MoveTarget;

    let h = Harness::new(cx);
    let home = |cx: &mut TestAppContext| h.session.read_with(cx, |s, _| s.ws.tree.children(ROOT).to_vec());
    let before = home(cx);

    // A bullet that is gone can't move: no page appears and nothing waits in the journal.
    let gone = h.session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(h.zoomed, 2, "gone");
        s.commit_structure(None, None, None, false, false, cx);
        s.ws.tree.delete(id);
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    let moved = h.page.update(cx, |p, cx| p.move_nodes_to(&[gone], MoveTarget::NewPage("Inbox".into()), cx));
    assert_eq!(moved, 0);
    assert_eq!(home(cx), before);
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.journal_mark()), 0);

    let moved = h.page.update(cx, |p, cx| p.move_nodes_to(&[h.a], MoveTarget::NewPage("Inbox".into()), cx));
    cx.run_until_parked();
    assert_eq!(moved, 1);
    let inbox = *home(cx).last().unwrap();
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(inbox).text, "Inbox");
        assert_eq!(s.ws.tree.parent(h.a), inbox);
    });

    h.session.update(cx, |s, cx| s.undo(cx));
    cx.run_until_parked();
    assert_eq!(home(cx), before);
    h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.parent(h.a), h.zoomed));
}

/// Menu checkmarks come from a cache of the targets; it must follow tree edits, the block
/// selection and the edited bullet without the page refreshing.
#[gpui::test]
fn menu_checkmarks_follow_the_tree_and_the_selection(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let h1 = |cx: &mut TestAppContext| {
        h.page.read_with(cx, |p, cx| p.command_state(&CommandId::new("format.block_kind"), &json!({ "kind": "h1" }), cx).checked)
    };
    let red = |cx: &mut TestAppContext| {
        h.page.read_with(cx, |p, cx| p.command_state(&CommandId::new("format.color"), &json!({ "color": "red" }), cx).checked)
    };

    h.page.update(cx, |p, _| p.model.block = Some(BlockSel { anchor: h.a, head: h.b }));
    assert!(!h1(cx));
    h.session.update(cx, |s, _| s.ws.tree.set_kind(h.a, flowie_core::BlockKind::H1));
    assert!(!h1(cx), "only one of the two selected bullets is a heading");
    h.session.update(cx, |s, _| s.ws.tree.set_kind(h.b, flowie_core::BlockKind::H1));
    assert!(h1(cx), "a tree edit alone refreshes the cached answer");

    h.page.update(cx, |p, _| p.model.block = Some(BlockSel { anchor: h.a, head: h.a }));
    assert!(h1(cx));
    assert!(!red(cx));
    h.session.update(cx, |s, _| s.ws.tree.set_text(h.a, "{red}all red{/}"));
    assert!(red(cx));
    h.session.update(cx, |s, _| s.ws.tree.set_text(h.a, "{red}half{/} plain"));
    assert!(!red(cx), "partly colored text is not checked");

    // From a block selection to editing `b`: the target follows the edit.
    h.page.update(cx, |p, _| p.model.block = None);
    h.session.update(cx, |s, _| s.ws.tree.set_kind(h.b, flowie_core::BlockKind::Bullet));
    h.edit(cx, Target::Text(h.b), 0..0);
    assert_eq!(h.page.read_with(cx, |p, cx| p.targets(cx)), vec![h.b]);
    assert!(!h1(cx));
}

#[gpui::test]
fn typing_in_one_row_leaves_other_row_heights_and_scroll_alone(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let kids: Vec<NodeId> = h.session.update(cx, |s, cx| {
        let kids = (0..200).map(|i| s.ws.tree.create_at(h.zoomed, 2 + i, &format!("row {i}"))).collect();
        s.commit_structure(None, None, None, false, false, cx);
        kids
    });
    h.page.update(cx, |p, cx| p.refresh(true, cx));
    let sync = |cx: &mut TestAppContext| {
        let page = h.page.clone();
        h.window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.sync_heights(600., window, cx))).unwrap();
    };
    sync(cx);
    let cached = |cx: &mut TestAppContext, id: NodeId| h.page.read_with(cx, |p, _| p.heights.cached_height(id, 0));
    let total =
        |cx: &mut TestAppContext| h.page.read_with(cx, |p, _| p.heights.item_span(p.model.display.len() + super::HEAD).map(|(top, _)| top));
    let before_other = cached(cx, kids[150]);
    let before_total = total(cx);
    assert!(before_other.is_some());
    let scroll = h.page.update(cx, |p, _| {
        p.list.scroll_to(gpui::ListOffset { item_ix: 100, offset_in_item: gpui::px(3.) });
        p.list.logical_scroll_top()
    });

    // Typing a long, wrapping line into row 10 only changes that row's height.
    let long = "word ".repeat(200);
    h.session.update(cx, |s, _| s.ws.tree.set_text(kids[10], &long));
    h.page.update(cx, |p, cx| p.commit_typing(kids[10], None, cx));
    assert!(h.page.read_with(cx, |p, _| !p.heights.dirty), "typing must not invalidate the whole table");
    sync(cx);

    assert_eq!(cached(cx, kids[150]), before_other);
    assert!(cached(cx, kids[10]).unwrap() > 100., "the typed row was re-predicted");
    assert!(total(cx).unwrap() > before_total.unwrap());
    let after = h.page.update(cx, |p, _| p.list.logical_scroll_top());
    assert_eq!((after.item_ix, after.offset_in_item), (scroll.item_ix, scroll.offset_in_item));
}

#[gpui::test]
fn editing_keeps_all_inline_markup_and_links_folded_across_caret_motion(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let raw = "see **bold** and [docs](https://example.com/guide) end";
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, raw);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();

    let folded_len = "see bold and docs end".len();
    // Caret at start, before/inside link, and at end: bold markers and external link URL stay hidden.
    h.edit(cx, Target::Text(h.a), 0..0);
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), folded_len);

    let link_start = raw.find("[docs]").unwrap();
    h.edit(cx, Target::Text(h.a), link_start - 1..link_start - 1);
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), folded_len);
    h.command(cx, "edit.right");
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), folded_len);

    // Word-left from line end skips the hidden URL cleanly to `link_start`.
    h.edit(cx, Target::Text(h.a), raw.len()..raw.len());
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), folded_len);
    h.command(cx, "edit.word_left"); // before "end"
    h.command(cx, "edit.word_left"); // skips folded external link to link_start
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.edit.as_ref().map(|e| e.sel.clone()), Some(link_start..link_start));
    });

    // Inserting a markdown link keeps the rendered label folded while preserving raw `[docs](https://)`.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, "read docs");
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.edit(cx, Target::Text(h.a), 5..9);
    h.page.update(cx, |p, cx| p.insert_markdown_link(cx));
    h.page.read_with(cx, |p, cx| {
        let text = p.edit_text(cx);
        assert_eq!(text, "read [docs](https://)");
        assert_eq!(p.edit_map(cx).to_display(text.len()), "read docs".len());
    });
}

#[gpui::test]
fn backspace_at_folded_external_link_outer_edge_deletes_label_glyphs_and_cleans_empty_link(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let raw = "and [go](https://example.com) end";
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, raw);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    let link_end = raw.find(" end").unwrap();
    h.edit(cx, Target::Text(h.a), link_end..link_end);
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), "and go end".len());

    // First Backspace skips the hidden `](https://example.com)` suffix and removes `'o'`;
    // second Backspace removes `'g'` and drops the emptied `[](https://example.com)` wrapper.
    h.command(cx, "edit.backspace");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.a).text.clone()), "and [g](https://example.com) end");
    h.command(cx, "edit.backspace");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.a).text.clone()), "and  end");
}

#[test]
fn double_click_beside_markup_selects_the_wrapped_word() {
    use super::editor_view::word_range;
    let raw = "see **bold** end";
    assert_eq!(word_range(raw, 4), 6..10);
    assert_eq!(word_range(raw, 5), 6..10);
    assert_eq!(word_range(raw, 12), 6..10);
    assert_eq!(word_range(raw, 1), 0..3);
    assert_eq!(word_range("{red}co{/}", 0), 5..7);
    assert_eq!(word_range("a +++ b", 3), 2..3);
}

#[gpui::test]
fn pasting_multiline_code_into_code_block_stays_in_one_node(cx: &mut TestAppContext) {
    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    let child = h.session.update(cx, |s, cx| {
        s.ws.tree.set_kind(h.a, flowie_core::BlockKind::Code);
        s.ws.tree.set_text(h.a, "x;");
        s.ws.tree.set_note(h.a, "existing note");
        let child = s.ws.tree.create_at(h.a, 0, "existing child");
        s.commit_structure(None, None, None, false, false, cx);
        child
    });
    cx.run_until_parked();
    h.edit(cx, Target::Text(h.a), 0..0);
    h.page.update(cx, |p, cx| p.replace_edit_text(0..0, "é = ", false, cx));
    let start = "é = ".len();
    h.edit(cx, Target::Text(h.a), start..start + 1);

    let code = "{\r\n\t# comment  \r\n\r    - α\n}";
    let item = gpui::ClipboardItem::new_string(format!("{code}\r\n"));
    h.page.update(cx, |p, cx| p.paste_clipboard_item(&item, cx));
    let expected = "é = {\n\t# comment  \n\n    - α\n};";
    let caret = expected.len() - 1;
    let check = |cx: &mut TestAppContext, text: &str, offset: usize| {
        h.page.read_with(cx, |p, cx| {
            let tree = &h.session.read(cx).ws.tree;
            assert_eq!(tree.children(h.zoomed), &[h.a, h.b]);
            assert_eq!(tree.children(h.a), &[child]);
            assert_eq!(tree.node(h.a).note, "existing note");
            assert_eq!(tree.node(h.a).text, text);
            assert_eq!(p.caret(), Some(flowie_core::Caret::text(h.a, offset)));
        });
    };
    check(cx, expected, caret);
    h.page.update(cx, |p, cx| p.replace_edit_text(caret..caret, "!", false, cx));
    h.command(cx, "edit.undo");
    check(cx, expected, caret);
    h.command(cx, "edit.undo");
    check(cx, "é = x;", start + 1);
    h.command(cx, "edit.redo");
    check(cx, expected, caret);
}

#[gpui::test]
fn pasting_copied_outline_into_code_block_keeps_its_structure(cx: &mut TestAppContext) {
    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    let item = h.session.update(cx, |s, cx| {
        s.ws.tree.set_kind(h.a, flowie_core::BlockKind::Code);
        s.ws.tree.create_at(h.b, 0, "nested");
        s.commit_structure(None, None, None, false, false, cx);
        let items = s.ws.tree.to_items(&[h.b]);
        gpui::ClipboardItem::new_string_with_json_metadata(flowie_core::io::to_markdown(&items), items)
    });
    cx.run_until_parked();
    h.edit(cx, Target::Text(h.a), 0..0);
    h.page.update(cx, |p, cx| p.paste_clipboard_item(&item, cx));
    h.session.read_with(cx, |s, _| {
        let tree = &s.ws.tree;
        let &[first, pasted, last] = tree.children(h.zoomed) else { panic!("expected one new sibling") };
        assert_eq!((first, last), (h.a, h.b));
        assert_eq!(tree.node(h.a).text, "héllo wörld");
        assert_eq!(tree.node(pasted).text, "second");
        assert_eq!(tree.node(tree.children(pasted)[0]).text, "nested");
    });
}

#[gpui::test]
fn wheel_scroll_near_bottom_of_large_outline_moves_same_distance_as_top(cx: &mut TestAppContext) {
    use gpui::{div, list, prelude::*, px, size, ListAlignment, ListOffset, ListState};

    struct ListView(ListState);
    impl Render for ListView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(list(self.0.clone(), |_, _, _| div().h(px(60.)).into_any_element()).size_full())
        }
    }

    let list_state = ListState::new(0, ListAlignment::Top, px(200.));
    let (view, cx) = cx.add_window_view(|_, _| ListView(list_state.clone()));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();
    // Simulate zoom-in/zoom-out after initial layout so uniform height hints stay intact.
    list_state.reset_with_uniform_height(300_000, px(60.));

    let mut map = scrollmap::HeightMap::default();
    map.reset(vec![60.; 300_000]);
    let top = || {
        let anchor = list_state.logical_scroll_top();
        // Independent oracle, without GPUI's rounded absolute pixel coordinate.
        anchor.item_ix as f64 * 60. + f64::from(anchor.offset_in_item)
    };
    let mut run_wheel = |start_ix: usize, distance: f32, dt: f32| -> f64 {
        view.update(cx, |v, cx| {
            v.0.scroll_to(ListOffset { item_ix: start_ix, offset_in_item: px(0.) });
            cx.notify();
        });
        cx.run_until_parked();

        let before = top();
        let mut wheel = super::navigation::WheelScroll::default();
        wheel.push(px(distance));
        for _ in 0..120 {
            if !wheel.running() {
                break;
            }
            wheel.step_dt(&list_state, &map, dt);
        }
        assert!(!wheel.running());
        top() - before
    };

    for distance in [60., -61.25, 0.25] {
        for start in [10, 280_000] {
            let moved = run_wheel(start, distance, 1. / 120.);
            assert!((moved - f64::from(distance)).abs() < 0.001, "row {start}: requested {distance}, moved {moved}");
        }
    }

    // Resolving the end sentinel before layout must not swallow an immediate reversal.
    list_state.scroll_to_end();
    let max = map.max_scroll(f64::from(list_state.viewport_bounds().size.height));
    assert!(super::heights::scroll_by(&map, &list_state, px(-0.25)));
    assert_eq!(top(), max - 0.25);
    assert!(!super::heights::scroll_by(&map, &list_state, px(0.5)));
    assert_eq!(list_state.logical_scroll_top().item_ix, 300_000);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(top(), max);
}

#[gpui::test]
fn precise_and_unsmoothed_scrolling_apply_each_event_immediately(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ListOffset, ScrollDelta, ScrollEvent};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    session.update(cx, |s, cx| {
        for i in 0..100 {
            s.ws.tree.create_at(ROOT, i, "row");
        }
        s.commit_structure(None, None, None, false, false, cx);
    });
    let config = cx.new(|_| {
        let mut config = AppConfig::default();
        config.smooth_scroll = false;
        ConfigStore::new(config)
    });
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config.clone(), ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    page.update(cx, |p, cx| {
        p.list.scroll_to(ListOffset { item_ix: 21, offset_in_item: px(1.) });
        cx.notify();
    });
    cx.run_until_parked();
    let top = |p: &NodePage| {
        let at = p.list.logical_scroll_top();
        p.heights.current_map(ROOT).unwrap().scroll_px(at.item_ix, at.offset_in_item.into())
    };
    for (delta, expected) in [(ScrollDelta::Pixels(point(px(0.), px(-0.25))), 0.25), (ScrollDelta::Lines(point(0., -1.)), 20.)] {
        let before = page.read_with(cx, |p, _| top(p));
        cx.simulate_event(ScrollEvent { position: point(px(400.), px(300.)), delta, ..Default::default() });
        page.read_with(cx, |p, _| {
            assert_eq!(top(p) - before, expected);
            assert!(!p.wheel.running());
        });
    }
}

#[gpui::test]
fn navigation_zoom_out_keeps_the_child_at_its_measured_height(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (wiki, kids) = session.update(cx, |s, cx| {
        let wiki = s.ws.tree.create_at(ROOT, 0, "Wikipedia");
        let mut kids = Vec::with_capacity(500);
        for i in 0..500 {
            let text = if i < 5 { format!("paragraph {i} {}", "word ".repeat(55)) } else { format!("short {i}") };
            kids.push(s.ws.tree.create_at(wiki, i, &text));
        }
        s.commit_structure(None, None, None, false, false, cx);
        (wiki, kids)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, wiki, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    cx.run_until_parked();

    // Scroll right past the Wikipedia header so item 1 (row 0) is at the top of the viewport,
    // and pick the last visible child near the bottom of the viewport.
    page.update(cx, |p, cx| {
        p.list.scroll_to(gpui::ListOffset { item_ix: super::HEAD, offset_in_item: gpui::px(0.) });
        cx.notify();
    });
    cx.run_until_parked();

    let target = page.read_with(cx, |p, _| kids.iter().copied().rev().find(|&id| p.row_on_screen(id)).unwrap());
    let relative_y = |p: &NodePage| {
        let b = p.list.bounds_for_item(p.list_item(target).unwrap()).expect("target is laid out");
        b.top() - p.list.viewport_bounds().top()
    };
    let before = page.read_with(cx, |p, _| relative_y(p));
    assert!(before > gpui::px(400.));
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            let generation = p.model.rows_gen;
            p.prepare_zoom(target, cx);
            p.open_zoom(target, true, window, cx);
            assert_eq!(p.model.rows_gen, generation + 1);
        });
    });
    cx.run_until_parked();
    session.update(cx, |s, cx| {
        s.ws.tree.create_at(wiki, 2, &"inserted paragraph ".repeat(90));
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.prepare_zoom(wiki, cx);
            p.open_zoom(wiki, true, window, cx);
        });
    });
    cx.run_until_parked();
    let after = page.read_with(cx, |p, _| relative_y(p));
    assert!((after - before).abs() < gpui::px(1.), "child moved from {before:?} to {after:?}");
    page.update(cx, |p, cx| p.scroll_to_top(cx));
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.list.logical_scroll_top().item_ix), 0);
}

#[gpui::test]
fn navigation_history_visits_restore_reading_and_editing_independently(cx: &mut TestAppContext) {
    use crate::outline::history::PageHistory;
    use crate::page::{PageRoute, PageViewState};
    use gpui::{px, ListOffset};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (page_id, other, note, reader) = session.update(cx, |s, _| {
        let page = s.ws.tree.create_at(ROOT, 0, "Notes");
        let other = s.ws.tree.create_at(ROOT, 1, "Linked page");
        let ids: Vec<_> = (0..250).map(|i| s.ws.tree.create_at(page, i, "short row")).collect();
        s.ws.tree.set_note(ids[20], "abcde");
        s.ws.tree.set_text(ids[200], &"long wrapped paragraph ".repeat(650));
        (page, other, ids[20], ids[200])
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, page_id, Default::default(), cx));
    cx.simulate_resize(gpui::size(px(640.), px(400.)));
    let mut history = PageHistory::default();
    let capture = |p: &NodePage, cx: &gpui::App| p.capture_view_state(cx);
    let restore = |p: &mut NodePage, state: &PageViewState, window: &mut Window, cx: &mut Context<NodePage>| {
        p.open_zoom(page_id, false, window, cx);
        p.restore_view_state(state, window, cx);
    };
    let first = ListOffset { item_ix: 200 + super::HEAD, offset_in_item: px(210.) };
    let second = ListOffset { offset_in_item: px(680.), ..first };
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit { sel: 1..4, reversed: true, ..Edit::new(Target::Note(note), 1) }), cx);
        p.list.scroll_to(first);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            assert!(!p.row_on_screen(note));
            assert!(p.list.bounds_for_item(first.item_ix).unwrap().size.height > px(1080.));
            history.push(PageRoute::Node(page_id), capture(p, cx));
            p.open_zoom(other, true, window, cx);
            history.push(PageRoute::Node(other), capture(p, cx));
            p.open_zoom(page_id, true, window, cx);
            p.list.scroll_to(second);
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            let other_entry = history.go_back(PageRoute::Node(page_id), capture(p, cx)).unwrap();
            let entry = history.go_back(other_entry.route, other_entry.view_state).unwrap();
            restore(p, &entry.view_state, window, cx);
        })
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        let edit = p.edit.as_ref().unwrap();
        assert_eq!((edit.target, edit.sel.clone(), edit.reversed), (Target::Note(note), 1..4, true));
        assert_eq!(p.list.logical_scroll_top(), first);
        assert!(p.row_on_screen(reader));
        assert!(!p.row_on_screen(note));
    });
    page.update(cx, |p, cx| {
        p.list.scroll_by(px(36.));
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.list.logical_scroll_top()), ListOffset { offset_in_item: px(246.), ..first });
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(note).note.clone()), "axe");
    assert!(page.read_with(cx, |p, _| p.row_on_screen(note)));
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            let other_entry = history.go_forward(PageRoute::Node(page_id), capture(p, cx)).unwrap();
            let entry = history.go_forward(other_entry.route, other_entry.view_state).unwrap();
            restore(p, &entry.view_state, window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.list.logical_scroll_top()), second);
    // On this visit the default caret is at the far end of the tall reading row.
    cx.simulate_keystrokes("z");
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let edit = p.edit.as_ref().unwrap();
        assert_eq!(edit.target, Target::Text(reader));
        let layout = edit.layout.as_ref().unwrap();
        let (caret_pos, lh) = layout.position_for_raw(edit.caret(), &p.edit_map(cx)).unwrap();
        let view = p.list.viewport_bounds();
        assert!(caret_pos.y >= view.top() && caret_pos.y + lh <= view.bottom() + px(1.));
    });
}

#[gpui::test]
fn navigation_restores_near_a_removed_or_collapsed_anchor(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let child = h.session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(h.a, 0, "deep row");
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    let state = h.page.update(cx, |p, cx| {
        let ix = p.list_item(child).unwrap();
        p.list.scroll_to(gpui::ListOffset { item_ix: ix, offset_in_item: gpui::px(8.) });
        p.set_edit_only(Some(Edit::new(Target::Text(child), 4)), cx);
        p.capture_view_state(cx)
    });
    for deleted in [false, true] {
        h.session.update(cx, |s, cx| {
            if deleted {
                s.ws.tree.delete(h.a);
            } else {
                s.ws.tree.set_collapsed(h.a, true);
            }
            s.commit_structure(None, None, None, false, false, cx);
        });
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    p.refresh_reset(cx);
                    p.restore_view_state(&state, window, cx);
                    let next = if deleted { h.b } else { h.a };
                    assert_eq!(
                        p.list.logical_scroll_top(),
                        gpui::ListOffset { item_ix: p.list_item(next).unwrap(), offset_in_item: gpui::px(0.) }
                    );
                    if deleted {
                        assert!(p.edit.is_none());
                    }
                })
            })
            .unwrap();
    }
}

#[gpui::test]
fn navigation_keyboard_zoom_out_reveals_an_offscreen_occurrence_inside_a_mirror(cx: &mut TestAppContext) {
    use gpui::{px, ListOffset};
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (mirror, real) = session.update(cx, |s, _| {
        let source = s.ws.tree.create_at(ROOT, 0, "Original");
        let ids: Vec<_> = (0..250).map(|_| s.ws.tree.create_at(source, usize::MAX, "Child")).collect();
        (s.ws.tree.create_mirror(source, ROOT, 1).unwrap(), ids[20])
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, mirror, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(gpui::size(px(640.), px(400.)));
    let occurrence = page.read_with(cx, |p, _| p.model.rows[20].id);
    assert_ne!(occurrence, real);
    let reading = ListOffset { item_ix: 200 + super::HEAD, offset_in_item: px(3.) };
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(occurrence), 2)), cx);
        p.list.scroll_to(reading);
        cx.notify();
    });
    cx.run_until_parked();
    let visit = page.read_with(cx, |p, cx| p.capture_view_state(cx));
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.zoom_in(window, cx);
            assert_eq!(p.model.zoom, occurrence);
            p.open_zoom(mirror, false, window, cx);
            p.restore_view_state(&visit, window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.list.logical_scroll_top()), reading);
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.zoom_in(window, cx);
            p.zoom_out(window, cx);
        })
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, mirror);
        assert!(p.row_on_screen(occurrence));
        let bounds = p.list.bounds_for_item(p.list_item(occurrence).unwrap()).unwrap();
        let view = p.list.viewport_bounds();
        assert!((bounds.top() - view.top() - view.size.height / 3.).abs() < px(1.));
    });
}

#[gpui::test]
fn navigation_restart_restores_header_and_first_row(cx: &mut TestAppContext) {
    use crate::page::PageScroll;
    use gpui::{px, ListOffset};

    let h = Harness::new(cx);
    for top in [ListOffset { item_ix: 0, offset_in_item: px(14.) }, ListOffset { item_ix: super::HEAD, offset_in_item: px(0.) }] {
        let encoded = h.page.update(cx, |p, _| {
            p.list.scroll_to(top);
            p.remember_scroll();
            p.page_scrolls[&h.zoomed].encode(h.zoomed)
        });
        let scrolls = PageScroll::decode(&encoded).into_iter().collect();
        let page = cx.new(|cx| NodePage::new(h.session.clone(), h.page.read(cx).config.clone(), h.zoomed, scrolls, cx));
        assert_eq!(page.read_with(cx, |p, _| p.list.logical_scroll_top()), top);
    }
}

#[gpui::test]
fn navigation_breadcrumb_zoom_out_across_levels_preserves_outer_origins(cx: &mut TestAppContext) {
    use gpui::{px, size, ListOffset};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (a, b, c) = session.update(cx, |s, cx| {
        for i in 0..40 {
            s.ws.tree.create_at(ROOT, i, &format!("root {i}"));
        }
        let a = s.ws.tree.create_at(ROOT, 40, "A");
        for i in 0..40 {
            s.ws.tree.create_at(a, i, &format!("a-child {i}"));
        }
        let b = s.ws.tree.create_at(a, 40, "B");
        let c = s.ws.tree.create_at(b, 0, "C");
        s.ws.tree.create_at(c, 0, "leaf");
        s.commit_structure(None, None, None, false, false, cx);
        (a, b, c)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Scroll ROOT so A sits near the lower half, then zoom into A.
    page.update(cx, |p, cx| {
        p.list.scroll_to(ListOffset { item_ix: p.list_item(a).unwrap() - 10, offset_in_item: px(0.) });
        cx.notify();
    });
    cx.run_until_parked();
    let y_a = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(a).unwrap()).unwrap().top() - p.list.viewport_bounds().top());
    assert!(y_a > px(200.));
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(a, true, w, cx)));
    cx.run_until_parked();

    // Scroll A so B sits in the lower half, then zoom into B -> C.
    page.update(cx, |p, cx| {
        p.list.scroll_to(ListOffset { item_ix: p.list_item(b).unwrap() - 12, offset_in_item: px(0.) });
        cx.notify();
    });
    cx.run_until_parked();
    let y_b = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(b).unwrap()).unwrap().top() - p.list.viewport_bounds().top());
    assert!(y_b > px(250.));
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(b, true, w, cx)));
    cx.run_until_parked();
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(c, true, w, cx)));
    cx.run_until_parked();

    // Breadcrumb jump directly from C back to A must restore B at y_b and keep ROOT's origin intact.
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(a, true, w, cx)));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, a);
        assert_eq!(p.editing_node(), Some(b));
        let after_b = p.list.bounds_for_item(p.list_item(b).unwrap()).unwrap().top() - p.list.viewport_bounds().top();
        assert!((after_b - y_b).abs() < px(1.), "B moved from {y_b:?} to {after_b:?}");
    });

    // Zooming out from A to ROOT must still restore A at y_a.
    cx.update(|w, cx| page.update(cx, |p, cx| p.zoom_out(w, cx)));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, ROOT);
        assert_eq!(p.editing_node(), Some(a));
        let after_a = p.list.bounds_for_item(p.list_item(a).unwrap()).unwrap().top() - p.list.viewport_bounds().top();
        assert!((after_a - y_a).abs() < px(1.), "A moved from {y_a:?} to {after_a:?}");
    });
}

#[gpui::test]
fn navigation_zoom_out_through_unvisited_intermediate_ancestor_keeps_outer_origin(cx: &mut TestAppContext) {
    use gpui::{px, size, ListOffset};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (wiki, article) = session.update(cx, |s, cx| {
        let wiki = s.ws.tree.create_at(ROOT, 0, "维基语料");
        let mut articles = Vec::new();
        for i in 0..200 {
            articles.push(s.ws.tree.create_at(wiki, i, &format!("Article {i}")));
        }
        s.ws.tree.create_at(articles[120], 0, "body");
        s.commit_structure(None, None, None, false, false, cx);
        (wiki, articles[120])
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Scroll ROOT so A sits near the lower half, then zoom into A.
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Scroll ROOT to middle of expanded wiki and enter article directly.
    page.update(cx, |p, cx| {
        p.list.scroll_to(ListOffset { item_ix: p.list_item(article).unwrap() - 10, offset_in_item: px(0.) });
        cx.notify();
    });
    cx.run_until_parked();
    let y_in_root =
        page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(article).unwrap()).unwrap().top() - p.list.viewport_bounds().top());
    assert!(y_in_root > px(200.));
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(article, true, w, cx)));
    cx.run_until_parked();

    // First zoom_out lands on unvisited intermediate parent `wiki`, placing article near upper third.
    cx.update(|w, cx| page.update(cx, |p, cx| p.zoom_out(w, cx)));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, wiki);
        let bounds = p.list.bounds_for_item(p.list_item(article).unwrap()).unwrap();
        let view = p.list.viewport_bounds();
        assert!((bounds.top() - view.top() - view.size.height / 3.).abs() < px(1.));
    });

    // Second zoom_out returns to ROOT and still restores article at its original y_in_root.
    cx.update(|w, cx| page.update(cx, |p, cx| p.zoom_out(w, cx)));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, ROOT);
        let after = p.list.bounds_for_item(p.list_item(article).unwrap()).unwrap().top() - p.list.viewport_bounds().top();
        assert!((after - y_in_root).abs() < px(1.), "article moved from {y_in_root:?} to {after:?}");
    });
}

#[gpui::test]
fn navigation_unvisited_zoom_out_normalizes_collapsed_branch_and_keeps_visible_saved_scroll(cx: &mut TestAppContext) {
    use gpui::{px, size, ListOffset};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (a, b, c) = session.update(cx, |s, cx| {
        let a = s.ws.tree.create_at(ROOT, 0, "A");
        for i in 0..80 {
            s.ws.tree.create_at(a, i, &format!("before {i}"));
        }
        let b = s.ws.tree.create_at(a, 80, "B");
        s.ws.tree.set_collapsed(b, true);
        let c = s.ws.tree.create_at(b, 0, "C");
        for i in 81..115 {
            s.ws.tree.create_at(a, i, &format!("after {i}"));
        }
        s.commit_structure(None, None, None, false, false, cx);
        (a, b, c)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, c, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Direct zoom-out from C to unvisited A (where B is collapsed) normalizes to B at upper third.
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(a, true, w, cx)));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, a);
        assert_eq!(p.editing_node(), Some(b));
        let bounds = p.list.bounds_for_item(p.list_item(b).unwrap()).unwrap();
        let view = p.list.viewport_bounds();
        assert!((bounds.top() - view.top() - view.size.height / 3.).abs() < px(1.));
    });

    // Save a scroll position in A where B sits near the bottom (still fully visible), jump elsewhere,
    // then jump to C and zoom out to A: A must keep its saved viewport steady without moving B.
    page.update(cx, |p, cx| {
        p.list.scroll_to(ListOffset { item_ix: p.list_item(b).unwrap() - 15, offset_in_item: px(0.) });
        cx.notify();
    });
    cx.run_until_parked();
    let saved_top = page.read_with(cx, |p, _| p.list.logical_scroll_top());
    let b_y_before =
        page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(b).unwrap()).unwrap().top() - p.list.viewport_bounds().top());
    assert!(b_y_before > px(320.));
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(c, true, w, cx)));
    cx.run_until_parked();
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(a, true, w, cx)));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.list.logical_scroll_top(), saved_top);
        let b_y_after = p.list.bounds_for_item(p.list_item(b).unwrap()).unwrap().top() - p.list.viewport_bounds().top();
        assert!((b_y_after - b_y_before).abs() < px(1.));
    });
}

#[gpui::test]
fn navigation_zoom_out_near_top_does_not_trigger_title_settle_drift(cx: &mut TestAppContext) {
    use gpui::{px, size, ListOffset};
    use std::time::Duration;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (wiki, child) = session.update(cx, |s, cx| {
        let wiki = s.ws.tree.create_at(ROOT, 0, "Wiki");
        let mut kids = Vec::new();
        for i in 0..80 {
            kids.push(s.ws.tree.create_at(wiki, i, &format!("row {i}")));
        }
        s.commit_structure(None, None, None, false, false, cx);
        (wiki, kids[4])
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, wiki, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Scroll to 28px into the header (inside 22..44px where settle_title snaps to 44px on user scroll).
    page.update(cx, |p, cx| {
        p.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(28.) });
        cx.notify();
    });
    cx.run_until_parked();
    let before =
        page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(child).unwrap()).unwrap().top() - p.list.viewport_bounds().top());
    cx.update(|w, cx| page.update(cx, |p, cx| p.open_zoom(child, true, w, cx)));
    cx.run_until_parked();
    cx.update(|w, cx| page.update(cx, |p, cx| p.zoom_out(w, cx)));
    cx.run_until_parked();

    // Advance past the 180ms settle_title timer and verify the child didn't snap upward.
    cx.background_executor.advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        let after = p.list.bounds_for_item(p.list_item(child).unwrap()).unwrap().top() - p.list.viewport_bounds().top();
        assert!((after - before).abs() < px(1.), "child drifted from {before:?} to {after:?}");
    });
}

#[gpui::test]
fn zoomed_page_title_settle_defers_during_active_scroll_and_cancels_on_reversal(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ScrollDelta, ScrollEvent};
    use std::time::Duration;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let wiki = session.update(cx, |s, cx| {
        let wiki = s.ws.tree.create_at(ROOT, 0, "Wiki");
        for i in 0..80 {
            s.ws.tree.create_at(wiki, i, &format!("row {i}"));
        }
        s.commit_structure(None, None, None, false, false, cx);
        wiki
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, wiki, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Scroll into 0..44px (at 28px), then feed sub-0.5px trackpad tail events past the 180ms
    // `watch_title_scroll` threshold: title snap must defer instead of fighting live inertia.
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-28.))),
        ..Default::default()
    });
    cx.run_until_parked();
    for _ in 0..4 {
        cx.background_executor.advance_clock(Duration::from_millis(55));
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-0.3))),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    let mid_px = page.read_with(cx, |p, cx| {
        assert!(!p.wheel.running(), "title settle must not hijack active sub-0.5px scroll tail");
        p.scroll_px(cx)
    });
    assert!((mid_px - 29.2).abs() < 0.5, "expected ~29.2px without snap jump, got {mid_px}");

    // Once idle elapses, `settle_title` arms toward 44px; an immediate upward trackpad scroll
    // stops the settle animation immediately and moves upward with zero lag.
    cx.background_executor.advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    let before_rev = page.read_with(cx, |p, cx| p.scroll_px(cx));
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(12.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let after_rev = page.read_with(cx, |p, cx| {
        assert!(!p.wheel.running(), "trackpad reversal must cancel pending title settle animation");
        p.scroll_px(cx)
    });
    assert!(((before_rev - after_rev) - 12.0).abs() < 0.5, "expected immediate -12px reversal, got {} -> {}", before_rev, after_rev);
}

#[gpui::test]
fn upward_scroll_across_unmeasured_nonuniform_rows_moves_exact_distance(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ListOffset, ScrollDelta, ScrollEvent};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (wiki, anchor) = session.update(cx, |s, cx| {
        let wiki = s.ws.tree.create_at(ROOT, 0, "Wiki");
        let mut kids = Vec::new();
        for i in 0..320 {
            let text = match i % 4 {
                0 => format!("short {i}"),
                1 => format!("medium {i} {}", "word ".repeat(28)),
                2 => format!("tall {i} {}", "wrapped paragraph ".repeat(55)),
                _ => format!("two line {i} {}", "token ".repeat(14)),
            };
            kids.push(s.ws.tree.create_at(wiki, i, &text));
        }
        s.commit_structure(None, None, None, false, false, cx);
        (wiki, kids[220])
    });
    let config = cx.new(|_| {
        let mut cfg = AppConfig::default();
        cfg.smooth_scroll = false;
        ConfigStore::new(cfg)
    });
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, wiki, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Jump straight to row 220 with a fresh Heights cache so rows 210..219 above it start unmeasured.
    page.update(cx, |p, cx| {
        let ix = p.list_item(anchor).unwrap();
        p.heights = super::heights::Heights::default();
        p.list.reset_with_uniform_height(p.model.display.len() + super::HEAD + 1, px(40.));
        p.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(10.) });
        cx.notify();
    });
    cx.run_until_parked();

    // Consecutive 25px upward scroll events across non-uniform wrapped paragraphs must move 25px each time.
    let mut checked = 0;
    for step in 0..10 {
        let before = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(anchor).unwrap()).map(|b| b.top()));
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(25.))),
            ..Default::default()
        });
        cx.run_until_parked();
        let after = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(anchor).unwrap()).map(|b| b.top()));
        if let (Some(b), Some(a)) = (before, after) {
            let moved = a - b;
            assert!((moved - px(25.)).abs() < px(1.), "step {step}: expected 25px downward shift, got {moved:?}");
            checked += 1;
        }
    }
    assert!(checked >= 5, "expected at least 5 visible upward steps, got {checked}");
}

#[gpui::test]
fn downward_scroll_across_unmeasured_nonuniform_rows_and_round_trip_preserve_distance(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ListOffset, ScrollDelta, ScrollEvent};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (wiki, start_row, tall_watch) = session.update(cx, |s, cx| {
        let wiki = s.ws.tree.create_at(ROOT, 0, "Wiki");
        let mut start_row = ROOT;
        let mut tall_watch = ROOT;
        for i in 0..22_000 {
            let text = match i % 4 {
                0 => format!("short {i}"),
                1 => format!("medium {i} {}", "word ".repeat(28)),
                2 => format!("tall {i} {}", "wrapped paragraph ".repeat(55)),
                _ => format!("two line {i} {}", "token ".repeat(14)),
            };
            let id = s.ws.tree.create_at(wiki, i, &text);
            if i == 5000 {
                start_row = id;
            }
            if i == 5002 {
                tall_watch = id;
            }
        }
        s.commit_structure(None, None, None, false, false, cx);
        (wiki, start_row, tall_watch)
    });
    let config = cx.new(|_| {
        let mut cfg = AppConfig::default();
        cfg.smooth_scroll = false;
        ConfigStore::new(cfg)
    });
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, wiki, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Jump straight to row 5000 with a fresh Heights cache and uniform 40px hints,
    // then scroll down across non-uniform tall wrapped rows (40px hint vs ~200px real height).
    page.update(cx, |p, cx| {
        let ix = p.list_item(start_row).unwrap();
        p.heights = super::heights::Heights::default();
        p.list.reset_with_uniform_height(p.model.display.len() + super::HEAD + 1, px(40.));
        p.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(10.) });
        cx.notify();
    });
    cx.run_until_parked();

    let start_top = page.read_with(cx, |p, _| p.list.logical_scroll_top());
    let mut checked = 0;
    for step in 0..8 {
        let before_watch = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(tall_watch).unwrap()).map(|b| b.top()));
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-25.))),
            ..Default::default()
        });
        cx.run_until_parked();
        let after_watch = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(tall_watch).unwrap()).map(|b| b.top()));
        if let (Some(b), Some(a)) = (before_watch, after_watch) {
            let moved = b - a;
            assert!((moved - px(25.)).abs() < px(1.), "down step {step}: expected 25px upward shift, got {moved:?}");
            checked += 1;
        }
    }
    assert!(checked >= 4, "expected at least 4 visible downward steps across tall row, got {checked}");

    // Reversing back up by the exact same 8 * 25px = 200px returns to the exact starting anchor.
    for _ in 0..8 {
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(25.))),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    let end_top = page.read_with(cx, |p, _| p.list.logical_scroll_top());
    assert_eq!(end_top.item_ix, start_top.item_ix);
    assert!((end_top.offset_in_item - start_top.offset_in_item).abs() < px(0.5));

    // Crossing completely unrefined rows (> LOCAL_BELOW away from 5000, still holding the coarse seed)
    // downward must also refine on-demand instead of jumping ~160px on the unrefined estimate.
    let unrefined_ix = page.read_with(cx, |p, _| {
        let ix = p.list_item(start_row).unwrap() + 70;
        let row_ix = ix - super::HEAD;
        assert!(!p.heights.is_refined(row_ix), "target row must still be unrefined");
        let span = p.heights.item_span(ix).unwrap().1;
        assert!(span < 50.0, "target row must still hold coarse seed, got {span}");
        ix
    });
    page.update(cx, |p, _| {
        p.list.scroll_to(ListOffset { item_ix: unrefined_ix, offset_in_item: px(10.) });
    });
    for step in 0..4 {
        let before = page.read_with(cx, |p, cx| p.scroll_px(cx));
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-25.))),
            ..Default::default()
        });
        cx.run_until_parked();
        let after = page.read_with(cx, |p, cx| p.scroll_px(cx));
        assert!(((after - before) - 25.0).abs() < 1.0, "unrefined down step {step}: expected +25px, got {}", after - before);
    }
}

#[gpui::test]
fn boundary_scrolls_do_not_spin_and_scroll_to_end_reverses_cleanly(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ScrollDelta, ScrollEvent, TouchPhase};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    session.update(cx, |s, cx| {
        for i in 0..80 {
            s.ws.tree.create_at(ROOT, i, &format!("row {i} {}", "wrap ".repeat((i % 5) * 8)));
        }
        s.commit_structure(None, None, None, false, false, cx);
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config.clone(), ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let epoch = |cx: &mut gpui::VisualTestContext| page.read_with(cx, |p, _| p.heights.viewport_epoch().0);

    // At top (0, 0): both high-precision pixel events and discrete wheel lines scrolling upward must not spin.
    let e0 = epoch(cx);
    for _ in 0..10 {
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(20.))),
            ..Default::default()
        });
        page.read_with(cx, |p, _| assert!(!p.wheel.running()));
        cx.run_until_parked();
    }
    assert_eq!(epoch(cx), e0, "top precise scroll must not wake scrollbar or spin");

    for _ in 0..10 {
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Lines(point(0., 1.)),
            ..Default::default()
        });
        page.read_with(cx, |p, _| assert!(!p.wheel.running(), "top discrete wheel must not arm at edge"));
        cx.run_until_parked();
    }
    assert_eq!(epoch(cx), e0, "top discrete wheel must not wake scrollbar or spin");

    // At bottom: both Pixels and Lines scrolling downward must not spin.
    page.update(cx, |p, cx| p.scroll_to_bottom(cx));
    cx.run_until_parked();
    let eb0 = epoch(cx);
    for _ in 0..10 {
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    assert_eq!(epoch(cx), eb0, "bottom precise scroll must not wake scrollbar or spin");

    for _ in 0..10 {
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Lines(point(0., -1.)),
            ..Default::default()
        });
        page.read_with(cx, |p, _| assert!(!p.wheel.running(), "bottom discrete wheel must not arm at edge"));
        cx.run_until_parked();
    }
    assert_eq!(epoch(cx), eb0, "bottom discrete wheel must not wake scrollbar or spin");

    // Immediate upward scroll right after `scroll_to_end()` (before layout resolves sentinel) moves exact distance.
    page.update(cx, |p, cx| {
        p.list.scroll_to_end();
        cx.notify();
    });
    cx.run_until_parked();
    let bottom_px = page.read_with(cx, |p, cx| p.scroll_px(cx));
    page.update(cx, |p, _| p.list.scroll_to_end());
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(30.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let after_up = page.read_with(cx, |p, cx| p.scroll_px(cx));
    assert!(
        ((bottom_px - after_up) - 30.0).abs() < 1.0,
        "expected 30px upward move from scroll_to_end sentinel ({bottom_px} -> {after_up})"
    );

    // TouchPhase::Started from a trackpad immediately halts any active discrete WheelScroll animation.
    page.update(cx, |p, _| p.push_wheel(px(-120.)));
    page.read_with(cx, |p, _| assert!(p.wheel.running()));
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(0.))),
        touch_phase: TouchPhase::Started,
        ..Default::default()
    });
    page.read_with(cx, |p, _| assert!(!p.wheel.running(), "trackpad touch start must arrest active wheel momentum"));
}

#[gpui::test]
fn long_list_scroll_pauses_offscreen_refinement_preserves_subpixels_and_respects_reduced_motion(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ListOffset, ScrollDelta, ScrollEvent};
    use std::time::Duration;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let target_row = session.update(cx, |s, cx| {
        let mut target = ROOT;
        for i in 0..25_000 {
            let id = s.ws.tree.create_at(ROOT, i, &format!("item {i} with sample text"));
            if i == 20_000 {
                target = id;
            }
        }
        s.commit_structure(None, None, None, false, false, cx);
        target
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    page.update(cx, |p, cx| {
        let ix = p.list_item(target_row).unwrap();
        p.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(10.) });
        cx.notify();
    });
    cx.run_until_parked();
    // Flush one extra frame so the newly scrolled viewport rows complete `measure_drawn_items`
    // before sampling `ref_before`.
    page.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();

    // 1. Sub-pixel precision deep in a 25,000-row list: 50 * 0.1px = 5.0px with zero loss,
    // and off-screen height refinement stays paused even while timers elapse mid-scroll.
    let start_px = page.read_with(cx, |p, cx| p.scroll_px(cx));
    let ref_before = page.read_with(cx, |p, _| p.heights.refined_count);
    for step in 0..50 {
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-0.1))),
            ..Default::default()
        });
        if step % 5 == 0 {
            cx.background_executor.advance_clock(Duration::from_millis(8));
        }
        cx.run_until_parked();
    }
    let end_px = page.read_with(cx, |p, cx| p.scroll_px(cx));
    let ref_after = page.read_with(cx, |p, _| p.heights.refined_count);
    assert!(((end_px - start_px) - 5.0).abs() < 0.05, "expected 5.0px sub-pixel total, got {}", end_px - start_px);
    assert_eq!(ref_after, ref_before, "active trackpad scrolling must pause off-screen height refinement");

    // 2. Background refinement resumes once the scroll cooldown elapses.
    cx.background_executor.advance_clock(Duration::from_millis(160));
    cx.run_until_parked();
    let ref_resumed = page.read_with(cx, |p, _| p.heights.refined_count);
    assert!(ref_resumed > ref_after, "refinement must resume after idle cooldown ({ref_after} -> {ref_resumed})");

    // 3. Reduced motion snaps active wheel / discrete wheel events immediately with zero animation frames.
    cx.update(|_, app| app.set_reduce_motion(true));
    let before_rm = page.read_with(cx, |p, cx| p.scroll_px(cx));
    cx.simulate_event(ScrollEvent { position: point(px(400.), px(300.)), delta: ScrollDelta::Lines(point(0., -3.)), ..Default::default() });
    page.read_with(cx, |p, _| assert!(!p.wheel.running(), "reduced motion must not arm wheel animation"));
    cx.run_until_parked();
    let after_rm = page.read_with(cx, |p, cx| p.scroll_px(cx));
    assert!(((after_rm - before_rm) - 60.0).abs() < 0.5, "expected immediate 60px jump under reduced motion");

    // 4. User scroll cancels pending `follow_edit` so caret follow never fights the scroll.
    page.update(cx, |p, _| p.follow_edit = 8);
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-24.))),
        ..Default::default()
    });
    page.read_with(cx, |p, _| assert_eq!(p.follow_edit, 0, "user scroll must clear pending follow_edit"));
}

#[gpui::test]
fn scroll_cooldown_uses_single_task_stops_refine_polling_and_skips_idle_refresh_when_done(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ScrollDelta, ScrollEvent};
    use std::time::Duration;

    // 1. Long continuous scroll on an unrefined 25,000-row page:
    // single cooldown task sleeping to latest deadline, zero 8ms refine polling, and resume after idle.
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    session.update(cx, |s, cx| {
        for i in 0..25_000 {
            s.ws.tree.create_at(ROOT, i, &format!("item {i} with sample text"));
        }
        s.commit_structure(None, None, None, false, false, cx);
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let (ref_before, refine_before) = page.read_with(cx, |p, _| {
        assert!(p.heights.refined_count < p.model.display.len());
        assert!(p.refine_task.is_some());
        (p.heights.refined_count, p.refine_wakeups)
    });

    for _ in 0..80 {
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-2.))),
            ..Default::default()
        });
        cx.run_until_parked();
        cx.background_executor.advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }

    page.read_with(cx, |p, _| {
        assert!(p.is_scroll_active());
        assert_eq!(p.scroll_idle_spawns, 1, "continuous scroll must reuse a single cooldown task");
        assert!(
            p.scroll_idle_wakeups.get() <= 14,
            "cooldown task must sleep to latest deadline instead of per-event wakeups (got {})",
            p.scroll_idle_wakeups.get()
        );
        assert_eq!(p.refine_wakeups, refine_before, "refine_task must not busy-poll every 8ms during scrolling");
        assert!(p.refine_task.is_none(), "refine_task must stop while scrolling");
        assert_eq!(p.heights.refined_count, ref_before, "off-screen refinement stays paused during scrolling");
    });

    cx.background_executor.advance_clock(Duration::from_millis(160));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert!(!p.is_scroll_active());
        assert!(p.scroll_idle_task.is_none());
        assert!(p.scroll_idle_deadline.is_none());
        assert!(p.heights.refined_count > ref_before, "unfinished refinement must resume after cooldown");
    });

    // 2. When all rows are already refined (no remaining work), cooldown expiry triggers no extra render.
    let small_session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    small_session.update(cx, |s, cx| {
        for i in 0..80 {
            s.ws.tree.create_at(ROOT, i, &format!("short row {i}"));
        }
        s.commit_structure(None, None, None, false, false, cx);
    });
    let small_cfg = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (small_page, cx) = cx.add_window_view(|_, cx| NodePage::new(small_session, small_cfg, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-24.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let (renders_after_scroll, spawns, wakeups) = small_page.read_with(cx, |p, cx| {
        assert!(!p.needs_height_refinement(cx));
        assert!(p.is_scroll_active());
        (p.render_count, p.scroll_idle_spawns, p.scroll_idle_wakeups.get())
    });
    assert_eq!((spawns, wakeups), (1, 0));

    cx.background_executor.advance_clock(Duration::from_millis(160));
    cx.run_until_parked();
    small_page.read_with(cx, |p, _| {
        assert!(!p.is_scroll_active());
        assert!(p.scroll_idle_task.is_none());
        assert_eq!(p.scroll_idle_wakeups.get(), 1);
        assert_eq!(p.render_count, renders_after_scroll, "cooldown expiry with no refinement work must not trigger extra render");
    });
}

#[gpui::test]
fn large_single_delta_round_trip_within_budget_on_25000_varying_rows(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ListOffset, ScrollDelta, ScrollEvent};

    // Build 25,000 varying-height rows (> FAST_SEED_LIMIT = 20,000), including both
    // alternating non-uniform rows and clustered short/tall sections.
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (alt_anchor, cluster_anchor) = session.update(cx, |s, cx| {
        let mut alt_anchor = ROOT;
        let mut cluster_anchor = ROOT;
        for i in 0..25_000 {
            let text = if (10_000..10_120).contains(&i) {
                if i < 10_040 {
                    format!("short cluster {i}")
                } else {
                    format!("tall cluster {i} {}", "wrapped paragraph ".repeat(55))
                }
            } else {
                match i % 4 {
                    0 => format!("short {i}"),
                    1 => format!("medium {i} {}", "word ".repeat(28)),
                    2 => format!("tall {i} {}", "wrapped paragraph ".repeat(55)),
                    _ => format!("two line {i} {}", "token ".repeat(14)),
                }
            };
            let id = s.ws.tree.create_at(ROOT, i, &text);
            if i == 5_000 {
                alt_anchor = id;
            }
            if i == 10_000 {
                cluster_anchor = id;
            }
        }
        s.commit_structure(None, None, None, false, false, cx);
        (alt_anchor, cluster_anchor)
    });
    let config = cx.new(|_| {
        let mut cfg = AppConfig::default();
        cfg.smooth_scroll = false;
        ConfigStore::new(cfg)
    });
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    for (label, anchor, delta_px) in
        [("alt-4500px", alt_anchor, 4500.0_f32), ("alt-8500px", alt_anchor, 8500.0_f32), ("cluster-2400px", cluster_anchor, 2400.0_f32)]
    {
        page.update(cx, |p, cx| {
            let ix = p.list_item(anchor).unwrap();
            p.heights = super::heights::Heights::default();
            p.list.reset_with_uniform_height(p.model.display.len() + super::HEAD + 1, px(40.));
            p.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(10.) });
            cx.notify();
        });
        cx.run_until_parked();

        let start_top = page.read_with(cx, |p, _| p.list.logical_scroll_top());
        let start_px = page.read_with(cx, |p, cx| p.scroll_px(cx));
        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-delta_px))),
            ..Default::default()
        });
        cx.run_until_parked();

        let mid_top = page.read_with(cx, |p, _| p.list.logical_scroll_top());
        assert!(mid_top.item_ix.saturating_sub(start_top.item_ix) > 32, "{label} must cross >32 rows");

        cx.simulate_event(ScrollEvent {
            position: point(px(400.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta_px))),
            ..Default::default()
        });
        cx.run_until_parked();

        let end_top = page.read_with(cx, |p, _| p.list.logical_scroll_top());
        let end_px = page.read_with(cx, |p, cx| p.scroll_px(cx));
        assert_eq!(end_top.item_ix, start_top.item_ix, "{label}: row mismatch {start_top:?} -> {end_top:?}");
        assert!((end_top.offset_in_item - start_top.offset_in_item).abs() < px(0.5), "{label}: offset mismatch");
        assert!((end_px - start_px).abs() < 0.5, "{label}: px mismatch {start_px} -> {end_px}");
    }

    // Beyond the 256-row on-demand cap, synchronous measurement remains bounded (no unbounded O(N) scan).
    page.update(cx, |p, cx| {
        let ix = p.list_item(alt_anchor).unwrap();
        p.heights = super::heights::Heights::default();
        p.list.reset_with_uniform_height(p.model.display.len() + super::HEAD + 1, px(40.));
        p.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(10.) });
        cx.notify();
    });
    cx.run_until_parked();
    let ref_before = page.read_with(cx, |p, _| p.heights.refined_count);
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40_000.0))),
        ..Default::default()
    });
    let ref_after = page.read_with(cx, |p, _| p.heights.refined_count);
    assert!(ref_after - ref_before <= 260, "on-demand scroll measurement must stay bounded, refined {}", ref_after - ref_before);
}

#[gpui::test]
fn local_structural_edits_update_active_search_incrementally_and_keep_new_rows(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (folder, hit, sibling) = h.session.update(cx, |s, cx| {
        let folder = s.ws.tree.create_at(h.zoomed, 2, "container");
        let hit = s.ws.tree.create_at(folder, 0, "needle alpha");
        let sibling = s.ws.tree.create_at(folder, 1, "unrelated");
        s.commit_structure(None, None, None, false, false, cx);
        (folder, hit, sibling)
    });
    cx.run_until_parked();

    h.page.update(cx, |p, cx| p.set_query("needle".into(), cx));
    cx.run_until_parked();
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.model.rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), [(folder, 0), (hit, 1)]);
        assert!(!p.model.rows.iter().any(|r| r.id == sibling));
    });

    // Pressing Enter at the end of `hit` creates an empty bullet that stays visible under active search.
    let len = "needle alpha".len();
    h.edit(cx, Target::Text(hit), len..len);
    h.command(cx, "edit.newline");
    let created = h.page.read_with(cx, |p, _| p.editing_node().unwrap());
    assert_ne!(created, hit);
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.model.rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), [(folder, 0), (hit, 1), (created, 1)]);
    });

    // Indenting and outdenting the newly created empty bullet updates its depth without losing it.
    h.command(cx, "edit.indent");
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.model.rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), [(folder, 0), (hit, 1), (created, 2)]);
    });
    h.command(cx, "edit.outdent");
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.model.rows.iter().map(|r| (r.id, r.depth)).collect::<Vec<_>>(), [(folder, 0), (hit, 1), (created, 1)]);
    });

    // Deleting both `created` and `hit` also prunes the non-matching `folder` ancestor from search results.
    h.command(cx, "outline.delete");
    h.edit(cx, Target::Text(hit), 0..0);
    h.command(cx, "outline.delete");
    h.page.read_with(cx, |p, _| {
        assert!(p.model.rows.is_empty(), "expected folder to prune once its last match was deleted: {:?}", p.model.rows);
    });
}

#[gpui::test]
fn inline_completion_caches_entries_across_render_move_and_confirm(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, draft) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "First");
        s.ws.tree.create_at(zoomed, 0, "Tagged #roadmap #rust @alice");
        s.ws.tree.create_at(zoomed, 1, "More #rust @bob");
        let draft = s.ws.tree.create_at(zoomed, 2, "");
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, draft)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let type_char = |ch: &str, page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext| {
        page.update_in(cx, |p, _, cx| {
            let caret = p.edit.as_ref().unwrap().caret();
            p.replace_edit_text(caret..caret, ch, false, cx);
            p.check_inline(ch, cx);
            cx.notify();
        });
        cx.run_until_parked();
    };

    // Start editing `draft` and type `#`: `check_inline` computes once, and `render_inline` + `inline_move` + `inline_confirm` reuse it.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(draft), 0, window, cx));
    cx.run_until_parked();

    type_char("#", &page, cx);
    let computes_after_open = page.read_with(cx, |p, app| {
        assert_eq!(
            p.inline_entries(app).iter().map(|e| (&e.label[..], &e.detail[..])).collect::<Vec<_>>(),
            [("#rust", "2"), ("#roadmap", "1")]
        );
        p.inline_cache.borrow().computes
    });
    assert_eq!(computes_after_open, 1);

    page.update_in(cx, |p, _, cx| {
        assert!(p.inline_move(1, cx));
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.inline_cache.borrow().computes), 1, "inline_move + render_inline must not rescan");

    page.update_in(cx, |p, window, cx| {
        assert!(p.inline_confirm(None, window, cx));
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.inline_cache.borrow().computes), 1, "inline_confirm must reuse cached entries");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(draft).text.clone()), "#roadmap ");

    // `[[` suppresses "New Page" when a bullet's plain-text label already matches (case-insensitively).
    type_char("[", &page, cx);
    type_char("[", &page, cx);
    for ch in ["f", "i", "r", "s", "t"] {
        type_char(ch, &page, cx);
    }
    page.read_with(cx, |p, app| {
        let entries = p.inline_entries(app);
        assert!(!entries.iter().any(|e| matches!(e.exec, super::inline::InlineExec::LinkNewPage(_))));
    });

    for ch in ["n", "e", "w"] {
        type_char(ch, &page, cx);
    }
    page.read_with(cx, |p, app| {
        let entries = p.inline_entries(app);
        assert!(entries.iter().any(|e| matches!(&e.exec, super::inline::InlineExec::LinkNewPage(name) if name == "firstnew")));
    });
}

#[gpui::test]
fn edit_map_cache_seeds_on_render_and_invalidates_on_edit_or_kind_change(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let raw = "see **bold** and [docs](https://example.com) end";
    let (zoomed, row) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "page");
        let row = s.ws.tree.create_at(zoomed, 0, raw);
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, row)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    page.update(cx, |p, cx| p.begin_edit(Target::Text(row), 0, false, cx));
    cx.run_until_parked();

    // Render seeded cached_map; edit_map borrows it directly without reparsing.
    page.read_with(cx, |p, cx| {
        assert!(p.edit.as_ref().and_then(|e| e.cached_map.as_ref()).is_some());
        assert!(matches!(p.edit_map(cx), std::borrow::Cow::Borrowed(_)));
    });

    // Moving into **bold** reuses the cached folded map directly without expanding `**`.
    let bold_in = raw.find("bold").unwrap() + 1;
    page.update(cx, |p, cx| p.move_caret(bold_in, false, cx));
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let map = p.edit_map(cx);
        assert!(matches!(map, std::borrow::Cow::Borrowed(_)));
        assert_eq!(map.to_display(raw.len()), "see bold and docs end".len());
    });

    // Switching the row to Code invalidates the cached non-code map immediately, even before render.
    session.update(cx, |s, cx| {
        s.ws.tree.set_kind(row, flowie_core::BlockKind::Code);
        s.commit_structure(None, None, None, false, false, cx);
    });
    page.read_with(cx, |p, cx| {
        let map = p.edit_map(cx);
        assert_eq!(map.to_display(raw.len()), raw.len());
    });
}

#[gpui::test]
fn copy_plain_strips_markup_for_selections_whole_bullet_and_blocks(cx: &mut TestAppContext) {
    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    let raw = "see **bold** and {red}[docs](https://example.com){/} end";
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_kind(h.a, flowie_core::BlockKind::Todo);
        s.ws.tree.set_text(h.a, raw);
        s.ws.tree.set_note(h.a, "note *detail*");
        s.ws.tree.create_at(h.a, 0, "hidden child");
        s.ws.tree.create_at(h.a, 1, "shown **child**");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();

    // Empty selection while editing copies the whole stripped bullet text, and command_state is enabled.
    h.edit(cx, Target::Text(h.a), 0..0);
    assert!(h.page.read_with(cx, |p, cx| p.command_state(&CommandId::new("edit.copy_plain"), &json!({}), cx).enabled));
    h.command(cx, "edit.copy_plain");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some("see bold and docs end".to_string()));

    // Partial selection inside `**bold**` strips enclosing markers cleanly.
    let b = raw.find("**bold**").unwrap();
    h.edit(cx, Target::Text(h.a), b + 1..b + 6);
    h.command(cx, "edit.copy_plain");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some("bold".to_string()));

    // Block selection respects search filter (`filter_shown`) and includes stripped notes.
    h.page.update(cx, |p, cx| {
        p.set_query("shown".into(), cx);
    });
    cx.run_until_parked();
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: h.a, head: h.a }), cx));
    h.command(cx, "edit.copy_plain");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some("see bold and docs end\nnote detail\n\tshown child\n".to_string()));
}

#[test]
fn input_read_converts_a_caret_once_and_distinct_endpoints_independently() {
    for (a, b, expected) in [(3, 3, 1), (1, 3, 2), (3, 1, 2)] {
        let mut calls = 0;
        let range = super::editor_view::map_input_range(&(a..b), |i| {
            calls += 1;
            2 * i
        });
        assert_eq!(range, 2 * a..2 * b);
        assert_eq!(calls, expected);
    }
}

#[gpui::test]
fn input_read_ranges_match_scalar_utf16_for_every_endpoint(cx: &mut TestAppContext) {
    use flowie_doc::utf16::{from_utf16, to_utf16};
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let raw = "a😀中$x$e\u{301}b";
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, raw);
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.edit(cx, Target::Text(h.a), 0..0);
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                // Include reversed, overlong and half-surrogate ranges. In "a😀",
                // UTF-16 endpoints 2 and 3 both resolve to the end of the emoji.
                let units = raw.encode_utf16().count();
                let offsets = (0..=units + 2).chain([usize::MAX]);
                for i in offsets.clone() {
                    for j in offsets.clone() {
                        let start = from_utf16(raw, i);
                        let end = from_utf16(raw, j).max(start);
                        let mut actual = None;
                        let got = p.text_for_range(i..j, &mut actual, window, cx);
                        assert_eq!(got.as_deref(), Some(&raw[start..end]), "{i}..{j}");
                        assert_eq!(actual, Some(to_utf16(raw, start)..to_utf16(raw, end)), "{i}..{j}");
                    }
                }
                // Byte offsets are clamped independently, even inside a multibyte character.
                let offsets = (0..=raw.len() + 2).chain([usize::MAX]);
                for i in offsets.clone() {
                    for j in offsets.clone() {
                        let edit = p.edit.as_mut().unwrap();
                        edit.sel = i..j;
                        edit.reversed = i > j;
                        let got = p.selected_text_range(false, window, cx).unwrap();
                        assert_eq!(got.range, to_utf16(raw, i)..to_utf16(raw, j), "{i}..{j}");
                        assert_eq!(got.reversed, i > j);
                    }
                }
                p.set_edit_only(None, cx);
                assert!(p.selected_text_range(false, window, cx).is_none());
                let mut actual = None;
                assert!(p.text_for_range(0..1, &mut actual, window, cx).is_none());
            });
        })
        .unwrap();
}

#[gpui::test]
fn input_read_view_reuses_long_text_notes_and_mirrored_preedit(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let text = "长行正文。**标题** 与 $x^2$。".repeat(512);
    let note = "镜像备注😀。".repeat(512);
    let mirror = h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, &text);
        s.ws.tree.set_note(h.a, &note);
        let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        mirror
    });
    cx.run_until_parked();
    let mut reused = Vec::new();
    let mut check_buffer = |p: &NodePage, cx: &gpui::App, source: &str| {
        let view = p.input_text(cx);
        assert_eq!(view, source);
        reused.push(view.as_ptr() == source.as_ptr());
    };
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                let revision = h.session.read(cx).ws.tree.revision();
                for (target, raw) in [(Target::Text(h.a), &text), (Target::Text(mirror), &text), (Target::Note(mirror), &note)] {
                    p.set_edit_only(Some(Edit::new(target, raw.len())), cx);
                    let source = h.session.read(cx).ws.tree.node(h.a);
                    check_buffer(p, cx, if matches!(target, Target::Note(_)) { &source.note } else { &source.text });
                    let base = raw.encode_utf16().count();
                    assert_eq!(p.selected_text_range(false, window, cx).unwrap().range, base..base);
                    p.replace_and_mark_text_in_range(None, "拼😀yin", Some(2..4), window, cx);
                    let preedit = p.edit.as_ref().unwrap().preedit.as_ref().unwrap();
                    check_buffer(p, cx, &preedit.text);
                    assert_eq!(p.marked_text_range(window, cx), Some(base..base + 6));
                    assert_eq!(p.selected_text_range(false, window, cx).unwrap().range, base + 3..base + 4);
                    let mut actual = None;
                    assert_eq!(p.text_for_range(base + 2..base + 4, &mut actual, window, cx).as_deref(), Some("y"));
                    assert_eq!(actual, Some(base + 3..base + 4));
                    p.cancel_composition(Some(window), cx);
                    assert_eq!(p.edit_text(cx), *raw);
                    assert_eq!(h.session.read(cx).ws.tree.revision(), revision);
                }
            });
        })
        .unwrap();
    assert_eq!(reused, [true; 6], "each read view should point at the active buffer");
}

#[gpui::test]
fn math_stays_rendered_with_atomic_cursor_selection_utf16_and_two_stage_delete(cx: &mut TestAppContext) {
    use flowie_ui::text::editor::EditLayout;
    use gpui::{point, px, size, Bounds, EntityInputHandler};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let raw = "前😀$x^2$后";
    // "前" = 0..3 (1 UTF-16), "😀" = 3..7 (2 UTF-16), "$x^2$" = 7..12 (5 UTF-16), "后" = 12..15 (1 UTF-16)
    let (zoomed, row, stay_row, bs_display_row, bs_esc_row) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "page");
        let row = s.ws.tree.create_at(zoomed, 0, raw);
        let stay_row = s.ws.tree.create_at(zoomed, 1, "x $$ y $$$$ z $$   $$ w $unclosed");
        let bs_display_row = s.ws.tree.create_at(zoomed, 2, "a$$b$$c");
        let bs_esc_row = s.ws.tree.create_at(zoomed, 3, "a\\$b");
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, row, stay_row, bs_display_row, bs_esc_row)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));

    let run_cmd = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, id: &str| {
        cx.update(|window, cx| {
            page.update(cx, |p, cx| p.handle_command(&CommandId::new(id), &json!({}), window, cx)).unwrap();
        });
        cx.run_until_parked();
    };

    // 1. Caret at 0: `$x^2$` is folded and rendered via `EditLayout::Segmented`.
    page.update(cx, |p, cx| p.begin_edit(Target::Text(row), 0, false, cx));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert!(matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_))));
    });

    // 2. Clicking left half vs right half of folded `$x^2$` snaps to `raw_range.start` (7) vs `raw_range.end` (12).
    page.read_with(cx, |p, cx| {
        let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
        let map = p.edit_map(cx);
        let (left_pt, lh) = layout.position_for_raw(7, &map).unwrap();
        let (right_pt, _) = layout.position_for_raw(12, &map).unwrap();
        assert!(right_pt.x > left_pt.x + px(2.));
        let mid_y = left_pt.y + lh * 0.5;
        assert_eq!(p.index_for_point(point(left_pt.x + px(0.5), mid_y), cx), Some(7));
        assert_eq!(p.index_for_point(point(right_pt.x - px(0.5), mid_y), cx), Some(12));
    });

    // 3. UTF-16 `EntityInputHandler` queries work accurately while `$x^2$` is folded next to emoji.
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            let sel16 = p.selected_text_range(false, window, cx).unwrap();
            assert_eq!(sel16.range, 0..0);
            let mut actual = None;
            assert_eq!(p.text_for_range(0..9, &mut actual, window, cx).as_deref(), Some("前😀$x^2$后"));
            assert_eq!(actual, Some(0..9));
            let b_emoji = p.bounds_for_range(1..3, Bounds::default(), window, cx).unwrap();
            let b_tail = p.bounds_for_range(8..9, Bounds::default(), window, cx).unwrap();
            assert!(b_tail.origin.x > b_emoji.origin.x);
            let end_utf16 = p.character_index_for_point(point(b_tail.right() + px(20.), b_tail.center().y), window, cx);
            assert_eq!(end_utf16, Some(9));
            // Replace trailing "后" (UTF-16 8..9) via IME `replace_text_in_range` and restore it.
            p.replace_text_in_range(Some(8..9), "末", window, cx);
            assert_eq!(p.edit_text(cx), "前😀$x^2$末");
            p.replace_text_in_range(Some(8..9), "后", window, cx);
            p.move_caret(0, false, cx);
        });
    });
    cx.run_until_parked();

    // 4. Right arrow steps onto 3 ("😀"), then 7 (before `$x^2$`), then atomically jumps across `$x^2$` to 12, then 15.
    // Formula stays rendered (`EditLayout::Segmented`) at every step.
    for expected in [3, 7, 12, 15] {
        run_cmd(&page, cx, "edit.right");
        assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), expected..expected);
        assert!(page.read_with(cx, |p, _| matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_)))));
    }

    // Left arrow steps back atomically (`15 -> 12 -> 7 -> 3 -> 0`) while keeping `$x^2$` rendered.
    for expected in [12, 7, 3, 0] {
        run_cmd(&page, cx, "edit.left");
        assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), expected..expected);
        assert!(page.read_with(cx, |p, _| matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_)))));
    }

    // 5. Shift-selection and Select All select across `$x^2$` atomically while keeping it rendered.
    page.update(cx, |p, cx| p.move_caret(7, false, cx));
    cx.run_until_parked();
    run_cmd(&page, cx, "edit.select_right");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), 7..12);
    assert!(page.read_with(cx, |p, _| matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_)))));

    run_cmd(&page, cx, "edit.select_all");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), 0..15);
    assert!(page.read_with(cx, |p, _| matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_)))));

    // 6. Empty `$$`, `$$$$`, whitespace `$$   $$`, unclosed `$unclosed`, and escaped `\$` stay `Plain`.
    for stay_text in ["x $$ y", "x $$$$ y", "x $$   $$ y", "x \\$y$ z", "x $unclosed y"] {
        session.update(cx, |s, cx| {
            s.ws.tree.set_text(stay_row, stay_text);
            s.commit_structure(None, None, None, false, false, cx);
        });
        page.update(cx, |p, cx| p.begin_edit(Target::Text(stay_row), 0, false, cx));
        cx.run_until_parked();
        assert!(
            page.read_with(cx, |p, _| matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Plain { .. }))),
            "{stay_text:?} should stay expanded as Plain"
        );
    }

    // 7. Two-stage Backspace/Delete on `$x^2$` and `$$b$$` (1st press selects capsule, 2nd press deletes it),
    // while escaped `\$` still deletes normally.
    page.update(cx, |p, cx| p.begin_edit(Target::Text(row), 12, false, cx));
    cx.run_until_parked();
    run_cmd(&page, cx, "edit.backspace");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), 7..12);
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), raw);
    run_cmd(&page, cx, "edit.backspace");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "前😀后");
    run_cmd(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), raw);

    page.update(cx, |p, cx| p.begin_edit(Target::Text(row), 7, false, cx));
    cx.run_until_parked();
    run_cmd(&page, cx, "edit.delete");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), 7..12);
    run_cmd(&page, cx, "edit.delete");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "前😀后");

    page.update(cx, |p, cx| p.begin_edit(Target::Text(bs_display_row), 6, false, cx));
    cx.run_until_parked();
    run_cmd(&page, cx, "edit.backspace");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), 1..6);
    run_cmd(&page, cx, "edit.backspace");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(bs_display_row).text.clone()), "ac");

    page.update(cx, |p, cx| p.begin_edit(Target::Text(bs_esc_row), 3, false, cx));
    cx.run_until_parked();
    run_cmd(&page, cx, "edit.backspace");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(bs_esc_row).text.clone()), "ab");
}

#[gpui::test]
fn segmented_multiline_and_display_math_vertical_navigation_and_heights(cx: &mut TestAppContext) {
    use flowie_ui::text::editor::EditLayout;
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let raw = "alpha $\\frac{a}{b}$ beta\n$$\\int_0^1 x\\,dx$$\ngamma $\\sqrt{y}$ delta";
    let (zoomed, plain_row, math_row) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "page");
        let plain_row = s.ws.tree.create_at(zoomed, 0, "single line");
        let math_row = s.ws.tree.create_at(zoomed, 1, raw);
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, plain_row, math_row)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Height prediction accounts for `$$…$$` display math blocks.
    let (plain_h, math_h) = cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            let spacing = p.config.read(cx).config().line_spacing;
            let h0 = p.predict_row_height(plain_row, 1, None, spacing, window, cx);
            let h1 = p.predict_row_height(math_row, 1, None, spacing, window, cx);
            (h0, h1)
        })
    });
    assert!(math_h > plain_h * 2.2, "display math + 2 text lines ({math_h}) must exceed 2 plain lines ({plain_h})");

    let run_cmd = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, id: &str| {
        cx.update(|window, cx| {
            page.update(cx, |p, cx| p.handle_command(&CommandId::new(id), &json!({}), window, cx)).unwrap();
        });
        cx.run_until_parked();
    };

    // Start on line 1 ("alpha $\frac{a}{b}$ beta", indices 0..24).
    page.update(cx, |p, cx| p.begin_edit(Target::Text(math_row), 0, false, cx));
    cx.run_until_parked();
    assert!(page.read_with(cx, |p, _| matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_)))));

    // `edit.end` and `edit.home` span the full `VisualLine` containing folded inline math.
    run_cmd(&page, cx, "edit.end");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), 24..24);
    run_cmd(&page, cx, "edit.home");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().sel.clone()), 0..0);

    // Word motion skips across folded inline math `$\frac{a}{b}$` (6..19) as a single unit.
    run_cmd(&page, cx, "edit.word_right");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret()), 5);
    run_cmd(&page, cx, "edit.word_right");
    assert_eq!(page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret()), 19);
    page.update(cx, |p, cx| p.move_caret(0, false, cx));
    cx.run_until_parked();

    // `edit.down` moves from line 1 onto line 2 (`$$\int_0^1 x\,dx$$`, indices 25..43), unfolding it while inline math stays folded.
    run_cmd(&page, cx, "edit.down");
    let on_display_math = page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret());
    assert!((25..=43).contains(&on_display_math), "expected caret on display math line, got {on_display_math}");
    assert!(page.read_with(cx, |p, _| matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_)))));

    // `edit.down` again moves onto line 3 ("gamma $\sqrt{y}$ delta", indices 44..66).
    run_cmd(&page, cx, "edit.down");
    let on_line3 = page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret());
    assert!(on_line3 >= 44, "expected caret on line 3, got {on_line3}");

    // `edit.up` twice returns back to line 1.
    run_cmd(&page, cx, "edit.up");
    run_cmd(&page, cx, "edit.up");
    let back_on_line1 = page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret());
    assert!(back_on_line1 <= 24, "expected caret back on line 1, got {back_on_line1}");
}

#[gpui::test]
fn internal_link_zooms_parents_and_top_level_but_locates_nested_leaves(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::page::{PageEvent, PageRoute};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (top_leaf, folder, nested_parent, nested_leaf) = session.update(cx, |s, cx| {
        let top_leaf = s.ws.tree.create_at(ROOT, 0, "Top level leaf");
        let folder = s.ws.tree.create_at(ROOT, 1, "Folder");
        let nested_parent = s.ws.tree.create_at(folder, 0, "Nested parent");
        let _grandchild = s.ws.tree.create_at(nested_parent, 0, "Grandchild");
        let nested_leaf = s.ws.tree.create_at(folder, 1, "Nested leaf");
        s.commit_structure(None, None, None, false, false, cx);
        (top_leaf, folder, nested_parent, nested_leaf)
    });

    session.read_with(cx, |s, _| {
        assert!(super::navigation::should_zoom_internal_link(&s.ws.tree, top_leaf));
        assert!(super::navigation::should_zoom_internal_link(&s.ws.tree, nested_parent));
        assert!(!super::navigation::should_zoom_internal_link(&s.ws.tree, nested_leaf));
    });

    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, top_leaf, Default::default(), cx));
    let events: Rc<RefCell<Vec<PageEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sink = events.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&page, move |_, ev: &PageEvent, _| {
            events_sink.borrow_mut().push(ev.clone());
        })
    });
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.open_internal_link(nested_parent, window, cx);
                p.open_internal_link(nested_leaf, window, cx);
            });
        })
        .unwrap();
    cx.run_until_parked();

    let evs = events.borrow();
    assert!(matches!(evs.first(), Some(PageEvent::Navigate(PageRoute::Node(id))) if *id == nested_parent));
    assert!(matches!(
        evs.get(1),
        Some(PageEvent::FocusRestoreAndOpen { parent, focus_node }) if *parent == folder && *focus_node == nested_leaf
    ));
}

#[gpui::test]
fn mirror_source_command_follows_the_original_and_gates_stale_or_hidden_targets(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let mirror = h.session.update(cx, |s, cx| {
        let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        mirror
    });
    cx.run_until_parked();
    let enabled = |cx: &mut TestAppContext| {
        h.page.read_with(cx, |p, cx| p.command_state(&CommandId::new("nav.mirror_source"), &json!({}), cx).enabled)
    };
    h.edit(cx, Target::Text(mirror), 0..0);
    assert!(enabled(cx));
    h.command(cx, "nav.mirror_source");
    h.page.read_with(cx, |p, _| assert_eq!(p.editing_node(), Some(h.a), "the command must focus the real row, not zoom into the mirror"));
    assert!(!enabled(cx));
    h.edit(cx, Target::Text(mirror), 0..0);
    // An in-progress composition on a mirror lives in the preedit buffer,
    // not in the mirror record (whose own text is empty).
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                use gpui::EntityInputHandler as _;
                p.replace_and_mark_text_in_range(None, "zhong", None, window, cx);
                assert!(p.is_composing());
            })
        })
        .unwrap();
    assert!(!enabled(cx));
    h.command(cx, "nav.mirror_source");
    h.page.read_with(cx, |p, cx| {
        assert!(p.is_composing());
        assert_eq!(p.editing_node(), Some(mirror));
        assert_eq!(p.edit_text(cx), "zhonghéllo wörld");
        assert_eq!(h.session.read(cx).ws.tree.node(h.a).text, "héllo wörld");
    });
    h.page.update(cx, |p, cx| p.cancel_composition(None, cx));
    h.edit(cx, Target::Text(mirror), 0..0);
    h.session.update(cx, |s, _| {
        s.ws.tree.set_completed(h.a, true);
        s.hide_completed = true;
    });
    assert!(!enabled(cx));
    h.session.update(cx, |s, _| s.hide_completed = false);
    assert!(enabled(cx));
    h.session.update(cx, |s, _| s.ws.tree.trash(h.a));
    assert!(!enabled(cx));
}

#[gpui::test]
fn mirror_source_command_requests_the_canonical_leaf_on_another_page(cx: &mut TestAppContext) {
    use crate::page::PageEvent;
    use std::{cell::Cell, rc::Rc};

    let h = Harness::new(cx);
    let (folder, leaf, mirror) = h.session.update(cx, |s, cx| {
        let folder = s.ws.tree.create_at(ROOT, 1, "Original page");
        let leaf = s.ws.tree.create_at(folder, 0, "Original leaf");
        let mirror = s.ws.tree.create_mirror(leaf, h.zoomed, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (folder, leaf, mirror)
    });
    cx.run_until_parked();
    let request = Rc::new(Cell::new(None));
    let sink = request.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&h.page, move |_, event: &PageEvent, _| {
            if let PageEvent::FocusRestoreAndOpen { parent, focus_node } = event {
                sink.set(Some((*parent, *focus_node)));
            }
        })
    });
    h.edit(cx, Target::Text(mirror), 0..0);
    h.command(cx, "nav.mirror_source");
    cx.run_until_parked();
    assert_eq!(request.get(), Some((folder, leaf)));
}

#[gpui::test]
fn mirror_source_path_tracks_canonical_ancestors_without_marking_virtual_children(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (folder, original, child, mirror) = h.session.update(cx, |s, cx| {
        let shelf = s.ws.tree.create_at(ROOT, 1, "**Library**");
        let folder = s.ws.tree.create_at(shelf, 0, "2025");
        let original = s.ws.tree.create_at(folder, 0, "Problem");
        let child = s.ws.tree.create_at(original, 0, "Answer");
        let mirror = s.ws.tree.create_mirror(original, h.zoomed, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (folder, original, child, mirror)
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, cx| {
        let projected = p.model.rows.iter().find(|r| r.id.is_virtual() && h.session.read(cx).ws.tree.resolve(r.id) == child).unwrap();
        assert_eq!(p.row_marks(projected.id, cx).mirror_source, None);
        assert_eq!(p.row_marks(original, cx).mirror_source, None);
        assert_eq!(p.row_marks(mirror, cx).mirror_source, Some(original));
        assert_eq!(p.mirror_source_path(original, cx), "Library › 2025");
    });
    h.session.update(cx, |s, _| s.ws.tree.set_text(folder, "2026"));
    h.page.read_with(cx, |p, cx| assert_eq!(p.mirror_source_path(original, cx), "Library › 2026"));
    h.page.update(cx, |p, cx| {
        p.compact_capture = true;
        assert_eq!(p.row_marks(mirror, cx).mirror_source, None);
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn mirror_source_path_click_locates_a_parent_row_instead_of_zooming_into_it(cx: &mut TestAppContext) {
    use gpui::{px, size, Modifiers};

    let mut tree = Tree::new();
    let parent = tree.create_at(ROOT, 0, &"Notes › 章节 › ".repeat(12));
    let original = tree.create_at(parent, 0, "Original");
    tree.create_at(original, 0, "Child");
    let page_id = tree.create_at(ROOT, 1, "Reading");
    let mirror = tree.create_mirror(original, page_id, 0).unwrap();
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, page_id, Default::default(), cx).with_ephemeral("Home"));
    for width in [320., 1440., 960.] {
        cx.simulate_resize(size(px(width), px(520.)));
        cx.run_until_parked();
        let path = cx.debug_bounds("mirror-source").expect("mirrors must expose a clickable source path");
        let row = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(mirror).unwrap()).unwrap());
        assert!(row.contains(&path.center()) && path.right() <= row.right(), "path {path:?} outside {row:?}");
        assert!(path.size.width > px(0.) && path.size.width <= px(320.));
    }
    let path = cx.debug_bounds("mirror-source").unwrap();
    cx.simulate_click(path.center(), Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, parent);
        assert_eq!(p.editing_node(), Some(original));
    });
}

#[gpui::test]
fn open_and_locate_expands_collapsed_ancestors_and_flashes_target(cx: &mut TestAppContext) {
    use flowie_ui::ui::anim::Channel;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (other, folder, mid, leaf) = session.update(cx, |s, cx| {
        let other = s.ws.tree.create_at(ROOT, 0, "Other page");
        let folder = s.ws.tree.create_at(ROOT, 1, "Folder");
        let mid = s.ws.tree.create_at(folder, 0, "Collapsed middle");
        let leaf = s.ws.tree.create_at(mid, 0, "Target leaf");
        s.ws.tree.set_collapsed(mid, true);
        s.commit_structure(None, None, None, false, false, cx);
        (other, folder, mid, leaf)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, other, Default::default(), cx));
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| p.open_and_locate(folder, leaf, window, cx));
        })
        .unwrap();
    cx.run_until_parked();

    page.read_with(cx, |p, cx| {
        assert_eq!(p.model.zoom, folder);
        assert!(!session.read(cx).ws.tree.node(mid).collapsed, "collapsed ancestor must be expanded");
        assert!(p.model.display_index(leaf).is_some(), "located leaf must be visible in display rows");
        assert_eq!(p.editing_node(), Some(leaf));
        assert!(p.anims.t(leaf, Channel::Flash).is_some(), "located leaf must pulse with Channel::Flash");
    });
}

#[gpui::test]
fn search_inline_expansion_does_not_mutate_collapsed_and_clears_on_query_clear_or_zoom(cx: &mut TestAppContext) {
    use flowie_core::SearchRole;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (proj, hit, child_a, child_b) = session.update(cx, |s, cx| {
        let proj = s.ws.tree.create_at(ROOT, 0, "Project");
        let hit = s.ws.tree.create_at(proj, 0, "target item");
        let child_a = s.ws.tree.create_at(hit, 0, "sub detail a");
        let child_b = s.ws.tree.create_at(hit, 1, "sub detail b");
        s.ws.tree.set_collapsed(hit, true);
        s.commit_structure(None, None, None, false, false, cx);
        (proj, hit, child_a, child_b)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    page.update(cx, |p, cx| p.set_query("target".into(), cx));
    page.read_with(cx, |p, _| {
        assert_eq!(
            p.model.rows.iter().map(|r| (r.id, r.role)).collect::<Vec<_>>(),
            vec![(proj, SearchRole::Ancestor), (hit, SearchRole::Match)]
        );
    });

    // Expanding in search reveals children inline without touching persistent collapsed state.
    page.update(cx, |p, cx| p.toggle_fold(hit, cx));
    assert!(session.read_with(cx, |s, _| s.ws.tree.node(hit).collapsed));
    page.read_with(cx, |p, _| {
        assert_eq!(
            p.model.rows.iter().map(|r| (r.id, r.role)).collect::<Vec<_>>(),
            vec![
                (proj, SearchRole::Ancestor),
                (hit, SearchRole::Match),
                (child_a, SearchRole::ExpandedDescendant),
                (child_b, SearchRole::ExpandedDescendant),
            ]
        );
    });

    // Collapsing in search hides them again without touching collapsed state.
    page.update(cx, |p, cx| p.toggle_fold(hit, cx));
    assert!(session.read_with(cx, |s, _| s.ws.tree.node(hit).collapsed));
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![proj, hit]);
    });

    // Clearing query clears search_expanded and restores normal outline collapsed view.
    page.update(cx, |p, cx| p.toggle_fold(hit, cx));
    assert!(!page.read_with(cx, |p, _| p.model.search_expanded.is_empty()));
    page.update(cx, |p, cx| p.set_query(String::new(), cx));
    page.read_with(cx, |p, _| {
        assert!(p.model.search_expanded.is_empty());
        assert_eq!(p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![proj, hit]);
    });

    // Changing zoom clears search_expanded.
    page.update(cx, |p, cx| {
        p.set_query("target".into(), cx);
        p.toggle_fold(hit, cx);
    });
    assert!(!page.read_with(cx, |p, _| p.model.search_expanded.is_empty()));
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.open_zoom(proj, false, window, cx))).unwrap();
    page.read_with(cx, |p, _| {
        assert!(p.model.search_expanded.is_empty());
        assert_eq!(p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![hit]);
    });
}

#[gpui::test]
fn the_footer_lists_backlinks_a_page_at_a_time_and_reads_them_once_per_revision(cx: &mut TestAppContext) {
    use super::footer::FOOTER_PAGE;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (target, other, linkers) = session.update(cx, |s, cx| {
        let target = s.ws.tree.create_at(ROOT, 0, "Target");
        let other = s.ws.tree.create_at(ROOT, 1, "Other");
        let linkers: Vec<_> = (0..120).map(|i| s.ws.tree.create_at(other, i, &format!("link {i} to [Target](flowie:{target})"))).collect();
        s.commit_structure(None, None, None, false, false, cx);
        (target, other, linkers)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, target, Default::default(), cx));
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    let first = page.update(cx, |p, cx| {
        let (links, mirrors, refs) = p.footer_listed(cx);
        assert_eq!((links, mirrors), (FOOTER_PAGE, 0));
        assert_eq!(refs.links, linkers, "in outline order");
        assert!(std::rc::Rc::ptr_eq(&refs, &p.footer_listed(cx).2), "read once while the outline stays the same");
        refs
    });

    // Renaming the parent changes the live breadcrumb, not the ordered reference ids.
    session.update(cx, |s, cx| {
        s.ws.tree.set_text(other, "Other, edited");
        s.commit_structure(None, None, None, false, false, cx);
    });
    page.update(cx, |p, cx| {
        assert!(std::rc::Rc::ptr_eq(&first, &p.footer_listed(cx).2), "unrelated text should not sort 120 links again");
    });

    // Rewording a link or moving it from the body to the note leaves the source in the same list.
    let note = format!("updated note [new label](flowie:{target})");
    session.update(cx, |s, cx| {
        let tree = &mut s.ws.tree;
        tree.set_text(linkers[0], &format!("[alias](flowie:{target})"));
        tree.set_note(linkers[0], &note);
        tree.set_text(linkers[0], "body without a link");
        s.commit_structure(None, None, None, false, false, cx);
    });
    page.update(cx, |p, cx| {
        let refs = p.footer_listed(cx).2;
        assert!(std::rc::Rc::ptr_eq(&first, &refs), "a label edit must not reorder references");
        let tree = &session.read(cx).ws.tree;
        let src = tree.content(refs.links[0]);
        assert_eq!(flowie_editor::backlinks::backlink_source_raw(&src.text, &src.note, Some(target)), note);
        assert_eq!(tree.content(tree.parent(refs.links[0])).text, "Other, edited");
        p.heights.edges.1 = Some(300.);
        p.show_more_footer_refs(cx);
        assert!(p.heights.edges.1.is_none(), "the footer's height is measured again");
        assert_eq!(p.footer_listed(cx).0, 2 * FOOTER_PAGE);
        p.show_more_footer_refs(cx);
        assert_eq!(p.footer_listed(cx).0, linkers.len());
    });

    // Another page starts from the first page again.
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.open_zoom(other, false, window, cx))).unwrap();
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.open_zoom(target, false, window, cx))).unwrap();
    page.update(cx, |p, cx| assert_eq!(p.footer_listed(cx).0, FOOTER_PAGE));
}

#[gpui::test]
fn footer_tracks_same_count_retargets_and_structural_undo(cx: &mut TestAppContext) {
    use flowie_core::tree::Remote;

    let h = Harness::new(cx);
    let target = h.zoomed;
    let url = format!("[page](flowie:{target})");
    let (group, a, b, c, mirror) = h.session.update(cx, |s, _| {
        let tree = &mut s.ws.tree;
        let group = tree.create_at(ROOT, 1, "Group");
        let a = tree.create_at(group, 0, &url);
        let b = tree.create_at(group, 1, &url);
        let c = tree.create_at(group, 2, "no link yet");
        let mirror = tree.create_mirror(target, group, 3).unwrap();
        tree.take_journal();
        (group, a, b, c, mirror)
    });
    let check = |cx: &mut TestAppContext, links: &[NodeId], mirrors: &[NodeId]| {
        h.page.update(cx, |p, cx| {
            let refs = p.footer_listed(cx).2;
            assert_eq!(refs.links, links);
            assert_eq!(refs.mirrors, mirrors);
            assert_eq!(p.row_marks(target, cx).references, links.len());
        });
    };
    check(cx, &[a, b], &[mirror]);

    // Change membership, not count or structure, before the page even receives an event.
    let edits = h.session.update(cx, |s, _| {
        let tree = &mut s.ws.tree;
        let structure = tree.structure_rev();
        tree.set_text(a, "link removed");
        tree.set_note(c, &url);
        assert_eq!(tree.structure_rev(), structure);
        tree.take_journal()
    });
    check(cx, &[b, c], &[mirror]);
    let redo = h.session.update(cx, |s, _| s.ws.tree.revert(&edits));
    check(cx, &[a, b], &[mirror]);
    h.session.update(cx, |s, _| s.ws.tree.revert(&redo));
    check(cx, &[b, c], &[mirror]);

    // Remote mirror changes need not touch either rank or text.
    h.session.update(cx, |s, _| {
        let tree = &mut s.ws.tree;
        let structure = tree.structure_rev();
        let mut changed = tree.node(mirror).clone();
        changed.mirror = h.a;
        tree.apply_remote([Remote::Put(changed)]);
        assert_eq!(tree.structure_rev(), structure);
    });
    check(cx, &[b, c], &[]);
    h.session.update(cx, |s, _| assert!(s.ws.tree.move_to(c, group, 0)));
    check(cx, &[c, b], &[]);
    let removal = h.session.update(cx, |s, _| {
        let tree = &mut s.ws.tree;
        tree.take_journal();
        tree.trash(group);
        tree.take_journal()
    });
    check(cx, &[], &[]);
    h.session.update(cx, |s, _| s.ws.tree.revert(&removal));
    check(cx, &[c, b], &[]);
    h.session.update(cx, |s, _| s.ws.tree.delete(c));
    check(cx, &[b], &[]);
}

#[gpui::test]
fn backlink_inline_expansion_is_local_clears_on_zoom_and_invalidates_footer(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (target, linker, child, other) = session.update(cx, |s, cx| {
        let target = s.ws.tree.create_at(ROOT, 0, "Target");
        let linker = s.ws.tree.create_at(ROOT, 1, &format!("Links to [Target](flowie:{target})"));
        let child = s.ws.tree.create_at(linker, 0, "Child detail");
        s.ws.tree.set_collapsed(linker, true);
        let other = s.ws.tree.create_at(ROOT, 2, "Other");
        s.commit_structure(None, None, None, false, false, cx);
        (target, linker, child, other)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, target, Default::default(), cx));
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    page.update(cx, |p, cx| {
        p.heights.edges.1 = Some(300.);
        p.toggle_backlink_expanded(linker, cx);
        assert!(p.expanded_backlinks.contains(&linker));
        assert!(p.heights.edges.1.is_none(), "footer cached height must be invalidated on toggle");
        assert!(session.read(cx).ws.tree.node(linker).collapsed, "tree collapsed flag must not be mutated");
    });

    // Zooming to another page clears expanded backlinks.
    window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| p.open_zoom(other, false, window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.expanded_backlinks.is_empty()));

    // Expanding again and deleting the child externally prunes expanded_backlinks in reconcile_with_tree.
    page.update(cx, |p, cx| p.toggle_backlink_expanded(linker, cx));
    assert!(page.read_with(cx, |p, _| p.expanded_backlinks.contains(&linker)));
    session.update(cx, |s, cx| {
        s.ws.tree.trash(child);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(!p.expanded_backlinks.contains(&linker)));
}

#[gpui::test]
fn typewriter_mode_centers_active_line_and_allows_free_wheel_scroll(cx: &mut TestAppContext) {
    use gpui::{point, px, size, Bounds, ScrollDelta, ScrollEvent};

    assert_eq!(super::footer::footer_min_height(800., false, false), 240.);
    assert!((super::footer::footer_min_height(800., false, true) - 440.).abs() < 0.1);
    let view = Bounds::new(point(px(40.), px(40.)), size(px(800.), px(600.)));
    let delta = super::navigation::typewriter_scroll_delta(px(450.), view).unwrap();
    // 40 + 600 * 0.45 = 310 -> 450 - 310 = +140
    assert!((delta - px(140.)).abs() < px(0.5));

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (wiki, target_row) = session.update(cx, |s, cx| {
        let wiki = s.ws.tree.create_at(ROOT, 0, "Long doc");
        let mut target = ROOT;
        for i in 0..80 {
            let id = s.ws.tree.create_at(wiki, i, &format!("Bullet line number {i}"));
            if i == 70 {
                target = id;
            }
        }
        s.commit_structure(None, None, None, false, false, cx);
        (wiki, target)
    });
    let config = cx.new(|_| {
        let mut cfg = AppConfig::default();
        cfg.smooth_scroll = false;
        cfg.typewriter_mode = true;
        ConfigStore::new(cfg)
    });
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config.clone(), wiki, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Begin editing row 70 (near the bottom) and type a character -> should center around 45% of viewport.
    page.update(cx, |p, cx| {
        p.begin_edit(Target::Text(target_row), 0, true, cx);
        p.replace_edit_text(0..0, "X", false, cx);
    });
    cx.run_until_parked();

    let centered_top = page.read_with(cx, |p, cx| {
        let view = p.list.viewport_bounds();
        let ix = p.list_item(target_row).unwrap();
        let b = p.list.bounds_for_item(ix).expect("edited row must be visible");
        let center_y = b.top() + b.size.height * 0.5 - view.top();
        let target_y = view.size.height * 0.45;
        assert!((center_y - target_y).abs() < px(8.), "expected caret row at 45% ({target_y:?}), got {center_y:?}");
        p.scroll_px(cx)
    });

    // Free wheel scroll must NOT snap back to the caret.
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(120.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let after_wheel = page.read_with(cx, |p, cx| p.scroll_px(cx));
    assert!(
        (after_wheel - centered_top).abs() > 40.,
        "free wheel scroll should move away from centered position ({centered_top} -> {after_wheel})"
    );

    // Smooth scroll + typewriter mode (including segmented math bullets) must schedule wheel motion via notify without panicking outside paint.
    config.update(cx, |store, cx| store.update(cx, |c| c.smooth_scroll = true));
    let math_row = session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(wiki, 0, "Formula $x^2$ row");
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    page.update(cx, |p, cx| {
        p.begin_edit(Target::Text(math_row), 0, true, cx);
        p.replace_edit_text(0..0, "Y", false, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.wheel.running(), "smooth_scroll typewriter should arm wheel animation cleanly"));

    // Toggling typewriter_mode invalidates the cached footer height.
    page.update(cx, |p, _| p.heights.edges.1 = Some(500.));
    config.update(cx, |store, cx| store.update(cx, |c| c.typewriter_mode = false));
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.heights.edges.1.is_none_or(|h| (h - 500.).abs() > 1.)));
}

#[gpui::test]
fn reading_mode_locks_edits_while_keeping_folding_todos_links_and_search_working(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let child_of_a = h.session.update(cx, |s, cx| {
        let c = s.ws.tree.create_at(h.a, 0, "Nested child");
        s.ws.tree.set_kind(h.b, BlockKind::Todo);
        s.commit_structure(None, None, None, false, false, cx);
        c
    });
    cx.run_until_parked();

    // Start editing h.a, then toggle Reading Mode on via command.
    h.edit(cx, Target::Text(h.a), 0..2);
    assert!(h.page.read_with(cx, |p, _| p.edit.is_some()));

    h.command(cx, "outline.reading_mode");
    cx.run_until_parked();

    h.page.read_with(cx, |p, cx| {
        assert!(p.reading_mode);
        assert!(p.edit.is_none(), "reading mode must clear active edit");
        assert!(p.model.block.is_none(), "reading mode must clear block selection");
        assert!(p.inline.is_none(), "reading mode must clear inline popup");

        let rm_state = p.command_state(&CommandId::new("outline.reading_mode"), &json!({}), cx);
        assert!(rm_state.enabled && rm_state.checked);

        // Mutating commands must be disabled.
        for cmd in [
            "edit.newline",
            "edit.indent",
            "edit.outdent",
            "edit.backspace",
            "edit.delete",
            "edit.undo",
            "edit.redo",
            "format.wrap",
            "format.color",
            "format.block_kind",
            "outline.complete",
            "outline.move_up",
            "outline.delete",
            "outline.duplicate",
            "outline.move_to",
            "outline.mirror",
        ] {
            let st = p.command_state(&CommandId::new(cmd), &json!({}), cx);
            assert!(!st.enabled, "{cmd} must be disabled in reading mode");
        }

        // Folding commands stay enabled.
        for cmd in ["outline.collapse", "outline.expand", "outline.expand_all", "outline.expand_level"] {
            let st = p.command_state(&CommandId::new(cmd), &json!({}), cx);
            assert!(st.enabled, "{cmd} must stay enabled in reading mode");
        }
    });

    // Attempting to edit, append, replace text via EntityInputHandler, or run mutating commands must not change the tree.
    let rev_before = h.session.read_with(cx, |s, _| s.ws.tree.revision());
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.begin_edit(Target::Text(h.a), 0, true, cx);
                p.append_child_and_edit(window, cx);
                p.replace_text_in_range(None, "blocked", window, cx);
                p.perform_drop(h.b, cx);
            });
        })
        .unwrap();
    h.command(cx, "edit.newline");
    h.command(cx, "outline.delete");
    cx.run_until_parked();

    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.revision()), rev_before, "tree must remain unchanged");
    assert!(h.page.read_with(cx, |p, _| p.edit.is_none()));

    // Kept-enabled actions still work: folding chevron, todo checkbox completion, search, and locating.
    h.page.update(cx, |p, cx| {
        p.toggle_fold(h.a, cx);
        p.toggle_checkbox(h.b, cx);
    });
    cx.run_until_parked();
    h.session.read_with(cx, |s, _| {
        assert!(s.ws.tree.node(h.a).collapsed, "folding chevron must work in reading mode");
        assert!(s.ws.tree.node(h.b).completed, "todo checkbox must still toggle in reading mode");
    });

    // Locating a nested node expands collapsed ancestor and pulses without entering edit mode.
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| p.open_and_locate(h.zoomed, child_of_a, window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    h.page.read_with(cx, |p, cx| {
        assert!(!h.session.read(cx).ws.tree.node(h.a).collapsed);
        assert!(p.edit.is_none(), "locating in reading mode must not start editing");
        assert!(p.anims.t(child_of_a, flowie_ui::ui::anim::Channel::Flash).is_some());
    });

    // Exiting reading mode restores editing.
    h.command(cx, "outline.reading_mode");
    cx.run_until_parked();
    h.page.update(cx, |p, cx| {
        assert!(!p.reading_mode);
        p.begin_edit(Target::Text(h.a), 0, false, cx);
        assert_eq!(p.editing_node(), Some(h.a));
    });
}

#[gpui::test]
fn find_escape_resumes_the_same_end_of_a_selection(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let field = h.page.read_with(cx, |p, _| p.search_field.clone());
    h.edit(cx, Target::Text(h.b), 3..6);
    h.page.update(cx, |p, _| p.edit.as_mut().unwrap().reversed = true);

    // Stay visible, get filtered out, then manually clear a fruitless search.
    for query in ["second", "wörld", "absent"] {
        h.page.update(cx, |p, cx| {
            p.set_query(query.into(), cx);
            assert_eq!(p.editing_node(), (query == "second").then_some(h.b));
            if query == "absent" {
                p.set_query(String::new(), cx);
                assert!(p.edit.is_none(), "clearing the field is not leaving it");
            }
        });
        field.update(cx, |_, cx| cx.emit(super::TextFieldEvent::Escape));
        cx.run_until_parked();
        h.page.read_with(cx, |p, cx| {
            let e = p.edit.as_ref().unwrap();
            assert_eq!((e.target, e.sel.clone(), e.caret()), (Target::Text(h.b), 3..6, 3));
            assert!(e.reversed && e.marked.is_none());
            assert!(p.model.query.is_empty() && p.filtered_selection.is_none());
            assert_eq!(h.session.read(cx).editing_node(), Some(h.b));
        });
    }
}

#[gpui::test]
fn find_escape_command_leaves_composition_to_the_ime(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    h.edit(cx, Target::Text(h.b), 1..5);
    h.window
        .update(cx, |_, window, cx| {
            let field = h.page.read(cx).search_field.clone();
            h.page.update(cx, |p, cx| p.find(window, cx));
            field.update(cx, |f, cx| f.replace_and_mark_text_in_range(None, "查", None, window, cx));
            h.page.update(cx, |p, cx| p.escape(window, cx));
            assert!(field.read(cx).is_focused(window) && field.read(cx).is_composing());
            field.update(cx, |f, cx| f.unmark_text(window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(h.page.read_with(cx, |p, _| p.editing_node()), None);
    h.command(cx, "search.escape");
    h.page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().unwrap();
        assert_eq!((e.target, e.sel.clone()), (Target::Text(h.b), 1..5));
    });
    assert!(h.window.update(cx, |_, window, cx| h.page.read(cx).focus.is_focused(window)).unwrap());
}

#[gpui::test]
fn find_escape_validates_the_mirrored_note_after_external_changes(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let mirror = h.session.update(cx, |s, cx| {
        s.ws.tree.set_note(h.b, "abcdef");
        let id = s.ws.tree.create_mirror(h.b, h.zoomed, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    cx.run_until_parked();
    h.edit(cx, Target::Note(mirror), 2..6);
    h.page.update(cx, |p, cx| p.set_query("absent".into(), cx));
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_note(h.b, "中");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.page.update(cx, |p, cx| {
        p.dismiss_search(cx);
        let e = p.edit.as_ref().unwrap();
        assert_eq!((e.target, e.sel.clone()), (Target::Note(mirror), 0..3));
        p.set_query("absent".into(), cx);
    });
    h.session.update(cx, |s, cx| {
        s.ws.tree.trash(mirror);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.page.update(cx, |p, cx| {
        p.dismiss_search(cx);
        assert_eq!(p.editing_node(), Some(h.a), "never resume on the surviving source");
    });
}

#[gpui::test]
fn find_escape_does_not_resurrect_an_abandoned_selection(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.page.update(cx, |p, cx| {
        let hide = |p: &mut NodePage, cx: &mut Context<NodePage>| {
            p.set_edit_only(Some(Edit::new(Target::Text(h.b), 4)), cx);
            p.set_query("wörld".into(), cx);
            assert!(p.filtered_selection.is_some());
        };
        hide(p, cx);
        p.set_edit_only(Some(Edit::new(Target::Text(h.a), 3)), cx);
        p.dismiss_search(cx);
        assert_eq!(p.caret(), Some(flowie_core::Caret::text(h.a, 3)));
        hide(p, cx);
        p.set_reading_mode(true, cx);
        p.dismiss_search(cx);
        assert!(p.edit.is_none() && p.filtered_selection.is_none());
        p.set_reading_mode(false, cx);
        hide(p, cx);
        p.prepare_zoom(ROOT, cx);
        p.dismiss_search(cx);
        assert_eq!(p.editing_node(), Some(h.zoomed));
    });
}

#[gpui::test]
fn a_new_search_leaves_out_the_bullet_the_caret_was_in_unless_it_matches(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (plain, hit) = session.update(cx, |s, cx| {
        let plain = s.ws.tree.create_at(ROOT, 0, "plain words");
        let hit = s.ws.tree.create_at(ROOT, 1, "a needle here");
        s.commit_structure(None, None, None, false, false, cx);
        (plain, hit)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.run_until_parked();
    let rows = |cx: &mut TestAppContext| page.read_with(cx, |p, _| p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>());

    // The caret sits in a bullet that doesn't match: the search leaves it out, and the edit ends.
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(plain), 0)), cx);
        p.set_query("needle".into(), cx);
    });
    cx.run_until_parked();
    assert_eq!(rows(cx), [hit]);
    assert_eq!(page.read_with(cx, |p, _| p.editing_node()), None);

    // The caret sits in one that matches: it stays, and stays while edits make it stop matching.
    page.update(cx, |p, cx| {
        p.set_query(String::new(), cx);
        p.set_edit_only(Some(Edit::new(Target::Text(hit), 0)), cx);
        p.set_query("needle".into(), cx);
    });
    cx.run_until_parked();
    assert_eq!(rows(cx), [hit]);
    assert_eq!(page.read_with(cx, |p, _| p.editing_node()), Some(hit));
    session.update(cx, |s, _| s.ws.tree.set_text(hit, "a pin here"));
    page.update(cx, |p, cx| p.refresh(false, cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), [hit], "the bullet being edited in the results stays");

    // A different query starts over: the edited bullet no longer matches, so it goes.
    page.update(cx, |p, cx| p.set_query("needles".into(), cx));
    cx.run_until_parked();
    assert!(rows(cx).is_empty());
    assert_eq!(page.read_with(cx, |p, _| p.editing_node()), None);
}

#[gpui::test]
fn search_keeps_edited_row_visible_and_expands_parent_on_newline_and_indent(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (proj, hit, sib) = session.update(cx, |s, cx| {
        let proj = s.ws.tree.create_at(ROOT, 0, "Project");
        let hit = s.ws.tree.create_at(proj, 0, "target alpha");
        let sib = s.ws.tree.create_at(proj, 1, "target beta");
        s.commit_structure(None, None, None, false, false, cx);
        (proj, hit, sib)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    page.update(cx, |p, cx| {
        p.set_query("target".into(), cx);
        p.set_edit_only(Some(Edit::new(Target::Text(hit), 12)), cx);
    });
    // Editing text so it no longer matches keeps it visible while actively edited.
    session.update(cx, |s, _| s.ws.tree.set_text(hit, "renamed item"));
    page.update(cx, |p, cx| p.refresh(false, cx));
    page.read_with(cx, |p, _| {
        assert!(p.model.rows.iter().any(|r| r.id == hit), "active edited row must stay visible during search");
        assert!(p.model.rows.iter().any(|r| r.id == proj), "ancestor of active edited row must stay visible");
    });

    // Indenting `sib` under `hit` while searching adds `hit` to search_expanded so `sib` stays visible.
    session.update(cx, |s, _| s.ws.tree.set_text(hit, "target alpha"));
    page.update(cx, |p, cx| {
        p.refresh(false, cx);
        p.set_edit_only(Some(Edit::new(Target::Text(sib), 0)), cx);
    });
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.indent(window, cx))).unwrap();
    page.read_with(cx, |p, _| {
        assert!(p.model.search_expanded.contains(&hit));
        assert!(p.model.rows.iter().any(|r| r.id == sib));
    });

    // Newline at the end of `sib` creates a new sibling under `hit`; `hit` is expanded and the new child stays visible.
    page.update(cx, |p, cx| {
        p.model.search_expanded.clear();
        p.refresh(false, cx);
        p.set_edit_only(Some(Edit::new(Target::Text(sib), "target beta".len())), cx);
    });
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.newline(window, cx))).unwrap();
    let created = page.read_with(cx, |p, _| p.editing_node().unwrap());
    assert_ne!(created, sib);
    page.update(cx, |p, cx| {
        p.set_edit_only(None, cx);
        p.refresh(false, cx);
    });
    page.read_with(cx, |p, _| {
        assert!(p.model.search_expanded.contains(&hit));
        assert!(p.model.rows.iter().any(|r| r.id == created), "newly added child should remain visible via search_expanded");
    });
}

#[gpui::test]
fn templates_toggle_command_persists_in_prefs_and_filters_deleted(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.edit(cx, Target::Text(h.a), 0..0);

    // Initially not a template.
    let st0 = h.page.read_with(cx, |p, cx| p.command_state(&CommandId::new("outline.toggle_template"), &json!({}), cx));
    assert!(st0.enabled && !st0.checked);

    // Toggle on via command.
    h.command(cx, "outline.toggle_template");
    cx.run_until_parked();
    h.session.read_with(cx, |s, _| {
        assert!(s.is_template(h.a));
        assert_eq!(s.active_templates(), vec![h.a]);
        assert_eq!(s.ws.pref("templates"), Some(h.a.to_string().as_str()));
    });
    let st1 = h.page.read_with(cx, |p, cx| p.command_state(&CommandId::new("outline.toggle_template"), &json!({}), cx));
    assert!(st1.enabled && st1.checked);

    // Trashing the node dynamically hides it from active_templates without crashing.
    h.session.update(cx, |s, cx| {
        s.ws.tree.trash(h.a);
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.session.read_with(cx, |s, _| {
        assert!(s.active_templates().is_empty());
        assert!(!s.is_template(h.a));
    });

    // Restoring brings it back; toggling off removes it from PREFS["templates"].
    h.session.update(cx, |s, cx| {
        s.restore_trash(h.a, cx);
    });
    h.edit(cx, Target::Text(h.a), 0..0);
    h.command(cx, "outline.toggle_template");
    h.session.read_with(cx, |s, _| {
        assert!(!s.is_template(h.a));
        assert!(s.active_templates().is_empty());
        assert_eq!(s.ws.pref("templates"), Some(""));
    });
}

#[gpui::test]
fn template_notice_shortens_only_the_confirmation_not_the_slash_result(cx: &mut TestAppContext) {
    use crate::services::session::SessionEvent;
    use flowie_ui::i18n::t;

    let original = format!("{}帆影", "雨落在檐下，远处的灯光映着书页。".repeat(24));
    let name = "Project Overview 2026 Review";
    let mut tree = Tree::new();
    let source = tree.create_at(ROOT, 0, &original);
    let target = tree.create_at(ROOT, 1, "");
    let short = tree.create_at(ROOT, 2, "周报");
    let family = "👨‍👩‍👧‍👦";
    let prefix = format!("{}e\u{301}", family.repeat(8));
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let notices = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = notices.clone();
    let _sub = cx.update(|app| {
        app.subscribe(&session, move |_, event: &SessionEvent, _| {
            if let SessionEvent::Toast(message) = event {
                observed.borrow_mut().push(message.clone());
            }
        })
    });
    session.update(cx, |s, cx| {
        assert!(s.toggle_template(source, cx));
        assert_eq!(s.template_display_name(source), original);
        assert!(s.set_template_meta(source, name, "weekly", cx));
        assert_eq!(DocumentSession::templates_in(&s.ws)[0].name, name);
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(target), 0, window, cx);
        p.replace_edit_text(0..0, "/", false, cx);
        p.replace_edit_text(1..1, "帆影", false, cx);
        let entries = p.inline_entries(cx);
        assert_eq!(entries[0].label, name);
        assert!(entries[0].detail.starts_with("/weekly"));
        assert!(p.inline_confirm(None, window, cx));
    });
    session.update(cx, |s, cx| {
        assert_eq!(s.ws.tree.node(target).text, original);
        assert!(!s.toggle_template(source, cx));
        assert_eq!(s.ws.tree.node(source).text, original);
        assert!(!s.is_template(source));
        assert!(s.toggle_template(short, cx));
        assert!(s.set_template_meta(short, &format!("{prefix}{family}"), "", cx));
        assert!(!s.toggle_template(short, cx));
    });
    cx.run_until_parked();
    assert_eq!(
        notices.borrow().as_slice(),
        [
            t!("toast.template_saved", name = "雨落在檐下，远处…"),
            t!("toast.template_removed", name = "Project Overview…"),
            t!("toast.template_saved", name = "周报"),
            t!("toast.template_removed", name = format!("{prefix}…")),
        ]
    );
}

#[gpui::test]
fn styles_switched_on_at_the_caret_wait_for_text(cx: &mut TestAppContext) {
    use flowie_ui::text::rich::CaretFoot;
    let h = Harness::new(cx);
    let foot = |p: &NodePage, cx: &gpui::App| p.caret_foot(&p.edit_map(cx), cx);
    let caret = |p: &NodePage| p.edit.as_ref().unwrap().sel.clone();
    let start = |raw: &str, at: usize, cx: &mut TestAppContext| {
        h.session.update(cx, |s, cx| {
            s.ws.tree.set_text(h.b, raw);
            s.commit_structure(None, None, None, false, false, cx);
        });
        h.edit(cx, Target::Text(h.b), at..at);
    };
    let text = |cx: &mut TestAppContext| h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone());

    // Nothing is written until text arrives, and one undo removes text and markers together.
    start("甲", 3, cx);
    h.page.update(cx, |p, cx| {
        p.wrap("**", "**", cx);
        assert_eq!(p.edit_text(cx), "甲");
        assert_eq!(foot(p, cx), CaretFoot::Both);
        p.replace_edit_text(3..3, "乙", false, cx);
        assert_eq!(p.edit_text(cx), "甲**乙**");
        assert_eq!(foot(p, cx), CaretFoot::Before);
        // The same key at the end steps out, and back in.
        p.wrap("**", "**", cx);
        assert_eq!((caret(p), foot(p, cx)), (10..10, CaretFoot::None));
        p.wrap("**", "**", cx);
        assert_eq!(caret(p), 8..8);
    });
    h.command(cx, "edit.undo");
    assert_eq!(text(cx), "甲");

    // Pressing the key twice, or moving away, leaves nothing behind.
    h.page.update(cx, |p, cx| {
        p.move_caret(3, false, cx);
        p.wrap("*", "*", cx);
        p.wrap("*", "*", cx);
        assert_eq!(foot(p, cx), CaretFoot::None);
        p.wrap("==", "==", cx);
        p.move_caret(0, false, cx);
        p.move_caret(3, false, cx);
        p.replace_edit_text(3..3, "x", false, cx);
        assert_eq!(p.edit_text(cx), "甲x");
    });

    // Several styles at once, and a space typed first.
    start("a", 1, cx);
    h.page.update(cx, |p, cx| {
        p.wrap("**", "**", cx);
        p.wrap("*", "*", cx);
        p.replace_edit_text(1..1, " ", false, cx);
        p.replace_edit_text(2..2, "b", false, cx);
        assert_eq!(p.edit_text(cx), "a ***b***");
    });

    // Words typed in italics never show their asterisks.
    start("", 0, cx);
    h.page.update(cx, |p, cx| {
        p.wrap("*", "*", cx);
        for ch in ["a", " ", "b"] {
            p.replace_edit_text(caret(p), ch, false, cx);
            let raw = p.edit_text(cx);
            assert_eq!(p.edit_map(cx).display_len(), raw.replace('*', "").len(), "{raw:?}");
        }
        assert_eq!(p.edit_text(cx), "*a* *b*");
    });

    // Switching a style off inside it splits it.
    start("**ab**", 3, cx);
    h.page.update(cx, |p, cx| {
        p.wrap("**", "**", cx);
        p.replace_edit_text(3..3, "x", false, cx);
        p.replace_edit_text(caret(p), "y", false, cx);
        assert_eq!(p.edit_text(cx), "**a**xy**b**");
    });
}

/// ⌘/ opens the format bar: one more key colors or clears, and anything else types as usual.
#[gpui::test]
fn the_format_bar_takes_one_key(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    let h = Harness::new(cx);
    let start = |raw: &str, sel: std::ops::Range<usize>, cx: &mut TestAppContext| {
        h.session.update(cx, |s, cx| {
            s.ws.tree.set_text(h.b, raw);
            s.commit_structure(None, None, None, false, false, cx);
        });
        h.edit(cx, Target::Text(h.b), sel);
        h.command(cx, "format.bar");
    };
    let key = |text: &str, cx: &mut TestAppContext| {
        h.window.update(cx, |_, window, cx| h.page.update(cx, |p, cx| p.replace_text_in_range(None, text, window, cx))).unwrap();
        h.page.read_with(cx, |p, cx| (p.edit_text(cx).to_string(), p.toolbar_open()))
    };
    let text = |cx: &mut TestAppContext| h.page.read_with(cx, |p, cx| (p.edit_text(cx).to_string(), p.toolbar_open()));

    // A digit colors the selection and closes the bar; Enter repeats the last color.
    start("one two", 0..3, cx);
    assert_eq!(text(cx).1, Some(true));
    assert_eq!(key("5", cx), ("{blue}one{/} two".into(), None));
    start("one two", 4..7, cx);
    h.command(cx, "edit.newline");
    assert_eq!(text(cx), ("one {blue}two{/}".into(), None));
    // Picking the color it already has keeps it, and 0 takes it off.
    start("{blue}one{/}", 6..9, cx);
    assert_eq!(key("5", cx).0, "{blue}one{/}");
    start("{blue}one{/}", 6..9, cx);
    assert_eq!(key("0", cx).0, "one");
    // Backspace clears the styles, not the letters.
    start("**{red}one{/}** two", 7..10, cx);
    h.command(cx, "edit.backspace");
    assert_eq!(text(cx), ("one two".into(), None));
    // 9 is not a color and must not replace the selected text; a letter still does.
    start("one", 0..3, cx);
    assert_eq!(key("9", cx), ("one".into(), Some(true)));
    assert_eq!(key("x", cx), ("x".into(), None));
    // The style shortcuts keep the bar open, and pressing ⌘/ again closes it.
    start("one", 0..3, cx);
    h.page.update(cx, |p, cx| p.wrap("**", "**", cx));
    assert_eq!(text(cx), ("**one**".into(), Some(true)));
    h.command(cx, "format.bar");
    assert_eq!(text(cx).1, None);

    // At a bare caret the color is for the text typed next, never the whole bullet.
    start("one ", 4..4, cx);
    assert_eq!(key("1", cx), ("one ".into(), None));
    assert_eq!(key("a", cx).0, "one {red}a{/}");
    assert_eq!(key("b", cx).0, "one {red}ab{/}");
    h.command(cx, "format.bar");
    assert_eq!(key("0", cx).0, "one {red}ab{/}");
    assert_eq!(key("c", cx).0, "one {red}ab{/}c");
    // Color joins the other pending styles.
    start("", 0..0, cx);
    key("4", cx);
    h.page.update(cx, |p, cx| p.wrap("**", "**", cx));
    assert_eq!(key("a", cx).0, "{green}**a**{/}");
    assert_eq!(key("b", cx).0, "{green}**ab**{/}");
    // Composed text takes the color too.
    start("", 0..0, cx);
    key("1", cx);
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.replace_and_mark_text_in_range(None, "zhong", None, window, cx);
                p.replace_text_in_range(None, "中", window, cx);
            })
        })
        .unwrap();
    assert_eq!(text(cx).0, "{red}中{/}");
}

/// The formula field keeps what is there: the caret starts at the end and Tab walks the brackets.
#[gpui::test]
fn the_formula_field_opens_at_its_end_beside_the_formula(cx: &mut TestAppContext) {
    let raw = "see $\\frac{a}{b}$ here";
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let row = session.update(cx, |s, cx| {
        let row = s.ws.tree.create_at(ROOT, 0, raw);
        s.commit_structure(None, None, None, false, false, cx);
        row
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(700.)));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(row), 0, window, cx);
        p.open_math_bar(p.capsule_for_raw(Target::Text(row), 5, cx).unwrap(), window, cx);
    });
    cx.run_until_parked();
    let field = page.read_with(cx, |p, _| p.math_bar.as_ref().unwrap().field.clone());
    for (keys, caret) in [("", 11), ("shift-tab", 9), ("shift-tab shift-tab tab", 6), ("tab tab tab", 11)] {
        cx.simulate_keystrokes(keys);
        assert_eq!(field.read_with(cx, |f, _| f.selection()), caret..caret, "{keys:?}");
    }
    page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_text(cx), raw, "Tab stays in the field");
        let anchor = p.math_bar_anchor(cx).expect("the formula is on screen");
        let row = p.edit.as_ref().unwrap().bounds.unwrap();
        assert!(anchor.left > row.left() && anchor.bottom <= row.bottom() + gpui::px(1.));
    });
}

/// A formula in the last row scrolls up until its bar fits below, and a formula has no format bar.
#[gpui::test]
fn the_formula_bar_gets_room_below_the_last_row(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let row = session.update(cx, |s, cx| {
        for i in 0..40 {
            s.ws.tree.create_at(ROOT, i, "row");
        }
        let row = s.ws.tree.create_at(ROOT, 40, "last $x$");
        s.commit_structure(None, None, None, false, false, cx);
        row
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(500.)));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 5, window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        p.set_edit_only(Some(Edit { sel: 5..8, ..Edit::new(Target::Text(row), 5) }), cx);
        p.toggle_format_bar(window, cx);
        assert_eq!(p.toolbar_open(), None);
        p.open_math_bar(p.capsule_for_raw(Target::Text(row), 6, cx).unwrap(), window, cx);
    });
    for _ in 0..8 {
        page.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    page.read_with(cx, |p, cx| {
        let anchor = p.math_bar_anchor(cx).expect("the formula is on screen");
        let bar = gpui::px(40.);
        assert!(matches!(anchor.place(gpui::px(240.), bar, gpui::px(4.)), Some((_, false))), "{anchor:?}");
    });
}

#[gpui::test]
fn pending_styles_survive_a_cancelled_composition(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    let h = Harness::new(cx);
    for (raw, at, styled) in [("甲", 3, "甲==字=="), ("**ab**", 3, "**a==字==b**")] {
        h.session.update(cx, |s, cx| {
            s.ws.tree.set_text(h.b, raw);
            s.commit_structure(None, None, None, false, false, cx);
        });
        h.edit(cx, Target::Text(h.b), at..at);
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    p.wrap("==", "==", cx);
                    // Deleting every composed letter, then Escape: the style still waits.
                    p.replace_and_mark_text_in_range(None, "z", Some(1..1), window, cx);
                    p.replace_and_mark_text_in_range(None, "zi", Some(2..2), window, cx);
                    assert_eq!(p.edit_text(cx), styled.replace("字", "zi"));
                    p.replace_and_mark_text_in_range(None, "", Some(0..0), window, cx);
                    assert_eq!((p.edit_text(cx).as_str(), p.is_composing()), (raw, false));
                    p.replace_and_mark_text_in_range(None, "z", Some(1..1), window, cx);
                    p.cancel_composition(Some(window), cx);
                    assert_eq!(p.edit_text(cx), raw);
                    p.replace_and_mark_text_in_range(None, "zi", Some(2..2), window, cx);
                    p.replace_text_in_range(None, "字", window, cx);
                    assert_eq!(p.edit_text(cx), styled);
                });
            })
            .unwrap();
        h.command(cx, "edit.undo");
        assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), raw);
    }
}

#[gpui::test]
fn highlights_and_code_edit_as_text(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let start = |raw: &str, sel: std::ops::Range<usize>, cx: &mut TestAppContext| {
        h.session.update(cx, |s, cx| {
            s.ws.tree.set_text(h.b, raw);
            s.commit_structure(None, None, None, false, false, cx);
        });
        h.edit(cx, Target::Text(h.b), sel);
    };

    // F2 has nothing to open, and Return splits the highlight into two.
    start("==ab==", 3..3, cx);
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                assert!(!p.edit_capsule_with_f2(window, cx));
                p.newline(window, cx);
                assert!(p.capsule_panel.is_none());
                assert_eq!(p.edit_text(cx), "==b==");
            });
        })
        .unwrap();
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "==a==");

    // Both arrows reach the end of a style with the same result; formatting then Right leaves it.
    start("a==b==c", 3..3, cx);
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                let caret = |p: &NodePage| p.edit.as_ref().unwrap().sel.clone();
                p.right(window, cx);
                assert_eq!(caret(p), 4..4);
                p.right(window, cx);
                p.left(window, cx);
                assert_eq!(caret(p), 4..4);
                p.edit.as_mut().unwrap().sel = 6..7;
                p.wrap("**", "**", cx);
                assert_eq!(p.edit_text(cx), "a==b==**c**");
                p.right(window, cx);
                p.replace_edit_text(caret(p), "d", false, cx);
                assert_eq!(p.edit_text(cx), "a==b==**c**d");
            });
        })
        .unwrap();
}

#[gpui::test]
fn inline_menu_returns_when_a_non_matching_query_is_deleted(cx: &mut TestAppContext) {
    use super::inline::InlineKind;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let row = session.update(cx, |s, cx| {
        s.ws.tree.create_at(ROOT, 0, "#work");
        let row = s.ws.tree.create_at(ROOT, 1, "");
        s.commit_structure(None, None, None, false, false, cx);
        row
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.add_window(|_, _| Root);
    cx.run_until_parked();

    page.update(cx, |p, cx| {
        let kind = |p: &NodePage| p.inline.as_ref().map(|i| i.kind);
        p.set_edit_only(Some(Edit::new(Target::Text(row), 0)), cx);
        for (trigger, expected) in [("/", InlineKind::Slash('/')), ("#", InlineKind::Tag('#'))] {
            p.replace_edit_text(0..0, trigger, false, cx);
            assert_eq!(kind(p), Some(expected));
            let all = p.inline_entries_len;
            for at in 1..5 {
                p.replace_edit_text(at..at, "z", false, cx);
            }
            assert_eq!(kind(p), None, "no entry matches");
            for at in (2..5).rev() {
                p.replace_edit_text(at..at + 1, "", false, cx);
                assert_eq!(kind(p), None, "still no entry matches");
            }
            p.replace_edit_text(1..2, "", false, cx);
            assert_eq!(kind(p), Some(expected), "back to the bare trigger");
            assert_eq!(p.inline_entries_len, all);
            p.replace_edit_text(0..1, "", false, cx);
            assert_eq!(kind(p), None, "deleting the trigger closes the menu");
        }

        // Replacing the whole query brings the menu back too.
        p.replace_edit_text(0..0, "/", false, cx);
        p.replace_edit_text(1..1, "zzzz", false, cx);
        p.replace_edit_text(1..5, "h", false, cx);
        assert_eq!(kind(p), Some(InlineKind::Slash('/')));

        // A dismissed menu stays closed.
        p.close_inline();
        p.replace_edit_text(1..2, "", false, cx);
        assert_eq!(kind(p), None);

        // A space ends the command, and a link can still start while the slash menu is hidden.
        p.replace_edit_text(0..1, "", false, cx);
        p.replace_edit_text(0..0, "/", false, cx);
        p.replace_edit_text(1..1, "zz", false, cx);
        p.replace_edit_text(3..3, " ", false, cx);
        p.replace_edit_text(3..4, "", false, cx);
        p.replace_edit_text(1..3, "", false, cx);
        assert_eq!(kind(p), None);
        p.replace_edit_text(0..1, "", false, cx);
        p.replace_edit_text(0..0, "/", false, cx);
        p.replace_edit_text(1..1, "zz", false, cx);
        p.replace_edit_text(3..3, "[[", false, cx);
        assert_eq!(kind(p), Some(InlineKind::Link));
    });
}

#[gpui::test]
fn slash_menu_lists_and_ranks_templates_and_inserts_in_single_undo_step(cx: &mut TestAppContext) {
    use super::inline::InlineExec;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (daily, sig, empty_target, inline_target) = session.update(cx, |s, cx| {
        let daily = s.ws.tree.create_at(ROOT, 0, "Daily Note");
        let h = s.ws.tree.create_at(daily, 0, "Log {{date}}");
        s.ws.tree.create_at(h, 0, "");
        let sig = s.ws.tree.create_at(ROOT, 1, "Sig");
        s.ws.tree.set_note(sig, "note {{today}}");
        let empty_target = s.ws.tree.create_at(ROOT, 2, "");
        let inline_target = s.ws.tree.create_at(ROOT, 3, "Hello ");
        s.commit_structure(None, None, None, false, false, cx);
        s.toggle_template(daily, cx);
        s.toggle_template(sig, cx);
        (daily, sig, empty_target, inline_target)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    // Typing `/` shows built-ins followed by templates as a trailing section.
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(empty_target), 0)), cx);
        p.replace_edit_text(0..0, "/", false, cx);
    });
    let all_entries = page.read_with(cx, |p, cx| p.inline_entries(cx));
    assert!(matches!(all_entries.last().map(|e| &e.exec), Some(InlineExec::InsertTemplate(id)) if *id == sig));
    assert!(matches!(all_entries[all_entries.len() - 2].exec, InlineExec::InsertTemplate(id) if id == daily));

    // Filtering `/daily` ranks "Daily Note" first.
    page.update(cx, |p, cx| {
        p.replace_edit_text(1..1, "daily", false, cx);
    });
    let filtered = page.read_with(cx, |p, cx| p.inline_entries(cx));
    assert!(!filtered.is_empty());
    assert!(matches!(filtered[0].exec, InlineExec::InsertTemplate(id) if id == daily));

    // Confirming inserts the cloned children, expands {{date}}, places caret on the empty child, and is 1 undo step.
    session.update(cx, |s, _| s.ws.history.seal());
    let today = flowie_core::search::today();
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| assert!(p.inline_confirm(Some(0), window, cx)))).unwrap();
    let expected_heading = format!("Log {today}");
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(empty_target).text, expected_heading);
        assert_eq!(s.ws.tree.children(empty_target).len(), 1);
    });
    let empty_child = session.read_with(cx, |s, _| s.ws.tree.children(empty_target)[0]);
    assert_eq!(page.read_with(cx, |p, _| p.editing_node()), Some(empty_child));

    // One undo reverts the entire template insertion cleanly.
    window
        .update(cx, |_, window, cx| page.update(cx, |p, cx| p.handle_command(&CommandId::new("edit.undo"), &json!({}), window, cx)))
        .unwrap()
        .unwrap();
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(empty_target).text, "/daily");
        assert!(s.ws.tree.children(empty_target).is_empty());
    });

    // Leaf snippet on non-empty bullet inserts inline at caret.
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(inline_target), 6)), cx);
        p.replace_edit_text(6..6, "/", false, cx);
        p.replace_edit_text(7..7, "sig", false, cx);
    });
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| assert!(p.inline_confirm(Some(0), window, cx)))).unwrap();
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(inline_target).text, "Hello Sig");
    });
}

#[gpui::test]
fn inline_query_excludes_self_descendants_other_queries_and_caps_at_20(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (q1, desc_todo, q2, code_q, todos) = session.update(cx, |s, cx| {
        let q1 = s.ws.tree.create_at(ROOT, 0, "{{query is:todo is:open}}");
        s.ws.tree.set_kind(q1, BlockKind::Todo);
        let desc_todo = s.ws.tree.create_at(q1, 0, "Nested todo inside query");
        s.ws.tree.set_kind(desc_todo, BlockKind::Todo);
        let q2 = s.ws.tree.create_at(ROOT, 1, "{{query is:todo is:open}}");
        s.ws.tree.set_kind(q2, BlockKind::Todo);
        let code_q = s.ws.tree.create_at(ROOT, 2, "{{query is:todo is:open}}");
        s.ws.tree.set_kind(code_q, BlockKind::Code);
        let folder = s.ws.tree.create_at(ROOT, 3, "Tasks");
        let mut todos = Vec::new();
        for i in 0..22 {
            let t = s.ws.tree.create_at(folder, i, &format!("Task {i}"));
            s.ws.tree.set_kind(t, BlockKind::Todo);
            todos.push(t);
        }
        s.commit_structure(None, None, None, false, false, cx);
        (q1, desc_todo, q2, code_q, todos)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));

    page.read_with(cx, |p, cx| {
        let (matches, has_more) = p.eval_inline_query(q1, "is:todo is:open", cx);
        assert_eq!(matches.len(), super::rows::INLINE_QUERY_LIMIT);
        assert!(has_more);
        assert!(!matches.contains(&q1));
        assert!(!matches.contains(&desc_todo));
        assert!(!matches.contains(&q2));
        assert_eq!(matches.as_ref(), &todos[..20]);
        assert!(p.inline_query_metrics(code_q, cx).is_none(), "code blocks must not evaluate as inline queries");
    });
}

#[gpui::test]
fn inline_query_height_cache_invalidates_on_distant_edits_and_fold_and_slash_wraps(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (dashboard, q_node, other, t1, t2, t3) = session.update(cx, |s, cx| {
        let dashboard = s.ws.tree.create_at(ROOT, 0, "Dashboard");
        let q_node = s.ws.tree.create_at(dashboard, 0, "{{query is:todo is:open}}");
        let other = s.ws.tree.create_at(ROOT, 1, "Backlog");
        let t1 = s.ws.tree.create_at(other, 0, "Ship feature");
        let t2 = s.ws.tree.create_at(other, 1, "Write docs");
        let t3 = s.ws.tree.create_at(other, 2, "Review PR");
        for t in [t1, t2, t3] {
            s.ws.tree.set_kind(t, BlockKind::Todo);
        }
        s.commit_structure(None, None, None, false, false, cx);
        (dashboard, q_node, other, t1, t2, t3)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, dashboard, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let (key_3, height_3) = page.read_with(cx, |p, cx| {
        let ix = p.list_item(q_node).unwrap();
        let (k, _) = p.row_key(q_node, 0, cx).unwrap();
        let (_, h) = p.heights.item_span(ix).unwrap();
        (k, h)
    });
    assert!(height_3 > 80.0, "expanded query with 3 results should be taller than a single line, got {height_3}");

    // Checking off a distant todo invalidates row_key and shrinks HeightMap.
    page.update(cx, |p, cx| p.toggle_checkbox(t1, cx));
    cx.run_until_parked();
    let (key_2, height_2) = page.read_with(cx, |p, cx| {
        let ix = p.list_item(q_node).unwrap();
        let (k, _) = p.row_key(q_node, 0, cx).unwrap();
        let (_, h) = p.heights.item_span(ix).unwrap();
        (k, h)
    });
    assert_ne!(key_3, key_2, "row_key must invalidate when a distant matching todo is completed");
    assert!(height_2 < height_3 - 10.0, "height must shrink when result count drops ({height_3} -> {height_2})");

    // Adding a new distant open todo grows HeightMap again.
    session.update(cx, |s, cx| {
        let t4 = s.ws.tree.create_at(other, 3, "Extra task");
        s.ws.tree.set_kind(t4, BlockKind::Todo);
        let t5 = s.ws.tree.create_at(other, 4, "Another task");
        s.ws.tree.set_kind(t5, BlockKind::Todo);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    let height_4 = page.read_with(cx, |p, _| p.heights.item_span(p.list_item(q_node).unwrap()).unwrap().1);
    assert!(height_4 > height_3 + 10.0, "height must grow when new distant matching todos are added ({height_3} -> {height_4})");

    // Collapsing the query bullet works even without tree children and shrinks HeightMap.
    page.update(cx, |p, cx| p.toggle_fold(q_node, cx));
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.ws.tree.node(q_node).collapsed));
    let height_collapsed = page.read_with(cx, |p, _| p.heights.item_span(p.list_item(q_node).unwrap()).unwrap().1);
    assert!(height_collapsed < height_2 - 20.0, "collapsed query should shrink to chip height ({height_collapsed} vs {height_2})");

    // Verify /query slash command inserts `{{query }}` with caret between delimiters.
    let blank = session.update(cx, |s, cx| {
        let b = s.ws.tree.create_at(dashboard, 1, "");
        s.commit_structure(None, None, None, false, false, cx);
        b
    });
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(blank), 0)), cx);
        p.replace_edit_text(0..0, "/", false, cx);
        p.replace_edit_text(1..1, "query", false, cx);
    });
    page.update_in(cx, |p, window, cx| assert!(p.inline_confirm(Some(0), window, cx)));
    session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(blank).text, "{{query }}"));
    assert_eq!(page.read_with(cx, |p, _| p.caret()), Some(flowie_core::Caret::text(blank, "{{query ".len())));

    let _ = (t2, t3);
}

#[gpui::test]
fn checking_a_todo_keeps_the_view_when_the_caret_is_scrolled_away(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;
    use gpui::{px, size, ListOffset};

    // The caret sits on the first row; the user scrolls down to an inline query and checks off one
    // of its results. The page must stay where the user is looking, not jump back to the caret.
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (editing, q_node, todo) = session.update(cx, |s, cx| {
        let editing = s.ws.tree.create_at(ROOT, 0, "Editing here");
        for i in 1..80 {
            s.ws.tree.create_at(ROOT, i, &format!("row {i}"));
        }
        let q_node = s.ws.tree.create_at(ROOT, 80, "{{query is:todo is:open}}");
        let backlog = s.ws.tree.create_at(ROOT, 81, "Backlog");
        let todo = s.ws.tree.create_at(backlog, 0, "Ship feature");
        s.ws.tree.set_kind(todo, BlockKind::Todo);
        s.commit_structure(None, None, None, false, false, cx);
        (editing, q_node, todo)
    });
    let config = cx.new(|_| {
        let mut config = AppConfig::default();
        config.smooth_scroll = false;
        ConfigStore::new(config)
    });
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    page.update(cx, |p, cx| p.begin_edit(Target::Text(editing), 0, false, cx));
    cx.run_until_parked();
    page.update(cx, |p, cx| {
        let ix = p.list_item(q_node).unwrap();
        p.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) });
        cx.notify();
    });
    cx.run_until_parked();
    let before = page.read_with(cx, |p, _| p.list.logical_scroll_top());
    assert!(before.item_ix > 40, "the caret row must be scrolled out of view");

    page.update(cx, |p, cx| p.toggle_checkbox(todo, cx));
    cx.run_until_parked();

    session.read_with(cx, |s, _| assert!(s.ws.tree.node(todo).completed));
    page.read_with(cx, |p, _| {
        assert_eq!(p.list.logical_scroll_top(), before, "checking a todo must not scroll back to the caret");
        assert_eq!(p.caret(), Some(flowie_core::Caret::text(editing, 0)), "the caret stays where it was");
    });
}

#[gpui::test]
fn inline_query_locate_match_navigates_or_restores_focus_in_parent(cx: &mut TestAppContext) {
    use crate::page::{PageEvent, PageRoute};
    use std::cell::RefCell;
    use std::rc::Rc;

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (top, leaf, with_kids) = session.update(cx, |s, cx| {
        let top = s.ws.tree.create_at(ROOT, 0, "Top");
        let leaf = s.ws.tree.create_at(top, 0, "Leaf item");
        let with_kids = s.ws.tree.create_at(top, 1, "Branch");
        s.ws.tree.create_at(with_kids, 0, "Child");
        s.commit_structure(None, None, None, false, false, cx);
        (top, leaf, with_kids)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    let events: Rc<RefCell<Vec<PageEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sub = events.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&page, move |_, ev: &PageEvent, _| {
            events_sub.borrow_mut().push(ev.clone());
        })
    });
    let window = cx.add_window(|_, _| Root);

    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.locate_query_match(top, window, cx))).unwrap();
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.locate_query_match(with_kids, window, cx))).unwrap();
    window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.locate_query_match(leaf, window, cx))).unwrap();
    cx.run_until_parked();

    let evs = events.borrow();
    assert!(matches!(evs[0], PageEvent::Navigate(PageRoute::Node(id)) if id == top));
    assert!(matches!(evs[1], PageEvent::Navigate(PageRoute::Node(id)) if id == with_kids));
    assert!(matches!(evs[2], PageEvent::FocusRestoreAndOpen { parent, focus_node } if parent == top && focus_node == leaf));
}

#[gpui::test]
fn journal_date_title_image_caption_heights_and_proportional_scaling(cx: &mut TestAppContext) {
    use flowie_core::images::BlobInfo;
    use flowie_core::BlockKind;
    use gpui::{px, size};

    assert!(super::editor_view::is_standalone_iso_date("2026-12-07"));
    assert!(super::editor_view::is_standalone_iso_date("  2026-12-07\n"));
    assert!(!super::editor_view::is_standalone_iso_date("Sprint 2026-12-07"));
    assert!(!super::editor_view::is_standalone_iso_date("2026-12-7"));
    assert!(!super::editor_view::is_standalone_iso_date("abcd-ef-gh"));

    let info = BlobInfo { name: "wide.png".into(), mime: "image/png".into(), width: 1120, height: 560, size: 1024 };
    let default = flowie_ui::ui::theme::ContentMetrics::from_base(15.);
    let (wide_w, wide_h) = NodePage::scaled_image_frame(Some(&info), 800., 0, &default);
    assert_eq!((wide_w, wide_h), (564., 284.));
    let (narrow_w, narrow_h) = NodePage::scaled_image_frame(Some(&info), 368., 0, &default);
    // avail_w = 368 - 40 - 24 = 304 -> max_inner_w = 300 -> 300x150 inner + 4px frame = 304x154
    assert_eq!((narrow_w, narrow_h), (304., 154.));
    let large = flowie_ui::ui::theme::ContentMetrics::from_base(24.);
    let (large_type_w, large_type_h) = NodePage::scaled_image_frame(Some(&info), 368., 0, &large);
    assert_eq!((large_type_w, large_type_h), (293., 149.));

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let img_node = session.update(cx, |s, cx| {
        let n = s.ws.tree.create_at(ROOT, 0, "");
        let mut rec = s.ws.tree.node(n).clone();
        rec.kind = BlockKind::Image;
        rec.image = "wide.png".into();
        s.ws.tree.put(rec);
        s.ws.blobs.insert("wide.png".into(), info.clone());
        s.commit_structure(None, None, None, false, false, cx);
        n
    });
    let mut cfg = AppConfig::default();
    cfg.typewriter_mode = true;
    let config = cx.new(|_| ConfigStore::new(cfg));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));

    // Cold typewriter sync seeds footer height at >= 55% of viewport, and empty unedited image skips caption line.
    let (unedit_h, edit_h, captioned_h) = cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.heights = super::heights::Heights::default();
            p.sync_heights(800., window, cx);
            let footer_ix = p.model.display.len() + super::HEAD;
            let (_, footer_seed) = p.heights.item_span(footer_ix).unwrap();
            assert!(footer_seed >= 300., "expected typewriter footer seed >= 300px, got {footer_seed}");

            let spacing = p.config.read(cx).config().line_spacing;
            let frame = Some((564., 284.));
            let h0 = p.predict_row_height(img_node, 0, frame, spacing, window, cx);
            p.set_edit_only(Some(Edit::new(Target::Text(img_node), 0)), cx);
            let h1 = p.predict_row_height(img_node, 0, frame, spacing, window, cx);
            p.set_edit_only(None, cx);
            session.update(cx, |s, _| s.ws.tree.set_text(img_node, "Diagram caption"));
            let h2 = p.predict_row_height(img_node, 0, frame, spacing, window, cx);
            (h0, h1, h2)
        })
    });
    assert!((edit_h - unedit_h - 20.).abs() < 0.5, "editing empty caption adds one note-sized line ({unedit_h} -> {edit_h})");
    assert!((captioned_h - edit_h).abs() < 0.5);
}

#[gpui::test]
fn inline_query_caches_across_renders_folds_and_unrelated_typing(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (dashboard, q_work, q_todos, branch, draft) = session.update(cx, |s, cx| {
        let dashboard = s.ws.tree.create_at(ROOT, 0, "Dashboard");
        let q_work = s.ws.tree.create_at(dashboard, 0, "{{query #work}}");
        let q_todos = s.ws.tree.create_at(dashboard, 1, "{{query is:todo is:open}}");
        let branch = s.ws.tree.create_at(dashboard, 2, "Collapsible branch");
        s.ws.tree.create_at(branch, 0, "Hidden child");
        let draft = s.ws.tree.create_at(dashboard, 3, "");

        let backlog = s.ws.tree.create_at(ROOT, 1, "Backlog");
        s.ws.tree.create_at(backlog, 0, "Quarterly plan #work");
        s.ws.tree.create_at(backlog, 1, "Client follow-up #work");
        for i in 0..22 {
            let t = s.ws.tree.create_at(backlog, i + 2, &format!("Open task {i}"));
            s.ws.tree.set_kind(t, BlockKind::Todo);
        }
        s.commit_structure(None, None, None, false, false, cx);
        (dashboard, q_work, q_todos, branch, draft)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, dashboard, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let (scans_initial, work_len, todos_len, todos_more) = page.read_with(cx, |p, cx| {
        let scans = p.inline_query_cache.borrow().full_scans;
        let (work_m, _) = p.eval_inline_query(q_work, "#work", cx);
        let (todos_m, todos_more) = p.eval_inline_query(q_todos, "is:todo is:open", cx);
        (scans, work_m.len(), todos_m.len(), todos_more)
    });
    assert_eq!(scans_initial, 2, "each visible query should scan once on initial render");
    assert_eq!(work_len, 2);
    assert_eq!(todos_len, super::rows::INLINE_QUERY_LIMIT);
    assert!(todos_more);

    // Folding/unfolding an unrelated branch and typing plain text must reuse cached query results.
    page.update(cx, |p, cx| p.toggle_fold(branch, cx));
    cx.run_until_parked();
    page.update(cx, |p, cx| p.toggle_fold(branch, cx));
    cx.run_until_parked();

    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(draft), 0, window, cx);
        p.replace_edit_text(0..0, "hello world", false, cx);
    });
    cx.run_until_parked();
    let scans_after_edit = page.read_with(cx, |p, _| p.inline_query_cache.borrow().full_scans);
    assert_eq!(scans_after_edit, 2, "folding and unrelated typing must reuse cached queries");

    // Creating a blank bullet (`Enter` / `structure_rev` bump) and deleting an unrelated leaf must ALSO reuse cached queries!
    let temp_leaf = session.update(cx, |s, cx| {
        let leaf = s.ws.tree.create_at(dashboard, 4, "");
        s.commit_structure(None, None, None, false, false, cx);
        leaf
    });
    cx.run_until_parked();
    let scans_after_create = page.read_with(cx, |p, cx| {
        let _ = p.eval_inline_query(q_work, "#work", cx);
        let _ = p.eval_inline_query(q_todos, "is:todo is:open", cx);
        p.inline_query_cache.borrow().full_scans
    });
    assert_eq!(scans_after_create, 2, "creating an empty bullet must not trigger full inline query scans");

    session.update(cx, |s, cx| {
        s.ws.tree.trash(temp_leaf);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    let scans_after_trash = page.read_with(cx, |p, cx| {
        let _ = p.eval_inline_query(q_work, "#work", cx);
        let _ = p.eval_inline_query(q_todos, "is:todo is:open", cx);
        p.inline_query_cache.borrow().full_scans
    });
    assert_eq!(scans_after_trash, 2, "trashing an unrelated leaf must not trigger full inline query scans");

    // Appending `#work` matches `q_work` without invalidating `q_todos`.
    page.update_in(cx, |p, _, cx| {
        let caret = p.edit.as_ref().unwrap().caret();
        p.replace_edit_text(caret..caret, " #work", false, cx);
    });
    cx.run_until_parked();
    let (scans_after_tag, work_matches) = page.read_with(cx, |p, cx| {
        let scans = p.inline_query_cache.borrow().full_scans;
        let (work_m, _) = p.eval_inline_query(q_work, "#work", cx);
        (scans, work_m)
    });
    assert_eq!(scans_after_tag, 3, "only the invalidated #work query should rescan");
    assert_eq!(work_matches.len(), 3);
    assert!(work_matches.contains(&draft));
}

#[gpui::test]
fn chinese_link_trigger_normalizes_and_consumes_closing_brackets_and_uses_concept_stem(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let concept = h.session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(
            ROOT,
            2,
            "资本主义经济危机：本质特征是生产相对过剩（相对于劳动人民有支付能力的需求），根源是资本主义基本矛盾",
        );
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));

    // Sequential Chinese `【`, `【`, `】` normalizes to `[[]`, keeps popup open at caret `[[|]`,
    // and confirms cleanly to `[资本主义经济危机](flowie:<id>)`.
    let page = h.page.clone();
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(h.a), 0, window, cx);
                p.replace_edit_text(0..0, "【", false, cx);
                assert!(p.inline.is_none());
                p.replace_edit_text(3..3, "【", false, cx);
                assert_eq!(p.edit_text(cx), "[[héllo wörld");
                assert!(matches!(p.inline.as_ref().map(|i| i.kind), Some(super::inline::InlineKind::Link)));
                assert_eq!(p.edit.as_ref().unwrap().caret(), 2);

                // Reflexive closing `】` normalizes to `]` and keeps popup open inside `[[|]`.
                p.replace_edit_text(2..2, "】", false, cx);
                assert_eq!(p.edit_text(cx), "[[]héllo wörld");
                assert_eq!(p.edit.as_ref().unwrap().caret(), 2);
                assert!(p.inline.is_some());

                // Filtering then confirming consumes the trailing `]` and uses concept stem.
                let caret = p.edit.as_ref().unwrap().caret();
                p.replace_edit_text(caret..caret, "资本", false, cx);
                let ix = p
                    .inline_entries(cx)
                    .iter()
                    .position(|e| matches!(e.exec, super::inline::InlineExec::LinkNode(id) if id == concept))
                    .expect("concept node should appear in inline link entries");
                assert!(p.inline_confirm(Some(ix), window, cx));
            });
        })
        .unwrap();
    cx.run_until_parked();
    let expected_a = format!("[资本主义经济危机](flowie:{concept})héllo wörld");
    let text_after_seq = h.page.read_with(cx, |p, cx| p.edit_text(cx));
    assert_eq!(text_after_seq, expected_a);

    // One-shot IME commit `【【】】` normalizes to `[[]]` with caret inside `[[|]]`.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(h.b), 0, window, cx);
                p.replace_edit_text(0..0, "【【】】", false, cx);
                assert_eq!(p.edit_text(cx), "[[]]second");
                assert_eq!(p.edit.as_ref().unwrap().caret(), 2);
                assert!(matches!(p.inline.as_ref().map(|i| i.kind), Some(super::inline::InlineKind::Link)));
                let ix = p
                    .inline_entries(cx)
                    .iter()
                    .position(|e| matches!(e.exec, super::inline::InlineExec::LinkNode(id) if id == concept))
                    .unwrap();
                assert!(p.inline_confirm(Some(ix), window, cx));
            });
        })
        .unwrap();
    let expected_b = format!("[资本主义经济危机](flowie:{concept})second");
    let text_after_ime = h.page.read_with(cx, |p, cx| p.edit_text(cx));
    assert_eq!(text_after_ime, expected_b);
}

#[gpui::test]
fn capsule_selection_copy_two_stage_delete_alias_edit_and_unlink(cx: &mut TestAppContext) {
    use super::capsule::{capsule_at_raw, CapsuleKind};
    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    let target = h.session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(ROOT, 2, "资本主义经济危机：本质特征是生产相对过剩");
        s.ws.tree.set_text(h.a, &format!("见 [资本主义经济危机](flowie:{id}) 与 [Docs](https://example.com) #tag `cargo` 2026-12-07"));
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));

    let raw_a = h.session.read_with(cx, |s, _| s.ws.tree.node(h.a).text.clone());
    let internal_start = raw_a.find("[资本主义").unwrap();
    let internal_end = raw_a.find(" 与").unwrap();
    assert_eq!(
        capsule_at_raw(&raw_a, Target::Text(h.a), internal_start + 1, false, false),
        Some(super::capsule::CapsuleSpan {
            target: Target::Text(h.a),
            raw_range: internal_start..internal_end,
            kind: CapsuleKind::InternalLink { target, label: "资本主义经济危机".into() },
        })
    );
    let web_start = raw_a.find("[Docs]").unwrap();
    let tag_start = raw_a.find("#tag").unwrap();
    let code_start = raw_a.find("`cargo`").unwrap();
    let date_start = raw_a.find("2026-12-07").unwrap();
    assert!(matches!(
        capsule_at_raw(&raw_a, Target::Text(h.a), web_start + 1, false, false).unwrap().kind,
        CapsuleKind::ExternalLink { bare: false, .. }
    ));
    assert!(matches!(capsule_at_raw(&raw_a, Target::Text(h.a), tag_start, false, false).unwrap().kind, CapsuleKind::Tag(_)));
    assert!(matches!(capsule_at_raw(&raw_a, Target::Text(h.a), code_start, false, false).unwrap().kind, CapsuleKind::Code(_)));
    assert!(matches!(capsule_at_raw(&raw_a, Target::Text(h.a), date_start, false, false).unwrap().kind, CapsuleKind::Date(_)));

    // Two-stage Backspace: 1st press right after internal link selects atom; 2nd press deletes it.
    let page = h.page.clone();
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(h.a), internal_end, window, cx);
                p.backspace(cx);
                assert_eq!(p.edit.as_ref().unwrap().sel, internal_start..internal_end);
                assert_eq!(p.edit_text(cx), raw_a);

                // Copy raw capsule (`⌘C`) and verify clipboard contents.
                p.copy(cx);
            });
        })
        .unwrap();
    let expected_raw_cap = format!("[资本主义经济危机](flowie:{target})");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some(expected_raw_cap));

    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                // Copy plain label (`⌘⇧C`) when capsule is selected.
                p.copy_plain(cx);
                let _ = window;
            });
        })
        .unwrap();
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some("资本主义经济危机".to_string()));

    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                // The panel rewrites `[alias](flowie:target)` in place and leaves the caret after it.
                let cap = p.selected_capsule(cx).unwrap();
                p.open_capsule_panel(cap, gpui::point(gpui::px(20.), gpui::px(20.)), window, cx);
                let field = p.capsule_panel.as_ref().unwrap().fields[0].1.clone();
                field.update(cx, |f, cx| f.set_text("经济[危机]简称", false, cx));
                p.commit_capsule_panel(false, window, cx);
                let renamed = format!("[经济危机简称](flowie:{target})");
                assert!(p.edit_text(cx).contains(&renamed));
                let end = internal_start + renamed.len();
                assert_eq!(p.edit.as_ref().unwrap().sel, end..end);

                // Unlink (from the panel the caret's capsule opens) keeps only the label.
                let cap = p.capsule_at_caret(cx).unwrap();
                p.open_capsule_panel(cap, gpui::point(gpui::px(20.), gpui::px(20.)), window, cx);
                p.run_capsule_action(super::capsule::CapsuleAction::Unlink, window, cx);
                assert!(p.capsule_panel.is_none());
                assert!(!p.edit_text(cx).contains(&format!("flowie:{target}")));
                assert!(p.edit_text(cx).contains("经济危机简称"));
            });
        })
        .unwrap();

    // Two-stage Delete before an internal link: 1st press selects, 2nd press deletes.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.b, &format!("前置[名称](flowie:{target})后缀"));
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(h.b), "前置".len(), window, cx);
                p.delete(cx);
                let atom_end = "前置".len() + format!("[名称](flowie:{target})").len();
                assert_eq!(p.edit.as_ref().unwrap().sel, "前置".len()..atom_end);
                p.delete(cx);
                assert_eq!(p.edit_text(cx), "前置后缀");
            });
        })
        .unwrap();
}

#[gpui::test]
fn backlink_text_expansion_is_local_clears_on_zoom_and_invalidates_footer(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (target, linker, other) = session.update(cx, |s, cx| {
        let target = s.ws.tree.create_at(ROOT, 0, "资本主义经济危机");
        let long_prefix =
            "这是一段很长的辨析内容，用于验证页面底部反向链接可以多行完整换行并在超过四行时默认折叠、点击展开全部。".repeat(4);
        let linker = s.ws.tree.create_at(ROOT, 1, &format!("{long_prefix} 见 [资本主义经济危机](flowie:{target})"));
        let other = s.ws.tree.create_at(ROOT, 2, "Other");
        s.commit_structure(None, None, None, false, false, cx);
        (target, linker, other)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page = cx.new(|cx| NodePage::new(session.clone(), config, target, Default::default(), cx));
    let window = cx.add_window(|_, _| Root);
    cx.run_until_parked();

    page.update(cx, |p, cx| {
        p.heights.edges.1 = Some(300.);
        p.toggle_backlink_text_expanded(linker, cx);
        assert!(p.expanded_backlink_texts.contains(&linker));
        assert!(p.heights.edges.1.is_none());
        p.toggle_backlink_text_expanded(linker, cx);
        assert!(!p.expanded_backlink_texts.contains(&linker));
        p.toggle_backlink_text_expanded(linker, cx);
    });

    window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| p.open_zoom(other, false, window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.expanded_backlink_texts.is_empty()));

    // Trashing the backlink externally prunes expanded_backlink_texts during reconcile_with_tree.
    page.update(cx, |p, cx| p.toggle_backlink_text_expanded(linker, cx));
    assert!(page.read_with(cx, |p, _| p.expanded_backlink_texts.contains(&linker)));
    session.update(cx, |s, cx| {
        s.ws.tree.trash(linker);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(!p.expanded_backlink_texts.contains(&linker)));
}

#[gpui::test]
fn large_outline_block_selection_and_search_never_reenter_list_state_or_dangle(cx: &mut TestAppContext) {
    use flowie_core::Item;
    use gpui::{px, size};

    // > 4096 rows triggers DisplayPos lazy mode (`ready == false`).
    let items: Vec<Item> = (0..5000).map(|i| Item { text: format!("Row {i} payload"), ..Default::default() }).collect();
    let mut tree = Tree::new();
    let ids = tree.insert_items(ROOT, 0, &items);
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(900.), px(720.)));
    cx.run_until_parked();

    // 1. Typing 1 char then pressing Esc selects 1 row as BlockSel and draws > 20 visible rows.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(ids[0]), 0, window, cx);
        p.replace_edit_text(0..0, "X", false, cx);
        p.escape(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.model.block), Some(BlockSel { anchor: ids[0], head: ids[0] }));

    // 2. Multi-hundred-row selection (offscreen anchor + scrolled head) & select-all draw cleanly.
    page.update(cx, |p, cx| {
        p.set_block_only(Some(BlockSel { anchor: ids[5], head: ids[600] }), cx);
        assert_eq!(p.block_roots(cx).unwrap().len(), 596);
        cx.notify();
    });
    cx.run_until_parked();

    page.update(cx, |p, cx| p.select_all(cx));
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.model.block), Some(BlockSel { anchor: ids[0], head: ids[4999] }));

    // 3. Filtering via set_query immediately clears stale BlockSel without crashing.
    page.update(cx, |p, cx| p.set_query("Row 42".into(), cx));
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.model.block), None);
}

#[gpui::test]
fn invalid_multiline_display_math_blur_renders_without_panicking(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (first, second) = session.update(cx, |s, cx| {
        let a = s.ws.tree.create_at(ROOT, 0, "$$\n\\begin{aligned}\na &= \\frac{1\nb &= 2\n$$");
        let b = s.ws.tree.create_at(ROOT, 1, "Next bullet");
        s.commit_structure(None, None, None, false, false, cx);
        (a, b)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Blurring `first` folds its invalid multi-line `$$...$$` into MathElement::Err across lines.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(first), 3, window, cx);
        p.start_edit(Target::Text(second), 0, window, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn inline_query_in_place_pagination_slices_clamps_and_updates_row_metrics_without_mutating_text(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (query_id, hit_ids) = session.update(cx, |s, cx| {
        let q = s.ws.tree.create_at(ROOT, 0, "{{query #paged}}");
        let mut hits = Vec::new();
        for i in 0..45 {
            hits.push(s.ws.tree.create_at(ROOT, i + 1, &format!("Item {i} #paged")));
        }
        s.commit_structure(None, None, None, false, false, cx);
        (q, hits)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // Page 0: items 0..20, total 45, metrics result_count == 20.
    page.read_with(cx, |p, cx| {
        let v0 = p.eval_inline_query_page(query_id, "#paged", cx);
        assert_eq!((v0.page, v0.page_count, v0.start, v0.end, v0.all.len()), (0, 3, 0, 20, 45));
        assert_eq!(v0.all[v0.start], hit_ids[0]);
        assert_eq!(p.inline_query_metrics(query_id, cx).unwrap().result_count, 20);
    });

    // Flip to page 2 (last page): items 40..45 (5 rows), height key changes, node text untouched.
    page.update(cx, |p, cx| p.set_inline_query_page(query_id, 2, cx));
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let v2 = p.eval_inline_query_page(query_id, "#paged", cx);
        assert_eq!((v2.page, v2.start, v2.end), (2, 40, 45));
        assert_eq!(v2.all[v2.start], hit_ids[40]);
        assert_eq!(p.inline_query_metrics(query_id, cx).unwrap().result_count, 5);
        assert_eq!(p.session.read(cx).ws.tree.node(query_id).text, "{{query #paged}}");
    });

    // Trashing 10 items shrinks total to 35 (2 pages) -> clamps page 2 down to page 1 (20..35).
    session.update(cx, |s, cx| {
        for &hid in &hit_ids[35..] {
            s.ws.tree.trash(hid);
        }
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let v_clamped = p.eval_inline_query_page(query_id, "#paged", cx);
        assert_eq!((v_clamped.page, v_clamped.page_count, v_clamped.start, v_clamped.end), (1, 2, 20, 35));
        assert_eq!(p.inline_query_metrics(query_id, cx).unwrap().result_count, 15);
    });
}

#[gpui::test]
fn async_paste_guard_does_not_follow_a_new_selection_or_mirror_source(cx: &mut TestAppContext) {
    use flowie_core::tree::Remote;
    use gpui::{ClipboardItem, EntityInputHandler};

    // GPUI's test platform owns this in-memory clipboard. The command schedules
    // its completion even when the native read returns a ready task.
    cx.update(|cx| {
        flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx);
        cx.write_to_clipboard(ClipboardItem::new_string("中文".into()));
    });
    let original = "前旧后";
    let mut overwritten = Vec::new();
    for action in ["note", "selection", "retarget", "rewrite", "workspace", "focus", "composition", "menu", "normal"] {
        let h = Harness::new(cx);
        let mirror = h.session.update(cx, |s, cx| {
            for id in [h.a, h.b] {
                s.ws.tree.set_text(id, original);
                s.ws.tree.set_note(id, original);
            }
            let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
            s.commit_structure(None, None, None, false, false, cx);
            mirror
        });
        cx.run_until_parked();
        let span = "前".len().."前旧".len();
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    p.start_edit(Target::Text(mirror), span.start, window, cx);
                    p.edit.as_mut().unwrap().sel = span.clone();
                    // A menu can briefly own focus while it dispatches the command.
                    let menu_focus = cx.focus_handle();
                    if action == "menu" {
                        window.focus(&menu_focus, cx);
                    }
                    assert!(p.handle_command(&CommandId::new("edit.paste"), &json!({}), window, cx).unwrap());
                    match action {
                        "note" => {
                            p.start_edit(Target::Note(mirror), span.start, window, cx);
                            p.edit.as_mut().unwrap().sel = span.clone();
                        }
                        "selection" => p.set_selected_text_range(2..3, window, cx),
                        "focus" => p.search_field.update(cx, |field, cx| field.focus(window, cx)),
                        "menu" => window.focus(&p.focus, cx),
                        "workspace" => h.session.update(cx, |s, _| {
                            let replacement = Tree::from_nodes(s.ws.tree.nodes().cloned());
                            assert_ne!(replacement.instance_id(), s.ws.tree.instance_id());
                            s.ws.tree = replacement;
                        }),
                        "composition" => p.replace_and_mark_text_in_range(None, "pin", None, window, cx),
                        _ => h.session.update(cx, |s, _| {
                            let mut changed = s.ws.tree.node(if action == "retarget" { mirror } else { h.a }).clone();
                            match action {
                                "retarget" => changed.mirror = h.b,
                                "rewrite" => changed.text = "前新后".into(),
                                _ => changed.note = "新备注".into(),
                            }
                            s.ws.tree.apply_remote([Remote::Put(changed)]);
                        }),
                    }
                });
            })
            .unwrap();
        cx.run_until_parked();
        h.session.read_with(cx, |s, _| {
            let a = s.ws.tree.node(h.a);
            let b = s.ws.tree.node(h.b);
            let expected = match action {
                "menu" => ("前中文后", original),
                "normal" => ("前中文后", "新备注"),
                "rewrite" => ("前新后", original),
                _ => (original, original),
            };
            if (a.text.as_str(), a.note.as_str()) != expected || b.text != original || b.note != original {
                overwritten.push((action, a.text.clone(), a.note.clone(), b.text.clone(), b.note.clone()));
            }
        });
        if action == "normal" {
            h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(h.a).text, "前中文后", "paste before undo"));
            h.command(cx, "edit.undo");
            h.session.read_with(cx, |s, _| {
                let a = s.ws.tree.node(h.a);
                assert_eq!((a.text.as_str(), a.note.as_str()), (original, "新备注"));
            });
        }
    }
    assert!(overwritten.is_empty(), "{overwritten:?}");
}

#[derive(Clone, Copy, Debug)]
enum ProjectedPaste {
    Body,
    Note,
    BlockHead,
    BlockAnchor,
}

fn check_projected_pastes(cx: &mut TestAppContext, targets: [ProjectedPaste; 2]) {
    use flowie_core::tree::virtual_id;
    use ProjectedPaste::{BlockAnchor, BlockHead, Body, Note};

    cx.update(|cx| {
        flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("中文".into()));
    });
    let mut unexpected = Vec::new();
    for target in targets {
        for keep in [true, false] {
            let h = Harness::new(cx);
            let (folder, source, first, second) = h.session.update(cx, |s, cx| {
                let tree = &mut s.ws.tree;
                let folder = tree.create_at(ROOT, 1, "文件夹");
                let source = tree.create_at(folder, 0, "前旧后");
                tree.set_note(source, "前旧后");
                let first = tree.create_mirror(folder, h.zoomed, 2).unwrap();
                let second = tree.create_mirror(folder, h.zoomed, 3).unwrap();
                s.commit_structure(None, None, None, false, false, cx);
                (folder, source, first, second)
            });
            cx.run_until_parked();
            let row = virtual_id(first, source);
            h.window
                .update(cx, |_, window, cx| {
                    h.page.update(cx, |p, cx| {
                        assert!(p.model.row_index(row).is_some());
                        match target {
                            Body | Note => {
                                let field = if matches!(target, Note) { Target::Note(row) } else { Target::Text(row) };
                                p.start_edit(field, "前".len(), window, cx);
                                p.edit.as_mut().unwrap().sel = "前".len().."前旧".len();
                            }
                            BlockHead | BlockAnchor => {
                                let (anchor, head) = if matches!(target, BlockHead) { (h.b, row) } else { (row, h.b) };
                                p.set_block_only(Some(BlockSel { anchor, head }), cx);
                                window.focus(&p.focus, cx);
                            }
                        }
                        assert!(p.handle_command(&CommandId::new("edit.paste"), &json!({}), window, cx).unwrap());
                        // Before refresh, the cached projection can still resolve to a live source.
                        h.session.update(cx, |s, _| {
                            s.ws.tree.trash(if keep { second } else { first });
                            assert!(s.ws.tree.contains(row));
                            assert_eq!(s.ws.tree.source(row), source);
                        });
                    });
                })
                .unwrap();
            cx.run_until_parked();
            h.session.read_with(cx, |s, _| {
                let tree = &s.ws.tree;
                let node = tree.node(source);
                let body = if keep && matches!(target, Body) { "前中文后" } else { "前旧后" };
                let note = if keep && matches!(target, Note) { "前中文后" } else { "前旧后" };
                let parent = if matches!(target, BlockAnchor) { h.zoomed } else { folder };
                let inserted: Vec<_> = tree.nodes().filter(|n| n.text == "中文").map(|n| n.parent).collect();
                let expected = (keep && matches!(target, BlockHead | BlockAnchor)).then_some(parent);
                if node.text != body || node.note != note || inserted.as_slice() != expected.as_slice() {
                    unexpected.push((target, keep, node.text.clone(), node.note.clone(), inserted));
                }
            });
        }
    }
    assert!(unexpected.is_empty(), "{unexpected:?}");
}

#[gpui::test]
fn async_paste_guard_checks_the_exact_projected_body_or_note(cx: &mut TestAppContext) {
    check_projected_pastes(cx, [ProjectedPaste::Body, ProjectedPaste::Note]);
}

#[gpui::test]
fn async_paste_guard_checks_both_projected_block_endpoints(cx: &mut TestAppContext) {
    check_projected_pastes(cx, [ProjectedPaste::BlockHead, ProjectedPaste::BlockAnchor]);
}

#[gpui::test]
fn async_paste_guard_keeps_internal_block_pastes_without_a_text_editor(cx: &mut TestAppContext) {
    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: h.a, head: h.b }), cx));
    h.command(cx, "edit.copy");
    h.command(cx, "edit.paste");
    cx.run_until_parked();
    h.session.read_with(cx, |s, _| {
        let tree = &s.ws.tree;
        let &[a, b, copy_a, copy_b] = tree.children(h.zoomed) else { panic!("expected both copied bullets") };
        assert_eq!((a, b), (h.a, h.b));
        assert_ne!(copy_a, a);
        assert_ne!(copy_b, b);
        assert_eq!(tree.node(copy_a).text, tree.node(a).text);
        assert_eq!(tree.node(copy_b).text, tree.node(b).text);
    });
    h.command(cx, "edit.undo");
    h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.children(h.zoomed), &[h.a, h.b]));
}

// Test reads normally resolve immediately. A window deactivation can itself
// drain ready tasks, so hold only the second Home paste until blur completes.
struct PasteReadGate(std::cell::Cell<Option<futures::channel::oneshot::Receiver<()>>>);

impl gpui::Global for PasteReadGate {}

pub(super) fn hold_paste(task: gpui::Task<Option<gpui::ClipboardItem>>, cx: &mut gpui::App) -> gpui::Task<Option<gpui::ClipboardItem>> {
    let Some(wait) = cx.try_global::<PasteReadGate>().and_then(|gate| gate.0.take()) else { return task };
    cx.spawn(async move |_| {
        wait.await.unwrap();
        task.await
    })
}

#[gpui::test]
fn async_paste_guard_on_home_drops_a_pending_paste_when_the_window_deactivates(cx: &mut TestAppContext) {
    cx.update(|cx| {
        flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("中文".into()));
    });
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let row = session.update(cx, |s, cx| {
        let row = s.ws.tree.create_at(ROOT, 0, "前后");
        s.commit_structure(None, None, None, false, false, cx);
        row
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    page.update_in(cx, |p, window, cx| {
        window.activate_window();
        p.start_edit(Target::Text(row), "前".len(), window, cx);
    });
    cx.run_until_parked();
    for deactivate in [false, true] {
        let (release, wait) = futures::channel::oneshot::channel();
        page.update_in(cx, |p, window, cx| {
            if deactivate {
                cx.set_global(PasteReadGate(std::cell::Cell::new(Some(wait))));
            }
            assert!(window.is_window_active() && p.focus.is_focused(window));
            assert!(p.handle_command(&CommandId::new("edit.paste"), &json!({}), window, cx).unwrap());
        });
        if deactivate {
            cx.deactivate_window();
            cx.run_until_parked();
            page.update_in(cx, |_, window, cx| {
                assert!(!window.is_window_active());
                assert_eq!(session.read(cx).ws.tree.node(row).text, "前中文后");
            });
            release.send(()).unwrap();
        }
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            assert_eq!(window.is_window_active(), !deactivate);
            assert_eq!(session.read(cx).ws.tree.node(row).text, "前中文后", "page focus retained: {}", p.focus.is_focused(window));
        });
    }
}

#[gpui::test]
fn multiline_paste_preserves_quotes_paragraphs_and_display_math_while_lists_still_split(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;
    use gpui::ClipboardItem;

    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (quote_id, para_id, math_wrap_id, bullet_math_id, list_target_id) = session.update(cx, |s, cx| {
        let q = s.ws.tree.create_at(ROOT, 0, "");
        s.ws.tree.set_kind(q, BlockKind::Quote);
        let p = s.ws.tree.create_at(ROOT, 1, "");
        s.ws.tree.set_kind(p, BlockKind::Paragraph);
        let m = s.ws.tree.create_at(ROOT, 2, "$$$$");
        let bm = s.ws.tree.create_at(ROOT, 3, "");
        let lt = s.ws.tree.create_at(ROOT, 4, "");
        s.commit_structure(None, None, None, false, false, cx);
        (q, p, m, bm, lt)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));

    // 1. Pasting multi-line prose into an empty Quote keeps Quote kind and internal newlines.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(quote_id), 0, window, cx);
        p.paste_clipboard_item(&ClipboardItem::new_string("First quote line\nSecond quote line".into()), cx);
    });
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(quote_id).kind, BlockKind::Quote);
        assert_eq!(s.ws.tree.node(quote_id).text, "First quote line\nSecond quote line");
    });

    // 2. Pasting multi-line prose into an empty Paragraph keeps Paragraph kind and internal newlines.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(para_id), 0, window, cx);
        p.paste_clipboard_item(&ClipboardItem::new_string("Para line 1\n\nPara line 3\n".into()), cx);
    });
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(para_id).kind, BlockKind::Paragraph);
        assert_eq!(s.ws.tree.node(para_id).text, "Para line 1\n\nPara line 3");
    });

    // 3. Pasting multi-line aligned LaTeX inside `$$|$$` (`/math` display wrapper) keeps 1 node.
    let aligned = "\\begin{aligned}\na &= 1 \\\\\nb &= 2\n\\end{aligned}";
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(math_wrap_id), 2, window, cx);
        p.paste_clipboard_item(&ClipboardItem::new_string(aligned.into()), cx);
    });
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(math_wrap_id).text, format!("$${aligned}$$"));
    });

    // 4. Pasting a full multi-line `$$...$$` block onto a regular Bullet keeps 1 node.
    let wrapped_math = format!("$$\n{aligned}\n$$");
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(bullet_math_id), 0, window, cx);
        p.paste_clipboard_item(&ClipboardItem::new_string(wrapped_math.clone()), cx);
    });
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(bullet_math_id).text, wrapped_math);
    });

    // 5. Pasting a Markdown bullet list onto an ordinary Bullet still splits into structured bullets.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(list_target_id), 0, window, cx);
        p.paste_clipboard_item(&ClipboardItem::new_string("- Item A\n  - Sub A1\n- Item B".into()), cx);
    });
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.children(ROOT).len(), 6);
    });

    // 6. Non-pure `$$...$$` containing `- ` list markers splits into parent + child bullets on paste.
    let split_math_id = session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(ROOT, 6, "");
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(split_math_id), 0, window, cx);
        p.paste_clipboard_item(&ClipboardItem::new_string("- $$var = 1\n  - sub 1\n  - sub 2$$".into()), cx);
    });
    session.read_with(cx, |s, _| {
        let inserted = *s.ws.tree.children(ROOT).last().unwrap();
        assert_eq!(s.ws.tree.node(inserted).text, "$$var = 1");
        assert_eq!(s.ws.tree.children(inserted).len(), 2);
    });
}

#[gpui::test]
fn template_custom_name_abbr_slash_trigger_and_is_template_search_work(cx: &mut TestAppContext) {
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (eq_tpl, plain_row, query_row, draft_row) = session.update(cx, |s, cx| {
        let eq = s.ws.tree.create_at(ROOT, 0, "$$\\begin{aligned}\nx &= {{date}}\n\\end{aligned}$$");
        let plain = s.ws.tree.create_at(ROOT, 1, "Regular note");
        let q = s.ws.tree.create_at(ROOT, 2, "{{query is:template}}");
        let draft = s.ws.tree.create_at(ROOT, 3, "");
        s.commit_structure(None, None, None, false, false, cx);
        s.set_template_meta(eq, "Aligned Math Block", "/align", cx);
        (eq, plain, q, draft)
    });

    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.run_until_parked();

    // 1. `{{query is:template}}` matches `eq_tpl` and updates reactively when `plain_row` is toggled.
    page.read_with(cx, |p, cx| {
        let (hits, _) = p.eval_inline_query(query_row, "is:template", cx);
        assert_eq!(&*hits, &[eq_tpl]);
    });
    session.update(cx, |s, cx| {
        s.toggle_template(plain_row, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let (hits, _) = p.eval_inline_query(query_row, "is:template", cx);
        assert_eq!(hits.len(), 2);
    });
    session.update(cx, |s, cx| {
        s.toggle_template(plain_row, cx);
    });

    // 2. Page search `is:template` and `-is:template` filter rows accurately.
    page.update(cx, |p, cx| p.set_query("is:template".into(), cx));
    page.read_with(cx, |p, _| {
        let ids: Vec<NodeId> = p.model.rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![eq_tpl]);
    });
    page.update(cx, |p, cx| p.set_query("-is:template".into(), cx));
    page.read_with(cx, |p, _| {
        assert!(!p.model.rows.iter().any(|r| r.id == eq_tpl));
        assert!(p.model.rows.iter().any(|r| r.id == plain_row));
    });
    page.update(cx, |p, cx| p.set_query(String::new(), cx));

    // 3. Typing `/align` in `draft_row` puts the custom-named template at rank 0 and inserts the multi-line formula.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(draft_row), 0, window, cx);
        p.replace_edit_text(0..0, "/", false, cx);
        p.replace_edit_text(1..1, "align", false, cx);
        let entries = p.inline_entries(cx);
        assert!(!entries.is_empty());
        assert_eq!(entries[0].label, "Aligned Math Block");
        assert!(entries[0].detail.starts_with("/align"));
        assert!(p.inline_confirm(None, window, cx));
    });
    session.read_with(cx, |s, _| {
        let inserted = &s.ws.tree.node(draft_row).text;
        assert!(inserted.starts_with("$$\\begin{aligned}\nx &= 20"));
        assert!(inserted.ends_with("\n\\end{aligned}$$"));
    });
}

#[gpui::test]
fn async_inline_link_completion_scans_incrementally_keeps_cache_and_finishes_on_confirm(cx: &mut TestAppContext) {
    let mut tree = crate::outline::search_work::large_test_tree();
    let draft = tree.create_at(ROOT, 0, "");
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.run_until_parked();

    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(draft), 0, window, cx);
        p.replace_edit_text(0..0, "[", false, cx);
        p.replace_edit_text(1..1, "[", false, cx);
        assert!(p.inline.is_some());
        assert!(p.inline_link_search.is_some(), "large outline [[ must scan asynchronously");
    });
    cx.run_until_parked();

    let initial_entries = page.read_with(cx, |p, cx| {
        assert!(p.inline_link_search.is_none());
        p.inline_entries(cx)
    });
    assert!(!initial_entries.is_empty());

    // Typing a query keeps prior cached entries visible until the new async scan completes.
    page.update_in(cx, |p, _, cx| {
        p.replace_edit_text(2..2, "item 4096", false, cx);
        assert!(p.inline_link_search.is_some());
        assert_eq!(p.inline_entries(cx).len(), initial_entries.len(), "previous entries stay visible while scanning");
    });
    cx.run_until_parked();

    page.read_with(cx, |p, cx| {
        let entries = p.inline_entries(cx);
        assert!(entries.iter().any(|e| matches!(e.exec, super::inline::InlineExec::LinkNode(id) if id == NodeId(4096))));
        let has_new_page = entries.iter().any(|e| matches!(e.exec, super::inline::InlineExec::LinkNewPage(_)));
        assert!(!has_new_page, "exact plain-label match must suppress New Page without building FindIndex");
    });

    // Confirming while a new query scan is still in flight finishes the tail synchronously on the spot.
    let before_roots = session.read_with(cx, |s, _| s.ws.tree.children(ROOT).len());
    page.update_in(cx, |p, window, cx| {
        let end = p.edit_text(cx).len();
        p.replace_edit_text(end..end, " fresh", false, cx);
        assert!(p.inline_link_search.is_some());
        assert!(p.inline_confirm(None, window, cx));
        assert!(p.inline.is_none());
        assert!(p.inline_link_search.is_none());
    });
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.children(ROOT).len(), before_roots + 1);
        let new_page = *s.ws.tree.children(ROOT).last().unwrap();
        assert_eq!(s.ws.tree.node(new_page).text, "item 4096 fresh");
        assert_eq!(s.ws.tree.node(draft).text, format!("[item 4096 fresh](flowie:{new_page})"));
    });
}

#[gpui::test]
fn undo_fast_path_note_caret_virtual_id_and_none_caret_focus_preservation(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    // 1. Typing in a note -> undo uses fast path (rows_gen unchanged) and restores Target::Note caret.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_note(h.a, "initial");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    let gen_before = h.page.read_with(cx, |p, _| p.model.rows_gen);
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.start_edit(Target::Note(h.a), 7, window, cx);
                p.replace_edit_text(7..7, " note", false, cx);
            });
        })
        .unwrap();
    h.command(cx, "edit.undo");
    h.page.read_with(cx, |p, cx| {
        assert_eq!(p.model.rows_gen, gen_before, "content-only undo must skip full row refresh");
        assert_eq!(p.edit_target(), Some(Target::Note(h.a)));
        assert_eq!(p.edit.as_ref().unwrap().caret(), 7);
        assert_eq!(h.session.read(cx).ws.tree.node(h.a).note, "initial");
    });

    // 2. Undoing a step with `caret == None` preserves existing visible focus.
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.start_edit(Target::Text(h.b), 3, window, cx);
            });
        })
        .unwrap();
    h.session.update(cx, |s, cx| {
        let cap = s.ws.tree.create_at(ROOT, 1, "quick captured");
        s.commit_structure(None, None, None, false, false, cx);
        let _ = cap;
    });
    cx.run_until_parked();
    h.command(cx, "edit.undo");
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.edit_target(), Some(Target::Text(h.b)), "None caret undo must keep visible focus");
        assert_eq!(p.edit.as_ref().unwrap().caret(), 3);
    });

    // 3. Inside a zoomed mirror, undoing an edit recorded on the real child resolves to its virtual row ID,
    //    and undoing an edit inside a collapsed parent clears the invisible caret instead of blind typing.
    let (mirror, src_child, folded_parent, folded_child) = h.session.update(cx, |s, cx| {
        let src = s.ws.tree.create_at(ROOT, 1, "Source");
        let src_child = s.ws.tree.create_at(src, 0, "before");
        let folded_parent = s.ws.tree.create_at(src, 1, "Folded");
        let folded_child = s.ws.tree.create_at(folded_parent, 0, "hidden");
        let mirror = s.ws.tree.create_mirror(src, ROOT, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (mirror, src_child, folded_parent, folded_child)
    });
    h.window.update(cx, |_, window, cx| h.page.update(cx, |p, cx| p.open_zoom(mirror, false, window, cx))).unwrap();
    let v_child = h.page.read_with(cx, |p, cx| {
        let tree = &h.session.read(cx).ws.tree;
        p.model.rows.iter().find(|r| tree.resolve(r.id) == src_child).unwrap().id
    });
    assert!(v_child.is_virtual());
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(src_child, "after");
        s.commit_structure(
            Some(flowie_core::Caret::text(src_child, 6)),
            Some(flowie_core::Caret::text(src_child, 5)),
            None,
            false,
            false,
            cx,
        );
    });
    cx.run_until_parked();
    h.command(cx, "edit.undo");
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, mirror, "must stay zoomed into the mirror");
        assert_eq!(p.edit_target(), Some(Target::Text(v_child)), "real caret must resolve to visible virtual row");
    });

    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(folded_child, "hidden edit");
        s.commit_structure(
            Some(flowie_core::Caret::text(folded_child, 2)),
            Some(flowie_core::Caret::text(folded_child, 11)),
            None,
            false,
            false,
            cx,
        );
        s.ws.tree.set_collapsed(folded_parent, true);
        s.ws.tree.take_journal();
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));
    h.command(cx, "edit.undo");
    h.page.read_with(cx, |p, _| {
        assert!(p.edit.is_none(), "collapsed invisible caret must be cleared rather than allowing blind typing");
    });
}

#[gpui::test]
fn atomic_link_to_new_page_target_rename_sync_and_alias_editor_callbacks(cx: &mut TestAppContext) {
    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });
    let h = Harness::new(cx);
    // 1. `[[FreshPage` confirm creates the page and inserts the link in ONE undo step.
    let home_before = h.session.read_with(cx, |s, _| s.ws.tree.children(ROOT).len());
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.start_edit(Target::Text(h.a), 0, window, cx);
                p.replace_edit_text(0..0, "[[", false, cx);
                p.replace_edit_text(2..2, "FreshPage", false, cx);
                assert!(p.inline_confirm(None, window, cx));
            });
        })
        .unwrap();
    let created_page = h.session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.children(ROOT).len(), home_before + 1);
        let p = *s.ws.tree.children(ROOT).last().unwrap();
        assert_eq!(s.ws.tree.node(p).text, "FreshPage");
        assert!(s.ws.tree.node(h.a).text.starts_with(&format!("[FreshPage](flowie:{p})")));
        p
    });
    h.command(cx, "edit.undo");
    h.session.read_with(cx, |s, _| {
        assert!(!s.ws.tree.contains(created_page), "one undo must remove the newly created page");
        assert!(s.ws.tree.node(h.a).text.starts_with("[[FreshPage"));
    });
    h.command(cx, "edit.redo");
    h.session.read_with(cx, |s, _| {
        assert!(s.ws.tree.contains(created_page));
        assert!(s.ws.tree.node(h.a).text.starts_with(&format!("[FreshPage](flowie:{created_page})")));
    });

    // 2. Renaming a target syncs default stem/full backlinks (even across empty intermediate text)
    //    while keeping custom aliases intact, and reverts atomically on undo.
    let (target, b_stem, b_full, b_alias) = h.session.update(cx, |s, cx| {
        let target = s.ws.tree.create_at(h.zoomed, 2, "Alpha: details");
        let b_stem = s.ws.tree.create_at(h.zoomed, 3, &format!("ref [Alpha](flowie:{target})"));
        let b_full = s.ws.tree.create_at(h.zoomed, 4, &format!("ref [Alpha: details](flowie:{target})"));
        let b_alias = s.ws.tree.create_at(h.zoomed, 5, &format!("ref [My Custom](flowie:{target})"));
        s.commit_structure(None, None, None, false, false, cx);
        (target, b_stem, b_full, b_alias)
    });
    cx.run_until_parked();
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.start_edit(Target::Text(target), 0, window, cx);
                let len = p.edit_text(cx).len();
                // Clearing to empty must NOT rewrite backlinks to Untitled.
                p.replace_edit_text(0..len, "", false, cx);
            });
        })
        .unwrap();
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(b_stem).text, format!("ref [Alpha](flowie:{target})"));
        assert_eq!(s.ws.tree.node(b_full).text, format!("ref [Alpha: details](flowie:{target})"));
    });
    h.page.update(cx, |p, cx| {
        p.replace_edit_text(0..0, "Beta: revised", false, cx);
    });
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(b_stem).text, format!("ref [Beta](flowie:{target})"));
        assert_eq!(s.ws.tree.node(b_full).text, format!("ref [Beta: revised](flowie:{target})"));
        assert_eq!(s.ws.tree.node(b_alias).text, format!("ref [My Custom](flowie:{target})"));
    });
    h.command(cx, "edit.undo");
    h.session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(target).text, "Alpha: details");
        assert_eq!(s.ws.tree.node(b_stem).text, format!("ref [Alpha](flowie:{target})"));
        assert_eq!(s.ws.tree.node(b_full).text, format!("ref [Alpha: details](flowie:{target})"));
    });

    // 3. Alias editor Enter submit and deferred Cmd+Enter via real keystrokes must not re-entrantly read TextField.
    let (alias_page, vcx) =
        cx.add_window_view(|_, cx| NodePage::new(h.session.clone(), h.page.read(cx).config.clone(), h.zoomed, Default::default(), cx));
    vcx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    vcx.run_until_parked();
    alias_page.update_in(vcx, |p, window, cx| {
        let raw = format!("ref [Alpha](flowie:{target})");
        p.start_edit(Target::Text(b_stem), 4, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = 4..raw.len();
        }
        let cap = p.selected_capsule(cx).unwrap();
        p.open_capsule_panel(cap, gpui::point(gpui::px(10.), gpui::px(10.)), window, cx);
        let field = p.capsule_panel.as_ref().unwrap().fields[0].1.clone();
        field.update(cx, |f, cx| f.set_text("ShortAlias", false, cx));
    });
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    alias_page.read_with(vcx, |p, cx| {
        assert!(p.capsule_panel.is_none());
        assert_eq!(h.session.read(cx).ws.tree.node(b_stem).text, format!("ref [ShortAlias](flowie:{target})"));
    });

    // Cmd+Enter commits via deferred callback without re-entrancy panic and activates the link.
    alias_page.update_in(vcx, |p, window, cx| {
        let cap = p.capsule_at_caret(cx).unwrap();
        p.open_capsule_panel(cap, gpui::point(gpui::px(10.), gpui::px(10.)), window, cx);
        let field = p.capsule_panel.as_ref().unwrap().fields[0].1.clone();
        field.update(cx, |f, cx| f.set_text("CmdAlias", false, cx));
    });
    vcx.run_until_parked();
    let sec_enter = if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" };
    vcx.simulate_keystrokes(sec_enter);
    vcx.run_until_parked();
    alias_page.read_with(vcx, |p, cx| {
        assert!(p.capsule_panel.is_none());
        assert_eq!(h.session.read(cx).ws.tree.node(b_stem).text, format!("ref [CmdAlias](flowie:{target})"));
    });
}

#[gpui::test]
fn mirror_content_kind_block_roots_iso_date_and_image_preview_caption(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;

    assert!(super::editor_view::is_standalone_iso_date("2026-12-08"));
    assert!(!super::editor_view::is_standalone_iso_date("2026-99-99"));
    assert!(!super::editor_view::is_standalone_iso_date("2026-13-01"));
    assert!(!super::editor_view::is_standalone_iso_date("2026-00-01"));

    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    let (src, child, mirror) = h.session.update(cx, |s, cx| {
        let src = s.ws.tree.create_at(h.zoomed, 2, "let x = 1;");
        let child = s.ws.tree.create_at(src, 0, "projected child");
        s.ws.tree.set_kind(src, BlockKind::Code);
        let mirror = s.ws.tree.create_mirror(src, h.zoomed, 3).unwrap();
        // Simulate stale mirror record kind while source is Code.
        let mut stale = s.ws.tree.node(mirror).clone();
        stale.kind = BlockKind::Bullet;
        s.ws.tree.put(stale);
        s.commit_structure(None, None, None, false, false, cx);
        (src, child, mirror)
    });
    cx.run_until_parked();

    // Mirror resolves source kind (Code) and content; pasting multiline onto mirror does NOT delete it!
    h.edit(cx, Target::Text(mirror), 0..0);
    h.page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_body_kind(cx), Some(BlockKind::Code));
        assert!(!p.edit_allows_inline_formatting(cx));
    });
    let clip = gpui::ClipboardItem::new_string("- one\n- two".to_string());
    h.page.update(cx, |p, cx| p.paste_clipboard_item(&clip, cx));
    assert!(h.session.read_with(cx, |s, _| s.ws.tree.contains(mirror)), "pasting multiline onto mirror must not delete it");

    // Block selection spanning a mirror and its projected child yields only `[mirror]` as root.
    let v_child = h.page.read_with(cx, |p, cx| {
        let tree = &h.session.read(cx).ws.tree;
        p.model.rows.iter().find(|r| r.id.is_virtual() && tree.resolve(r.id) == child).unwrap().id
    });
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: mirror, head: v_child }), cx));
    assert_eq!(h.page.read_with(cx, |p, cx| p.block_roots(cx)), Some(vec![mirror]));

    // Toggle complete on mirror updates source completion.
    h.command(cx, "outline.complete");
    assert!(h.session.read_with(cx, |s, _| s.ws.tree.node(src).completed));

    // ImagePreviewModal resolves caption via source(mirror).
    let (img_src, img_mirror) = h.session.update(cx, |s, cx| {
        let img = s.ws.tree.create_at(h.zoomed, 4, "**Caption**");
        let mut n = s.ws.tree.node(img).clone();
        n.kind = flowie_core::BlockKind::Image;
        n.image = "fake.png".into();
        s.ws.tree.put(n);
        let m = s.ws.tree.create_mirror(img, h.zoomed, 5).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (img, m)
    });
    let src_resolved = h.session.read_with(cx, |s, _| s.ws.tree.source(img_mirror));
    assert_eq!(src_resolved, img_src);
    assert_eq!(h.session.read_with(cx, |s, _| flowie_core::markup::plain_text(&s.ws.tree.content(img_mirror).text)), "Caption");
}

#[gpui::test]
fn multi_select_boundary_prechecks_prevent_partial_mutations(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (c, a1, a2) = h.session.update(cx, |s, cx| {
        let c = s.ws.tree.create_at(h.zoomed, 2, "third");
        let a1 = s.ws.tree.create_at(h.a, 0, "a1");
        let a2 = s.ws.tree.create_at(h.a, 1, "a2");
        s.commit_structure(None, None, None, false, false, cx);
        (c, a1, a2)
    });
    cx.run_until_parked();

    // 1. Indent `[a, b]` when `a` has no prev sibling -> complete no-op (`b` stays sibling of `a`).
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: h.a, head: h.b }), cx));
    h.command(cx, "edit.indent");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.zoomed).to_vec()), vec![h.a, h.b, c]);

    // 2. Outdent `[a2, b]` when `b` is at zoom floor -> complete no-op (`a2` stays under `a`).
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: a2, head: h.b }), cx));
    h.command(cx, "edit.outdent");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.a).to_vec()), vec![a1, a2]);

    // 3. Move up `[a, b]` at top of zoom -> no-op (`b` does NOT jump above `a`).
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: h.a, head: h.b }), cx));
    h.command(cx, "outline.move_up");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.zoomed).to_vec()), vec![h.a, h.b, c]);

    // 4. Move down `[b, c]` at bottom of zoom -> no-op (`b` does NOT jump below `c`).
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: h.b, head: c }), cx));
    h.command(cx, "outline.move_down");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.zoomed).to_vec()), vec![h.a, h.b, c]);

    // 5. Move down `[a1, a2]` across parent boundary into next sibling `b` moves both in order.
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: a1, head: a2 }), cx));
    h.command(cx, "outline.move_down");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.a).to_vec()), Vec::<NodeId>::new());
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.b).to_vec()), vec![a1, a2]);

    // 6. Move up `[a1, a2]` across parent boundary back into `a` moves both in order.
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: a1, head: a2 }), cx));
    h.command(cx, "outline.move_up");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.a).to_vec()), vec![a1, a2]);
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.children(h.b).to_vec()), Vec::<NodeId>::new());
}

#[gpui::test]
fn title_note_motion_code_guards_history_sealing_and_styled_word_edits(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;

    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);

    // 1. Title note Down & PageUp / PageDown.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_note(h.zoomed, "page note");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.edit(cx, Target::Note(h.zoomed), 5..5);
    h.command(cx, "nav.page_up");
    assert_eq!(h.page.read_with(cx, |p, _| p.edit.as_ref().map(|e| (e.target, e.caret()))), Some((Target::Note(h.zoomed), 0)));
    h.command(cx, "edit.down");
    assert_eq!(h.page.read_with(cx, |p, _| p.edit_target()), Some(Target::Text(h.a)));
    h.edit(cx, Target::Note(h.zoomed), 2..2);
    h.command(cx, "nav.page_down");
    assert!(matches!(h.page.read_with(cx, |p, _| p.edit_target()), Some(Target::Text(id)) if id != h.zoomed));

    // 2. Code block guards: Text formatting blocked, Note formatting allowed.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_kind(h.a, BlockKind::Code);
        s.ws.tree.set_text(h.a, "fn main() {}");
        s.ws.tree.set_note(h.a, "code note");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.edit(cx, Target::Text(h.a), 3..7);
    h.page.read_with(cx, |p, cx| {
        assert!(!p.command_state(&CommandId::new("format.wrap"), &json!({"open": "**", "close": "**"}), cx).enabled);
        assert!(!p.command_state(&CommandId::new("format.color"), &json!({"color": "red"}), cx).enabled);
        assert!(!p.command_state(&CommandId::new("format.color_cycle"), &json!({}), cx).enabled);
    });
    h.page.update(cx, |p, cx| {
        p.wrap("**", "**", cx);
        p.insert_markdown_link(cx);
        p.set_color(Some(0), cx);
        p.cycle_color(cx);
    });
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.a).text.clone()), "fn main() {}");

    // Block-selected Code block ignores set_color.
    h.page.update(cx, |p, cx| p.set_block_only(Some(BlockSel { anchor: h.a, head: h.a }), cx));
    h.page.update(cx, |p, cx| p.set_color(Some(0), cx));
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.a).text.clone()), "fn main() {}");

    // Code block's Note still allows formatting!
    h.edit(cx, Target::Note(h.a), 0..4);
    h.page.read_with(cx, |p, cx| {
        assert!(p.command_state(&CommandId::new("format.wrap"), &json!({"open": "**", "close": "**"}), cx).enabled);
        assert!(p.command_state(&CommandId::new("format.color"), &json!({"color": "red"}), cx).enabled);
    });
    h.page.update(cx, |p, cx| p.wrap("**", "**", cx));
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.a).note.clone()), "**code** note");

    // 3. History sealing: typing immediately followed by wrap / cut / single-line paste never coalesces!
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.b, "");
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.start_edit(Target::Text(h.b), 0, window, cx);
                p.replace_edit_text(0..0, "hello", false, cx);
                if let Some(e) = p.edit.as_mut() {
                    e.sel = 0..5;
                }
                p.wrap("**", "**", cx);
            });
        })
        .unwrap();
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "**hello**");
    h.command(cx, "edit.undo");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "hello", "wrap must be its own undo step");

    // Single-line paste must also seal from prior typing.
    h.page.update(cx, |p, cx| {
        p.replace_edit_text(5..5, " ", false, cx);
        p.paste_clipboard_item(&gpui::ClipboardItem::new_string("world".into()), cx);
    });
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "hello world");
    h.command(cx, "edit.undo");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "hello ");

    // 4. Word motion skips `{red}` / `{/}` markers and styled delete_word_left preserves balance.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.b, "foo {red}bar{/} baz");
        s.commit_structure(None, None, None, false, false, cx);
    });
    let bar_start = "foo {red}".len();
    h.edit(cx, Target::Text(h.b), bar_start..bar_start);
    h.command(cx, "edit.word_left");
    assert_eq!(h.page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret()), 0, "word_left must skip {{red}}");
    h.command(cx, "edit.word_right"); // end of "foo"
    h.command(cx, "edit.word_right"); // end of "bar"
    assert_eq!(h.page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret()), "foo {red}bar".len());

    // delete_word_left at `{red}|bar{/}` at start of line -> no-op.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.b, "{red}bar{/}");
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.edit(cx, Target::Text(h.b), 5..5);
    h.command(cx, "edit.delete_word");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "{red}bar{/}");

    // delete_word_left at `foo {red}|bar{/}` -> deletes `foo `, keeps `{red}|bar{/}`.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.b, "foo {red}bar{/}");
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.edit(cx, Target::Text(h.b), 9..9);
    h.command(cx, "edit.delete_word");
    h.page.read_with(cx, |p, cx| {
        assert_eq!(h.session.read(cx).ws.tree.node(h.b).text, "{red}bar{/}");
        assert_eq!(p.edit.as_ref().unwrap().caret(), 5);
    });

    // delete_word_left at `foo {red}bar{/}|` -> removes entire `{red}bar{/}` leaving `foo `.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.b, "foo {red}bar{/}");
        s.commit_structure(None, None, None, false, false, cx);
    });
    let len = "foo {red}bar{/}".len();
    h.edit(cx, Target::Text(h.b), len..len);
    h.command(cx, "edit.delete_word");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "foo ");

    // delete_word_left at `foo {red}one two{/}|` -> deletes `two`, keeps `{/}` balanced.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.b, "foo {red}one two{/}");
        s.commit_structure(None, None, None, false, false, cx);
    });
    let len = "foo {red}one two{/}".len();
    h.edit(cx, Target::Text(h.b), len..len);
    h.command(cx, "edit.delete_word");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(h.b).text.clone()), "foo {red}one {/}");
}

#[gpui::test]
fn zoom_clears_search_sticky_outdent_and_hide_completed_consistency(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (parent, child, sibling, completed_parent, completed_hit, q_row) = h.session.update(cx, |s, cx| {
        let parent = s.ws.tree.create_at(h.zoomed, 2, "target parent");
        let child = s.ws.tree.create_at(parent, 0, "plain child");
        let sibling = s.ws.tree.create_at(h.zoomed, 3, "after parent");
        let completed_parent = s.ws.tree.create_at(h.zoomed, 4, "done folder");
        s.ws.tree.set_completed(completed_parent, true);
        let completed_hit = s.ws.tree.create_at(completed_parent, 0, "target inside done");
        let q_row = s.ws.tree.create_at(h.zoomed, 5, "{{query target}}");
        s.commit_structure(None, None, None, false, false, cx);
        (parent, child, sibling, completed_parent, completed_hit, q_row)
    });
    cx.run_until_parked();

    // 1. Outdenting a non-matching child to depth 0 during search keeps it visible via search_sticky_nodes.
    h.page.update(cx, |p, cx| {
        p.set_query("target".into(), cx);
        p.toggle_fold(parent, cx);
    });
    h.edit(cx, Target::Text(child), 0..0);
    h.command(cx, "edit.outdent");
    h.page.update(cx, |p, cx| {
        p.set_edit_only(None, cx);
        p.refresh(false, cx);
    });
    h.page.read_with(cx, |p, _| {
        assert!(p.model.search_sticky_nodes.contains(&child));
        assert!(p.model.rows.iter().any(|r| r.id == child && r.depth == 0), "sticky outdented child stays visible");
    });

    // 2. Switching zoom clears query, search_field, highlight_terms, search_expanded, and search_sticky_nodes.
    h.window.update(cx, |_, window, cx| h.page.update(cx, |p, cx| p.open_zoom(parent, false, window, cx))).unwrap();
    h.page.read_with(cx, |p, cx| {
        assert!(p.model.query.is_empty());
        assert!(p.search_field.read(cx).text().is_empty());
        assert!(!p.search_open);
        assert!(p.model.highlight_terms.is_empty());
        assert!(p.model.search_expanded.is_empty());
        assert!(p.model.search_sticky_nodes.is_empty());
    });

    // 3. `toggle_complete` with `hide_completed = true` handles Target::Note and skips expanded children.
    h.window.update(cx, |_, window, cx| h.page.update(cx, |p, cx| p.open_zoom(h.zoomed, false, window, cx))).unwrap();
    let sub_child = h.session.update(cx, |s, cx| {
        let sc = s.ws.tree.create_at(parent, 0, "sub child");
        s.ws.tree.set_note(parent, "parent note");
        s.hide_completed = true;
        s.commit_structure(None, None, None, false, false, cx);
        sc
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));
    h.edit(cx, Target::Note(parent), 0..0);
    h.command(cx, "outline.complete");
    h.page.read_with(cx, |p, _| {
        assert_ne!(p.editing_node(), Some(sub_child), "must skip hidden child subtree");
        assert_eq!(p.editing_node(), Some(child), "must land on next visible sibling after subtree");
    });
    let _ = sibling;

    // 4. Inline query respects `hide_completed` (pruning completed subtrees) and shows them for `is:done`.
    h.page.read_with(cx, |p, cx| {
        let (hits, _) = p.eval_inline_query(q_row, "target", cx);
        assert!(!hits.contains(&completed_hit), "completed ancestor must hide descendant from inline query");
        let (done_hits, _) = p.eval_inline_query(q_row, "is:done", cx);
        assert!(done_hits.contains(&completed_parent));
    });
    h.session.update(cx, |s, cx| {
        s.toggle_hide_completed(cx);
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, cx| {
        let (hits, _) = p.eval_inline_query(q_row, "target", cx);
        assert!(hits.contains(&completed_hit), "toggling hide_completed off reveals completed subtree in inline query");
    });

    // 5. `save_search` emits no duplicate PageEvent::Toast (SessionEvent::Toast owns it).
    let page_toasts = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let session_toasts = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let pt = page_toasts.clone();
    let st = session_toasts.clone();
    let _subs = cx.update(|cx| {
        let s1 = cx.subscribe(&h.page, move |_, ev: &crate::page::PageEvent, _| {
            if matches!(ev, crate::page::PageEvent::Toast(_)) {
                pt.set(pt.get() + 1);
            }
        });
        let s2 = cx.subscribe(&h.session, move |_, ev: &crate::services::session::SessionEvent, _| {
            if matches!(ev, crate::services::session::SessionEvent::Toast(_)) {
                st.set(st.get() + 1);
            }
        });
        (s1, s2)
    });
    h.page.update(cx, |p, cx| {
        p.set_query("target".into(), cx);
        p.save_search(cx);
    });
    cx.run_until_parked();
    assert_eq!(page_toasts.get(), 0, "save_search must not emit a duplicate PageEvent::Toast");
    assert_eq!(session_toasts.get(), 1, "toggle_saved_search emits the single SessionEvent::Toast");
}

#[gpui::test]
fn repaired_math_warning_popover_renders_and_closes_on_delete(cx: &mut TestAppContext) {
    use super::popover::PopoverKind;
    use flowie_ui::text::rich::{self, Piece, Style};
    use gpui::{px, size};

    let raw = r"prefix $\frac{a}{b$ suffix".to_string();
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let bullet = session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(ROOT, 0, &raw);
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(900.), px(720.)));
    cx.run_until_parked();

    let (source, diagnostics) = {
        let theme = flowie_ui::ui::theme::Theme::light();
        let style = Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let (pieces, _) = rich::build_display(&raw, &style);
        pieces
            .into_iter()
            .find_map(|p| match p {
                Piece::Math { source, diagnostics, .. } => Some((source, diagnostics)),
                Piece::Text { .. } => None,
            })
            .expect("repaired math piece")
    };
    assert!(!diagnostics.is_empty());
    assert!(diagnostics.iter().all(|d| !d.message.trim().is_empty()));

    let kind = PopoverKind::MathError { anchor_node: Some(bullet), source, display: false, diagnostics, hard_error: None };

    page.update_in(cx, |p, window, cx| {
        p.popover.shot_open(kind.clone(), gpui::point(px(120.), px(120.)));
        assert!(p.popover.is_open(&kind));
        assert!(p.render_popover(window, cx).is_some());
        cx.notify();
    });
    cx.run_until_parked();

    session.update(cx, |s, cx| {
        s.ws.tree.trash(bullet);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(!p.popover.any_open()));
}

#[gpui::test]
fn compact_capture_bridges_tags_links_and_templates_from_reference_session(cx: &mut TestAppContext) {
    use super::inline::InlineExec;
    use super::popover::PopoverKind;
    use gpui::{px, size};

    let ref_session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (project_node, tpl_node, tpl_c1, tpl_c2) = ref_session.update(cx, |s, cx| {
        let project = s.ws.tree.create_at(ROOT, 0, "Project Alpha #work #rust");
        let _child = s.ws.tree.create_at(project, 0, "Milestone 1 #work");
        let tpl = s.ws.tree.create_at(ROOT, 1, "Meeting Notes");
        let c1 = s.ws.tree.create_at(tpl, 0, "Agenda");
        let c2 = s.ws.tree.create_at(tpl, 1, "Action items");
        s.commit_structure(None, None, None, false, false, cx);
        s.toggle_template(tpl, cx);
        s.set_template_meta(tpl, "Meeting Notes", "mtg", cx);
        (project, tpl, c1, c2)
    });
    let (ref_rev_before, ref_len_before) = ref_session.read_with(cx, |s, _| (s.ws.tree.revision(), s.ws.tree.len()));

    let scratch_session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (draft, seed_local) = scratch_session.update(cx, |s, cx| {
        let draft = s.ws.tree.create_at(ROOT, 0, "");
        let local = s.ws.tree.create_at(ROOT, 1, "Scratch note #work #localonly");
        s.commit_structure(None, None, None, false, false, cx);
        (draft, local)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| {
        NodePage::new(scratch_session.clone(), config, ROOT, Default::default(), cx).with_compact_capture(ref_session.clone())
    });
    cx.simulate_resize(size(px(640.), px(420.)));
    cx.run_until_parked();

    // 1. `#tag` merges counts from reference_session and scratch session (count desc, tag asc).
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(draft), 0, window, cx);
        p.replace_edit_text(0..0, "#", false, cx);
        let entries = p.inline_entries(cx);
        let pairs: Vec<(String, String)> = entries.iter().map(|e| (e.label.clone(), e.detail.clone())).collect();
        assert_eq!(pairs, vec![("#work".into(), "3".into()), ("#localonly".into(), "1".into()), ("#rust".into(), "1".into())]);
        assert!(p.inline_confirm(Some(0), window, cx));
    });
    assert_eq!(scratch_session.read_with(cx, |s, _| s.ws.tree.node(draft).text.clone()), "#work ");

    // 2. `[[link]]` queries reference_session without offering LinkNewPage, and link preview works read-only.
    page.update_in(cx, |p, window, cx| {
        let end = p.edit_text(cx).len();
        p.replace_edit_text(end..end, "[[", false, cx);
        let q_start = p.edit_text(cx).len();
        p.replace_edit_text(q_start..q_start, "BrandNewMissing", false, cx);
        let missing_entries = p.inline_entries(cx);
        let no_new_page = missing_entries.iter().all(|e| !matches!(e.exec, InlineExec::LinkNewPage(_)));
        assert!(no_new_page);

        let cur_len = p.edit_text(cx).len();
        p.replace_edit_text(q_start..cur_len, "Proj", false, cx);
        let entries = p.inline_entries(cx);
        let has_project = entries.iter().any(|e| matches!(e.exec, InlineExec::LinkNode(id) if id == project_node));
        let still_no_new_page = entries.iter().all(|e| !matches!(e.exec, InlineExec::LinkNewPage(_)));
        assert!(has_project && still_no_new_page);
        assert!(p.inline_confirm(Some(0), window, cx));

        let kind = PopoverKind::Link(project_node);
        p.popover.shot_open(kind.clone(), gpui::point(px(100.), px(100.)));
        assert!(p.render_popover(window, cx).is_some());
        p.open_internal_link(project_node, window, cx);
        assert!(!p.popover.any_open());
        assert_eq!(p.model.zoom, ROOT);
    });
    let expected_link = format!("#work [Project Alpha #work #rust](flowie:{project_node})");
    assert_eq!(scratch_session.read_with(cx, |s, _| s.ws.tree.node(draft).text.clone()), expected_link);

    // 3. `/template` filters non-capture slash commands and expands detached items from reference_session.
    let tpl_slot = scratch_session.update(cx, |s, cx| {
        let id = s.ws.tree.create_at(ROOT, 2, "");
        s.commit_structure(None, None, None, false, false, cx);
        id
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(tpl_slot), 0, window, cx);
        p.replace_edit_text(0..0, "/", false, cx);
        let all_slash = p.inline_entries(cx);
        let blocked_absent = all_slash.iter().all(|e| match &e.exec {
            InlineExec::Dispatch(bt) => !matches!(
                bt.simple_command_id(),
                Some(
                    "format.link"
                        | "outline.mirror"
                        | "outline.move_to"
                        | "nav.whats_new"
                        | "file.export_package"
                        | "outline.manage_templates"
                )
            ),
            _ => true,
        });
        assert!(blocked_absent);
        assert!(all_slash.iter().any(|e| matches!(e.exec, InlineExec::InsertTemplate(id) if id == tpl_node)));

        p.replace_edit_text(1..1, "mtg", false, cx);
        let matched = p.inline_entries(cx);
        assert!(matches!(matched.first().map(|e| &e.exec), Some(InlineExec::InsertTemplate(id)) if *id == tpl_node));
        assert!(p.inline_confirm(Some(0), window, cx));
    });
    cx.run_until_parked();

    let (scratch_children, scratch_texts): (Vec<NodeId>, Vec<String>) = scratch_session.read_with(cx, |s, _| {
        let kids = s.ws.tree.children(ROOT).to_vec();
        let texts = kids.iter().map(|&id| s.ws.tree.node(id).text.clone()).collect();
        (kids, texts)
    });
    assert_eq!(scratch_texts, vec![expected_link, "Scratch note #work #localonly".into(), "Agenda".into(), "Action items".into()]);
    assert!(scratch_children.contains(&draft) && scratch_children.contains(&seed_local));
    assert!(scratch_children.iter().all(|&id| id != tpl_node && id != tpl_c1 && id != tpl_c2));

    let (ref_rev_after, ref_len_after) = ref_session.read_with(cx, |s, _| (s.ws.tree.revision(), s.ws.tree.len()));
    assert_eq!(ref_rev_after, ref_rev_before);
    assert_eq!(ref_len_after, ref_len_before);
}

#[gpui::test]
fn newline_below_two_tall_display_formulas_does_not_scroll_upward(cx: &mut TestAppContext) {
    use gpui::{px, size, ListOffset};

    let aligned = r"$$\begin{aligned}\frac1{1-\frac13\mathrm{e}^{\mathrm{i}\theta}}& =\frac1{1-\frac13\cos(\theta)-\mathrm{i}\frac13\sin(\theta)}  \\&=\frac1{1-\frac13\cos(\theta)-\mathrm{i}\frac13\sin(\theta)}\cdot\frac{1-\frac13\cos(\theta)+\mathrm{i}\frac13\sin(\theta)}{1-\frac13\cos(\theta)+\mathrm{i}\frac13\sin(\theta)} \\&=\frac{1-\frac13\cos(\theta)+\mathrm{i}\frac13\sin(\theta)}{\left(1-\frac13\cos(\theta)\right)^2+\left(\frac13\sin(\theta)\right)^2} \\&=\frac{1-\frac13\cos(\theta)+\mathrm{i}\frac13\sin(\theta)}{1-\frac23\cos(\theta)+\frac19\cos^2(\theta)+\frac19\sin^2(\theta)} \\&=\frac{1-\frac13\cos(\theta)+\mathrm{i}\frac13\sin(\theta)}{1-\frac23\cos(\theta)+\frac19} \\&=\frac{9-3\cos(\theta)+\mathrm{i}3\sin(\theta)}{10-6\cos(\theta)} \\&=\frac{9-3\cos(\theta)}{10-6\cos(\theta)}+\mathrm{i}\frac{3\sin(\theta)}{10-6\cos(\theta)}.\end{aligned}$$";

    let mut tree = Tree::new();
    let _intro = tree.create_at(ROOT, 0, "Intro");
    let group = tree.create_at(ROOT, 1, "Formulas");
    let f1 = tree.create_at(group, 0, aligned);
    let _f2 = tree.create_at(group, 1, aligned);
    let b1 = tree.create_at(group, 2, "");
    let b2 = tree.create_at(group, 3, "");
    let _b3 = tree.create_at(group, 4, "");

    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(720.)));
    cx.run_until_parked();

    // Measure initial rows and then scroll deep into the first tall formula so `b1` sits in the
    // middle of the viewport while `goal_top` for revealing `b1`/`b2` still falls earlier inside `f1`.
    let f1_ix = page.read_with(cx, |p, _| p.list_item(f1).unwrap());
    let f1_h = page.read_with(cx, |p, _| p.list.bounds_for_item(f1_ix).unwrap().size.height);
    assert!(f1_h > px(200.), "expected tall 7-line aligned formula, got {f1_h:?}");

    let pinned = ListOffset { item_ix: f1_ix, offset_in_item: f1_h - px(48.) };
    page.update(cx, |p, cx| {
        p.list.scroll_to(pinned);
        cx.notify();
    });
    cx.run_until_parked();

    let settled_top = page.read_with(cx, |p, _| {
        let view = p.list.viewport_bounds();
        let b1_bounds = p.list.bounds_for_item(p.list_item(b1).unwrap()).expect("b1 visible");
        assert!(b1_bounds.bottom() + px(80.) < view.bottom(), "b1 should sit well above the viewport bottom: {b1_bounds:?} vs {view:?}");
        p.list.logical_scroll_top()
    });
    assert_eq!(settled_top.item_ix, f1_ix);

    // Moving down across visible bullets and creating a new bullet below the two tall formulas
    // must keep the viewport steady rather than scrolling backward to pin the new row at the bottom.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(b1), 0, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.list.logical_scroll_top()), settled_top);

    page.update_in(cx, |p, window, cx| {
        p.down(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| (p.editing_node(), p.list.logical_scroll_top())), (Some(b2), settled_top));

    page.update_in(cx, |p, window, cx| {
        p.newline(window, cx);
    });
    cx.run_until_parked();
    for _ in 0..10 {
        page.update(cx, |p, cx| {
            p.anims.clear();
            cx.notify();
        });
        cx.run_until_parked();
    }
    let after_newline = page.read_with(cx, |p, _| p.list.logical_scroll_top());
    assert_eq!(after_newline, settled_top, "creating a visible bullet below two tall formulas must not scroll upward");
}

#[gpui::test]
fn segmented_math_and_internal_link_caret_steps_never_skip_following_glyphs(cx: &mut TestAppContext) {
    use flowie_ui::text::editor::EditLayout;
    use gpui::{px, size};

    let mut tree = Tree::new();
    let target_a = tree.create_at(ROOT, 0, "测");
    let target_b = tree.create_at(ROOT, 1, "a");
    let link_a = format!("[测](flowie:{target_a})");
    let link_b = format!("[a](flowie:{target_b})");
    let prefix = "有点反直觉$a^{a^{a}}$ ";
    let raw = format!("{prefix}{link_a}222");
    let row = tree.create_at(ROOT, 2, &raw);
    let adj_raw = format!("$x${link_b}{link_a}22");
    let adj_row = tree.create_at(ROOT, 3, &adj_raw);

    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(600.)));
    cx.run_until_parked();

    let painted_caret_x = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext| -> (usize, gpui::Pixels) {
        page.read_with(cx, |p, app| {
            let e = p.edit.as_ref().expect("active edit");
            assert!(matches!(e.layout, Some(EditLayout::Segmented(_))), "expected folded math SegmentedLayout");
            let caret = e.caret();
            let map = p.edit_map(app);
            let (pt, _) = e.layout.as_ref().unwrap().position_for_raw(caret, &map).expect("caret position");
            (caret, pt.x)
        })
    };

    // Place caret right before `[测](flowie:...)` (past the space after `$a^{a^{a}}$`, so math is folded).
    let link_start = prefix.len();
    let link_end = link_start + link_a.len();
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), link_start, window, cx));
    cx.run_until_parked();

    let mut positions = vec![painted_caret_x(&page, cx)];
    for _ in 0..4 {
        page.update_in(cx, |p, window, cx| p.right(window, cx));
        cx.run_until_parked();
        positions.push(painted_caret_x(&page, cx));
    }

    let expected_offsets = [link_start, link_end, link_end + 1, link_end + 2, link_end + 3];
    let actual_offsets: Vec<usize> = positions.iter().map(|(off, _)| *off).collect();
    assert_eq!(actual_offsets, expected_offsets);
    for pair in positions.windows(2) {
        assert!(
            pair[1].1 > pair[0].1 + px(2.),
            "painted caret x must strictly advance across link pill and each trailing '2': {positions:?}"
        );
    }

    // Also verify 1-byte link label + back-to-back internal links immediately after folded math.
    let b_start = "$x$".len();
    let b_end = b_start + link_b.len();
    let a_end = b_end + link_a.len();
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(adj_row), b_end, window, cx));
    cx.run_until_parked();
    let (_, x_between_links) = painted_caret_x(&page, cx);
    page.update_in(cx, |p, window, cx| p.right(window, cx));
    cx.run_until_parked();
    let (off_after_second, x_after_second) = painted_caret_x(&page, cx);
    assert_eq!(off_after_second, a_end);
    assert!(x_after_second > x_between_links + px(2.));
    page.update_in(cx, |p, window, cx| p.right(window, cx));
    cx.run_until_parked();
    let (off_after_first_two, x_after_first_two) = painted_caret_x(&page, cx);
    assert_eq!(off_after_first_two, a_end + 1);
    assert!(x_after_first_two > x_after_second + px(2.));
}

#[gpui::test]
fn drag_move_after_bulk_expand_on_large_outline_stays_viewport_bounded(cx: &mut TestAppContext) {
    use gpui::{point, px, size};

    let mut tree = Tree::new();
    let bulk = tree.create_at(ROOT, 0, "Bulk");
    for i in 0..6_000 {
        tree.create_at(bulk, i, &format!("bulk row {i}"));
    }
    tree.set_collapsed(bulk, true);
    let journal = tree.create_at(ROOT, 1, "Journal");
    let first = tree.create_at(journal, 0, "first");
    let second = tree.create_at(journal, 1, "second");
    let dragged = tree.create_at(journal, 2, "dragged");

    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(640.)));
    cx.run_until_parked();

    // Bulk-expand 6,000 rows (> LAZY_DISPLAY_POS_THRESHOLD) and draw a single frame at the trailing
    // Journal section so `DisplayPos` is still unindexed AND off-screen heights are still unrefined.
    page.update(cx, |p, cx| {
        p.toggle_fold(bulk, cx);
        p.anims.clear();
        p.list.scroll_to_end();
        cx.notify();
    });
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let (first_bounds, dragged_bounds) = page.read_with(cx, |p, _| {
        assert!(p.model.display.len() > 6_000);
        assert!(p.heights.refined_count < p.model.display.len(), "off-screen heights must still be mid-refinement");
        let f_ix = p.list_item(first).expect("trailing visible row resolves in O(1) viewport window");
        let d_ix = p.list_item(dragged).expect("trailing dragged row resolves in O(1) viewport window");
        (p.list.bounds_for_item(f_ix).expect("first row mounted"), p.list.bounds_for_item(d_ix).expect("dragged row mounted"))
    });

    // Hovering inside `first`, moving onto the trailing footer area, and leaving the list viewport must
    // update and clear `drop` via viewport-bounded checks without scanning all 6,000 rows per event.
    let inside = point(first_bounds.left() + px(48.), first_bounds.top() + px(2.));
    page.update(cx, |p, cx| {
        p.update_drop_at_point(inside, &[dragged], cx);
    });
    assert!(page.read_with(cx, |p, _| p.drop.is_some()), "drop target stays active while pointer is over a visible row");

    let over_footer = point(first_bounds.left() + px(48.), dragged_bounds.bottom() + px(40.));
    page.update(cx, |p, cx| p.update_drop_at_point(over_footer, &[dragged], cx));
    assert!(page.read_with(cx, |p, _| p.drop.is_none()), "moving onto footer outside outline rows clears drop target");

    page.update(cx, |p, cx| p.update_drop_at_point(inside, &[dragged], cx));
    assert!(page.read_with(cx, |p, _| p.drop.is_some()));
    let outside_viewport = point(px(-10.), px(10.));
    page.update(cx, |p, cx| p.update_drop_at_point(outside_viewport, &[dragged], cx));
    assert!(page.read_with(cx, |p, _| p.drop.is_none()), "moving outside viewport clears drop target");

    // Re-hover above `first` and drop `dragged` before `first`.
    page.update(cx, |p, cx| {
        p.update_drop_at_point(inside, &[dragged], cx);
        p.perform_drop_nodes(None, &[dragged], cx);
    });
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.children(journal).to_vec()), vec![dragged, first, second]);
}

#[gpui::test]
fn note_shift_vertical_selection_reaches_note_boundaries_without_block_escalation(cx: &mut TestAppContext) {
    use flowie_ui::ui::theme::ThemeRegistry;
    use gpui::{point, px, size, MouseButton};

    cx.update(|cx| {
        flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx);
        ThemeRegistry::with_custom(&[]).install(cx);
    });

    let note_text = "first note line\nsecond note line";
    let mut tree = Tree::new();
    let a = tree.create_at(ROOT, 0, "first bullet");
    tree.set_note(a, note_text);
    let b = tree.create_at(ROOT, 1, "second bullet");

    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // 1. From line 2 of the note, Shift+Up moves to line 1, a second Shift+Up extends to offset 0,
    //    and a third Shift+Up stays inside the note instead of escalating to BlockSel.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Note(a), 20, window, cx));
    cx.run_until_parked();

    page.update(cx, |p, cx| p.select_up(cx));
    page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().expect("still editing note");
        assert_eq!(e.target, Target::Note(a));
        assert!(e.layout.is_some(), "real note layout must be active");
        assert!(e.sel.start > 0 && e.sel.start < 15, "first Shift+Up lands on line 1 column: {:?}", e.sel);
        assert_eq!(e.sel.end, 20);
        assert!(e.reversed);
        assert!(p.model.block.is_none());
    });

    page.update(cx, |p, cx| p.select_up(cx));
    page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().expect("still editing note");
        assert_eq!((e.target, e.sel.clone(), e.reversed), (Target::Note(a), 0..20, true));
        assert!(p.model.block.is_none());
    });

    page.update(cx, |p, cx| p.select_up(cx));
    page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().expect("third Shift+Up stays in note");
        assert_eq!((e.target, e.sel.clone(), e.reversed), (Target::Note(a), 0..20, true));
        assert!(p.model.block.is_none());
    });

    // 2. Symmetrically from line 1, Shift+Down moves to line 2, a second Shift+Down extends to
    //    `note_text.len()`, and a third Shift+Down stays bounded inside the note.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Note(a), 4, window, cx));
    cx.run_until_parked();

    page.update(cx, |p, cx| p.select_down(cx));
    page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().expect("still editing note");
        assert_eq!(e.sel.start, 4);
        assert!(e.sel.end > 16 && e.sel.end < note_text.len(), "first Shift+Down lands on line 2 column: {:?}", e.sel);
        assert!(!e.reversed);
        assert!(p.model.block.is_none());
    });

    page.update(cx, |p, cx| p.select_down(cx));
    page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().expect("still editing note");
        assert_eq!((e.target, e.sel.clone(), e.reversed), (Target::Note(a), 4..note_text.len(), false));
        assert!(p.model.block.is_none());
    });

    page.update(cx, |p, cx| p.select_down(cx));
    page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().expect("third Shift+Down stays in note");
        assert_eq!((e.target, e.sel.clone(), e.reversed), (Target::Note(a), 4..note_text.len(), false));
        assert!(p.model.block.is_none());
    });

    // 3. Mouse-dragging from inside a note across onto a neighbor bullet stays isolated inside the note.
    let (note_start, b_center) = page.read_with(cx, |p, _| {
        let nb = p.edit.as_ref().and_then(|e| e.bounds).expect("note editor bounds");
        let b_ix = p.list_item(b).expect("row b mounted");
        let bb = p.list.bounds_for_item(b_ix).expect("row b bounds");
        (point(nb.left() + px(12.), nb.top() + px(4.)), bb.center())
    });
    cx.simulate_mouse_down(note_start, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(b_center, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(b_center, MouseButton::Left, Default::default());
    page.read_with(cx, |p, _| {
        assert_eq!(p.edit_target(), Some(Target::Note(a)));
        assert!(p.model.block.is_none(), "mouse drag originating in a note must not escalate to multi-row BlockSel");
    });
}

#[test]
fn deep_outline_body_and_drop_bands_share_the_gutter() {
    use super::heights::row_text_width;
    use crate::page::{outline_marker_width, OutlineGrid, OUTLINE_MARKER_GAP, PAD_X};
    use flowie_core::BlockKind;
    use flowie_ui::ui::theme::{ContentMetrics, CONTENT_SIZES};

    for size in CONTENT_SIZES {
        let content = ContentMetrics::from_base(f32::from(size));
        let marker = outline_marker_width(&content);
        for column in [320., 390., 960.] {
            let grid = OutlineGrid::new(column, &content);
            for depth in 0..=6 {
                assert_eq!(grid.row_left(depth), grid.left(depth));
            }
            for depth in [7, 14, 30, u16::MAX] {
                let x = grid.row_left(depth);
                let width = row_text_width(column, depth, BlockKind::Todo, &content);
                assert_eq!(x + marker + OUTLINE_MARKER_GAP + width + PAD_X, column);
                assert!(width >= content.len(85.));
                assert_eq!(grid.drop_depth_after(depth, x + marker / 2.), depth);
            }

            let pitch = grid.left(1) - grid.left(0);
            let x = grid.row_left(14);
            for (depth, start) in [(13, x - pitch), (14, x), (15, x + pitch)] {
                assert_eq!(grid.drop_left_after(14, depth), start);
                assert_eq!(grid.drop_depth_after(14, start), depth);
                assert_eq!(grid.drop_depth_after(14, start + pitch - 0.5), depth);
            }
            for depth in 0..=15 {
                assert_eq!(grid.drop_depth_after(14, grid.drop_left_after(14, depth)), depth);
            }
        }
    }

    let normal = ContentMetrics::from_base(15.);
    assert_eq!(OutlineGrid::new(316.75, &normal).row_left(14), 164.);
    assert_eq!(OutlineGrid::new(317., &normal).row_left(14), 188.);
    // Even when there are fewer gutter pixels than ancestors, a real
    // pointer destination has a stable inverse and left margin escape.
    for column in [100., 175., 320.] {
        let grid = OutlineGrid::new(column, &normal);
        for x in 0..=column as u16 {
            let depth = grid.drop_depth_after(u16::MAX, f32::from(x));
            assert_eq!(grid.drop_depth_after(u16::MAX, grid.drop_left_after(u16::MAX, depth)), depth);
        }
    }
}

#[test]
fn deep_outline_drag_preserves_the_outer_path_through_a_mirror() {
    use crate::page::OutlineGrid;
    use flowie_doc::drop::{place_in_rows, Place};
    use flowie_ui::ui::theme::ContentMetrics;

    let mut tree = Tree::new();
    let mut branch = ROOT;
    for _ in 0..12 {
        branch = tree.create_at(branch, 0, "branch");
    }
    let source = tree.create_at(ROOT, 1, "source");
    let child = tree.create_at(source, 0, "child");
    let leaf = tree.create_at(child, 0, "leaf");
    tree.create_mirror(source, branch, 0).unwrap();
    let dragged = tree.create_at(ROOT, 2, "dragged");
    let (rows, map) = flowie_core::flatten_mapped(&tree, ROOT, &Default::default());
    tree.add_virtuals(map);
    let gap = rows.iter().position(|r| r.id == source).unwrap();
    let above = rows[gap - 1];
    assert!(above.id.is_virtual());
    assert_eq!((above.depth, tree.resolve(above.id)), (14, leaf));
    let grid = OutlineGrid::new(320., &ContentMetrics::from_base(24.));
    for (depth, parent, index) in [(12, branch, 1), (13, source, 1), (14, child, 1), (15, leaf, 0)] {
        let x = grid.drop_left_after(above.depth, depth);
        let want = grid.drop_depth_after(above.depth, x);
        assert_eq!(place_in_rows(&tree, ROOT, &rows, gap, want, &[dragged]), Some(Place { depth, parent, index }));
    }
    assert!(place_in_rows(&tree, ROOT, &rows, gap, grid.drop_depth_after(14, 146.), &[source]).is_none());
}

#[gpui::test]
fn deep_outline_drag_targets_the_same_gap_from_either_side_and_undoes(cx: &mut TestAppContext) {
    use crate::page::{outline_marker_width, OutlineGrid};
    use flowie_ui::ui::theme::ActiveTheme;
    use gpui::{point, px, size};

    let mut tree = Tree::new();
    let mut branch = Vec::new();
    let mut leaf = ROOT;
    for _ in 0..=14 {
        leaf = tree.create_at(leaf, 0, "a");
        branch.push(leaf);
    }
    let next = tree.create_at(ROOT, 1, "next");
    let dragged = tree.create_at(ROOT, 2, "drag");
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);
    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(320.), px(1000.)));
    cx.run_until_parked();

    page.update(cx, |p, cx| {
        let view = p.list.viewport_bounds();
        let grid = OutlineGrid::new(f32::from(view.size.width), &cx.theme().content);
        let center = grid.row_left(14) + outline_marker_width(&cx.theme().content) / 2.;
        assert!(center < grid.left(14));
        let pitch = grid.left(1) - grid.left(0);
        let a = p.list.bounds_for_item(p.list_item(leaf).unwrap()).unwrap();
        let b = p.list.bounds_for_item(p.list_item(next).unwrap()).unwrap();
        for (x, depth, parent, index) in
            [(5., 0, ROOT, 1), (center - pitch, 13, branch[12], 1), (center + pitch, 15, leaf, 0), (center, 14, branch[13], 1)]
        {
            for (y, node, below) in [(a.bottom() - px(2.), leaf, true), (b.top() + px(2.), next, false)] {
                let pos = point(view.left() + px(x), y);
                p.update_drop_at_point(pos, &[dragged], cx);
                let t = p.drop.expect("same live gap");
                assert_eq!((t.node, t.below, t.depth, t.parent, t.index), (node, below, depth, parent, index));
                assert!(!p.sync_drop_at_point(pos, &[dragged], cx));
            }
        }
        p.perform_drop_nodes(None, &[dragged], cx);
    });
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.children(branch[13]).to_vec()), [leaf, dragged]);
    session.update(cx, |s, cx| s.undo(cx));
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.children(ROOT).to_vec()), [branch[0], next, dragged]);
}

#[gpui::test]
fn drag_hit_testing_narrow_column_margins_updates_without_freezing(cx: &mut TestAppContext) {
    use flowie_ui::config::ContentWidth;
    use gpui::{point, px, size};

    let mut tree = Tree::new();
    let a = tree.create_at(ROOT, 0, "a");
    let a1 = tree.create_at(a, 0, "a1");
    let b = tree.create_at(ROOT, 1, "b");
    let dragged = tree.create_at(ROOT, 2, "dragged");

    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let mut cfg = AppConfig::default();
    cfg.content_width = ContentWidth::Narrow;
    let config = cx.new(|_| ConfigStore::new(cfg));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(1280.), px(640.)));
    cx.run_until_parked();

    let (a1_bounds, b_bounds) = page.read_with(cx, |p, _| {
        let a1_ix = p.list_item(a1).expect("a1 mounted");
        let b_ix = p.list_item(b).expect("b mounted");
        (p.list.bounds_for_item(a1_ix).unwrap(), p.list.bounds_for_item(b_ix).unwrap())
    });

    // Moving horizontally into the left side margin (x = 40 < col_left = 300) clamps to depth 0.
    let left_margin_below_a1 = point(px(40.), a1_bounds.bottom() - px(2.));
    page.update(cx, |p, cx| p.update_drop_at_point(left_margin_below_a1, &[dragged], cx));
    let drop_left = page.read_with(cx, |p, _| p.drop.expect("drop target in left margin"));
    assert_eq!((drop_left.node, drop_left.below, drop_left.depth), (a1, true, 0));

    // Moving into the right side margin (x = 1200 > col_left + 680 = 980) updates & clamps to depth 2 (child of a1).
    let right_margin_below_a1 = point(px(1200.), a1_bounds.bottom() - px(2.));
    page.update(cx, |p, cx| p.update_drop_at_point(right_margin_below_a1, &[dragged], cx));
    let drop_right = page.read_with(cx, |p, _| p.drop.expect("drop target in right margin"));
    assert_eq!((drop_right.node, drop_right.below, drop_right.depth), (a1, true, 2));

    // Moving vertically onto `b` while still in the right side margin updates to `b` instead of freezing on `a1`.
    let right_margin_over_b = point(px(1200.), b_bounds.top() + px(2.));
    page.update(cx, |p, cx| p.update_drop_at_point(right_margin_over_b, &[dragged], cx));
    let drop_b = page.read_with(cx, |p, _| p.drop.expect("drop target on b from right margin"));
    assert_eq!(drop_b.node, b);
    assert!(!drop_b.below);
}

#[gpui::test]
fn drag_multi_row_block_sel_and_unselected_drag_preserve_invariants(cx: &mut TestAppContext) {
    use gpui::{point, px, size};

    let mut tree = Tree::new();
    let a = tree.create_at(ROOT, 0, "a");
    let b1 = tree.create_at(ROOT, 1, "b1");
    let b2 = tree.create_at(ROOT, 2, "b2");
    let b3 = tree.create_at(ROOT, 3, "b3");
    let c = tree.create_at(ROOT, 4, "c");
    let target = tree.create_at(ROOT, 5, "target");

    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);
    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(640.)));
    cx.run_until_parked();

    let a_bounds = page.read_with(cx, |p, _| {
        let ix = p.list_item(a).unwrap();
        p.list.bounds_for_item(ix).unwrap()
    });

    // Select [b1..b3] and verify DragNode payload captures all 3 in order.
    page.update(cx, |p, cx| {
        p.set_block_only(Some(BlockSel { anchor: b1, head: b3 }), cx);
        let drag = p.make_drag_node(b2, "b2".into(), cx);
        assert_eq!(drag.session, p.session.entity_id());
        assert_eq!(drag.ids(), &[b1, b2, b3]);
        assert_eq!(drag.count(), 3);

        let top_of_a = point(px(220.), a_bounds.top() + px(2.));
        p.update_drop_for_drag(&drag, top_of_a, cx);
        p.perform_drop_drag(&drag, cx);
    });
    cx.run_until_parked();

    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.children(ROOT).to_vec()), vec![b1, b2, b3, a, c, target]);
    assert_eq!(page.read_with(cx, |p, _| p.model.block), Some(BlockSel { anchor: b1, head: b3 }));

    // Single undo step reverts all 3 moved bullets together.
    cx.update(|window, cx| {
        page.update(cx, |p, cx| p.handle_command(&CommandId::new("edit.undo"), &serde_json::json!({}), window, cx).unwrap());
    });
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.children(ROOT).to_vec()), vec![a, b1, b2, b3, c, target]);

    // Dragging an unselected bullet `c` clears existing `BlockSel` without tearing selection.
    let a_bounds = page.read_with(cx, |p, _| {
        let ix = p.list_item(a).unwrap();
        p.list.bounds_for_item(ix).unwrap()
    });
    page.update(cx, |p, cx| {
        p.set_block_only(Some(BlockSel { anchor: b1, head: b3 }), cx);
        let drag = p.make_drag_node(c, "c".into(), cx);
        assert_eq!(drag.ids(), &[c]);
        assert_eq!(drag.count(), 1);

        let top_of_a = point(px(220.), a_bounds.top() + px(2.));
        p.update_drop_for_drag(&drag, top_of_a, cx);
        p.perform_drop_drag(&drag, cx);
    });
    cx.run_until_parked();

    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.children(ROOT).to_vec()), vec![c, a, b1, b2, b3, target]);
    assert_eq!(page.read_with(cx, |p, _| p.model.block), None);
}

#[gpui::test]
fn drag_guards_reject_search_foreign_session_and_heal_stale_drop(cx: &mut TestAppContext) {
    use super::structure::DragNode;
    use gpui::{point, px, size, MouseButton};

    let mut tree = Tree::new();
    let a = tree.create_at(ROOT, 0, "alpha");
    let b = tree.create_at(ROOT, 1, "beta");

    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);
    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let foreign_session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(640.)));
    cx.run_until_parked();

    let (a_center, b_bullet) = page.read_with(cx, |p, cx| {
        let view = p.list.viewport_bounds();
        let list_w = f32::from(view.size.width);
        let col_left = f32::from(view.left()) + p.column_layout_for(list_w, cx).left;
        let a_bounds = p.list.bounds_for_item(p.list_item(a).unwrap()).unwrap();
        let b_bounds = p.list.bounds_for_item(p.list_item(b).unwrap()).unwrap();
        let b_bullet = point(px(col_left + crate::page::PAD_X + 9.0), b_bounds.center().y);
        (a_bounds.center(), b_bullet)
    });

    // 1. Stale `p.drop` (both bare `p.drop` and cancelled GPUI drag) self-heals to `None` on next render when `!cx.has_active_drag()`.
    page.update(cx, |p, _| {
        p.drop = Some(super::structure::DropTarget { node: a, below: false, depth: 0, parent: ROOT, index: 0 });
    });
    assert!(!cx.read(|cx| cx.has_active_drag()));
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(page.read_with(cx, |p, _| p.drop.is_none() && p.drag_state.is_none()));

    // Start a real GPUI drag on `b`, hover `a`, then stop active drag (simulating Escape / window deactivation).
    cx.simulate_mouse_down(b_bullet, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(b_bullet + point(px(10.), px(0.)), MouseButton::Left, Default::default());
    cx.simulate_mouse_move(a_center, MouseButton::Left, Default::default());
    assert!(cx.read(|cx| cx.has_active_drag()));
    assert!(page.read_with(cx, |p, _| p.drop.is_some()));
    cx.update(|window, cx| {
        cx.stop_active_drag(window);
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(!cx.read(|cx| cx.has_active_drag()));
    assert!(page.read_with(cx, |p, _| p.drop.is_none() && p.drag_state.is_none()));

    // Right-click during an active drag cancels the drag without triggering `on_drop`.
    let rev_before = session.read_with(cx, |s, _| s.ws.tree.revision());
    cx.simulate_mouse_down(b_bullet, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(b_bullet + point(px(10.), px(0.)), MouseButton::Left, Default::default());
    cx.simulate_mouse_move(a_center, MouseButton::Left, Default::default());
    assert!(cx.read(|cx| cx.has_active_drag()));
    assert!(page.read_with(cx, |p, _| p.drop.is_some()));
    cx.simulate_mouse_down(a_center, MouseButton::Right, Default::default());
    cx.simulate_mouse_up(a_center, MouseButton::Right, Default::default());
    assert!(!cx.read(|cx| cx.has_active_drag()));
    assert!(page.read_with(cx, |p, _| p.drop.is_none() && p.drag_state.is_none()));
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.revision()), rev_before);

    // 2. Foreign-session `DragNode` guard ignores & clears `p.drop`.
    let foreign_id = foreign_session.entity_id();
    page.update(cx, |p, cx| {
        p.update_drop_at_point(a_center, &[b], cx);
        assert!(p.drop.is_some());
        let foreign_drag = DragNode::eager(foreign_id, b, vec![b], "b");
        p.update_drop_for_drag(&foreign_drag, a_center, cx);
        assert!(p.drop.is_none(), "foreign drag session must clear drop target");

        p.update_drop_at_point(a_center, &[b], cx);
        assert!(p.drop.is_some());
        p.perform_drop_nodes(Some(foreign_id), &[b], cx);
        assert!(p.drop.is_none(), "foreign perform_drop_nodes must clear drop target");
    });
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.revision()), rev_before);

    // 3. Search-mode guard refuses to set `p.drop`.
    page.update(cx, |p, cx| p.set_query("alpha".into(), cx));
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    page.update(cx, |p, cx| {
        p.update_drop_at_point(a_center, &[b], cx);
        assert!(p.drop.is_none(), "search mode must refuse to set drop target");
    });
}

#[gpui::test]
fn outline_column_keeps_side_gutters_and_synced_heights_across_widths(cx: &mut TestAppContext) {
    use flowie_ui::config::ContentWidth;
    use flowie_ui::ui::theme::{DEFAULT_CONTENT_GUTTER, DEFAULT_CONTENT_WIDTH, NARROW_CONTENT_WIDTH};
    use gpui::{px, size};

    let mut tree = Tree::new();
    let long = tree.create_at(ROOT, 0, &"word ".repeat(80));
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let mut cfg = AppConfig::default();
    cfg.sidebar_open = false;
    cfg.content_width = ContentWidth::Medium;
    let config = cx.new(|_| ConfigStore::new(cfg));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config.clone(), ROOT, Default::default(), cx));

    // At 960px pane width, Medium (960) and Full must both shrink by 2*gutter instead of sitting flush.
    cx.simulate_resize(size(px(960.), px(640.)));
    cx.run_until_parked();
    page.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let expected_col = 960. - 2. * DEFAULT_CONTENT_GUTTER;
        assert_eq!(p.heights.column, expected_col);
        assert_eq!(p.content_width(window, cx), expected_col);
        let ix = p.list_item(long).unwrap();
        let drawn_h = f64::from(f32::from(p.list.bounds_for_item(ix).unwrap().size.height));
        let map_h = p.heights.current_map(p.model.zoom).expect("height map").sums.get(ix);
        assert!((drawn_h - map_h).abs() < 1.0, "drawn={drawn_h} map={map_h}");
    });

    // Full width at 1280px still reserves side gutters on both sides.
    config.update(cx, |store, cx| store.update_mut(cx, |c| c.content_width = ContentWidth::Full));
    cx.simulate_resize(size(px(1280.), px(640.)));
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert_eq!(p.heights.column, 1280. - 2. * DEFAULT_CONTENT_GUTTER);
    });

    // Narrow width at 1280px keeps 680px centered; at 480px narrows smoothly with compact gutter.
    config.update(cx, |store, cx| store.update_mut(cx, |c| c.content_width = ContentWidth::Narrow));
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert_eq!(p.heights.column, NARROW_CONTENT_WIDTH));

    cx.simulate_resize(size(px(480.), px(640.)));
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let layout = p.column_layout_for(480., cx);
        assert!(layout.gutter >= 12. && layout.gutter < DEFAULT_CONTENT_GUTTER);
        assert_eq!(p.heights.column, layout.column);
        assert_eq!(layout.column, 480. - 2. * layout.gutter);
        assert!(layout.column < DEFAULT_CONTENT_WIDTH);
    });
}

#[gpui::test]
fn external_typing_takes_content_fast_path_and_structural_edit_refreshes(cx: &mut TestAppContext) {
    let mut tree = Tree::new();
    let a = tree.create_at(ROOT, 0, "short a");
    let b = tree.create_at(ROOT, 1, "short b");
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);

    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let page_a = cx.new(|cx| NodePage::new(session.clone(), config.clone(), ROOT, Default::default(), cx));
    let win_b = cx.add_window(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    let page_b = cx.update(|cx| win_b.entity(cx).unwrap());
    cx.run_until_parked();

    // Settle heights on page_b and record baseline metrics.
    win_b
        .update(cx, |p, w, cx| {
            p.sync_heights(600., w, cx);
            while p.heights.refined_count < p.model.display.len() {
                p.sync_heights(600., w, cx);
            }
        })
        .unwrap();
    let rows_gen_before = page_b.read_with(cx, |p, _| p.model.rows_gen);
    let height_a_before = page_b.read_with(cx, |p, _| p.heights.cached_height(a, 0).expect("a height cached"));
    let height_b_before = page_b.read_with(cx, |p, _| p.heights.cached_height(b, 0).expect("b height cached"));

    // Pure text edit in page_a must update page_b via the O(1) content fast-path without re-flattening.
    let long = "wrapping word ".repeat(80);
    page_a.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(a), 0)), cx);
        p.replace_edit_text(0..0, &long, false, cx);
    });
    cx.run_until_parked();

    page_b.read_with(cx, |p, _| {
        assert_eq!(p.model.rows_gen, rows_gen_before, "pure content edit must skip full flatten on peer NodePage");
        assert!(!p.heights.dirty, "pure content edit must not invalidate full height table");
    });
    win_b.update(cx, |p, w, cx| p.sync_heights(600., w, cx)).unwrap();
    let height_a_after = page_b.read_with(cx, |p, _| p.heights.cached_height(a, 0).expect("a height re-predicted"));
    let height_b_after = page_b.read_with(cx, |p, _| p.heights.cached_height(b, 0).expect("b height preserved"));
    assert!(height_a_after > height_a_before, "edited row height must grow after invalidation");
    assert_eq!(height_b_after, height_b_before, "unedited sibling height must stay intact");

    // Structural edit in page_a must increment rows_gen on page_b and keep existing rows refined.
    let c = page_a.update(cx, |p, cx| {
        let id = p.session.update(cx, |s, _| s.ws.tree.create_after(a, "created sibling"));
        p.set_edit_only(Some(Edit::new(Target::Text(id), 0)), cx);
        p.commit_structure(None, false, cx);
        id
    });
    cx.run_until_parked();

    page_b.read_with(cx, |p, _| {
        assert!(p.model.rows_gen > rows_gen_before, "structural edit must refresh rows on peer NodePage");
        assert!(p.model.row_index(c).is_some(), "newly created sibling must appear in peer NodePage");
        assert!(p.heights.refined_count >= 2, "local structural splice must keep existing rows refined");
    });
}

#[gpui::test]
fn a_mirror_away_from_the_edit_keeps_structural_edits_incremental(cx: &mut TestAppContext) {
    use flowie_core::{flatten_mapped, ViewOptions};

    let mut tree = Tree::new();
    let mut articles = Vec::new();
    for i in 0..4 {
        let a = tree.create_at(ROOT, i, &format!("Article {i}"));
        tree.create_at(a, 0, &format!("Child {i}"));
        articles.push(a);
    }
    // A mirror under a folded article, as the tutorial keeps one: no mirror row shows.
    let holder = articles[3];
    tree.create_mirror(articles[0], holder, 1).unwrap();
    tree.set_collapsed(holder, true);
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);

    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();
    assert!(page.read_with(cx, |p, _| p.model.virtual_rows.is_empty()));

    let edit = |cx: &mut gpui::VisualTestContext, change: &dyn Fn(&mut Tree)| {
        session.update(cx, |s, _| {
            change(&mut s.ws.tree);
            let changes = s.ws.tree.journal().to_vec();
            s.ws.commit_with_imports(None, None, None);
            changes
        })
    };
    let matches_flatten = |cx: &mut gpui::VisualTestContext| {
        page.read_with(cx, |p, cx| {
            let s = p.session.read(cx);
            let opts = ViewOptions { hide_completed: s.hide_completed, ..Default::default() };
            p.model.rows == flatten_mapped(&s.ws.tree, p.model.zoom, &opts).0
        })
    };

    let child = session.read_with(cx, |s, _| s.ws.tree.children(articles[1])[0]);
    let changes = edit(cx, &|t| {
        t.create_after(child, "new");
    });
    assert!(page.update(cx, |p, cx| p.try_incremental_outline_refresh(&changes, false, cx)), "spliced");
    assert!(matches_flatten(cx));

    // Unfolding the article that holds the mirror would bring its rows in: read the page again.
    let changes = edit(cx, &|t| t.set_collapsed(holder, false));
    assert!(!page.update(cx, |p, cx| p.try_incremental_outline_refresh(&changes, false, cx)));
}

#[gpui::test]
fn edits_from_outside_the_page_splice_its_rows(cx: &mut TestAppContext) {
    use flowie_core::{flatten_mapped, ViewOptions};

    let mut tree = Tree::new();
    let mut articles = Vec::new();
    for i in 0..6 {
        let a = tree.create_at(ROOT, i, &format!("Article {i}"));
        tree.create_at(a, 0, &format!("Child {i}"));
        articles.push(a);
    }
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);

    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();

    // What the agent and imports do: change the tree, then commit with no page as the origin.
    let external = |cx: &mut gpui::VisualTestContext, label: &str, change: &dyn Fn(&mut Tree)| {
        let before = page.read_with(cx, |p, _| p.full_refreshes);
        session.update(cx, |s, cx| {
            change(&mut s.ws.tree);
            s.commit_structure(None, None, None, false, false, cx);
        });
        cx.run_until_parked();
        page.read_with(cx, |p, cx| {
            let s = p.session.read(cx);
            let opts = ViewOptions { hide_completed: s.hide_completed, ..Default::default() };
            assert_eq!(p.model.rows, flatten_mapped(&s.ws.tree, p.model.zoom, &opts).0, "{label}: rows diverged from a fresh flatten");
            assert_eq!(p.full_refreshes, before, "{label}: spliced, not read again");
        });
    };

    let child = session.read_with(cx, |s, _| s.ws.tree.children(articles[2])[0]);
    external(cx, "create", &|t| {
        t.create_after(child, "from the agent");
    });
    external(cx, "move", &|t| {
        t.move_to(child, articles[4], 0);
    });
    external(cx, "fold", &|t| t.set_collapsed(articles[1], true));
    external(cx, "trash", &|t| {
        t.trash(articles[3]);
    });
}

#[gpui::test]
fn incremental_outline_splice_matches_fresh_flatten_and_keeps_leaving_invariants(cx: &mut TestAppContext) {
    use flowie_core::{flatten_mapped, ViewOptions};

    let mut tree = Tree::new();
    let mut articles = Vec::new();
    for i in 0..8 {
        let a = tree.create_at(ROOT, i, &format!("Article {i}"));
        let c1 = tree.create_at(a, 0, &format!("Child {i}.1"));
        let _gc1 = tree.create_at(c1, 0, &format!("Grandchild {i}.1.1"));
        let _c2 = tree.create_at(a, 1, &format!("Child {i}.2"));
        articles.push(a);
    }
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);

    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();

    let assert_invariants = |cx: &mut gpui::VisualTestContext, label: &str| {
        page.read_with(cx, |p, cx| {
            let s = p.session.read(cx);
            let opts = ViewOptions { hide_completed: s.hide_completed, ..Default::default() };
            let (expected, _) = flatten_mapped(&s.ws.tree, p.model.zoom, &opts);
            assert_eq!(p.model.rows, expected, "{label}: rows diverged from fresh flatten_mapped");

            let live_display: Vec<_> = p.model.display.iter().filter(|d| !d.leaving).map(|d| d.row).collect();
            assert_eq!(live_display, p.model.rows, "{label}: live display rows diverged from rows");

            let actual_leaving: Vec<usize> = p.model.display.iter().enumerate().filter(|(_, d)| d.leaving).map(|(i, _)| i).collect();
            assert_eq!(p.model.leaving_indices, actual_leaving, "{label}: leaving_indices out of sync");
            assert_eq!(p.list.item_count(), p.model.display.len() + super::HEAD + 1, "{label}: ListState count mismatch");
        });
    };

    assert_invariants(cx, "initial");

    // 1. Create after a mid child.
    let mid = articles[4];
    let mid_c1 = session.read_with(cx, |s, _| s.ws.tree.children(mid)[0]);
    let created = page.update(cx, |p, cx| {
        let id = p.session.update(cx, |s, _| s.ws.tree.create_after(mid_c1, "created"));
        p.set_edit_only(Some(Edit::new(Target::Text(id), 0)), cx);
        p.commit_structure(None, false, cx);
        id
    });
    assert_invariants(cx, "create_after");

    // 2. Move down & move up.
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(created), 0)), cx);
        p.move_down(cx);
    });
    assert_invariants(cx, "move_down");
    page.update(cx, |p, cx| {
        p.move_up(cx);
    });
    assert_invariants(cx, "move_up");

    // 3. Indent & outdent.
    cx.update(|window, cx| {
        page.update(cx, |p, cx| p.indent(window, cx));
    });
    assert_invariants(cx, "indent");
    page.update(cx, |p, cx| p.outdent(cx));
    assert_invariants(cx, "outdent");

    // 4. Rapid collapse -> expand while leaving animations are still active (no duplicate rows).
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(mid), 0)), cx);
        p.set_fold(true, cx);
    });
    assert_invariants(cx, "collapse mid");
    assert!(page.read_with(cx, |p, _| !p.model.leaving_indices.is_empty()), "collapse should start leave animations");
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(mid), 0)), cx);
        p.set_fold(false, cx);
    });
    assert_invariants(cx, "rapid expand mid while leaving");
    assert!(page.read_with(cx, |p, _| p.model.leaving_indices.is_empty()), "rapid expand must absorb leaving rows without duplicates");

    // 5. Consecutive deletes in distant regions while earlier leaving rows are still active.
    let first_del = articles[6];
    let second_del = articles[1];
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(first_del), 0)), cx);
        p.delete_node(cx);
    });
    assert_invariants(cx, "first distant delete");
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(second_del), 0)), cx);
        p.delete_node(cx);
    });
    assert_invariants(cx, "second distant delete");
    assert_eq!(page.read_with(cx, |p, _| p.model.leaving_indices.len()), 2, "both distant leave animations must remain tracked");

    // Also collapse two distant surviving articles to create multi-row leaving runs across a wide gap.
    let far_collapse_a = articles[5];
    let far_collapse_b = articles[0];
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(far_collapse_a), 0)), cx);
        p.set_fold(true, cx);
        p.set_edit_only(Some(Edit::new(Target::Text(far_collapse_b), 0)), cx);
        p.set_fold(true, cx);
    });
    assert_invariants(cx, "two distant multi-row collapses while delete leaves active");
    assert_eq!(page.read_with(cx, |p, _| p.model.leaving_indices.len()), 8, "all distant leaving rows must stay tracked across splices");

    // Expire leaving animations via tick and verify clean removal across distant runs.
    page.update(cx, |p, cx| {
        p.anims.clear();
        p.tick(cx);
    });
    assert_invariants(cx, "post-tick cleanup");
    assert!(page.read_with(cx, |p, _| p.model.leaving_indices.is_empty()));

    // Restore collapsed articles before testing undo/redo of the deletes.
    page.update(cx, |p, cx| {
        p.set_edit_only(Some(Edit::new(Target::Text(far_collapse_b), 0)), cx);
        p.set_fold(false, cx);
        p.set_edit_only(Some(Edit::new(Target::Text(far_collapse_a), 0)), cx);
        p.set_fold(false, cx);
    });
    assert_invariants(cx, "expand restored articles");

    // 6. Structural undo & redo.
    cx.update(|window, cx| {
        page.update(cx, |p, cx| p.handle_command(&CommandId::new("edit.undo"), &serde_json::json!({}), window, cx).unwrap());
    });
    assert_invariants(cx, "undo delete");
    cx.update(|window, cx| {
        page.update(cx, |p, cx| p.handle_command(&CommandId::new("edit.redo"), &serde_json::json!({}), window, cx).unwrap());
    });
    assert_invariants(cx, "redo delete");

    // 7. Distant perform_drop (move article 7 before article 0).
    let src_art = articles[7];
    let dst_art = articles[0];
    page.update(cx, |p, cx| {
        p.drop = Some(super::structure::DropTarget { node: dst_art, below: false, depth: 0, parent: ROOT, index: 0 });
        p.perform_drop(src_art, cx);
    });
    assert_invariants(cx, "distant perform_drop");

    // 8. Lazy DragNode stays unresolved across Cmd+A render and resolves on demand.
    page.update(cx, |p, cx| {
        p.select_all(cx);
        if p.model.block.is_none() {
            p.select_all(cx);
        }
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    page.read_with(cx, |p, cx| {
        assert!(p.model.block.is_some(), "Cmd+A must enter BlockSel");
        assert!(p.targets_cache.borrow().is_none(), "rendering selected rows must not eagerly scan block_roots");
        let lazy = p.make_lazy_drag_node(articles[0], true);
        assert!(lazy.ids().is_empty(), "lazy DragNode must start unresolved");
        let resolved = lazy.resolve_ids_in(p, cx);
        assert!(!resolved.is_empty());
        assert_eq!(lazy.count(), resolved.len());
    });
}

#[gpui::test]
fn offscreen_jump_and_typing_does_not_build_pos_index(cx: &mut TestAppContext) {
    let mut tree = Tree::new();
    let mut ids = Vec::with_capacity(5000);
    for i in 0..5000 {
        ids.push(tree.create_at(ROOT, i, &format!("Row {i}")));
    }
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);

    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();

    // Scroll far down (row 4000), then start editing and type on row 1 without triggering PosIndex build.
    page.update(cx, |p, _| {
        p.list.scroll_to(gpui::ListOffset { item_ix: 4000 + super::HEAD, offset_in_item: gpui::px(0.) });
        p.sync_scroll_top_row();
    });
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.start_edit(Target::Text(ids[1]), 0, window, cx);
            p.replace_edit_text(0..0, "x", false, cx);
        });
        window.refresh();
        window.draw(cx).clear(cx);
    });

    page.read_with(cx, |p, _| {
        assert!(!p.model.display_pos.is_ready(), "single off-screen edit must not allocate full 250k PosIndex");
    });
}

#[gpui::test]
fn a_followed_row_far_below_the_drawn_rows_comes_into_view(cx: &mut TestAppContext) {
    // Long wrapped paragraphs the list hasn't drawn yet, then a folded branch an agent
    // writes into: following it unfolds the branch and must scroll all the way to the row.
    let mut tree = Tree::new();
    for i in 0..120 {
        let text = if i % 3 == 0 { format!("paragraph {i} {}", "word ".repeat(60)) } else { format!("short {i}") };
        tree.create_at(ROOT, i, &text);
    }
    let branch = tree.create_at(ROOT, 120, "folded branch");
    for i in 0..5 {
        tree.create_at(branch, i, &format!("hidden {i}"));
    }
    tree.set_collapsed(branch, true);
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);
    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();

    let target = session.update(cx, |s, cx| {
        let target = s.ws.tree.create_at(branch, 0, "from the agent");
        s.commit_structure(None, None, None, true, true, cx);
        s.ws.tree.set_collapsed(branch, false);
        s.ws.tree.take_journal();
        target
    });
    page.update(cx, |p, cx| {
        p.refresh(false, cx);
        p.reveal_followed(target);
    });
    // The test window draws only when notified; the app asks for animation frames instead.
    for _ in 0..8 {
        page.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    page.read_with(cx, |p, _| {
        assert!(p.row_on_screen(target), "followed row is off screen at {:?}", p.list.logical_scroll_top());
        assert!(p.follow_row.is_none(), "following stops once the row shows");
    });
}

#[gpui::test]
fn a_large_page_refines_its_heights_between_frames(cx: &mut TestAppContext) {
    let mut tree = Tree::new();
    for i in 0..3000 {
        let text = if i % 4 == 0 { format!("paragraph {i} {}", "word ".repeat(40)) } else { format!("row {i}") };
        tree.create_at(ROOT, i, &text);
    }
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert!(p.heights.refined_count < p.model.display.len(), "a large page isn't refined in its first frame");
        assert!(!p.is_animating(), "refinement asks for no frames");
        assert!(p.needs_height_refinement(cx));
    });
    for _ in 0..400 {
        cx.executor().advance_clock(std::time::Duration::from_millis(16));
        cx.run_until_parked();
        if page.read_with(cx, |p, _| p.heights.refined_count >= p.model.display.len()) {
            break;
        }
    }
    page.read_with(cx, |p, _| {
        assert_eq!(p.heights.refined_count, p.model.display.len(), "refined between frames");
        assert!(p.refine_task.is_none(), "the task ends with the work");
    });
}

#[gpui::test]
fn search_results_take_edits_from_outside_the_page_and_folds_row_by_row(cx: &mut TestAppContext) {
    use flowie_core::flatten::FilterRows;

    let mut tree = Tree::new();
    let mut notes = Vec::new();
    for i in 0..8 {
        let n = tree.create_at(ROOT, i, &format!("note {i}"));
        tree.create_at(n, 0, &format!("needle under {i}"));
        tree.create_at(n, 1, &format!("hay under {i}"));
        notes.push(n);
    }
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);
    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    page.update(cx, |p, cx| p.set_query("needle".into(), cx));
    cx.run_until_parked();

    let check = |cx: &mut gpui::VisualTestContext, label: &str| {
        page.read_with(cx, |p, cx| {
            let s = p.session.read(cx);
            let opts = p.view_options(cx);
            let mut scan = FilterRows::new(&s.ws.tree, p.model.zoom, opts.query.clone().unwrap(), opts.hide_completed)
                .with_expansion(opts.search_expanded.clone(), opts.keep_visible);
            scan.advance(&s.ws.tree, usize::MAX);
            assert_eq!(p.model.rows, scan.finish().0, "{label}: rows differ from a fresh scan");
        });
    };
    let external = |cx: &mut gpui::VisualTestContext, label: &str, change: &dyn Fn(&mut Tree)| {
        let before = page.read_with(cx, |p, _| p.full_refreshes);
        session.update(cx, |s, cx| {
            change(&mut s.ws.tree);
            s.commit_structure(None, None, None, false, false, cx);
        });
        cx.run_until_parked();
        check(cx, label);
        assert_eq!(page.read_with(cx, |p, _| p.full_refreshes), before, "{label}: matched row by row");
    };
    let hay = session.read_with(cx, |s, _| s.ws.tree.children(notes[3])[1]);
    external(cx, "a text change makes a row match", &|t| t.set_text(hay, "needle now"));
    external(cx, "a new row that doesn't match stays out", &|t| {
        t.create_at(notes[5], 0, "plain");
    });
    external(cx, "a new matching row comes in", &|t| {
        t.create_at(notes[6], 0, "another needle");
    });
    external(cx, "a matching row leaves", &|t| {
        let needle = t.children(notes[1])[0];
        t.trash(needle);
    });

    // Opening a result in place shows what is below it, then hides it again.
    let before = page.read_with(cx, |p, _| p.full_refreshes);
    page.update(cx, |p, cx| p.toggle_fold(notes[2], cx));
    check(cx, "opened in the results");
    page.update(cx, |p, cx| p.toggle_fold(notes[2], cx));
    check(cx, "closed in the results");
    assert_eq!(page.read_with(cx, |p, _| p.full_refreshes), before, "folds in the results match row by row");
}

#[gpui::test]
fn edits_of_hundreds_of_bullets_splice_the_rows(cx: &mut TestAppContext) {
    use flowie_core::{flatten_mapped, ViewOptions};

    let mut tree = Tree::new();
    let mut articles = Vec::new();
    for i in 0..20 {
        let a = tree.create_at(ROOT, i, &format!("Article {i}"));
        tree.create_at(a, 0, &format!("Child {i}"));
        articles.push(a);
    }
    let mut ws = Workspace::new(tree);
    ws.commit_with_imports(None, None, None);
    let session = cx.new(|_| DocumentSession::new(ws, None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(960.), gpui::px(640.)));
    cx.run_until_parked();

    let check = |cx: &mut gpui::VisualTestContext, label: &str, before: usize| {
        page.read_with(cx, |p, cx| {
            let s = p.session.read(cx);
            let opts = ViewOptions { hide_completed: s.hide_completed, ..Default::default() };
            assert_eq!(p.model.rows, flatten_mapped(&s.ws.tree, p.model.zoom, &opts).0, "{label}: rows diverged from a fresh flatten");
            assert_eq!(p.full_refreshes, before, "{label}: spliced, not read again");
        });
    };
    let local = |cx: &mut gpui::VisualTestContext, label: &str, change: &dyn Fn(&mut Tree)| {
        let before = page.read_with(cx, |p, _| p.full_refreshes);
        page.update(cx, |p, cx| {
            p.session.update(cx, |s, _| change(&mut s.ws.tree));
            p.commit_structure(None, false, cx);
        });
        cx.run_until_parked();
        check(cx, label, before);
    };
    let external = |cx: &mut gpui::VisualTestContext, label: &str, change: &dyn Fn(&mut Tree)| {
        let before = page.read_with(cx, |p, _| p.full_refreshes);
        session.update(cx, |s, cx| {
            change(&mut s.ws.tree);
            s.commit_structure(None, None, None, false, false, cx);
        });
        cx.run_until_parked();
        check(cx, label, before);
    };

    let a3 = articles[3];
    local(cx, "paste 500 bullets", &|t| {
        for i in 0..500 {
            t.create_at(ROOT, 4 + i, &format!("pasted {i}"));
        }
    });
    local(cx, "indent 300 of them", &|t| {
        let pasted: Vec<NodeId> = t.children(ROOT)[4..304].to_vec();
        for (i, id) in pasted.into_iter().enumerate() {
            t.move_to(id, a3, 1 + i);
        }
    });
    external(cx, "an import adds 400 under another article", &|t| {
        for i in 0..400 {
            t.create_at(articles[10], i, &format!("imported {i}"));
        }
    });
    external(cx, "an agent trashes the 400", &|t| {
        let imported: Vec<NodeId> = t.children(articles[10])[..400].to_vec();
        for id in imported {
            t.trash(id);
        }
    });
}

#[gpui::test]
fn redo_split_keeps_the_new_row_in_the_same_mirror_occurrence(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (child, mirror) = h.session.update(cx, |s, cx| {
        let child = s.ws.tree.create_at(h.a, 0, "abcDEF");
        s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
        let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 3).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (child, mirror)
    });
    cx.run_until_parked();
    let start = flowie_core::tree::virtual_id(mirror, child);
    h.edit(cx, Target::Text(start), 3..3);
    h.command(cx, "edit.newline");
    cx.run_until_parked();

    let tail = h.session.read_with(cx, |s, _| s.ws.tree.children(h.a)[1]);
    let end = flowie_core::tree::virtual_id(mirror, tail);
    let check_split = |cx: &mut TestAppContext, step: &str| {
        h.page.read_with(cx, |p, cx| {
            let tree = &h.session.read(cx).ws.tree;
            assert_eq!(tree.children(h.a), &[child, tail]);
            assert_eq!(tree.content(start).text, "abc");
            assert_eq!(tree.content(end).text, "DEF");
            assert!(p.model.row_index(tail).is_some());
            assert!(p.model.row_index(end).is_some());
            assert_eq!(p.caret(), Some(flowie_core::Caret::text(end, 0)), "{step} lost the second mirror occurrence");
        });
    };
    check_split(cx, "split");
    h.command(cx, "edit.undo");
    cx.run_until_parked();
    h.page.read_with(cx, |p, cx| {
        let tree = &h.session.read(cx).ws.tree;
        assert_eq!(tree.children(h.a), &[child]);
        assert_eq!(tree.content(start).text, "abcDEF");
        assert_eq!(p.caret(), Some(flowie_core::Caret::text(start, 3)));
        assert!(p.model.row_index(end).is_none());
    });
    h.command(cx, "edit.redo");
    cx.run_until_parked();
    check_split(cx, "redo");
}

#[gpui::test]
fn enter_inside_mirror_keeps_caret_on_the_mirrored_row(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, mirror, src, child) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "page");
        // The source is on the same page as its mirror, so the new bullet shows up twice.
        let src = s.ws.tree.create_at(zoomed, 0, "source");
        let child = s.ws.tree.create_at(src, 0, "子树数:$[\\lceil m/2\\rceil,\\ m]$");
        let mirror = s.ws.tree.create_mirror(src, zoomed, 1).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, mirror, src, child)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let resolve = |cx: &mut gpui::VisualTestContext, id: NodeId| session.read_with(cx, |s, _| s.ws.tree.resolve(id));
    let rows = |cx: &mut gpui::VisualTestContext| page.read_with(cx, |p, _| p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>());
    let mirrored_child = *rows(cx).iter().skip_while(|&&r| r != mirror).find(|&&r| r.is_virtual()).expect("mirror shows its child");
    assert_eq!(resolve(cx, mirrored_child), child);

    // Return at the end of a row inside the mirror: the caret lands on the new bullet in the
    // mirror, not on the source's copy above or on a row that is not shown.
    let len = session.read_with(cx, |s, _| s.ws.tree.content(child).text.len());
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(mirrored_child), len, window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| p.newline(window, cx));
    cx.run_until_parked();
    let created = session.read_with(cx, |s, _| s.ws.tree.children(src)[1]);
    let editing = page.read_with(cx, |p, _| p.editing_node()).expect("still editing");
    let all = rows(cx);
    assert!(editing.is_virtual(), "caret should stay inside the mirror");
    assert_eq!(resolve(cx, editing), created);
    assert_eq!(all.iter().position(|&r| r == editing), all.iter().position(|&r| r == mirrored_child).map(|i| i + 1));
    {
        let snap = page.update_in(cx, |p, window, cx| p.debug_edit_snapshot(window, cx));
        assert_eq!(snap["edit"]["shown"], true);
        assert_eq!(snap["edit"]["target"]["real"], created.to_string());
        assert_eq!(snap["trace"][0]["kind"], "remapped");
    }

    // Return inside the mirrored source itself (real rows) keeps the caret on the source's copy.
    let child_len = session.read_with(cx, |s, _| s.ws.tree.content(child).text.len());
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(child), child_len, window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| p.newline(window, cx));
    cx.run_until_parked();
    let created = session.read_with(cx, |s, _| s.ws.tree.children(src)[1]);
    let all = rows(cx);
    assert_eq!(page.read_with(cx, |p, _| p.editing_node()), Some(created));
    assert_eq!(all.iter().position(|&r| r == created), all.iter().position(|&r| r == child).map(|i| i + 1));

    // Return at the end of the mirror row adds a plain bullet after it.
    let mirror_len = session.read_with(cx, |s, _| s.ws.tree.content(mirror).text.len());
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(mirror), mirror_len, window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| p.newline(window, cx));
    cx.run_until_parked();
    let after = session.read_with(cx, |s, _| s.ws.tree.children(zoomed)[2]);
    assert_eq!(page.read_with(cx, |p, _| p.editing_node()), Some(after));
    assert!(page.read_with(cx, |p, _| p.model.row_index(after).is_some()));
}

#[gpui::test]
fn folding_by_arrow_without_a_caret_undoes_and_redoes(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let child = h.session.update(cx, |s, cx| {
        let child = s.ws.tree.create_at(h.a, 0, "child");
        s.commit_structure(None, None, None, false, false, cx);
        child
    });
    cx.run_until_parked();
    let shown = |cx: &mut TestAppContext| h.page.read_with(cx, |p, _| p.model.row_index(child).is_some());
    let collapsed = |cx: &mut TestAppContext| h.session.read_with(cx, |s, _| s.ws.tree.node(h.a).collapsed);
    assert!(shown(cx));

    // Clicking the arrow with no caret folds the row and gives the page keyboard focus.
    let page = h.page.clone();
    h.window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.click_fold_arrow(h.a, window, cx))).unwrap();
    cx.run_until_parked();
    assert!(collapsed(cx) && !shown(cx));
    let focused = h.window.update(cx, |_, window, cx| page.read(cx).focus.is_focused(window)).unwrap();
    assert!(focused, "the page takes focus so Undo reaches it");

    h.command(cx, "edit.undo");
    cx.run_until_parked();
    assert!(!collapsed(cx) && shown(cx));
    h.command(cx, "edit.redo");
    cx.run_until_parked();
    assert!(collapsed(cx) && !shown(cx));
}

#[gpui::test]
fn undo_redo_keep_note_at_the_same_visible_mirror_occurrence(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (child, first, second) = h.session.update(cx, |s, cx| {
        let src = s.ws.tree.create_at(ROOT, 1, "other page");
        let child = s.ws.tree.create_at(src, 0, "shared");
        s.ws.tree.set_note(child, "abc");
        let first = s.ws.tree.create_mirror(src, h.zoomed, 2).unwrap();
        let second = s.ws.tree.create_mirror(src, h.zoomed, 3).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (child, flowie_core::tree::virtual_id(first, child), flowie_core::tree::virtual_id(second, child))
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, _| {
        assert!(p.model.row_index(first).is_some());
        assert!(p.model.row_index(second).is_some());
        assert!(p.model.row_index(child).is_none());
    });

    // Returning to the source or picking the first mirror would both edit the right data in the wrong place.
    h.edit(cx, Target::Note(second), 3..3);
    h.page.update(cx, |p, cx| p.replace_edit_text(3..3, "!", false, cx));
    cx.run_until_parked();
    h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.content(child).note, "abc!"));
    for (command, note, offset) in [("edit.undo", "abc", 3), ("edit.redo", "abc!", 4)] {
        h.command(cx, command);
        cx.run_until_parked();
        h.page.read_with(cx, |p, cx| {
            assert_eq!(p.model.zoom, h.zoomed, "{command} left the page containing the mirror");
            assert_eq!(p.caret(), Some(flowie_core::Caret::note(second, offset)), "{command} changed occurrence");
            let tree = &h.session.read(cx).ws.tree;
            assert!(p.model.row_index(second).is_some());
            assert_eq!(tree.content(child).note, note);
            assert_eq!(tree.content(first).note, note);
            assert_eq!(tree.content(second).note, note);
        });
    }
}

#[gpui::test]
fn undoing_an_edit_on_another_page_goes_to_that_page(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (other, item) = h.session.update(cx, |s, cx| {
        let other = s.ws.tree.create_at(ROOT, 1, "other page");
        let item = s.ws.tree.create_at(other, 0, "before");
        s.commit_structure(None, None, None, false, false, cx);
        (other, item)
    });
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(item, "after");
        s.commit_structure(Some(flowie_core::Caret::text(item, 6)), Some(flowie_core::Caret::text(item, 5)), None, false, false, cx);
    });
    cx.run_until_parked();
    assert_eq!(h.page.read_with(cx, |p, _| p.model.zoom), h.zoomed);

    // Undo only touches edits: it reverts the text and takes the page to where it changed.
    h.command(cx, "edit.undo");
    cx.run_until_parked();
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.content(item).text.clone()), "before");
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, other);
        assert_eq!(p.caret(), Some(flowie_core::Caret::text(item, 6)));
    });
}

#[gpui::test]
fn breadcrumb_keeps_the_search_but_other_zooms_clear_it(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let (hit, miss) = h.session.update(cx, |s, cx| {
        let hit = s.ws.tree.create_at(h.b, 0, "needle here");
        let miss = s.ws.tree.create_at(h.b, 1, "nothing");
        s.commit_structure(None, None, None, false, false, cx);
        (hit, miss)
    });
    let page = h.page.clone();
    page.update(cx, |p, _| p.ephemeral = true);
    let zoom = |id: NodeId, crumb: bool, cx: &mut TestAppContext| {
        let page = page.clone();
        h.window
            .update(cx, |_, window, cx| {
                page.update(cx, |p, cx| if crumb { p.zoom_to_crumb(id, window, cx) } else { p.zoom_to(id, window, cx) })
            })
            .unwrap();
        cx.run_until_parked();
    };
    let state = |cx: &mut TestAppContext| {
        h.page.read_with(cx, |p, cx| {
            (
                p.model.zoom,
                p.model.query.clone(),
                p.search_field.read(cx).text().to_string(),
                p.model.row_index(hit).is_some(),
                p.model.row_index(miss).is_some(),
            )
        })
    };

    zoom(h.b, false, cx);
    h.page.update(cx, |p, cx| p.set_query("needle".into(), cx));
    cx.run_until_parked();
    assert_eq!(state(cx), (h.b, "needle".into(), "needle".into(), true, false));

    // Up a level through the breadcrumb: the new level is filtered by the same search.
    zoom(h.zoomed, true, cx);
    assert_eq!(state(cx), (h.zoomed, "needle".into(), "needle".into(), true, false));

    // Any other zoom still starts the new page without a search.
    zoom(h.b, false, cx);
    assert_eq!(state(cx), (h.b, String::new(), String::new(), true, true));
}

#[gpui::test]
fn folding_several_bullets_in_a_row_undoes_in_one_step(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.session.update(cx, |s, cx| {
        s.ws.tree.create_at(h.a, 0, "a1");
        s.ws.tree.create_at(h.b, 0, "b1");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    let collapsed =
        |cx: &mut TestAppContext| h.session.read_with(cx, |s, _| (s.ws.tree.node(h.a).collapsed, s.ws.tree.node(h.b).collapsed));
    let page = h.page.clone();
    let fold = |id: NodeId, cx: &mut TestAppContext| {
        let page = page.clone();
        h.window.update(cx, |_, window, cx| page.update(cx, |p, cx| p.click_fold_arrow(id, window, cx))).unwrap();
        cx.run_until_parked();
    };

    fold(h.a, cx);
    // Moving the caret between folds keeps them one step.
    h.edit(cx, Target::Text(h.b), 0..0);
    fold(h.b, cx);
    assert_eq!(collapsed(cx), (true, true));

    h.command(cx, "edit.undo");
    cx.run_until_parked();
    assert_eq!(collapsed(cx), (false, false));
    h.command(cx, "edit.redo");
    cx.run_until_parked();
    assert_eq!(collapsed(cx), (true, true));
}

#[gpui::test]
fn click_on_a_capsule_in_the_edited_line_opens_its_popover_below_it(cx: &mut TestAppContext) {
    use super::capsule::{CapsuleAction, CapsuleKind};
    use gpui::{point, px, size, Modifiers, MouseButton};

    let mut tree = Tree::new();
    let target = tree.create_at(ROOT, 0, "Target");
    tree.create_at(target, 0, "inside");
    let link = format!("[Target](flowie:{target})");
    let raw = format!("go {link} then #tag");
    let row = tree.create_at(ROOT, 1, &raw);
    let link_start = "go ".len();
    let tag_start = raw.len() - "#tag".len();

    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(960.), px(600.)));
    cx.run_until_parked();

    let edit_at = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, caret: usize| {
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), caret, window, cx));
        cx.run_until_parked();
    };
    let point_at = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, raw_ix: usize| {
        page.read_with(cx, |p, app| {
            let e = p.edit.as_ref().expect("editing the row");
            let (pt, lh) = e.layout.as_ref().unwrap().position_for_raw(raw_ix, &p.edit_map(app)).expect("glyph position");
            point(pt.x + px(1.), pt.y + lh * 0.5)
        })
    };
    let click = |cx: &mut gpui::VisualTestContext, at, modifiers: Modifiers| {
        cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
        cx.run_until_parked();
    };

    // ⌥-click selects the whole link instead of opening the popover or page.
    edit_at(&page, cx, 0);
    let on_link = point_at(&page, cx, link_start + 2);
    click(cx, on_link, Modifiers::alt());
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, ROOT);
        assert!(p.capsule_panel.is_none());
        assert_eq!(p.edit.as_ref().map(|e| e.sel.clone()), Some(link_start..link_start + link.len()));
    });

    // Plain click on the internal link while editing opens its capsule popover below it.
    edit_at(&page, cx, 0);
    let on_link = point_at(&page, cx, link_start + 2);
    click(cx, on_link, Modifiers::none());
    page.read_with(cx, |p, _| {
        assert_eq!(p.model.zoom, ROOT);
        let panel = p.capsule_panel.as_ref().expect("link popover opened");
        assert!(matches!(panel.capsule.kind, CapsuleKind::InternalLink { .. }));
    });
    // Running "Open page" from inside the popover jumps to the target page.
    page.update_in(cx, |p, window, cx| p.run_capsule_action(CapsuleAction::Open, window, cx));
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert_eq!(p.model.zoom, target));

    // Back home: plain click on #tag while editing opens the tag popover (even when caret is elsewhere).
    page.update_in(cx, |p, window, cx| p.zoom_to(ROOT, window, cx));
    cx.run_until_parked();
    edit_at(&page, cx, 0);
    let on_tag = point_at(&page, cx, tag_start + 2);
    click(cx, on_tag, Modifiers::none());
    page.read_with(cx, |p, _| {
        assert!(p.model.query.is_empty());
        let panel = p.capsule_panel.as_ref().expect("tag popover opened");
        assert_eq!(panel.capsule.kind, CapsuleKind::Tag("#tag".into()));
    });

    // Outside edit mode (view mode), clicking #tag still searches it.
    page.update_in(cx, |p, window, cx| {
        p.close_capsule_overlays(window, cx);
        p.set_edit_only(None, cx);
    });
    cx.run_until_parked();
    click(cx, on_tag, Modifiers::none());
    page.read_with(cx, |p, _| assert_eq!(p.model.query, "#tag"));
}

#[gpui::test]
fn f2_link_capsule_escape_keeps_the_link_and_its_active_end_but_enter_commits(cx: &mut TestAppContext) {
    let cfg = AppConfig::default();
    let host = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host.as_ref(), cx);
    });
    let mut tree = Tree::new();
    let target = tree.create_at(ROOT, 0, "笔记");
    let web = "[主页](https://example.invalid)";
    let internal = format!("[笔记](flowie:{target})");
    let raw = format!("前文 {web} 然后 {internal} 后文");
    let row = tree.create_at(ROOT, 1, &raw);
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(cfg));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(720.)));
    cx.run_until_parked();

    // Enter F2 from a caret touching a link and from a backward selection.
    for (link, reversed) in [(web, false), (internal.as_str(), true)] {
        let start = raw.find(link).unwrap();
        let range = start..start + link.len();
        page.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(row), range.end, window, cx);
            if reversed {
                let e = p.edit.as_mut().unwrap();
                e.sel = range.clone();
                e.reversed = true;
            }
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("f2");
        cx.run_until_parked();
        let label = page.read_with(cx, |p, _| {
            assert_eq!(p.edit.as_ref().unwrap().sel, range);
            p.capsule_panel.as_ref().expect("F2 opened the link").fields[0].1.clone()
        });
        label.update(cx, |f, cx| f.set_text("未提交", false, cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            assert!(p.focus.is_focused(window));
            assert!(p.capsule_panel.is_none());
            assert_eq!(p.edit_text(cx), raw);
            let e = p.edit.as_ref().unwrap();
            assert_eq!(e.sel, range);
            assert_eq!(e.reversed, reversed);
        });
    }

    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    let label = page.read_with(cx, |p, _| p.capsule_panel.as_ref().unwrap().fields[0].1.clone());
    label.update(cx, |f, cx| f.set_text("新标题", false, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let renamed = format!("[新标题](flowie:{target})");
        let end = raw.find(&internal).unwrap() + renamed.len();
        assert!(p.capsule_panel.is_none());
        assert_eq!(p.edit_text(cx), raw.replace(&internal, &renamed));
        assert_eq!(p.edit.as_ref().unwrap().sel, end..end);
    });
}

#[gpui::test]
fn stale_capsule_panel_cannot_overwrite_another_edit_or_lose_a_draft(cx: &mut TestAppContext) {
    use super::capsule::CapsuleAction;

    let cfg = AppConfig::default();
    let host = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host.as_ref(), cx);
    });
    // The old range is still valid, but the link at that address no longer belongs to this panel.
    let old = "[Old](https://a.example)";
    let new = "[New](https://b.example)";
    let mut tree = Tree::new();
    let rows: [NodeId; 5] = std::array::from_fn(|i| tree.create_at(ROOT, i, old));
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(cfg));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(720.)));
    cx.run_until_parked();

    let mut results = Vec::new();
    for (row, action) in rows.into_iter().zip(["scroll", "enter", "outside", "unlink", "other field"]) {
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 2, window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("f2");
        cx.run_until_parked();
        let label = page.read_with(cx, |p, _| p.capsule_panel.as_ref().unwrap().fields[0].1.clone());
        if action != "scroll" {
            label.update(cx, |f, cx| f.set_text("草稿", false, cx));
        }
        session.update(cx, |s, cx| {
            if action == "other field" {
                s.ws.tree.set_note(row, "新备注");
            } else {
                s.ws.tree.set_text(row, new);
            }
            s.commit_structure(None, None, None, false, false, cx);
        });
        cx.run_until_parked();
        match action {
            "scroll" => page.update_in(cx, |p, window, cx| p.commit_capsule_panel_on_scroll(window, cx)),
            "outside" => page.update_in(cx, |p, window, cx| {
                p.try_dismiss_capsule_panel(window, cx);
            }),
            "unlink" => page.update_in(cx, |p, window, cx| p.run_capsule_action(CapsuleAction::Unlink, window, cx)),
            _ => {
                cx.simulate_keystrokes("enter");
            }
        }
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            let live = session.read(cx).ws.tree.node(row);
            if action == "other field" {
                assert_eq!(live.text, "[草稿](https://a.example)");
                assert_eq!(live.note, "新备注");
                assert!(p.capsule_panel.is_none());
            } else {
                let kept = action == "scroll" || p.capsule_panel.as_ref().is_some_and(|q| q.fields[0].1.read(cx).text() == "草稿");
                results.push((action, live.text.clone(), kept));
                p.close_capsule_overlays(window, cx);
            }
        });
        cx.run_until_parked();
    }
    assert!(results.iter().all(|(_, text, kept)| text == new && *kept), "{results:?}");
}

#[gpui::test]
fn stale_capsule_panel_checks_mirror_source_and_escape_before_sync_arrives(cx: &mut TestAppContext) {
    use flowie_core::tree::Remote;

    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    let old = "ab [Old](https://a.example)";
    let mirror = h.session.update(cx, |s, cx| {
        s.ws.tree.set_note(h.a, old);
        s.ws.tree.set_note(h.b, old);
        let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        mirror
    });
    cx.run_until_parked();
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.start_edit(Target::Note(mirror), 5, window, cx);
                assert!(p.edit_capsule_with_f2(window, cx));
                let label = p.capsule_panel.as_ref().unwrap().fields[0].1.clone();
                label.update(cx, |f, cx| f.set_text("草稿", false, cx));

                // The note bytes, occurrence id and raw range match, but the source changed.
                h.session.update(cx, |s, _| {
                    let mut changed = s.ws.tree.node(mirror).clone();
                    changed.mirror = h.b;
                    s.ws.tree.apply_remote([Remote::Put(changed)]);
                    assert_eq!(s.ws.tree.source(mirror), h.b);
                });
                p.commit_capsule_panel(false, window, cx);
                assert_eq!(p.edit_text(cx), old);
                assert_eq!(h.session.read(cx).ws.tree.node(h.a).note, old);
                assert_eq!(p.capsule_panel.as_ref().unwrap().fields[0].1.read(cx).text(), "草稿");

                // Escape runs before the event clamps byte 3, now inside the emoji.
                h.session.update(cx, |s, _| s.ws.tree.set_note(h.b, "😀新"));
                p.escape(window, cx);
                assert!(p.capsule_panel.is_none());
                assert_eq!(p.edit_text(cx), "😀新");
                assert_eq!(p.edit.as_ref().unwrap().sel, 0.."😀新".len());
            });
        })
        .unwrap();
}

#[gpui::test]
fn paper_capsule_editing_covers_links_mentions_tags_highlights_ime_and_undo(cx: &mut TestAppContext) {
    use super::capsule::{CapsuleAction, CapsuleError, CapsuleField, CapsuleKind, CapsuleSuggestionItem};
    use gpui::{point, px, size, EntityInputHandler, Modifiers, MouseButton};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (page_a, page_b, row, other_mention, subtag_row) = session.update(cx, |s, cx| {
        let page_a = s.ws.tree.create_at(ROOT, 0, "Alpha Notes");
        let page_b = s.ws.tree.create_at(ROOT, 1, "Beta Spec");
        let row =
            s.ws.tree.create_at(ROOT, 2, &format!("check [Alpha Notes](flowie:{page_a}) with @sam #项目/设计 ==重要结论== 2026-12-20"));
        let other_mention = s.ws.tree.create_at(ROOT, 3, "ping @alex and @sam");
        let subtag_row = s.ws.tree.create_at(ROOT, 4, "also #项目/设计/细节 and #项目");
        s.commit_structure(None, None, None, false, false, cx);
        (page_a, page_b, row, other_mention, subtag_row)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();

    let point_at = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, raw_ix: usize| {
        page.read_with(cx, |p, app| {
            let e = p.edit.as_ref().expect("editing row");
            let (pt, lh) = e.layout.as_ref().unwrap().position_for_raw(raw_ix, &p.edit_map(app)).expect("glyph position");
            point(pt.x + px(1.), pt.y + lh * 0.5)
        })
    };
    let click = |cx: &mut gpui::VisualTestContext, at| {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    };

    let right_click = |cx: &mut gpui::VisualTestContext, at| {
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
    };

    // 1. Clicking ==highlight== while editing only places the caret; a right-click opens its popover.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();
    let hl_ix = page.read_with(cx, |p, cx| p.edit_text(cx).find("重要结论").unwrap() + 1);
    let hl_pt = point_at(&page, cx, hl_ix);
    click(cx, hl_pt);
    page.read_with(cx, |p, _| {
        assert!(p.capsule_panel.is_none());
        assert!(p.edit.as_ref().unwrap().sel.is_empty());
    });
    right_click(cx, hl_pt);
    page.read_with(cx, |p, cx| {
        let panel = p.capsule_panel.as_ref().expect("highlight popover");
        assert_eq!(panel.capsule.kind, CapsuleKind::Highlight("重要结论".into()));
        // While open, == markers stay folded in edit_map (capsule stays rendered!).
        let map = p.edit_map(cx);
        let raw = p.edit_text(cx);
        assert!(map.display_len() < raw.len());
    });

    // Test Chinese IME composition inside the highlight field: Esc/Enter during composition must not close/commit.
    let hl_field = page.read_with(cx, |p, _| p.capsule_panel.as_ref().unwrap().fields[0].1.clone());
    hl_field.update_in(cx, |f, window, cx| {
        f.set_text("", false, cx);
        f.replace_and_mark_text_in_range(None, "zhong", None, window, cx);
        assert!(f.is_composing());
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.capsule_panel.is_some(), "Enter during IME must not close popover"));
    hl_field.update_in(cx, |f, window, cx| {
        f.replace_text_in_range(None, "最终方案", window, cx);
        assert!(!f.is_composing());
    });
    // Commit via Enter (and verify 1 undo step + focus & caret after capsule).
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.capsule_panel.is_none());
        assert!(p.focus.is_focused(window));
        let txt = p.edit_text(cx);
        assert!(txt.contains("==最终方案=="));
        let expected_caret = txt.find("==最终方案==").unwrap() + "==最终方案==".len();
        assert_eq!(p.edit.as_ref().unwrap().sel, expected_caret..expected_caret);
    });
    // Undo restores ==重要结论== in one step.
    session.update(cx, |s, cx| s.undo(cx));
    session.read_with(cx, |s, _| assert!(s.ws.tree.node(row).text.contains("==重要结论==")));

    // Remove highlight unwraps ==重要结论== into plain text in one undo step.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();
    let hl_ix = page.read_with(cx, |p, cx| p.edit_text(cx).find("重要结论").unwrap() + 1);
    let hl_pt = point_at(&page, cx, hl_ix);
    right_click(cx, hl_pt);
    page.update_in(cx, |p, window, cx| p.run_capsule_action(CapsuleAction::RemoveHighlight, window, cx));
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        let t = &s.ws.tree.node(row).text;
        assert!(t.contains(" 重要结论 ") && !t.contains("==重要结论=="));
    });
    session.update(cx, |s, cx| s.undo(cx));

    // 2. Mention popover: lists existing @mentions and replaces ONLY the clicked mention in place.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();
    let m_ix = page.read_with(cx, |p, cx| p.edit_text(cx).find("@sam").unwrap() + 2);
    let m_pt = point_at(&page, cx, m_ix);
    click(cx, m_pt);
    let alex_ix = page.read_with(cx, |p, _| {
        let panel = p.capsule_panel.as_ref().expect("mention popover");
        assert_eq!(panel.capsule.kind, CapsuleKind::Mention("@sam".into()));
        panel
            .suggestions
            .iter()
            .position(|s| matches!(s, CapsuleSuggestionItem::Mention { name, .. } if name == "@alex"))
            .expect("@alex suggestion")
    });
    page.update_in(cx, |p, window, cx| {
        p.apply_capsule_suggestion(alex_ix, true, window, cx);
    });
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        assert!(s.ws.tree.node(row).text.contains("@alex"));
        // The other row's @sam must remain untouched!
        assert_eq!(s.ws.tree.node(other_mention).text, "ping @alex and @sam");
    });

    // 3. Internal link: change target page via page search + custom label, 1 undo step.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();
    let l_ix = page.read_with(cx, |p, cx| p.edit_text(cx).find("[Alpha Notes]").unwrap() + 2);
    let l_pt = point_at(&page, cx, l_ix);
    click(cx, l_pt);
    page.update_in(cx, |p, window, cx| {
        let panel = p.capsule_panel.as_ref().unwrap();
        let target_field = panel.fields.iter().find(|(f, _)| *f == CapsuleField::Target).unwrap().1.clone();
        target_field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.set_text("Beta", false, cx);
        });
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let panel = p.capsule_panel.as_ref().unwrap();
        assert!(panel.suggestions.iter().any(|s| matches!(s, CapsuleSuggestionItem::Page { id, .. } if *id == page_b)));
        p.apply_capsule_suggestion(0, false, window, cx);
        p.commit_capsule_panel(false, window, cx);
    });
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        assert!(s.ws.tree.node(row).text.contains(&format!("[Beta Spec](flowie:{page_b})")));
    });

    // 4. Hierarchical #父/子 tag rename shows affected count and updates child tags too.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();
    let tag_ix = page.read_with(cx, |p, cx| p.edit_text(cx).find("#项目/设计").unwrap() + 2);
    let tag_pt = point_at(&page, cx, tag_ix);
    click(cx, tag_pt);
    page.read_with(cx, |p, _| {
        let panel = p.capsule_panel.as_ref().expect("tag popover");
        assert_eq!(panel.tag_usage, Some((2, 2)));
    });
    // Esc cancels without changes and places caret right after the capsule!
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert!(p.capsule_panel.is_none());
        let txt = p.edit_text(cx);
        let expected_caret = txt.find("#项目/设计").unwrap() + "#项目/设计".len();
        assert_eq!(p.edit.as_ref().unwrap().sel, expected_caret..expected_caret);
    });
    // Reopen via Enter when caret is strictly inside #项目/设计, then rename!
    page.update_in(cx, |p, window, cx| {
        let caret = p.edit_text(cx).find("#项目/设计").unwrap() + 2;
        if let Some(e) = p.edit.as_mut() {
            e.sel = caret..caret;
        }
        p.newline(window, cx);
        let field = p.capsule_panel.as_ref().expect("Enter inside tag opens popover").fields[0].1.clone();
        field.update(cx, |f, cx| f.set_text("#产品/视觉", false, cx));
        p.commit_capsule_panel(false, window, cx);
    });
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        assert!(s.ws.tree.node(row).text.contains("#产品/视觉"));
        assert_eq!(s.ws.tree.node(subtag_row).text, "also #产品/视觉/细节 and #项目");
    });

    // Enter at the END of a line after #tag still creates a new bullet instead of opening popover.
    let end_caret = session.read_with(cx, |s, _| s.ws.tree.node(subtag_row).text.len());
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(subtag_row), end_caret, window, cx);
        p.newline(window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert!(p.capsule_panel.is_none());
        assert_ne!(p.editing_node(), Some(subtag_row));
    });
    let _ = (CapsuleError::TargetNotFound, page_a);
}

#[gpui::test]
fn capsule_panel_renames_a_tag_everywhere_in_one_undo_step(cx: &mut TestAppContext) {
    use super::capsule::{CapsuleError, CapsuleField};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (a, b) = session.update(cx, |s, cx| {
        let a = s.ws.tree.create_at(ROOT, 0, "plan #work and #Work/sub, not #workday");
        let b = s.ws.tree.create_at(ROOT, 1, "later #WORK");
        s.commit_structure(None, None, None, false, false, cx);
        (a, b)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.run_until_parked();

    let tag_start = "plan ".len();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(a), tag_start + 2, window, cx);
        let cap = p.capsule_at_caret(cx).expect("caret is in the tag");
        p.open_capsule_panel(cap, gpui::point(gpui::px(10.), gpui::px(10.)), window, cx);
        let panel = p.capsule_panel.as_ref().unwrap();
        assert_eq!(panel.tag_usage, Some((3, 2)));
        let field = panel.fields[0].1.clone();

        // A tag with a space is refused and the panel stays open on it.
        field.update(cx, |f, cx| f.set_text("two words", false, cx));
        p.commit_capsule_panel(false, window, cx);
        assert_eq!(p.capsule_panel.as_ref().unwrap().error, Some((CapsuleField::Tag, CapsuleError::InvalidTag)));

        field.update(cx, |f, cx| f.set_text("job", false, cx));
        p.commit_capsule_panel(false, window, cx);
        assert!(p.capsule_panel.is_none());
        let caret = tag_start + "#job".len();
        assert_eq!(p.edit.as_ref().unwrap().sel, caret..caret);
    });
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(a).text, "plan #job and #job/sub, not #workday");
        assert_eq!(s.ws.tree.node(b).text, "later #job");
    });

    session.update(cx, |s, cx| s.undo(cx));
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(a).text, "plan #work and #Work/sub, not #workday");
        assert_eq!(s.ws.tree.node(b).text, "later #WORK");
    });
}

#[gpui::test]
fn capsule_panel_edits_dates_code_and_image_captions(cx: &mut TestAppContext) {
    use super::capsule::CapsuleAction;

    let mut tree = Tree::new();
    let row = tree.create_at(ROOT, 0, "due 2026-12-10 run `ls -l`");
    let pic = tree.create_at(ROOT, 1, "old caption");
    {
        let mut n = tree.node(pic).clone();
        n.kind = flowie_core::BlockKind::Image;
        n.image = "abc.png".into();
        tree.put(n);
    }
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.run_until_parked();
    let at = gpui::point(gpui::px(10.), gpui::px(10.));

    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(row), "due 20".len(), window, cx);
        let cap = p.capsule_at_caret(cx).unwrap();
        p.open_capsule_panel(cap, at, window, cx);
        let panel = p.capsule_panel.as_ref().unwrap();
        assert_eq!(panel.month, Some((2026, 12)));
        let field = panel.fields[0].1.clone();
        field.update(cx, |f, cx| f.set_text("2027-01-05", false, cx));
        p.commit_capsule_panel(false, window, cx);
        assert_eq!(p.edit_text(cx), "due 2027-01-05 run `ls -l`");

        // Unwrapping inline code keeps its content.
        let code_at = p.edit_text(cx).find('`').unwrap() + 1;
        let cap = p.capsule_for_raw(Target::Text(row), code_at, cx).unwrap();
        p.open_capsule_panel(cap, at, window, cx);
        p.run_capsule_action(CapsuleAction::Unwrap, window, cx);
        assert_eq!(p.edit_text(cx), "due 2027-01-05 run ls -l");

        let cap = p.image_capsule(pic, cx).expect("image bullet");
        p.open_capsule_panel(cap, at, window, cx);
        let field = p.capsule_panel.as_ref().unwrap().fields[0].1.clone();
        field.update(cx, |f, cx| f.set_text("new caption", false, cx));
        p.commit_capsule_panel(false, window, cx);
    });
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(pic).text, "new caption");
        assert_eq!(s.ws.tree.node(pic).image, "abc.png");
    });
}

#[gpui::test]
fn displayed_mixed_text_dispatches_hits_across_math_and_uses_current_child_bounds(cx: &mut TestAppContext) {
    use super::capsule::CapsuleKind;
    use super::popover::PopoverKind;
    use gpui::{point, px, size, Modifiers, MouseButton};
    use std::time::Duration;

    let mut tree = Tree::new();
    let destination = tree.create_at(ROOT, 0, "目标页");
    let link = format!("[目标页](flowie:{destination})");
    let raw = format!("前，**重点** $x$ 后。{link} #标签");
    let row = tree.create_at(ROOT, 1, &raw);
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx).with_ephemeral("Home"));

    // Read independent hit positions from the unmodified segmented editor, then
    // dismiss it before dispatching. Both sides of the math box are separate
    // text pieces with local display offsets starting at zero.
    let display = |cx: &mut gpui::VisualTestContext| {
        page.update_in(cx, |p, _, cx| {
            p.set_edit_only(None, cx);
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |p, _| assert!(p.edit.is_none()));
    };
    let click = |cx: &mut gpui::VisualTestContext, pos, button, mods| {
        cx.simulate_mouse_down(pos, button, mods);
        cx.simulate_mouse_up(pos, button, mods);
        cx.run_until_parked();
    };
    for width in [1120., 840.] {
        cx.simulate_resize(size(px(width), px(640.)));
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
        cx.run_until_parked();
        let [first, after, label, tag] = page.read_with(cx, |p, app| {
            let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
            let map = p.edit_map(app);
            ["前", "后", "标页", "标签"].map(|s| {
                let (pt, h) = layout.position_for_raw(raw.find(s).unwrap(), &map).unwrap();
                point(pt.x + px(2.), pt.y + h * 0.5)
            })
        });
        for (pos, raw_index) in [(first, 0), (after, raw.find('后').unwrap())] {
            display(cx);
            click(cx, pos, MouseButton::Left, Modifiers::none());
            page.read_with(cx, |p, _| assert_eq!(p.edit.as_ref().unwrap().sel, raw_index..raw_index, "{pos:?} at width {width}"));
        }
        display(cx);
        cx.simulate_mouse_move(label, None, Modifiers::none());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(350));
        cx.run_until_parked();
        page.read_with(cx, |p, _| assert!(p.popover.is_open(&PopoverKind::Link(destination))));
        cx.simulate_mouse_move(first, None, Modifiers::none());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(350));
        cx.run_until_parked();
        page.read_with(cx, |p, _| assert!(!p.popover.any_open()));
        click(cx, label, MouseButton::Left, Modifiers::alt());
        let start = raw.find('[').unwrap();
        page.read_with(cx, |p, _| assert_eq!(p.edit.as_ref().unwrap().sel, start..start + link.len()));
        display(cx);
        click(cx, tag, MouseButton::Right, Modifiers::none());
        page.read_with(cx, |p, _| assert_eq!(p.capsule_panel.as_ref().unwrap().capsule.kind, CapsuleKind::Tag("#标签".into())));
        page.update_in(cx, |p, window, cx| p.close_capsule_overlays(window, cx));
    }
}

#[gpui::test]
fn right_to_left_drag_on_a_math_row_reaches_the_first_character(cx: &mut TestAppContext) {
    use gpui::{point, px, size, MouseButton};

    let mut tree = Tree::new();
    let raw = "比较的极限形式：$\\lim \\frac{a_n}{b_n} = l$。";
    let row = tree.create_at(ROOT, 0, raw);
    let end_of_jixian = "比较的极限".len();

    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(960.), px(600.)));
    cx.run_until_parked();

    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), raw.len(), window, cx));
    cx.run_until_parked();
    let (from, left_edge, y) = page.read_with(cx, |p, app| {
        let layout = p.edit.as_ref().and_then(|e| e.layout.as_ref()).expect("edit layout");
        let map = p.edit_map(app);
        let (a, lh) = layout.position_for_raw(end_of_jixian, &map).unwrap();
        let (z, _) = layout.position_for_raw(0, &map).unwrap();
        // Each CJK character is its own one-glyph token: the left half of 比 is offset 0.
        assert_eq!(p.index_for_point(point(z.x + px(1.), a.y + lh * 0.5), app), Some(0));
        (a.x, z.x, a.y + lh * 0.5)
    });

    cx.simulate_mouse_down(point(from, y), MouseButton::Left, Default::default());
    cx.run_until_parked();
    for dx in [40., 20., 8., 2., 0.5, -1., -4., -12.] {
        cx.simulate_mouse_move(point(left_edge + px(dx), y), MouseButton::Left, Default::default());
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(point(left_edge - px(12.), y), MouseButton::Left, Default::default());
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        let e = p.edit.as_ref().expect("editing the row");
        assert_eq!(e.sel, 0..end_of_jixian, "dragging left past 比 selects from the first character");
        assert!(e.reversed);
    });
}

#[gpui::test]
fn displayed_cjk_drag_across_a_soft_wrap_preserves_raw_offsets(cx: &mut TestAppContext) {
    use gpui::{point, px, size, MouseButton};

    let mut tree = Tree::new();
    // Folded markers separate display and raw offsets. The tag forces the rich flex row.
    let raw = format!("**起**点甲{}乙末 #复习", "换行".repeat(32));
    let row = tree.create_at(ROOT, 0, &raw);
    let start = raw.find('甲').unwrap();
    let end = raw.find('乙').unwrap();
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(440.), px(720.)));
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();

    // Obtain independent hit coordinates from the editor, not the display listener.
    let [from, to] = page.read_with(cx, |p, app| {
        let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
        let map = p.edit_map(app);
        [start, end].map(|i| {
            let (pt, h) = layout.position_for_raw(i, &map).unwrap();
            let hit = point(pt.x + px(2.), pt.y + h * 0.5);
            assert_eq!(p.index_for_point(hit, app), Some(i));
            hit
        })
    });
    assert!(to.y > from.y, "must cross a soft wrap");
    page.update_in(cx, |p, _, cx| {
        p.set_edit_only(None, cx);
        cx.notify();
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.edit.is_none()));

    cx.simulate_mouse_down(from, MouseButton::Left, Default::default());
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        let edit = p.edit.as_ref().expect("display press enters editing");
        assert_eq!(edit.target, Target::Text(row));
        assert_eq!(edit.mouse_anchor, Some(start));
        assert_eq!(edit.sel, start..start);
    });
    cx.simulate_mouse_move(to, MouseButton::Left, Default::default());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Default::default());
    cx.run_until_parked();
    page.read_with(cx, |p, app| {
        let edit = p.edit.as_ref().unwrap();
        assert_eq!(edit.sel, start..end);
        assert!(!edit.reversed && !edit.selecting_with_mouse);
        assert_eq!(p.edit_text(app), raw);
    });
}

#[gpui::test]
fn displayed_deep_cjk_link_navigates_at_a_wrap_edge(cx: &mut TestAppContext) {
    use gpui::{point, px, size, MouseButton};

    let mut tree = Tree::new();
    let destination = tree.create_at(ROOT, 0, "目标页");
    let mut parent = ROOT;
    for _ in 0..10 {
        parent = tree.create_at(parent, 0, "层");
    }
    // Above the atomic pill byte limit, but short enough to avoid display truncation.
    let label = "链接".repeat(14);
    let raw = format!("[{label}](flowie:{destination})");
    let row = tree.create_at(parent, 0, &raw);
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(360.), px(960.)));
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();

    // Use the last visible glyph of line one, not the empty gap at the end of the row.
    let edge = page.read_with(cx, |p, app| {
        let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
        let map = p.edit_map(app);
        let (first, h) = layout.position_for_raw(1, &map).unwrap();
        let mut last = first;
        for (i, _) in label.char_indices().skip(1) {
            let (pt, _) = layout.position_for_raw(1 + i, &map).unwrap();
            if pt.y > first.y {
                let hit = point(last.x + px(2.), last.y + h * 0.5);
                assert!(layout.bounds().contains(&hit));
                assert_eq!(p.link_at_point(hit, app), Some(0..raw.len()));
                return hit;
            }
            last = pt;
        }
        panic!("the indented link did not wrap");
    });
    page.update_in(cx, |p, _, cx| {
        p.set_edit_only(None, cx);
        cx.notify();
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.edit.is_none()));
    cx.simulate_mouse_down(edge, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(edge, MouseButton::Left, Default::default());
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert_eq!(p.model.zoom, destination, "click at {edge:?} must follow the displayed link"));
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn outline_rows_preserve_fold_indent_todo_note_mirror_ime_undo_save_across_light_and_dark(cx: &mut TestAppContext) {
    use flowie_core::images::ImageDir;
    use flowie_core::BlockKind;
    use flowie_ui::ui::theme::{set_active_theme, ActiveTheme, Theme};
    use gpui::{px, size, EntityInputHandler as _};

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("outline.sqlite");
    let (ws, _) = Workspace::open(&db, ImageDir::beside(&db), |_| {}).unwrap();
    let session = cx.new(|_| DocumentSession::new(ws, Some(db.clone()), &[], None));
    let (parent, child, todo, mirror) = session.update(cx, |s, cx| {
        let parent = s.ws.tree.create_at(ROOT, 0, "Parent");
        let child = s.ws.tree.create_at(parent, 0, "Child");
        let todo = s.ws.tree.create_at(ROOT, 1, "Task");
        s.ws.tree.set_kind(todo, BlockKind::Todo);
        s.ws.tree.set_note(todo, "initial note");
        let mirror = s.ws.tree.create_mirror(todo, ROOT, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        (parent, child, todo, mirror)
    });

    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(640.)));
    cx.run_until_parked();

    // Multi-row frameless block selection renders cleanly in both light and dark themes.
    for dark in [false, true] {
        cx.update(|window, app| {
            set_active_theme(if dark { Theme::dark() } else { Theme::light() }, app);
            window.refresh();
        });
        page.update(cx, |p, cx| {
            p.set_block_only(Some(BlockSel { anchor: parent, head: todo }), cx);
            assert_eq!(cx.theme().dark, dark);
        });
        cx.run_until_parked();
    }

    // Fold and unfold keep indented subtree consistent.
    page.update(cx, |p, cx| {
        p.set_block_only(None, cx);
        p.toggle_fold(parent, cx);
        assert!(p.model.row_index(child).is_none());
        p.toggle_fold(parent, cx);
        assert!(p.model.row_index(child).is_some());
    });
    cx.run_until_parked();

    // Indent moves `todo` under `parent`, then undo restores its level.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(todo), 0, window, cx);
        p.handle_command(&CommandId::new("edit.indent"), &json!({}), window, cx).unwrap();
    });
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.parent(todo)), parent);
    page.update_in(cx, |p, window, cx| {
        p.handle_command(&CommandId::new("edit.undo"), &json!({}), window, cx).unwrap();
    });
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.parent(todo)), ROOT);

    // Todo checkbox updates source and mirror; IME composition in note commits, undoes/redoes, and persists.
    page.update_in(cx, |p, window, cx| {
        p.toggle_checkbox(todo, cx);
        assert!(session.read(cx).ws.tree.content(mirror).completed);

        let note_len = session.read(cx).ws.tree.content(todo).note.len();
        p.start_edit(Target::Note(todo), note_len, window, cx);
        window.refresh();
        p.replace_and_mark_text_in_range(None, "zh", None, window, cx);
        assert!(p.marked_text_range(window, cx).is_some());
        p.replace_text_in_range(None, "中文", window, cx);
        assert!(p.marked_text_range(window, cx).is_none());
        assert_eq!(session.read(cx).ws.tree.content(mirror).note, "initial note中文");
    });
    cx.run_until_parked();

    page.update_in(cx, |p, window, cx| {
        p.handle_command(&CommandId::new("edit.undo"), &json!({}), window, cx).unwrap();
    });
    assert!(session.read_with(cx, |s, _| s.ws.tree.content(mirror).note == "initial note"));
    page.update_in(cx, |p, window, cx| {
        p.handle_command(&CommandId::new("edit.redo"), &json!({}), window, cx).unwrap();
    });
    assert!(session.read_with(cx, |s, _| s.ws.tree.content(mirror).note == "initial note中文"));

    session.update(cx, |s, _| s.ws.flush().unwrap());
    let (reopened, _) = Workspace::open(&db, ImageDir::beside(&db), |_| {}).unwrap();
    assert!(reopened.tree.content(todo).completed);
    assert_eq!(reopened.tree.content(todo).note, "initial note中文");
    assert_eq!(reopened.tree.content(mirror).note, "initial note中文");
}

#[gpui::test]
fn capsule_panel_survives_zero_displacement_boundary_and_short_page_scrolls(cx: &mut TestAppContext) {
    use super::capsule::CapsuleField;
    use gpui::{point, px, size, ScrollDelta, ScrollEvent};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let open_link_with_draft =
        |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, node: NodeId, field_kind: CapsuleField, draft: &str| {
            page.update_in(cx, |p, window, cx| {
                let link_start = p
                    .session
                    .read(cx)
                    .ws
                    .tree
                    .content(node)
                    .text
                    .find("[Alpha]")
                    .or_else(|| p.session.read(cx).ws.tree.content(node).text.find("[Omega]"))
                    .unwrap();
                p.start_edit(Target::Text(node), link_start + 2, window, cx);
                let cap = p.capsule_at_caret(cx).expect("caret inside link capsule");
                p.open_capsule_panel(cap, point(px(20.), px(20.)), window, cx);
                let field = p.capsule_panel.as_ref().unwrap().fields.iter().find(|(f, _)| *f == field_kind).unwrap().1.clone();
                field.update(cx, |f, cx| {
                    f.set_text(draft, false, cx);
                    f.focus(window, cx);
                });
                field
            })
        };

    // 1. Short page: zero displacement outward (both up and down, Pixels and Lines) keeps panel, focus, and draft.
    let short_session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let short_row = short_session.update(cx, |s, cx| {
        let r = s.ws.tree.create_at(ROOT, 0, "see [Alpha](https://alpha.example)");
        s.ws.tree.create_at(ROOT, 1, "second short row");
        s.commit_structure(None, None, None, false, false, cx);
        r
    });
    let short_cfg = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (short_page, cx) = cx.add_window_view(|_, cx| NodePage::new(short_session, short_cfg, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let field = open_link_with_draft(&short_page, cx, short_row, CapsuleField::Label, "DraftLabel");
    cx.run_until_parked();
    for delta in [
        ScrollDelta::Pixels(point(px(0.), px(24.))),
        ScrollDelta::Pixels(point(px(0.), px(-24.))),
        ScrollDelta::Lines(point(0., 2.)),
        ScrollDelta::Lines(point(0., -2.)),
    ] {
        cx.simulate_event(ScrollEvent { position: point(px(700.), px(500.)), delta, ..Default::default() });
        cx.run_until_parked();
        short_page.update_in(cx, |p, window, cx| {
            assert_eq!(p.scroll_px(cx), 0.0, "short page must stay at 0px on {delta:?}");
            assert!(p.capsule_panel.is_some(), "short page no-op scroll {delta:?} must keep capsule panel open");
            assert!(field.read(cx).is_focused(window), "short page no-op scroll {delta:?} must keep field focus");
            assert_eq!(field.read(cx).text(), "DraftLabel");
        });
    }
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    field.read_with(cx, |f, _| assert_eq!(f.text(), "DraftLabelx", "continuing keystrokes must edit capsule field"));

    // 2. Long page top and bottom boundaries: outward Pixels and Lines keep panel, focus, and draft.
    let long_session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (first_row, last_row) = long_session.update(cx, |s, cx| {
        let first = s.ws.tree.create_at(ROOT, 0, "top [Alpha](https://alpha.example)");
        for i in 1..79 {
            s.ws.tree.create_at(ROOT, i, &format!("filler row {i}"));
        }
        let last = s.ws.tree.create_at(ROOT, 79, "bottom [Omega](https://omega.example)");
        s.commit_structure(None, None, None, false, false, cx);
        (first, last)
    });
    let long_cfg = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (long_page, cx) = cx.add_window_view(|_, cx| NodePage::new(long_session, long_cfg, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let top_field = open_link_with_draft(&long_page, cx, first_row, CapsuleField::Label, "TopDraft");
    cx.run_until_parked();
    for delta in [ScrollDelta::Pixels(point(px(0.), px(24.))), ScrollDelta::Lines(point(0., 2.))] {
        cx.simulate_event(ScrollEvent { position: point(px(700.), px(500.)), delta, ..Default::default() });
        cx.run_until_parked();
        long_page.update_in(cx, |p, window, cx| {
            assert_eq!(p.scroll_px(cx), 0.0);
            assert!(p.capsule_panel.is_some(), "top outward scroll {delta:?} must keep capsule panel open");
            assert!(top_field.read(cx).is_focused(window), "top outward scroll {delta:?} must keep field focus");
            assert_eq!(top_field.read(cx).text(), "TopDraft");
        });
    }
    cx.simulate_keystrokes("1");
    cx.run_until_parked();
    top_field.read_with(cx, |f, _| assert_eq!(f.text(), "TopDraft1"));

    // Bottom boundary.
    long_page.update(cx, |p, cx| {
        p.capsule_panel = None;
        p.scroll_to_bottom(cx);
    });
    cx.run_until_parked();
    let bottom_px = long_page.read_with(cx, |p, cx| p.scroll_px(cx));
    assert!(bottom_px > 200.0);
    let bottom_field = open_link_with_draft(&long_page, cx, last_row, CapsuleField::Url, "https://omega-draft.example");
    cx.run_until_parked();
    for delta in [ScrollDelta::Pixels(point(px(0.), px(-24.))), ScrollDelta::Lines(point(0., -2.))] {
        cx.simulate_event(ScrollEvent { position: point(px(700.), px(500.)), delta, ..Default::default() });
        cx.run_until_parked();
        long_page.update_in(cx, |p, window, cx| {
            assert!((p.scroll_px(cx) - bottom_px).abs() < 0.5, "bottom must not move outward on {delta:?}");
            assert!(p.capsule_panel.is_some(), "bottom outward scroll {delta:?} must keep capsule panel open");
            assert!(bottom_field.read(cx).is_focused(window), "bottom outward scroll {delta:?} must keep field focus");
            assert_eq!(bottom_field.read(cx).text(), "https://omega-draft.example");
        });
    }
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    bottom_field.read_with(cx, |f, _| assert_eq!(f.text(), "https://omega-draft.examplea"));
}

#[gpui::test]
fn capsule_panel_real_scroll_and_on_scroll_preserve_drafts_focus_and_ime_composition(cx: &mut TestAppContext) {
    use super::capsule::{CapsuleError, CapsuleField};
    use gpui::{point, px, size, EntityInputHandler as _, ScrollDelta, ScrollEvent};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let row0 = session.update(cx, |s, cx| {
        let r0 = s.ws.tree.create_at(ROOT, 0, "visit [Alpha](https://alpha.example)");
        for i in 1..80 {
            s.ws.tree.create_at(ROOT, i, &format!("filler row {i}"));
        }
        s.commit_structure(None, None, None, false, false, cx);
        r0
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    let open_capsule = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, field_kind: CapsuleField| {
        page.update_in(cx, |p, window, cx| {
            p.scroll_to_top(cx);
            let link_start = p.session.read(cx).ws.tree.content(row0).text.find('[').unwrap();
            p.start_edit(Target::Text(row0), link_start + 2, window, cx);
            let cap = p.capsule_at_caret(cx).expect("caret inside link capsule");
            p.open_capsule_panel(cap, point(px(20.), px(20.)), window, cx);
            let field = p.capsule_panel.as_ref().unwrap().fields.iter().find(|(f, _)| *f == field_kind).unwrap().1.clone();
            field.update(cx, |f, cx| f.focus(window, cx));
            field
        })
    };

    // 1. Real scroll with a valid draft commits safely and restores focus to the outline editor.
    let label_field = open_capsule(&page, cx, CapsuleField::Label);
    label_field.update(cx, |f, cx| f.set_text("Docs", false, cx));
    cx.run_until_parked();
    cx.simulate_event(ScrollEvent {
        position: point(px(700.), px(500.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.scroll_px(cx) > 20.0);
        assert!(p.capsule_panel.is_none());
        assert!(p.focus.is_focused(window), "valid commit on scroll must return focus to page editor");
        assert_eq!(p.session.read(cx).ws.tree.content(row0).text, "visit [Docs](https://alpha.example)");
    });
    cx.simulate_keystrokes("!");
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.content(row0).text, "visit [Docs](https://alpha.example)!");
    });

    // 2. Real scroll (Pixels and Lines) with an invalid URL draft keeps panel, error, draft, and field focus.
    let url_field = open_capsule(&page, cx, CapsuleField::Url);
    url_field.update(cx, |f, cx| f.set_text("not a url", false, cx));
    cx.run_until_parked();
    for delta in [ScrollDelta::Pixels(point(px(0.), px(-40.))), ScrollDelta::Lines(point(0., -1.))] {
        cx.simulate_event(ScrollEvent { position: point(px(700.), px(500.)), delta, ..Default::default() });
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            assert!(p.scroll_px(cx) > 20.0);
            let panel = p.capsule_panel.as_ref().expect("invalid draft must keep capsule panel open on scroll");
            assert_eq!(panel.error, Some((CapsuleField::Url, CapsuleError::InvalidUrl)));
            assert!(url_field.read(cx).is_focused(window), "invalid draft must keep focus in URL field");
            assert_eq!(url_field.read(cx).text(), "not a url");
            assert!(!p.session.read(cx).ws.tree.content(row0).text.contains("not a url"));
        });
    }
    cx.simulate_keystrokes(".org");
    cx.run_until_parked();
    url_field.read_with(cx, |f, _| assert_eq!(f.text(), "not a url.org"));

    // 3. Real scroll during active IME composition must not force-write preedit text or drop focus.
    page.update(cx, |p, _| p.capsule_panel = None);
    let label_field = open_capsule(&page, cx, CapsuleField::Label);
    label_field.update_in(cx, |f, window, cx| {
        f.set_text("", false, cx);
        f.replace_and_mark_text_in_range(None, "zhong", None, window, cx);
        assert!(f.is_composing());
    });
    cx.run_until_parked();
    cx.simulate_event(ScrollEvent {
        position: point(px(700.), px(500.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.scroll_px(cx) > 20.0);
        assert!(p.capsule_panel.is_some(), "IME composition must keep capsule panel open on scroll");
        assert!(label_field.read(cx).is_composing(), "IME composition must not be cleared on scroll");
        assert!(label_field.read(cx).is_focused(window), "IME composition must keep field focus");
        assert!(!p.session.read(cx).ws.tree.content(row0).text.contains("zhong"));
    });
    label_field.update_in(cx, |f, window, cx| {
        f.replace_text_in_range(None, "中文", window, cx);
        assert!(!f.is_composing());
    });
    cx.simulate_keystrokes("A");
    cx.run_until_parked();
    label_field.read_with(cx, |f, _| assert_eq!(f.text(), "中文A"));

    // 4. `on_scroll` fallback path (when `heights.current_map` is unavailable) also preserves drafts, focus, and IME.
    page.update(cx, |p, _| p.capsule_panel = None);
    let url_field = open_capsule(&page, cx, CapsuleField::Url);
    url_field.update(cx, |f, cx| f.set_text("bad url", false, cx));
    cx.run_until_parked();
    page.update(cx, |p, _| p.heights.invalidate());
    cx.simulate_event(ScrollEvent {
        position: point(px(700.), px(500.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let panel = p.capsule_panel.as_ref().expect("on_scroll must keep invalid draft panel open");
        assert_eq!(panel.error, Some((CapsuleField::Url, CapsuleError::InvalidUrl)));
        assert!(url_field.read(cx).is_focused(window));
        assert_eq!(url_field.read(cx).text(), "bad url");
    });
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    url_field.read_with(cx, |f, _| assert_eq!(f.text(), "bad url2"));

    // Valid draft through `on_scroll` fallback commits and returns focus to the bullet editor.
    page.update(cx, |p, _| p.capsule_panel = None);
    let label_field = open_capsule(&page, cx, CapsuleField::Label);
    label_field.update(cx, |f, cx| f.set_text("HomeLink", false, cx));
    cx.run_until_parked();
    page.update(cx, |p, _| p.heights.invalidate());
    cx.simulate_event(ScrollEvent {
        position: point(px(700.), px(500.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.capsule_panel.is_none());
        assert!(p.focus.is_focused(window));
        assert_eq!(p.session.read(cx).ws.tree.content(row0).text, "visit [HomeLink](https://alpha.example)!");
    });
    cx.simulate_keystrokes("?");
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.content(row0).text, "visit [HomeLink](https://alpha.example)?!");
    });

    // `on_scroll` fallback during IME composition also preserves composing state and focus.
    let label_field = open_capsule(&page, cx, CapsuleField::Label);
    label_field.update_in(cx, |f, window, cx| {
        f.set_text("", false, cx);
        f.replace_and_mark_text_in_range(None, "ce", None, window, cx);
        assert!(f.is_composing());
    });
    cx.run_until_parked();
    page.update(cx, |p, _| p.heights.invalidate());
    cx.simulate_event(ScrollEvent {
        position: point(px(700.), px(500.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.capsule_panel.is_some(), "on_scroll during IME must keep capsule panel open");
        assert!(label_field.read(cx).is_composing());
        assert!(label_field.read(cx).is_focused(window));
    });

    // 5. Internal link with unmatched Target search draft keeps panel, error, draft, and focus on scroll.
    let target_page = session.update(cx, |s, cx| {
        let t = s.ws.tree.create_at(ROOT, 80, "Target Page");
        s.ws.tree.set_text(row0, &format!("link [Target Page](flowie:{t})"));
        s.commit_structure(None, None, None, false, false, cx);
        t
    });
    cx.run_until_parked();
    let target_field = page.update_in(cx, |p, window, cx| {
        p.capsule_panel = None;
        p.scroll_to_top(cx);
        let link_start = p.session.read(cx).ws.tree.content(row0).text.find('[').unwrap();
        p.start_edit(Target::Text(row0), link_start + 2, window, cx);
        let cap = p.capsule_at_caret(cx).expect("caret inside internal link capsule");
        p.open_capsule_panel(cap, point(px(20.), px(20.)), window, cx);
        let field = p.capsule_panel.as_ref().unwrap().fields.iter().find(|(f, _)| *f == CapsuleField::Target).unwrap().1.clone();
        field.update(cx, |f, cx| {
            f.set_text("", false, cx);
            f.focus(window, cx);
        });
        field
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("n o s u c h p a g e");
    cx.run_until_parked();
    cx.simulate_event(ScrollEvent {
        position: point(px(700.), px(500.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..Default::default()
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let panel = p.capsule_panel.as_ref().expect("unmatched internal-link target draft must keep panel open");
        assert_eq!(panel.error, Some((CapsuleField::Target, CapsuleError::TargetNotFound)));
        assert!(target_field.read(cx).is_focused(window));
        assert_eq!(target_field.read(cx).text(), "nosuchpage");
        assert_eq!(p.session.read(cx).ws.tree.content(row0).text, format!("link [Target Page](flowie:{target_page})"));
    });
    cx.simulate_keystrokes("!");
    cx.run_until_parked();
    target_field.read_with(cx, |f, _| assert_eq!(f.text(), "nosuchpage!"));
}

#[gpui::test]
fn always_rich_editing_preserves_data_across_cursor_mouse_delete_copy_split_and_undo(cx: &mut TestAppContext) {
    use super::capsule::CapsuleField;
    use gpui::{point, px, size, Modifiers, MouseButton};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, _target_page, row, second) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "Rich Spec");
        let target_page = s.ws.tree.create_at(zoomed, 0, "Target");
        let raw = format!(
            "see **bold** *it* ~~del~~ ==hi== {{red}}co{{/}} `cd` [Docs](https://flowie.org) [Target](flowie:{target_page}) \\* end"
        );
        let row = s.ws.tree.create_at(zoomed, 1, &raw);
        let second = s.ws.tree.create_at(zoomed, 2, "**tail**");
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, target_page, row, second)
    });
    let initial_raw = session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone());
    let expected_plain = "see bold it del hi co cd Docs Target * end";

    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();

    let run = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, id: &str| {
        page.update_in(cx, |p, window, cx| {
            assert!(p.handle_command(&CommandId::new(id), &serde_json::json!({}), window, cx).unwrap(), "unhandled command {id}");
        });
        cx.run_until_parked();
    };

    // 1. Stepping right and left across every span keeps markers hidden at every stop with zero dead steps.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
    cx.run_until_parked();
    // Target is one atomic internal link, so cursor stops = chars("see bold it del hi co cd Docs ") + 1 (atom) + chars(" * end")
    let expected_stops = "see bold it del hi co cd Docs ".chars().count() + 1 + " * end".chars().count();
    let mut stops = 0;
    loop {
        let (caret, disp_len, at_end) = page.read_with(cx, |p, cx| {
            let e = p.edit.as_ref().unwrap();
            let map = p.edit_map(cx);
            (e.caret(), map.display_len(), map.is_at_visual_end(e.caret()))
        });
        assert_eq!(disp_len, expected_plain.len(), "marker leaked at caret {caret}");
        if at_end {
            break;
        }
        let before = caret;
        run(&page, cx, "edit.right");
        let after = page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret());
        assert!(after > before, "edit.right stalled at {before}");
        stops += 1;
    }
    assert_eq!(stops, expected_stops);

    let mut back_stops = 0;
    loop {
        let (caret, disp_len, at_start) = page.read_with(cx, |p, cx| {
            let e = p.edit.as_ref().unwrap();
            let map = p.edit_map(cx);
            (e.caret(), map.display_len(), map.is_at_visual_start(e.caret()))
        });
        assert_eq!(disp_len, expected_plain.len(), "marker leaked on reverse step at {caret}");
        if at_start {
            break;
        }
        let before = caret;
        run(&page, cx, "edit.left");
        let after = page.read_with(cx, |p, _| p.edit.as_ref().unwrap().caret());
        assert!(after < before, "edit.left stalled at {before}");
        back_stops += 1;
    }
    assert_eq!(back_stops, expected_stops);
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), initial_raw);

    // 2. Mouse drag across "**bold** *it*" selects balanced rich text; Copy preserves Markdown, Copy Plain strips it.
    let pt_for = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, raw_ix: usize| {
        page.read_with(cx, |p, app| {
            let e = p.edit.as_ref().unwrap();
            let (pt, lh) = e.layout.as_ref().unwrap().position_for_raw(raw_ix, &p.edit_map(app)).unwrap();
            point(pt.x + px(1.), pt.y + lh * 0.5)
        })
    };
    let drag_from = initial_raw.find("bold").unwrap() + 2; // bo|ld
    let drag_to = initial_raw.find("it*").unwrap() + 1; // i|t
    let p0 = pt_for(&page, cx, drag_from);
    let p1 = pt_for(&page, cx, drag_to);
    cx.simulate_mouse_down(p0, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(p1, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(p1, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();

    run(&page, cx, "edit.copy");
    let copied_md = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied_md.as_deref(), Some("**ld** *i*"));

    run(&page, cx, "edit.copy_plain");
    let copied_plain = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied_plain.as_deref(), Some("ld i"));

    // Deleting that cross-span selection keeps both surviving spans balanced (`**bo***t*`), and Undo restores `initial_raw`.
    run(&page, cx, "edit.backspace");
    let after_cross_del = session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone());
    assert!(after_cross_del.starts_with("see **bo***t* ~~del~~"), "unexpected cross-span delete: {after_cross_del}");
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), initial_raw);

    // 3. Double-clicking "bold" selects it and `wrap("**", "**")` unwraps cleanly without stray asterisks.
    let bold_mid = pt_for(&page, cx, initial_raw.find("bold").unwrap() + 2);
    cx.simulate_click(bold_mid, Modifiers::none());
    cx.simulate_mouse_down(bold_mid, MouseButton::Left, Modifiers::none()); // click_count 1; test explicit word_range + wrap
    cx.simulate_mouse_up(bold_mid, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let bold_start = initial_raw.find("bold").unwrap();
    page.update(cx, |p, cx| {
        if let Some(e) = p.edit.as_mut() {
            e.sel = bold_start - 2..bold_start + 4; // half-wrapped `**bold` drag selection
        }
        p.wrap("**", "**", cx);
    });
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.starts_with("see bold *it*")));
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), initial_raw);

    // 4. `link_or_edit_capsule` on plain text inserts `[label](https://)` and opens CapsulePanel on the URL field.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(row), 0, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = 0..3; // "see"
        }
        p.link_or_edit_capsule(window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let panel = p.capsule_panel.as_ref().expect("link capsule panel opened");
        assert!(panel.fields.iter().any(|(f, _)| *f == CapsuleField::Url));
        assert!(p.edit_text(cx).starts_with("[see](https://) **bold**"));
    });
    page.update_in(cx, |p, window, cx| p.close_capsule_overlays(window, cx));
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), initial_raw);

    // 5. Return mid-bold (`**ta|il**`) closes & reopens `**` across both bullets; Backspace at visual start merges back; Undo restores.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(second), 4, window, cx));
    cx.run_until_parked();
    run(&page, cx, "edit.newline");
    let split_sib = page.read_with(cx, |p, _| p.editing_node().unwrap());
    assert_ne!(split_sib, second);
    session.read_with(cx, |s, _| {
        assert_eq!(s.ws.tree.node(second).text, "**ta**");
        assert_eq!(s.ws.tree.node(split_sib).text, "**il**");
    });
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(second).text.clone()), "**tail**");
}

#[gpui::test]
fn ime_composition_at_formatting_boundaries_never_exposes_markers_or_shifts_glyphs(cx: &mut TestAppContext) {
    use gpui::{px, size, Bounds, EntityInputHandler};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, bold_end_row, bold_start_row, link_end_row, cross_row) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "IME Boundaries");
        let bold_end_row = s.ws.tree.create_at(zoomed, 0, "**加粗边界**");
        let bold_start_row = s.ws.tree.create_at(zoomed, 1, "**加粗边界**");
        let link_end_row = s.ws.tree.create_at(zoomed, 2, "[外部链接](https://flowie.org)");
        let cross_row = s.ws.tree.create_at(zoomed, 3, "**加粗边界**和*斜体*");
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, bold_end_row, bold_start_row, link_end_row, cross_row)
    });

    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();

    // Case 1: Trailing bold boundary `**加粗边界**|` (reproducing `/tmp/ime-inspect.jpg` pre / mid / post composition).
    let end_len = "**加粗边界**".len();
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(bold_end_row), end_len, window, cx));
    cx.run_until_parked();

    let (pre_disp_len, pre_caret_x) = page.update_in(cx, |p, window, cx| {
        let disp_len = p.edit_map(cx).display_len();
        let sel16 = p.selected_text_range(false, window, cx).unwrap().range;
        let caret_bounds = p.bounds_for_range(sel16, Bounds::default(), window, cx).unwrap();
        (disp_len, caret_bounds.origin.x)
    });
    assert_eq!(pre_disp_len, "加粗边界".len(), "** must stay hidden before IME starts");

    // Step 1a: Pinyin composition `nihao`
    page.update_in(cx, |p, window, cx| {
        p.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
    });
    cx.run_until_parked();
    let (mid_disp_len, mid_comp_x) = page.update_in(cx, |p, window, cx| {
        let marked16 = p.marked_text_range(window, cx).expect("marked IME range");
        let comp_bounds = p.bounds_for_range(marked16.start..marked16.start, Bounds::default(), window, cx).unwrap();
        (p.edit_map(cx).display_len(), comp_bounds.origin.x)
    });
    assert_eq!(mid_disp_len, "加粗边界nihao".len(), "** must stay hidden during IME composition");
    assert!((mid_comp_x - pre_caret_x).abs() < px(0.5), "composition anchor jumped horizontally: {pre_caret_x:?} -> {mid_comp_x:?}");

    // Step 1b: Multi-step pinyin update `nihao,ceshi` then commit `，测试`
    page.update_in(cx, |p, window, cx| {
        p.replace_and_mark_text_in_range(None, "nihao,ceshi", None, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "加粗边界nihao,ceshi".len());

    page.update_in(cx, |p, window, cx| {
        p.replace_text_in_range(None, "，测试", window, cx);
    });
    cx.run_until_parked();
    let (post_disp_len, post_commit_x) = page.update_in(cx, |p, window, cx| {
        assert!(p.marked_text_range(window, cx).is_none());
        // The caret at the end is inside the bold, and so is what is composed there.
        let comma_utf16 = "**加粗边界".encode_utf16().count();
        let comma_bounds = p.bounds_for_range(comma_utf16..comma_utf16, Bounds::default(), window, cx).unwrap();
        (p.edit_map(cx).display_len(), comma_bounds.origin.x)
    });
    assert_eq!(post_disp_len, "加粗边界，测试".len(), "** must remain hidden after IME commit");
    assert!((post_commit_x - pre_caret_x).abs() < px(0.5), "committed text shifted horizontally: {pre_caret_x:?} -> {post_commit_x:?}");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(bold_end_row).text.clone()), "**加粗边界，测试**");

    // Case 2: Leading bold boundary `|**加粗边界**` and trailing link capsule boundary `[外部链接](https://flowie.org)|`
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(bold_start_row), 0, window, cx);
        p.replace_and_mark_text_in_range(None, "qian", None, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "qian加粗边界".len());
    page.update_in(cx, |p, window, cx| p.replace_text_in_range(None, "前缀", window, cx));
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "前缀加粗边界".len());
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(bold_start_row).text.clone()), "前缀**加粗边界**");

    let link_len = "[外部链接](https://flowie.org)".len();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(link_end_row), link_len, window, cx);
        p.replace_and_mark_text_in_range(None, "hou", None, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "外部链接hou".len());
    page.update_in(cx, |p, window, cx| p.replace_text_in_range(None, "后续", window, cx));
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "外部链接后续".len());
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(link_end_row).text.clone()), "[外部链接](https://flowie.org)后续");

    // Case 3: Cross-span selection replaced by IME composition balances `**` and `*` immediately during composition.
    let cross_raw = "**加粗边界**和*斜体*";
    let sel_s = cross_raw.find("粗边界").unwrap();
    let sel_e = cross_raw.find("体*").unwrap();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(cross_row), sel_s, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = sel_s..sel_e;
        }
        p.replace_and_mark_text_in_range(None, "zhong", None, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "加zhong体".len());
    page.update_in(cx, |p, window, cx| p.replace_text_in_range(None, "中", window, cx));
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "加中体".len());
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(cross_row).text.clone()), "**加**中*体*");
}

#[gpui::test]
fn input_normalization_borrows_single_line_text_even_on_formula_rows(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let target = Target::Text(h.a);
    h.edit(cx, target, 0..0);
    let old = "公式 $x^2$ 与价格 $1,234.50 元。".repeat(128);
    let end = old.len()..old.len();
    h.page.read_with(cx, |p, cx| {
        for input in ["zhong", "中文🌱", "$", " $5 ", "\t", "\u{2028}"] {
            let clean = p.sanitize_edit_input(target, &old, &end, input, false, cx);
            assert_eq!(clean, input);
            assert_eq!(clean.as_ptr(), input.as_ptr(), "single-line input should reuse its buffer");
        }
        assert!(p.sanitize_edit_input(target, &old, &end, "", false, cx).is_empty());
    });
}

#[gpui::test]
fn input_normalization_keeps_line_break_policies(cx: &mut TestAppContext) {
    use flowie_core::BlockKind;
    let h = Harness::new(cx);
    let (quote, code) = h.session.update(cx, |s, cx| {
        let quote = s.ws.tree.create_at(h.zoomed, 2, "");
        let code = s.ws.tree.create_at(h.zoomed, 3, "");
        s.ws.tree.set_kind(quote, BlockKind::Quote);
        s.ws.tree.set_kind(code, BlockKind::Code);
        s.commit_structure(None, None, None, false, false, cx);
        (quote, code)
    });
    let raw = "a\r\nb\rc\nd";
    let lines = "a\nb\nc\nd";
    let prose = "a  b c d"; // Ordinary bullets replace CR and LF separately, including CRLF.
    for (target, old, pos, explicit, expected) in [
        (Target::Text(h.a), "正文", 0, false, prose),
        (Target::Text(h.a), "$x$", 3, false, prose),
        (Target::Text(h.a), "$x$", 1, false, lines),
        (Target::Text(h.a), "正文", 0, true, lines),
        (Target::Note(h.a), "", 0, false, lines),
        (Target::Text(quote), "", 0, false, lines),
        (Target::Text(code), "", 0, false, lines),
    ] {
        h.edit(cx, target, pos..pos);
        h.page.read_with(cx, |p, cx| assert_eq!(p.sanitize_edit_input(target, old, &(pos..pos), raw, explicit, cx), expected));
    }
}

#[gpui::test]
fn input_normalization_keeps_ime_commit_and_single_undo_on_formula_rows(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let h = Harness::new(cx);
    let old = "公式 $x^2$ 结果：";
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, old);
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.edit(cx, Target::Text(h.a), old.len()..old.len());
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                p.replace_and_mark_text_in_range(None, "zh", None, window, cx);
                p.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
                assert_eq!(p.edit_text(cx), format!("{old}zhong"));
                assert_eq!(h.session.read(cx).ws.tree.node(h.a).text, old);
                p.replace_text_in_range(None, "中🌱", window, cx);
                p.unmark_text(window, cx);
                assert!(!p.is_composing());
                assert_eq!(p.edit_text(cx), format!("{old}中🌱"));
            });
        })
        .unwrap();
    h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(h.a).text, format!("{old}中🌱")));
    h.command(cx, "edit.undo");
    h.session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(h.a).text, old));
}

#[gpui::test]
fn ime_marked_text_pauses_auto_conversions_commits_once_and_preserves_undo_redo_on_cancel(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let (target, ref_row, empty_row) = h.session.update(cx, |s, cx| {
        let target = s.ws.tree.create_at(ROOT, 2, "旧标题");
        let ref_row = s.ws.tree.create_at(ROOT, 3, &format!("[旧标题](flowie:{target})"));
        let empty_row = s.ws.tree.create_at(ROOT, 4, "");
        s.commit_structure(None, None, None, false, false, cx);
        // Create an undo + redo branch before IME starts so cancel proves redo stays intact.
        s.ws.tree.set_text(target, "旧标题!");
        s.ws.commit_typing(target, Some(flowie_core::Caret::text(target, 9)), Some(flowie_core::Caret::text(target, 10)));
        s.ws.history.seal();
        s.undo(cx);
        (target, ref_row, empty_row)
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));
    cx.run_until_parked();

    let page = h.page.clone();

    // 1. Marked text pauses backlink label sync, Tree/History mutation, and inline trigger conversion,
    //    and canceling via setMarkedText("") / Escape / Cmd+Z restores state without touching undo/redo.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                let rev_before = h.session.read(cx).ws.tree.revision();
                let target_len = "旧标题".len();
                p.start_edit(Target::Text(target), target_len, window, cx);
                p.replace_and_mark_text_in_range(None, "xin", None, window, cx);
                assert!(p.is_composing());
                assert_eq!(p.edit_text(cx), "旧标题xin");
                assert_eq!(h.session.read(cx).ws.tree.node(target).text, "旧标题");
                assert_eq!(h.session.read(cx).ws.tree.node(ref_row).text, format!("[旧标题](flowie:{target})"));
                assert_eq!(h.session.read(cx).ws.tree.revision(), rev_before);
                assert!(h.session.read(cx).ws.history.can_redo(), "marked text must not clear redo stack");

                // Commands during marked text must not mutate text or drop marked range.
                p.handle_command(&CommandId::new("edit.backspace"), &json!({}), window, cx).unwrap();
                p.handle_command(&CommandId::new("edit.newline"), &json!({}), window, cx).unwrap();
                p.handle_command(&CommandId::new("format.wrap"), &json!({"open":"**","close":"**"}), window, cx).unwrap();
                assert_eq!(p.edit_text(cx), "旧标题xin");
                assert!(p.is_composing());

                // Cancel via Escape keeps edit mode, restores caret, preserves tree & redo.
                p.handle_command(&CommandId::new("search.escape"), &json!({}), window, cx).unwrap();
                assert!(!p.is_composing());
                assert_eq!(p.edit_text(cx), "旧标题");
                assert_eq!(p.edit.as_ref().unwrap().sel, target_len..target_len);
                assert_eq!(h.session.read(cx).ws.tree.revision(), rev_before);
                assert!(h.session.read(cx).ws.history.can_redo());

                // Cancel via Cmd+Z (edit.undo) while composing drops only composition, not prior history.
                p.replace_and_mark_text_in_range(None, "ceshi", None, window, cx);
                p.handle_command(&CommandId::new("edit.undo"), &json!({}), window, cx).unwrap();
                assert!(!p.is_composing());
                assert_eq!(p.edit_text(cx), "旧标题");
                assert_eq!(h.session.read(cx).ws.tree.revision(), rev_before);
                assert!(h.session.read(cx).ws.history.can_redo());

                // Cancel via setMarkedText("") also leaves tree & redo untouched.
                p.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
                p.replace_and_mark_text_in_range(None, "", Some(0..0), window, cx);
                assert!(!p.is_composing());
                assert_eq!(p.edit_text(cx), "旧标题");
                assert_eq!(h.session.read(cx).ws.tree.revision(), rev_before);
                assert!(h.session.read(cx).ws.history.can_redo());

                // Commit updates Tree & backlink ONCE, and one Undo reverts the whole phrase.
                p.replace_and_mark_text_in_range(None, "xin", None, window, cx);
                p.replace_text_in_range(None, "新", window, cx);
                // Trailing unmark_text after replace_text_in_range must be a no-op.
                p.unmark_text(window, cx);
                assert!(!p.is_composing());
                assert_eq!(h.session.read(cx).ws.tree.node(target).text, "旧标题新");
                assert_eq!(h.session.read(cx).ws.tree.node(ref_row).text, format!("[旧标题新](flowie:{target})"));
            });
        })
        .unwrap();
    cx.run_until_parked();

    h.command(cx, "edit.undo");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(target).text.clone()), "旧标题");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(ref_row).text.clone()), format!("[旧标题](flowie:{target})"));
    h.command(cx, "edit.redo");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(target).text.clone()), "旧标题新");
    assert_eq!(h.session.read_with(cx, |s, _| s.ws.tree.node(ref_row).text.clone()), format!("[旧标题新](flowie:{target})"));

    // 2. Bracket/slash triggers pause while marked, then normalize & open ONCE on commit
    //    (both via replace_text_in_range + trailing unmark_text, and via set_marked_text + unmark_text).
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(empty_row), 0, window, cx);
                p.replace_and_mark_text_in_range(None, "【【】】", None, window, cx);
                assert!(p.inline.is_none(), "pair trigger must stay paused during marked text");
                assert_eq!(p.edit_text(cx), "【【】】");

                p.replace_text_in_range(None, "【【】】", window, cx);
                p.unmark_text(window, cx);
                assert_eq!(p.edit_text(cx), "[[]]");
                assert_eq!(p.edit.as_ref().unwrap().caret(), 2);
                assert!(matches!(p.inline.as_ref().map(|i| i.kind), Some(super::inline::InlineKind::Link)));

                // Composing inside open `[[` pauses inline query filtering until commit.
                let computes_before = p.inline_cache.borrow().computes;
                p.replace_and_mark_text_in_range(None, "ziben", None, window, cx);
                let _ = p.inline_entries(cx);
                assert_eq!(p.inline_cache.borrow().computes, computes_before, "inline query must pause while marked");
                // Canceling composition keeps `[[` link popup open.
                p.handle_command(&CommandId::new("search.escape"), &json!({}), window, cx).unwrap();
                assert!(matches!(p.inline.as_ref().map(|i| i.kind), Some(super::inline::InlineKind::Link)));
                assert_eq!(p.edit_text(cx), "[[]]");

                // Commit via unmark_text alone processes commit once (here `、` at empty line).
                p.close_inline();
                p.replace_edit_text(0..4, "", false, cx);
                p.replace_and_mark_text_in_range(None, "、", None, window, cx);
                assert!(p.inline.is_none(), "slash trigger must pause while marked");
                p.unmark_text(window, cx);
                p.unmark_text(window, cx);
                assert_eq!(p.edit_text(cx), "、");
                assert!(matches!(p.inline.as_ref().map(|i| i.kind), Some(super::inline::InlineKind::Slash('、'))));
            });
        })
        .unwrap();
}

#[gpui::test]
fn ime_composition_at_formatting_math_link_and_punctuation_boundaries_keeps_chars_and_layout_steady(cx: &mut TestAppContext) {
    use flowie_ui::text::editor::EditLayout;
    use gpui::{px, size, Bounds, EntityInputHandler as _};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, row_a, row_math, row_b, empty_id, concept) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "page");
        let concept = s.ws.tree.create_at(ROOT, 1, "概念");
        let row_a = s.ws.tree.create_at(zoomed, 0, "**加粗**");
        let row_math = s.ws.tree.create_at(zoomed, 1, "$x^2$");
        let row_b = s.ws.tree.create_at(zoomed, 2, &format!("[概念](flowie:{concept})"));
        let empty_id = s.ws.tree.create_at(zoomed, 3, "");
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, row_a, row_math, row_b, empty_id, concept)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // 1. At `**加粗**|`: markers stay folded throughout marked text (no fold jump),
    //    and Chinese punctuation `，测试` commits cleanly without exposing asterisks.
    let bold_end = "**加粗**".len();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(row_a), bold_end, window, cx);
        // The row's end is inside the bold; the Bold command steps out of it.
        p.wrap("**", "**", cx);
        assert_eq!(p.edit.as_ref().unwrap().sel, bold_end..bold_end);
    });
    cx.run_until_parked();

    let x_before_ime = page.read_with(cx, |p, cx| {
        let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
        let map = p.edit_map(cx);
        assert_eq!(map.to_display(bold_end), "加粗".len(), "** markers stay hidden before IME");
        layout.position_for_raw(bold_end, &map).unwrap().0.x
    });

    page.update_in(cx, |p, window, cx| {
        p.replace_and_mark_text_in_range(None, "nihao", Some(2..2), window, cx);
        assert_eq!(p.edit.as_ref().unwrap().sel, (bold_end + 2)..(bold_end + 2));
        assert_eq!(p.edit.as_ref().unwrap().marked, Some(bold_end..(bold_end + 5)));
    });
    cx.run_until_parked();

    let x_during_ime = page.read_with(cx, |p, cx| {
        let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
        let map = p.edit_map(cx);
        assert_eq!(map.to_display(bold_end), "加粗".len(), "** markers stay hidden while composing");
        layout.position_for_raw(bold_end, &map).unwrap().0.x
    });
    assert_eq!(x_before_ime, x_during_ime, "bold boundary must not jump horizontally during composition");

    page.update_in(cx, |p, window, cx| {
        p.replace_text_in_range(None, "，测试", window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_text(cx), "**加粗**，测试");
        assert!(p.edit.as_ref().unwrap().marked.is_none());
        let map = p.edit_map(cx);
        assert_eq!(map.to_display(bold_end), "加粗".len(), "markers stay folded after commit");
    });

    // 2. The rendered formula stays atomic before, during and after composition.
    //    Its trailing edge must not move when the preedit appears or commits.
    let math_edge = |p: &NodePage, cx: &gpui::App| {
        let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
        assert!(matches!(layout, EditLayout::Segmented(_)), "formula must never unfold to source text");
        layout.position_for_raw("$x^2$".len(), &p.edit_map(cx)).unwrap().0.x
    };
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row_math), "$x^2$".len(), window, cx));
    cx.run_until_parked();
    let edge_before = page.read_with(cx, math_edge);

    page.update_in(cx, |p, window, cx| {
        p.replace_and_mark_text_in_range(None, "zhongwen", None, window, cx);
        let b = p.bounds_for_range(5..13, Bounds::default(), window, cx);
        assert!(b.is_some());
    });
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, math_edge), edge_before, "formula edge shifted during preedit");
    page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_text(cx), "$x^2$zhongwen");
        assert_eq!(p.edit.as_ref().unwrap().marked, Some(5..13));
        assert_eq!(p.session.read(cx).ws.tree.node(row_math).text, "$x^2$");
    });

    page.update_in(cx, |p, window, cx| {
        p.replace_text_in_range(None, "、", window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_text(cx), "$x^2$、");
        assert_eq!(math_edge(p, cx), edge_before, "formula edge shifted on commit");
        assert!(!p.is_composing());
        assert!(p.inline.is_none(), "ideographic comma after math must not falsely open slash menu");
    });

    // Append Chinese IME text after internal link `[概念](flowie:<id>)|`, plus reconversion.
    let link_end = format!("[概念](flowie:{concept})").len();
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row_b), link_end, window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        p.replace_and_mark_text_in_range(None, "jieshu", None, window, cx);
        assert!(p.bounds_for_range(link_end..(link_end + 6), Bounds::default(), window, cx).is_some());
        p.replace_text_in_range(None, "结束。", window, cx);
        assert_eq!(p.edit_text(cx), format!("[概念](flowie:{concept})结束。"));
        // Reconvert "结束" via explicit UTF-16 range and commit "结尾".
        let full_u16 = flowie_doc::utf16::to_utf16(&p.edit_text(cx), p.edit_text(cx).len());
        p.replace_and_mark_text_in_range(Some((full_u16 - 3)..(full_u16 - 1)), "jiewei", None, window, cx);
        p.replace_text_in_range(None, "结尾", window, cx);
        assert_eq!(p.edit_text(cx), format!("[概念](flowie:{concept})结尾。"));
    });
    cx.run_until_parked();

    // 3. Empty bullet `bounds_for_range` stays at left edge before re-render (no jump past placeholder space).
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(empty_id), 0, window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let origin_b = p.bounds_for_range(0..0, Bounds::default(), window, cx).unwrap();
        p.replace_and_mark_text_in_range(None, "ni", None, window, cx);
        let during_b = p.bounds_for_range(0..2, Bounds::default(), window, cx).unwrap();
        assert_eq!(during_b.origin.x, origin_b.origin.x, "empty row bounds_for_range must not jump past placeholder space");
    });
}

#[gpui::test]
fn input_bounds_use_the_painted_map_until_the_next_frame(cx: &mut TestAppContext) {
    use flowie_ui::text::editor::EditLayout;
    use gpui::{point, px, size, Bounds, EntityInputHandler, Pixels};

    fn caret(p: &mut NodePage, at: usize, window: &mut Window, cx: &mut Context<NodePage>) -> Bounds<Pixels> {
        p.bounds_for_range(at..at, Bounds::default(), window, cx).unwrap()
    }

    let measure = std::env::var_os("FLOWIE_MEASURE_INPUT_BOUNDS").is_some();
    let extra = " **标记**".repeat(if measure { 128 } else { 0 });
    let mut tree = Tree::new();
    let empty = tree.create_at(ROOT, 0, "");
    let plain = tree.create_at(ROOT, 1, &format!("**ABCD**中文{extra}\nאבג 结尾"));
    let math = tree.create_at(ROOT, 2, &format!("**ABCD**中文 $x^2$ {extra}\nאבג 结尾"));
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(800.)));
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(empty), 0, window, cx);
        assert!(p.bounds_for_range(0..0, Bounds::default(), window, cx).is_none());
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let origin = caret(p, 0, window, cx);
        p.replace_and_mark_text_in_range(None, "ni", None, window, cx);
        assert_eq!(p.edit.as_ref().unwrap().layout_raw_len, 0);
        assert_eq!(caret(p, 2, window, cx), origin, "do not advance past the placeholder space");
        p.cancel_composition(Some(window), cx);
    });

    for (row, segmented) in [(plain, false), (math, true)] {
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row), 0, window, cx));
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            let e = p.edit.as_ref().unwrap();
            assert_eq!(matches!(e.layout, Some(EditLayout::Segmented(_))), segmented);
            assert_eq!(e.layout_map.as_ref().unwrap().to_display(4), 2);
            let old = caret(p, 4, window, cx);
            assert!(old.left() > caret(p, 2, window, cx).left());
            let tail = caret(p, usize::MAX, window, cx);
            assert!(tail.top() > old.top());
            let across = p.bounds_for_range(4..usize::MAX, Bounds::default(), window, cx).unwrap();
            assert_eq!(across, old, "a multiline candidate rect stays at the first character");
            let han = p.bounds_for_range(9..10, Bounds::default(), window, cx).unwrap();
            assert_eq!(p.character_index_for_point(point(han.left() + px(0.5), han.center().y), window, cx), Some(9));

            let rtl = p.edit_text(cx).split_once('\n').unwrap().0.encode_utf16().count() + 1;
            let start = caret(p, rtl, window, cx);
            let end = caret(p, rtl + 3, window, cx);
            let rect = p.bounds_for_range(rtl..rtl + 3, Bounds::default(), window, cx).unwrap();
            assert_eq!(rect.origin, start.origin);
            assert_eq!(rect.right(), end.left().max(start.left() + px(1.)));

            if measure {
                use std::hint::black_box;
                let mut samples = [std::time::Duration::ZERO; 5];
                for sample in &mut samples {
                    let start = flowie_ui::platform::Instant::now();
                    for _ in 0..32 {
                        black_box(caret(p, 0, window, cx));
                    }
                    *sample = start.elapsed();
                }
                samples.sort_unstable();
                eprintln!("input bounds segmented={segmented}, median of five batches of 32: {:?}", samples[2]);
            }

            // A layout without a stored map still recovers it from the unchanged buffer.
            let e = p.edit.as_mut().unwrap();
            let painted = e.layout_map.take().unwrap();
            e.cached_map = None;
            assert_eq!(caret(p, 4, window, cx), old);
            assert!(p.edit.as_ref().unwrap().cached_map.is_some());
            p.edit.as_mut().unwrap().layout_map = Some(painted);

            // Without another frame, UTF-16 2 now means byte 4 in the live buffer.
            // The painted layout still hides **, so it must use display byte 2, not 4.
            p.replace_and_mark_text_in_range(None, "😀", Some(2..2), window, cx);
            assert_eq!(p.edit_map(cx).to_display(4), 4);
            assert_eq!(caret(p, 1, window, cx), old);
            assert_eq!(caret(p, 2, window, cx), old);
            assert_eq!(caret(p, usize::MAX, window, cx), tail);
            assert!(p.edit.as_ref().unwrap().cached_map.is_none());
        });
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            let e = p.edit.as_ref().unwrap();
            assert_eq!(e.layout_raw_len, p.edit_text(cx).len());
            assert_eq!(e.layout_map.as_ref().unwrap().to_display(4), 4);
            assert_eq!(caret(p, 1, window, cx), caret(p, 2, window, cx));
            p.cancel_composition(Some(window), cx);
        });
    }
}

#[gpui::test]
fn ime_plain_editor_bounds_and_hit_test_use_real_raw_len_across_hidden_markup_and_links(cx: &mut TestAppContext) {
    use flowie_ui::text::editor::EditLayout;
    use gpui::{point, px, size, Bounds, EntityInputHandler as _};

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, bold_row, link_row) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "page");
        let bold_row = s.ws.tree.create_at(zoomed, 0, "**加粗**末尾中文");
        let link_row = s.ws.tree.create_at(zoomed, 1, "[外链](https://example.com)结尾");
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, bold_row, link_row)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    for (row_id, raw) in [(bold_row, "**加粗**末尾中文"), (link_row, "[外链](https://example.com)结尾")] {
        let raw_len = raw.len();
        let u16_len = flowie_doc::utf16::to_utf16(raw, raw_len);
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(row_id), raw_len, window, cx));
        cx.run_until_parked();

        page.update_in(cx, |p, window, cx| {
            let e = p.edit.as_ref().unwrap();
            assert!(matches!(e.layout, Some(EditLayout::Plain { .. })));
            assert_eq!(e.layout_raw_len, raw_len, "Plain editor must store raw byte len, not folded display len");

            let b_prev = p.bounds_for_range((u16_len - 2)..(u16_len - 1), Bounds::default(), window, cx).unwrap();
            let b_last = p.bounds_for_range((u16_len - 1)..u16_len, Bounds::default(), window, cx).unwrap();
            let b_end = p.bounds_for_range(u16_len..u16_len, Bounds::default(), window, cx).unwrap();
            assert!(b_last.origin.x > b_prev.origin.x, "trailing multibyte char must advance past previous char");
            assert!(b_end.origin.x > b_last.origin.x, "line end must advance past last multibyte char");

            let hit_end = p.character_index_for_point(point(b_end.right() + px(24.), b_end.center().y), window, cx);
            assert_eq!(hit_end, Some(u16_len), "point past line end must map to full UTF-16 length");

            // Also verify during active IME preedit at the end of folded markup/link.
            p.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
        });
        cx.run_until_parked();

        let composed = format!("{raw}nihao");
        let comp_u16 = flowie_doc::utf16::to_utf16(&composed, composed.len());
        page.update_in(cx, |p, window, cx| {
            let e = p.edit.as_ref().unwrap();
            assert!(matches!(e.layout, Some(EditLayout::Plain { .. })));
            assert_eq!(e.layout_raw_len, composed.len());
            let b_pre_end = p.bounds_for_range(comp_u16..comp_u16, Bounds::default(), window, cx).unwrap();
            let hit_pre_end = p.character_index_for_point(point(b_pre_end.right() + px(24.), b_pre_end.center().y), window, cx);
            assert_eq!(hit_pre_end, Some(comp_u16));
            p.cancel_composition(Some(window), cx);
        });
    }
}

#[gpui::test]
fn ime_source_guard_rejects_retargeted_text_and_empty_notes(cx: &mut TestAppContext) {
    use crate::services::session::SessionEvent;
    use flowie_core::tree::Remote;
    use gpui::EntityInputHandler as _;

    for (note, event_first) in [(false, true), (true, true), (false, false), (true, false)] {
        let h = Harness::new(cx);
        let mirror = h.session.update(cx, |s, cx| {
            s.ws.tree.set_text(h.a, "同文");
            s.ws.tree.set_text(h.b, "同文");
            let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
            s.commit_structure(None, None, None, false, false, cx);
            mirror
        });
        cx.run_until_parked();
        let target = if note { Target::Note(mirror) } else { Target::Text(mirror) };
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    p.start_edit(target, 0, window, cx);
                    let end = p.edit_text(cx).len();
                    p.edit.as_mut().unwrap().sel = 0..end;
                    p.replace_and_mark_text_in_range(None, "pin", None, window, cx);
                    assert!(p.is_composing());
                });
            })
            .unwrap();
        let revision = h.session.update(cx, |s, cx| {
            let mut row = s.ws.tree.node(mirror).clone();
            row.mirror = h.b;
            s.ws.tree.apply_remote([Remote::Put(row)]);
            assert_eq!(s.ws.tree.source(mirror), h.b);
            if event_first {
                cx.emit(SessionEvent::TreeChanged { origin: None, outcome: s.ws.take_remote_outcome(), animate: false, follow: false });
            }
            s.ws.tree.revision()
        });
        if event_first {
            cx.run_until_parked();
        }
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    // Neither completion path may write the old composition to the new source.
                    if note {
                        p.unmark_text(window, cx);
                    } else {
                        p.replace_text_in_range(None, "拼", window, cx);
                    }
                    p.unmark_text(window, cx);
                    assert!(!p.is_composing());
                    for id in [h.a, h.b] {
                        let n = h.session.read(cx).ws.tree.node(id);
                        assert_eq!((n.text.as_str(), n.note.as_str()), ("同文", ""), "note={note}, event_first={event_first}");
                    }
                    assert_eq!(h.session.read(cx).ws.tree.revision(), revision);

                    // Explicitly editing the new mirror still works, including a trailing unmark.
                    p.start_edit(target, 0, window, cx);
                    p.replace_and_mark_text_in_range(None, "xin", None, window, cx);
                    p.replace_text_in_range(None, "新", window, cx);
                    p.unmark_text(window, cx);
                    assert_eq!(p.edit_text(cx), if note { "新" } else { "新同文" });
                });
            })
            .unwrap();
        h.command(cx, "edit.undo");
        h.session.read_with(cx, |s, _| {
            assert_eq!(s.ws.tree.source(mirror), h.b);
            let n = s.ws.tree.node(h.b);
            assert_eq!((n.text.as_str(), n.note.as_str()), ("同文", ""));
        });
    }
}

#[gpui::test]
fn ime_source_guard_reconciles_a_rewrite_before_commit_or_undo(cx: &mut TestAppContext) {
    use flowie_core::tree::Remote;
    use gpui::EntityInputHandler as _;

    for action in ["unmark", "empty mark", "undo", "insert"] {
        let h = Harness::new(cx);
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    p.start_edit(Target::Text(h.a), 1, window, cx);
                    p.edit.as_mut().unwrap().sel = 1..5;
                    p.replace_and_mark_text_in_range(None, "pin", None, window, cx);
                    h.session.update(cx, |s, _| {
                        let mut changed = s.ws.tree.node(h.a).clone();
                        changed.text = "😀外部".into();
                        s.ws.tree.apply_remote([Remote::Put(changed)]);
                    });
                    // The old selection starts inside the new emoji. Only an explicit insert
                    // can add confirmed text, at the clamped caret rather than over the selection.
                    match action {
                        "unmark" => p.unmark_text(window, cx),
                        "empty mark" => p.replace_and_mark_text_in_range(None, "", None, window, cx),
                        "undo" => assert!(p.handle_command(&CommandId::new("edit.undo"), &json!({}), window, cx).unwrap()),
                        _ => p.replace_text_in_range(Some(1..4), "拼", window, cx),
                    }
                    assert!(!p.is_composing());
                    assert_eq!(h.session.read(cx).history_seq(), 0, "{action} must not undo the previous step");
                    let expected = if action == "insert" { "拼😀外部" } else { "😀外部" };
                    assert_eq!(h.session.read(cx).ws.tree.node(h.a).text, expected, "{action}");
                    assert_eq!(p.edit_text(cx), expected);
                    let at = expected.find('😀').unwrap();
                    assert_eq!(p.edit.as_ref().unwrap().sel, at..at);
                    p.replace_text_in_range(None, "。", window, cx);
                    assert_eq!(p.edit_text(cx), format!("{}。😀外部", &expected[..at]));
                });
            })
            .unwrap();
    }
}

#[gpui::test]
fn ime_source_guard_distinguishes_old_marked_ranges_from_new_selections(cx: &mut TestAppContext) {
    use crate::services::session::SessionEvent;
    use flowie_core::tree::Remote;
    use gpui::EntityInputHandler as _;

    for action in ["confirm", "empty mark", "new selection", "new range"] {
        let h = Harness::new(cx);
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    p.start_edit(Target::Text(h.a), 1, window, cx);
                    p.edit.as_mut().unwrap().sel = 1..5;
                    p.replace_and_mark_text_in_range(None, "pin", None, window, cx);
                    assert_eq!(p.marked_text_range(window, cx), Some(1..4));
                });
            })
            .unwrap();
        h.session.update(cx, |s, cx| {
            let mut changed = s.ws.tree.node(h.a).clone();
            changed.text = "😀外部".into();
            s.ws.tree.apply_remote([Remote::Put(changed)]);
            cx.emit(SessionEvent::TreeChanged { origin: None, outcome: s.ws.take_remote_outcome(), animate: false, follow: false });
        });
        cx.run_until_parked();
        // Harness has processed the event but not mounted the page for its next draw.
        h.window
            .update(cx, |_, window, cx| {
                h.page.update(cx, |p, cx| {
                    assert!(!p.is_composing() && p.pending_text_input_sync);
                    let expected = match action {
                        "empty mark" => {
                            p.replace_and_mark_text_in_range(Some(1..4), "", None, window, cx);
                            "😀外部"
                        }
                        "new selection" => {
                            p.set_selected_text_range(1..4, window, cx);
                            p.replace_text_in_range(Some(1..4), "拼", window, cx);
                            "😀拼"
                        }
                        "new range" => {
                            p.replace_text_in_range(Some(2..3), "拼", window, cx);
                            "😀拼部"
                        }
                        _ => {
                            p.replace_text_in_range(Some(1..4), "拼", window, cx);
                            "拼😀外部"
                        }
                    };
                    assert_eq!(h.session.read(cx).ws.tree.node(h.a).text, expected, "{action}");
                });
            })
            .unwrap();
    }
}

#[gpui::test]
fn ime_source_guard_preserves_other_fields_and_the_first_keystroke_after_idle(cx: &mut TestAppContext) {
    use crate::services::session::SessionEvent;
    use flowie_core::tree::Remote;
    use gpui::{px, size, EntityInputHandler};

    let host = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&AppConfig::default(), host.as_ref(), cx);
    });
    let mut tree = Tree::new();
    let a = tree.create_at(ROOT, 0, "标题");
    let b = tree.create_at(ROOT, 1, "标题");
    let mirror = tree.create_mirror(a, ROOT, 2).unwrap();
    tree.take_journal();
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();

    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(mirror), 0, window, cx);
        p.replace_and_mark_text_in_range(None, "xin", None, window, cx);
    });
    session.update(cx, |s, cx| {
        s.ws.tree.set_note(a, "备注");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.is_composing());
        p.replace_text_in_range(None, "新", window, cx);
        p.move_caret(0, false, cx);
        p.replace_and_mark_text_in_range(None, "pin", None, window, cx);
    });
    session.update(cx, |s, cx| {
        let mut row = s.ws.tree.node(mirror).clone();
        row.mirror = b;
        s.ws.tree.apply_remote([Remote::Put(row)]);
        cx.emit(SessionEvent::TreeChanged { origin: None, outcome: s.ws.take_remote_outcome(), animate: false, follow: false });
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, _| assert!(!p.is_composing() && p.focus.is_focused(window)));
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    session.read_with(cx, |s, _| {
        let first = s.ws.tree.node(a);
        assert_eq!((first.text.as_str(), first.note.as_str()), ("新标题", "备注"));
        assert_eq!(s.ws.tree.node(b).text, "x标题");
    });
}

#[gpui::test]
fn ime_reconcile_external_update_drops_marked_and_stale_ranges_without_overwriting_new_text(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let (row_caret, row_sel) = h.session.update(cx, |s, cx| {
        let row_caret = s.ws.tree.create_at(h.zoomed, 2, "旧文本");
        let row_sel = s.ws.tree.create_at(h.zoomed, 3, "旧选区");
        s.commit_structure(None, None, None, false, false, cx);
        (row_caret, row_sel)
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));
    cx.run_until_parked();

    let page = h.page.clone();

    // 1. External update while composing at caret drops preedit AND marked range, restores base_sel,
    //    and subsequent IME commit inserts without overwriting the external text.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(row_caret), "旧文本".len(), window, cx);
                p.replace_and_mark_text_in_range(None, "pingyin", None, window, cx);
                assert!(p.is_composing());
                assert_eq!(p.edit.as_ref().unwrap().marked, Some(9..16));
            });
        })
        .unwrap();

    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(row_caret, "外部更新后的全新内容");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();

    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                assert!(!p.is_composing(), "external update must clear both preedit and marked");
                assert_eq!(p.marked_text_range(window, cx), None);
                assert_eq!(p.edit_text(cx), "外部更新后的全新内容");
                assert_eq!(p.edit.as_ref().unwrap().sel, 9..9, "caret must not keep stale preedit offset 16");
                p.replace_text_in_range(None, "。", window, cx);
                assert_eq!(p.edit_text(cx), "外部更。新后的全新内容");
            });
        })
        .unwrap();

    // 2. External update while composing over an initial selection collapses base_sel rather than selecting new text.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(row_sel), 0, window, cx);
                p.edit.as_mut().unwrap().sel = 0.."旧选区".len();
                p.replace_and_mark_text_in_range(None, "xuanqu", None, window, cx);
                assert!(p.is_composing());
            });
        })
        .unwrap();

    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(row_sel, "全新的外部文本");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();

    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                assert!(!p.is_composing());
                assert_eq!(p.edit.as_ref().unwrap().marked, None);
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..0, "must not leave stale 0..9 selection over external text");
                p.replace_text_in_range(None, "前-", window, cx);
                assert_eq!(p.edit_text(cx), "前-全新的外部文本");
            });
        })
        .unwrap();
}

#[gpui::test]
fn ime_page_switch_reading_mode_selection_and_empty_marked_text_protect_confirmed_text(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let row = h.a;
    let page = h.page.clone();

    // 1. Page switch (on_deactivate), reading mode, and nav/search commands must cancel uncommitted pinyin,
    //    protecting confirmed text and capturing clean view state.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(row), 0, window, cx);
                p.replace_edit_text(0.."héllo wörld".len(), "已确认", false, cx);
                let confirmed_len = "已确认".len();

                // on_deactivate
                p.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
                let state = p.capture_view_state(cx);
                assert_eq!(state.edit.as_ref().map(|s| s.selection.clone()), Some(confirmed_len..confirmed_len));
                p.on_deactivate(window, cx);
                assert!(!p.is_composing());
                assert_eq!(p.edit_text(cx), "已确认");
                assert_eq!(h.session.read(cx).ws.tree.node(row).text, "已确认");

                // Reading mode
                p.replace_and_mark_text_in_range(None, "ceshi", None, window, cx);
                p.set_reading_mode(true, cx);
                assert!(!p.is_composing());
                assert_eq!(h.session.read(cx).ws.tree.node(row).text, "已确认");
                p.set_reading_mode(false, cx);

                // Non-editing command while composing (e.g. search.find)
                p.start_edit(Target::Text(row), confirmed_len, window, cx);
                p.replace_and_mark_text_in_range(None, "weiqueren", None, window, cx);
                p.handle_command(&CommandId::new("search.find"), &json!({}), window, cx).unwrap();
                assert!(!p.is_composing());
                assert_eq!(h.session.read(cx).ws.tree.node(row).text, "已确认");

                // 2. Empty setMarkedText when NOT composing must not delete selected text or collapse caret.
                p.start_edit(Target::Text(row), confirmed_len, window, cx);
                p.edit.as_mut().unwrap().sel = 0..confirmed_len;
                p.replace_and_mark_text_in_range(None, "", Some(0..0), window, cx);
                assert_eq!(p.edit_text(cx), "已确认");
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..confirmed_len);

                // 3. Selection replacement with IME: Escape restores selection, commit replaces once, undo restores.
                p.replace_and_mark_text_in_range(None, "xin", None, window, cx);
                assert_eq!(p.edit_text(cx), "xin");
                p.handle_command(&CommandId::new("search.escape"), &json!({}), window, cx).unwrap();
                assert_eq!(p.edit_text(cx), "已确认");
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..confirmed_len);

                // Explicit empty-range setMarkedText("") during active composition must not commit marked pinyin.
                p.replace_and_mark_text_in_range(None, "xin", None, window, cx);
                p.replace_and_mark_text_in_range(Some(0..0), "", Some(0..0), window, cx);
                assert!(!p.is_composing());
                assert_eq!(h.session.read(cx).ws.tree.node(row).text, "已确认");
            });
        })
        .unwrap();
}

#[gpui::test]
fn ime_inline_confirm_and_empty_marked_text_keep_popup_and_caret_consistent(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let (target, row_link, row_new, row_empty_sel) = h.session.update(cx, |s, cx| {
        let target = s.ws.tree.create_at(ROOT, 1, "概念");
        let row_link = s.ws.tree.create_at(h.zoomed, 2, "[[概念 尾");
        let row_new = s.ws.tree.create_at(h.zoomed, 3, "[[新页 尾");
        let row_empty_sel = s.ws.tree.create_at(h.zoomed, 4, "[[old");
        s.commit_structure(None, None, None, false, false, cx);
        (target, row_link, row_new, row_empty_sel)
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));
    cx.run_until_parked();

    let page = h.page.clone();
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                // 1. inline_confirm while composing LinkNode must cancel uncommitted pinyin and preserve trailing text.
                let query_end = "[[概念".len();
                p.start_edit(Target::Text(row_link), 0, window, cx);
                p.replace_edit_text(0..2, "[[", false, cx);
                p.replace_edit_text(2..query_end, "概念", false, cx);
                assert!(p.inline.is_some());
                p.replace_and_mark_text_in_range(None, "pinyin", None, window, cx);
                assert!(p.inline_confirm(Some(0), window, cx));
                assert!(!p.is_composing());
                assert_eq!(h.session.read(cx).ws.tree.node(row_link).text, format!("[概念](flowie:{target}) 尾"));

                // 2. inline_confirm while composing LinkNewPage must cancel uncommitted pinyin and preserve trailing text.
                let new_end = "[[新页".len();
                p.start_edit(Target::Text(row_new), 0, window, cx);
                p.replace_edit_text(0..2, "[[", false, cx);
                p.replace_edit_text(2..new_end, "新页", false, cx);
                assert!(p.inline.is_some());
                p.replace_and_mark_text_in_range(None, "pinyin", None, window, cx);
                assert!(p.inline_confirm(Some(0), window, cx));
                assert!(!p.is_composing());
                let new_text = &h.session.read(cx).ws.tree.node(row_new).text;
                assert!(new_text.ends_with(" 尾") && !new_text.contains("pinyin"), "got {new_text:?}");

                // 3. Empty setMarkedText after deleting inline query must update/close popup and place caret cleanly.
                p.start_edit(Target::Text(row_empty_sel), 0, window, cx);
                p.replace_edit_text(0..2, "[[", false, cx);
                p.replace_edit_text(2.."[[old".len(), "old", false, cx);
                assert!(p.inline.is_some());
                p.edit.as_mut().unwrap().sel = 0.."[[old".len();
                p.replace_and_mark_text_in_range(None, "ni", None, window, cx);
                p.replace_and_mark_text_in_range(None, "", Some(0..0), window, cx);
                assert!(!p.is_composing());
                assert_eq!(p.edit_text(cx), "");
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..0);
                assert!(p.inline.is_none(), "inline popup must close when empty setMarkedText clears trigger");
            });
        })
        .unwrap();
}

#[gpui::test]
fn rich_wrap_and_insert_link_preserve_styles_reject_invalid_nesting_and_undo_cleanly(cx: &mut TestAppContext) {
    use gpui::{px, size};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, red_row, code_row, bold_row, link_bold_row, link_row) = session.update(cx, |s, cx| {
        let zoomed = s.ws.tree.create_at(ROOT, 0, "Rich Format Guards");
        let red_row = s.ws.tree.create_at(zoomed, 0, "see {red}hello{/} end");
        let code_row = s.ws.tree.create_at(zoomed, 1, "see `code` end");
        let bold_row = s.ws.tree.create_at(zoomed, 2, "see **hello** end");
        let link_bold_row = s.ws.tree.create_at(zoomed, 3, "see **bold** end");
        let link_row = s.ws.tree.create_at(zoomed, 4, "see [Docs](https://a.com) end");
        s.commit_structure(None, None, None, false, false, cx);
        (zoomed, red_row, code_row, bold_row, link_bold_row, link_row)
    });

    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();

    let run = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, id: &str| {
        page.update_in(cx, |p, window, cx| {
            assert!(p.handle_command(&CommandId::new(id), &serde_json::json!({}), window, cx).unwrap(), "unhandled command {id}");
        });
        cx.run_until_parked();
    };

    // 1. `see {red}hello{/} end` 10..13 bold keeps `{red}...{/}` intact around `**ell**` and undoes in one step.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(red_row), 10, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = 10..13;
        }
        p.wrap("**", "**", cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_text(cx), "see {red}h**ell**o{/} end");
        assert_eq!(p.edit.as_ref().unwrap().sel, 12..15);
    });
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(red_row).text.clone()), "see {red}hello{/} end");

    // 2. `see `code` end` 6..8 bold/link are refused as no-ops without collapsing reversed selection or dirtying tree revision.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(code_row), 6, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = 6..8;
            e.reversed = true;
        }
        let rev_before = p.session.read(cx).ws.tree.revision();
        p.wrap("**", "**", cx);
        p.insert_markdown_link(cx);
        p.link_or_edit_capsule(window, cx);
        assert_eq!(p.session.read(cx).ws.tree.revision(), rev_before);
        assert!(p.capsule_panel.is_none());
        let e = p.edit.as_ref().unwrap();
        assert_eq!(e.sel, 6..8);
        assert!(e.reversed);
    });
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(code_row).text.clone()), "see `code` end");

    // 3. `see **hello** end` 7..10 italic and bold both produce clean markers and undo cleanly.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(bold_row), 7, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = 7..10;
        }
        p.wrap("*", "*", cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_text(cx), "see **h*ell*o** end");
        assert_eq!(p.edit.as_ref().unwrap().sel, 8..11);
    });
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(bold_row).text.clone()), "see **hello** end");

    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(bold_row), 7, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = 7..10;
        }
        p.wrap("**", "**", cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert_eq!(p.edit_text(cx), "see **h**ell**o** end");
        assert_eq!(p.edit.as_ref().unwrap().sel, 9..12);
    });
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(bold_row).text.clone()), "see **hello** end");

    // 4. `see **bold** end` 6..10 insert link keeps bold outside and selects `https://`, undoing in one step.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(link_bold_row), 6, window, cx);
        if let Some(e) = p.edit.as_mut() {
            e.sel = 6..10;
        }
        p.insert_markdown_link(cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let text = p.edit_text(cx);
        assert_eq!(text, "see **[bold](https://)** end");
        assert_eq!(&text[p.edit.as_ref().unwrap().sel.clone()], "https://");
    });
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(link_bold_row).text.clone()), "see **bold** end");

    // 5. `see [Docs](https://a.com) end` 0..7 reversed & 6..8 refuse nesting/splitting without losing selection or URL.
    for (sel, reversed) in [(0..7, true), (6..8, false)] {
        page.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(link_row), sel.start, window, cx);
            if let Some(e) = p.edit.as_mut() {
                e.sel = sel.clone();
                e.reversed = reversed;
            }
            let rev_before = p.session.read(cx).ws.tree.revision();
            p.insert_markdown_link(cx);
            p.link_or_edit_capsule(window, cx);
            p.wrap("**", "**", cx);
            assert_eq!(p.session.read(cx).ws.tree.revision(), rev_before);
            assert!(p.capsule_panel.is_none());
            let e = p.edit.as_ref().unwrap();
            assert_eq!(e.sel, sel);
            assert_eq!(e.reversed, reversed);
        });
        assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(link_row).text.clone()), "see [Docs](https://a.com) end");
    }
}

#[gpui::test]
fn rich_counterexamples_ime_empty_mark_delete_word_escape_step_split_and_bracket_links(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;

    let h = Harness::new(cx);
    let (
        r_ime_a,
        r_ime_b,
        r_ime_c,
        r_ime_d,
        r_dwl,
        r_dwl_nested,
        r_esc,
        r_esc_bold,
        r_split,
        r_split_nested,
        r_split_outside,
        r_br_plain,
        r_br_bold,
        r_br_esc,
    ) = h.session.update(cx, |s, cx| {
        let r_ime_a = s.ws.tree.create_at(h.zoomed, 2, "**a**🎉");
        let r_ime_b = s.ws.tree.create_at(h.zoomed, 3, "**a**🎉");
        let r_ime_c = s.ws.tree.create_at(h.zoomed, 4, "**b**🎉");
        let r_ime_d = s.ws.tree.create_at(h.zoomed, 5, "**a**");
        let r_dwl = s.ws.tree.create_at(h.zoomed, 6, "{red}a{/} **bold**");
        let r_dwl_nested = s.ws.tree.create_at(h.zoomed, 7, "{red}a **bold**{/}");
        let r_esc = s.ws.tree.create_at(h.zoomed, 8, "price \\$5");
        let r_esc_bold = s.ws.tree.create_at(h.zoomed, 9, "a **\\$5**");
        let r_split = s.ws.tree.create_at(h.zoomed, 10, "**tail**");
        let r_split_nested = s.ws.tree.create_at(h.zoomed, 11, "see **{red}bold world{/}** end");
        let r_split_outside = s.ws.tree.create_at(h.zoomed, 12, "hello **world**");
        let r_br_plain = s.ws.tree.create_at(h.zoomed, 13, "见 [示例] 文");
        let r_br_bold = s.ws.tree.create_at(h.zoomed, 14, "见 **[示例]** 文");
        let r_br_esc = s.ws.tree.create_at(h.zoomed, 15, "见 \\[示例\\] 文");
        s.commit_structure(None, None, None, false, false, cx);
        (
            r_ime_a,
            r_ime_b,
            r_ime_c,
            r_ime_d,
            r_dwl,
            r_dwl_nested,
            r_esc,
            r_esc_bold,
            r_split,
            r_split_nested,
            r_split_outside,
            r_br_plain,
            r_br_bold,
            r_br_esc,
        )
    });
    h.page.update(cx, |p, cx| p.refresh(false, cx));
    cx.run_until_parked();

    let page = h.page.clone();

    // 1. `**a**🎉` deleting `a` + empty setMarkedText + UTF16 0..0 keeps selection on valid UTF-8 boundaries and in-bounds.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(r_ime_a), 3, window, cx);
                p.handle_command(&CommandId::new("edit.backspace"), &json!({}), window, cx).unwrap();
                p.replace_and_mark_text_in_range(None, "", Some(0..0), window, cx);
                p.replace_and_mark_text_in_range(Some(0..0), "", Some(0..0), window, cx);
                let t = p.edit_text(cx);
                let sel = p.edit.as_ref().unwrap().sel.clone();
                assert_eq!(t, "🎉");
                assert_eq!(sel, 0..0);
                assert!(t.is_char_boundary(sel.start) && sel.end <= t.len());
                assert_eq!(p.selected_text_range(false, window, cx).map(|s| s.range), Some(0..0));

                p.start_edit(Target::Text(r_ime_b), 3, window, cx);
                p.replace_and_mark_text_in_range(Some(2..3), "", Some(0..0), window, cx);
                assert_eq!(p.edit_text(cx), "🎉");
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..0);
                assert_eq!(p.selected_text_range(false, window, cx).map(|s| s.range), Some(0..0));

                p.start_edit(Target::Text(r_ime_c), 2, window, cx);
                p.edit.as_mut().unwrap().sel = 2..3;
                p.replace_and_mark_text_in_range(None, "a", Some(1..1), window, cx);
                p.replace_and_mark_text_in_range(None, "", Some(0..0), window, cx);
                assert_eq!(p.edit_text(cx), "🎉");
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..0);

                p.start_edit(Target::Text(r_ime_d), 3, window, cx);
                p.replace_and_mark_text_in_range(Some(2..3), "", Some(0..0), window, cx);
                assert_eq!(p.edit_text(cx), "");
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..0);
            });
        })
        .unwrap();

    // 2. `{red}a{/} **bold**` at 12: `edit.delete_word` removes `{red}a{/} ` and lands at `**|bold**` (byte 2), not inside `**`.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(r_dwl), 12, window, cx);
                p.handle_command(&CommandId::new("edit.delete_word"), &json!({}), window, cx).unwrap();
                assert_eq!(p.edit_text(cx), "**bold**");
                assert_eq!(p.edit.as_ref().unwrap().sel, 2..2);
                p.replace_text_in_range(None, "x", window, cx);
                assert_eq!(p.edit_text(cx), "**xbold**");

                p.start_edit(Target::Text(r_dwl_nested), 9, window, cx);
                p.handle_command(&CommandId::new("edit.delete_word"), &json!({}), window, cx).unwrap();
                assert_eq!(p.edit_text(cx), "{red}**bold**{/}");
                assert_eq!(p.edit.as_ref().unwrap().sel, 7..7);
                p.replace_text_in_range(None, "x", window, cx);
                assert_eq!(p.edit_text(cx), "{red}**xbold**{/}");
            });
        })
        .unwrap();

    // 3. `price \$5` after `$` (byte 8): `edit.left` steps before `\$` (byte 6) so typing `x` does not tear the escape.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(r_esc), 8, window, cx);
                p.handle_command(&CommandId::new("edit.left"), &json!({}), window, cx).unwrap();
                assert_eq!(p.edit.as_ref().unwrap().sel, 6..6);
                p.replace_text_in_range(None, "x", window, cx);
                assert_eq!(p.edit_text(cx), "price x\\$5");

                p.start_edit(Target::Text(r_esc_bold), 6, window, cx);
                p.handle_command(&CommandId::new("edit.left"), &json!({}), window, cx).unwrap();
                // At the start of the bold, typing continues the text before it.
                assert_eq!(p.edit.as_ref().unwrap().sel, 2..2);
                p.replace_text_in_range(None, "x", window, cx);
                assert_eq!(p.edit_text(cx), "a x**\\$5**");
            });
        })
        .unwrap();

    // 4. Splitting mid-format (`**ta|il**` at 4, nested at 15) places caret inside reopened format on new bullet;
    //    splitting outside format (`hello |**world**` at 6) keeps caret outside `**world**`.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                p.start_edit(Target::Text(r_split), 4, window, cx);
                p.handle_command(&CommandId::new("edit.newline"), &json!({}), window, cx).unwrap();
                assert_eq!(p.edit.as_ref().unwrap().sel, 2..2);
                p.replace_text_in_range(None, "x", window, cx);
                assert_eq!(p.edit_text(cx), "**xil**");

                p.start_edit(Target::Text(r_split_nested), 15, window, cx);
                p.handle_command(&CommandId::new("edit.newline"), &json!({}), window, cx).unwrap();
                assert_eq!(p.edit.as_ref().unwrap().sel, 7..7);
                p.replace_text_in_range(None, "x", window, cx);
                assert_eq!(p.edit_text(cx), "**{red}x world{/}** end");

                p.start_edit(Target::Text(r_split_outside), 6, window, cx);
                p.handle_command(&CommandId::new("edit.newline"), &json!({}), window, cx).unwrap();
                assert_eq!(p.edit.as_ref().unwrap().sel, 0..0);
                p.replace_text_in_range(None, "x", window, cx);
                assert_eq!(p.edit_text(cx), "x**world**");
            });
        })
        .unwrap();

    // 5. Literal `[示例]` in plain, bold, and escaped paths refuses link insertion without losing brackets or reversed selection.
    h.window
        .update(cx, |_, window, cx| {
            page.update(cx, |p, cx| {
                for (row, expected, sel, reversed) in [
                    (r_br_plain, "见 [示例] 文", 4..12, true),
                    (r_br_bold, "见 **[示例]** 文", 6..14, true),
                    (r_br_bold, "见 **[示例]** 文", 4..16, false),
                    (r_br_esc, "见 \\[示例\\] 文", 4..14, true),
                ] {
                    p.start_edit(Target::Text(row), sel.start, window, cx);
                    if let Some(e) = p.edit.as_mut() {
                        e.sel = sel.clone();
                        e.reversed = reversed;
                    }
                    let rev_before = h.session.read(cx).ws.tree.revision();
                    p.insert_markdown_link(cx);
                    p.link_or_edit_capsule(window, cx);
                    assert_eq!(h.session.read(cx).ws.tree.revision(), rev_before);
                    assert!(p.capsule_panel.is_none());
                    assert_eq!(p.edit_text(cx), expected);
                    let e = p.edit.as_ref().unwrap();
                    assert_eq!(e.sel, sel);
                    assert_eq!(e.reversed, reversed);
                }
            });
        })
        .unwrap();
}

#[gpui::test]
fn ime_and_always_rich_combined_regression_cjk_emoji_cross_style_lifecycle_and_coords(cx: &mut TestAppContext) {
    use flowie_doc::utf16::{from_utf16, to_utf16};
    use flowie_ui::text::editor::EditLayout;
    use gpui::{point, px, size, Bounds, EntityInputHandler as _};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (zoomed, _target_page, plain_cross, seg_cross, ext_rewrite_row, focus_row, coords_plain, coords_seg) =
        session.update(cx, |s, cx| {
            let zoomed = s.ws.tree.create_at(ROOT, 0, "Combined Rich + IME Regression");
            let target_page = s.ws.tree.create_at(ROOT, 1, "内链目标");
            let plain_cross = s.ws.tree.create_at(zoomed, 0, "前缀 **加粗🎉中文** 与 *斜体🚀片段* 后缀");
            let seg_cross = s.ws.tree.create_at(zoomed, 1, "前缀 **加粗🎉中文** 与 *斜体🚀片段* #标签 后缀");
            let ext_rewrite_row = s.ws.tree.create_at(zoomed, 2, "前缀 **加粗🎉中文** 与 *斜体🚀片段* 后缀");
            let focus_row = s.ws.tree.create_at(zoomed, 3, "已确认🎉");
            let coords_plain = s.ws.tree.create_at(zoomed, 4, "**加粗🎉** *斜体* 末尾🚀中文");
            let coords_seg = s.ws.tree.create_at(
                zoomed,
                5,
                &format!("**前导** [外链🌐](https://flowie.org/long/url/path) [内链目标](flowie:{target_page}) 末尾🎉中文"),
            );
            s.commit_structure(None, None, None, false, false, cx);
            (zoomed, target_page, plain_cross, seg_cross, ext_rewrite_row, focus_row, coords_plain, coords_seg)
        });

    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, zoomed, Default::default(), cx));
    cx.simulate_resize(size(px(980.), px(720.)));
    cx.run_until_parked();

    let run = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, id: &str| {
        page.update_in(cx, |p, window, cx| {
            assert!(p.handle_command(&CommandId::new(id), &json!({}), window, cx).unwrap(), "unhandled command {id}");
        });
        cx.run_until_parked();
    };

    // 1. Reversed cross-bold/italic Chinese+emoji selection: multi-round preedit keeps markers balanced & hidden,
    //    aligns UTF-16 ranges with `inserted_range`, and cancelling restores exact reversed selection.
    let orig_plain = "前缀 **加粗🎉中文** 与 *斜体🚀片段* 后缀";
    let sel_s = orig_plain.find("🎉中文").unwrap();
    let sel_e = orig_plain.find("片段*").unwrap();

    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(plain_cross), sel_s, window, cx);
        let e = p.edit.as_mut().unwrap();
        e.sel = sel_s..sel_e;
        e.reversed = true;
    });
    cx.run_until_parked();

    let rev_before = session.read_with(cx, |s, _| s.ws.tree.revision());

    // Round 1 -> Round 2 -> Round 3 preedit, then cancel via Escape restores reversed selection.
    for (preedit_str, caret_u16, expected_rev) in [("ni", 2usize, 1u64), ("nihao✨", 7usize, 2u64), ("你好🌟世界", 2usize, 3u64)] {
        page.update_in(cx, |p, window, cx| {
            p.replace_and_mark_text_in_range(None, preedit_str, Some(caret_u16..caret_u16), window, cx);
        });
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            assert!(p.is_composing());
            let expected_raw = format!("前缀 **加粗**{preedit_str}*片段* 后缀");
            let expected_disp = format!("前缀 加粗{preedit_str}片段 后缀");
            assert_eq!(p.edit_text(cx), expected_raw);
            assert_eq!(p.edit_map(cx).display_len(), expected_disp.len(), "markers must stay hidden during preedit");

            let e = p.edit.as_ref().unwrap();
            assert!(matches!(e.layout, Some(EditLayout::Plain { .. })));
            assert_eq!(e.layout_raw_len, expected_raw.len());
            assert_eq!(e.cached_map.as_ref().map(|c| c.1), Some(expected_rev), "cached_map must track preedit_rev");

            let ins_start = "前缀 **加粗**".len();
            let ins_end = ins_start + preedit_str.len();
            assert_eq!(e.marked, Some(ins_start..ins_end));
            let expected_caret = ins_start + from_utf16(preedit_str, caret_u16);
            assert_eq!(e.sel, expected_caret..expected_caret);

            let marked_u16 = p.marked_text_range(window, cx).expect("marked UTF-16 range");
            assert_eq!(marked_u16, to_utf16(&expected_raw, ins_start)..to_utf16(&expected_raw, ins_end));
            let sel_u16 = p.selected_text_range(false, window, cx).expect("selected UTF-16 range");
            assert_eq!(sel_u16.range, to_utf16(&expected_raw, expected_caret)..to_utf16(&expected_raw, expected_caret));
            assert!(p.bounds_for_range(marked_u16, Bounds::default(), window, cx).is_some());
        });
    }
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.revision()), rev_before);

    run(&page, cx, "search.escape");
    page.update_in(cx, |p, window, cx| {
        assert!(!p.is_composing());
        assert_eq!(p.marked_text_range(window, cx), None);
        assert_eq!(p.edit_text(cx), orig_plain);
        let e = p.edit.as_ref().unwrap();
        assert_eq!(e.sel, sel_s..sel_e);
        assert!(e.reversed, "cancel must restore reversed selection direction");
        let sel_u16 = p.selected_text_range(false, window, cx).unwrap();
        assert!(sel_u16.reversed);
    });

    // 2. Multi-round composition -> commit -> duplicate `unmark_text` -> single-step Undo (`撤销一次`) & Redo.
    page.update_in(cx, |p, window, cx| {
        p.replace_and_mark_text_in_range(None, "kua", Some(3..3), window, cx);
        p.replace_and_mark_text_in_range(None, "kuageshi🎯", Some(10..10), window, cx);
        p.replace_and_mark_text_in_range(None, "跨格式🎯预编", Some(3..3), window, cx);
        p.replace_text_in_range(None, "跨格式🎯完成", window, cx);
        p.unmark_text(window, cx);
        p.unmark_text(window, cx);
        assert!(!p.is_composing());
        assert_eq!(p.marked_text_range(window, cx), None);
    });
    cx.run_until_parked();

    let committed_plain = "前缀 **加粗**跨格式🎯完成*片段* 后缀";
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(plain_cross).text.clone()), committed_plain);
    assert_eq!(page.read_with(cx, |p, cx| p.edit_map(cx).display_len()), "前缀 加粗跨格式🎯完成片段 后缀".len());

    // Single Undo restores the entire pre-IME cross-format text in one step; Redo reapplies it.
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(plain_cross).text.clone()), orig_plain);
    run(&page, cx, "edit.redo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(plain_cross).text.clone()), committed_plain);

    // Also verify Segmented cross-style row committed via `unmark_text` alone + duplicate `unmark_text` + single Undo.
    let orig_seg = "前缀 **加粗🎉中文** 与 *斜体🚀片段* #标签 后缀";
    let seg_s = orig_seg.find("🎉中文").unwrap();
    let seg_e = orig_seg.find("片段*").unwrap();
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(seg_cross), seg_s, window, cx);
        let e = p.edit.as_mut().unwrap();
        e.sel = seg_s..seg_e;
        e.reversed = true;
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_))));
        p.replace_and_mark_text_in_range(None, "fen", Some(3..3), window, cx);
        p.replace_and_mark_text_in_range(None, "分段✨确认", Some(6..6), window, cx);
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let e = p.edit.as_ref().unwrap();
        assert!(matches!(e.layout, Some(EditLayout::Segmented(_))));
        assert_eq!(e.layout_raw_len, p.edit_text(cx).len());
        p.unmark_text(window, cx);
        p.unmark_text(window, cx);
        p.unmark_text(window, cx);
        assert!(!p.is_composing());
    });
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(seg_cross).text.clone()), "前缀 **加粗**分段✨确认*片段* #标签 后缀");
    run(&page, cx, "edit.undo");
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(seg_cross).text.clone()), orig_seg);

    // 3. External rewrite during active cross-style composition drops stale preedit/marked ranges
    //    and allows continued IME typing without overwriting external text or breaking markers.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(ext_rewrite_row), sel_s, window, cx);
        let e = p.edit.as_mut().unwrap();
        e.sel = sel_s..sel_e;
        e.reversed = true;
        p.replace_and_mark_text_in_range(None, "zhongwen🎈", Some(9..9), window, cx);
        assert!(p.is_composing());
    });
    session.update(cx, |s, cx| {
        s.ws.tree.set_text(ext_rewrite_row, "外部🚀**新加粗**与*新斜体*内容");
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();

    page.update_in(cx, |p, window, cx| {
        assert!(!p.is_composing());
        assert_eq!(p.marked_text_range(window, cx), None);
        let cur = p.edit_text(cx);
        assert_eq!(cur, "外部🚀**新加粗**与*新斜体*内容");
        let sel = p.edit.as_ref().unwrap().sel.clone();
        assert!(sel.is_empty() && cur.is_char_boundary(sel.start) && sel.end <= cur.len());

        // Continue typing with IME at the reconciled caret and verify balanced rich text.
        p.replace_and_mark_text_in_range(None, "jixu", Some(4..4), window, cx);
        p.replace_text_in_range(None, "继续✨", window, cx);
        p.unmark_text(window, cx);
    });
    cx.run_until_parked();
    let after_ext_type = session.read_with(cx, |s, _| s.ws.tree.node(ext_rewrite_row).text.clone());
    assert_eq!(after_ext_type, "外部🚀**新继续✨加粗**与*新斜体*内容");
    assert_eq!(flowie_core::markup::plain_text(&after_ext_type), "外部🚀新继续✨加粗与新斜体内容");

    // 4. Focus switch while composing cancels uncommitted pinyin without leaking into either field.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(focus_row), "已确认🎉".len(), window, cx);
        p.replace_and_mark_text_in_range(None, "weishangping", Some(12..12), window, cx);
        assert!(p.is_composing());
        p.search_field.update(cx, |f, cx| f.focus(window, cx));
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        assert!(!p.is_composing(), "focus switch must cancel uncommitted composition");
        assert_eq!(p.edit_text(cx), "已确认🎉");
        let end = "已确认🎉".len();
        assert_eq!(p.edit.as_ref().unwrap().sel, end..end, "caret must return to the confirmed UTF-8 boundary");
        assert_eq!(p.session.read(cx).ws.tree.node(focus_row).text, "已确认🎉");
        assert_eq!(p.search_field.read(cx).text(), "");
    });

    // 5. Link and line-end coordinates across both Plain and Segmented layouts (idle + during preedit).
    let plain_str = "**加粗🎉** *斜体* 末尾🚀中文";
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(coords_plain), plain_str.len(), window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let e = p.edit.as_ref().unwrap();
        assert!(matches!(e.layout, Some(EditLayout::Plain { .. })));
        assert_eq!(e.layout_raw_len, plain_str.len());
        let u16_len = to_utf16(plain_str, plain_str.len());
        let b_bold_end = p.bounds_for_range(to_utf16(plain_str, 12)..to_utf16(plain_str, 12), Bounds::default(), window, cx).unwrap();
        let b_prev = p.bounds_for_range((u16_len - 2)..(u16_len - 1), Bounds::default(), window, cx).unwrap();
        let b_last = p.bounds_for_range((u16_len - 1)..u16_len, Bounds::default(), window, cx).unwrap();
        let b_end = p.bounds_for_range(u16_len..u16_len, Bounds::default(), window, cx).unwrap();
        assert!(b_prev.origin.x > b_bold_end.origin.x);
        assert!(b_last.origin.x > b_prev.origin.x);
        assert!(b_end.origin.x > b_last.origin.x);
        assert_eq!(p.character_index_for_point(point(b_end.right() + px(32.), b_end.center().y), window, cx), Some(u16_len));
    });

    let seg_str = session.read_with(cx, |s, _| s.ws.tree.node(coords_seg).text.clone());
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(coords_seg), seg_str.len(), window, cx));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let e = p.edit.as_ref().unwrap();
        assert!(matches!(e.layout, Some(EditLayout::Segmented(_))));
        assert_eq!(e.layout_raw_len, seg_str.len());

        let ext_s = seg_str.find("[外链🌐]").unwrap();
        let ext_e = seg_str.find(" [内链目标]").unwrap();
        let int_s = ext_e + 1;
        let int_e = seg_str.find(" 末尾🎉中文").unwrap();
        let u16_len = to_utf16(&seg_str, seg_str.len());

        let b_ext_s = p.bounds_for_range(to_utf16(&seg_str, ext_s)..to_utf16(&seg_str, ext_s), Bounds::default(), window, cx).unwrap();
        let b_ext_e = p.bounds_for_range(to_utf16(&seg_str, ext_e)..to_utf16(&seg_str, ext_e), Bounds::default(), window, cx).unwrap();
        let b_int_s = p.bounds_for_range(to_utf16(&seg_str, int_s)..to_utf16(&seg_str, int_s), Bounds::default(), window, cx).unwrap();
        let b_int_e = p.bounds_for_range(to_utf16(&seg_str, int_e)..to_utf16(&seg_str, int_e), Bounds::default(), window, cx).unwrap();
        let b_last = p.bounds_for_range((u16_len - 1)..u16_len, Bounds::default(), window, cx).unwrap();
        let b_end = p.bounds_for_range(u16_len..u16_len, Bounds::default(), window, cx).unwrap();

        let ext_pill_w = b_ext_e.origin.x - b_ext_s.origin.x;
        assert!(ext_pill_w > px(20.) && ext_pill_w < px(140.), "external link bounds must wrap visible pill, got {ext_pill_w:?}");
        assert!(b_int_s.origin.x >= b_ext_e.origin.x);
        assert!(b_int_e.origin.x > b_int_s.origin.x);
        assert!(b_last.origin.x > b_int_e.origin.x);
        assert!(b_end.origin.x > b_last.origin.x);
        assert_eq!(p.character_index_for_point(point(b_end.right() + px(32.), b_end.center().y), window, cx), Some(u16_len));

        p.replace_and_mark_text_in_range(None, "wei✨", Some(5..5), window, cx);
    });
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let comp = p.edit_text(cx);
        let comp_u16 = to_utf16(&comp, comp.len());
        assert_eq!(p.edit.as_ref().unwrap().layout_raw_len, comp.len());
        let b_comp_end = p.bounds_for_range(comp_u16..comp_u16, Bounds::default(), window, cx).unwrap();
        assert_eq!(p.character_index_for_point(point(b_comp_end.right() + px(32.), b_comp_end.center().y), window, cx), Some(comp_u16));
        p.cancel_composition(Some(window), cx);
    });
}

#[gpui::test]
fn paper_math_bar_covers_click_drag_arrows_preview_errors_ime_and_undo(cx: &mut TestAppContext) {
    use super::capsule::{CapsuleError, CapsuleKind};
    use super::math_bar::MathMenuAction;
    use flowie_ui::components::outline::math_bar::MathBarMetrics;
    use flowie_ui::text::editor::EditLayout;
    use gpui::{point, px, size, ClipboardItem, EntityInputHandler, Modifiers, MouseButton};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (inline_row, display_row, create_row, code_row) = session.update(cx, |s, cx| {
        let inline_row = s.ws.tree.create_at(ROOT, 0, "公式 $x^2$ 与 $unclosed");
        let display_row = s.ws.tree.create_at(ROOT, 1, "$$\\int_0^1 x\\,dx$$");
        let create_row = s.ws.tree.create_at(ROOT, 2, "推导 y^2");
        let code_row = s.ws.tree.create_at(ROOT, 3, "code $x$");
        s.ws.tree.set_kind(code_row, flowie_core::BlockKind::Code);
        s.commit_structure(None, None, None, false, false, cx);
        (inline_row, display_row, create_row, code_row)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();

    let math_bounds = |page: &Entity<NodePage>, cx: &mut gpui::VisualTestContext, raw_start: usize| {
        page.read_with(cx, |p, app| {
            let e = p.edit.as_ref().expect("editing row");
            let layout = e.layout.as_ref().expect("edit layout");
            let map = p.edit_map(app);
            let (left, lh) = layout.position_for_raw(raw_start, &map).expect("math left");
            let end = p.capsule_for_raw(e.target, raw_start, app).expect("math capsule").raw_range.end;
            let (right, _) = layout.position_for_raw(end, &map).expect("math right");
            (left, right, lh)
        })
    };

    // 1. Arrow keys passing across a formula and multi-text drag selection never open bottom bar.
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(inline_row), 0, window, cx));
    cx.run_until_parked();
    let m_start = page.read_with(cx, |p, cx| p.edit_text(cx).find("$x^2$").unwrap());
    let m_end = m_start + "$x^2$".len();
    page.update_in(cx, |p, window, cx| {
        p.right(window, cx);
        p.right(window, cx);
        p.right(window, cx);
        p.right(window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.math_bar.is_none(), "arrow traversal must never open MathBar"));

    let (left, right, lh) = math_bounds(&page, cx, m_start);
    let cy = left.y + lh * 0.5;
    // Cross-text drag selection ("式 $x^2$") keeps focus in NodePage.
    cx.simulate_mouse_down(point(left.x - px(10.), cy), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(right.x + px(4.), cy), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(point(right.x + px(4.), cy), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    page.update_in(cx, |p, window, _cx| {
        assert!(p.math_bar.is_none(), "cross-text multi-selection must not steal focus");
        assert!(p.focus.is_focused(window));
    });

    // Drag-selecting ONLY the complete math capsule opens MathBar on release.
    cx.simulate_mouse_down(point(left.x - px(1.), cy), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(right.x + px(1.), cy), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(point(right.x + px(1.), cy), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        let bar = p.math_bar.as_ref().expect("drag-selecting whole math opens MathBar");
        assert_eq!(bar.capsule.kind, CapsuleKind::Math { source: "x^2".into(), display: false });
        assert!(matches!(p.edit.as_ref().unwrap().layout, Some(EditLayout::Segmented(_))));
    });

    // Esc restores bullet and NodePage focus; caret lands after the capsule.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.math_bar.is_none());
        assert!(p.focus.is_focused(window));
        assert_eq!(p.edit_text(cx), "公式 $x^2$ 与 $unclosed");
        assert_eq!(p.edit.as_ref().unwrap().sel, m_end..m_end);
    });

    // 2. Single left-click enters bottom bar; invalid preview preserves draft + last valid layout + concise warning.
    let m_mid = point((left.x + right.x) * 0.5, cy);
    cx.simulate_mouse_down(m_mid, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(m_mid, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let field = page.read_with(cx, |p, _| {
        let bar = p.math_bar.as_ref().expect("click opens MathBar");
        assert!(bar.last_valid.is_some());
        bar.field.clone()
    });
    let prior_layout = page.read_with(cx, |p, _| p.math_bar.as_ref().unwrap().last_valid.as_ref().unwrap().clone());

    field.update_in(cx, |f, window, cx| {
        let len = f.text().len();
        f.replace_text_in_range(Some(0..len), "a + $b", window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        let bar = p.math_bar.as_ref().expect("bar stays open on invalid preview");
        assert!(bar.live_warning.is_some());
        assert!(std::sync::Arc::ptr_eq(bar.live_layout.as_ref().unwrap(), &prior_layout));
    });
    // Click outside & scroll must never drop invalid draft!
    cx.simulate_mouse_down(point(px(24.), px(24.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(point(px(24.), px(24.)), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let bar = p.math_bar.as_ref().expect("click outside keeps invalid draft");
        assert_eq!(bar.field.read(cx).text(), "a + $b");
    });

    // Submitting invalid delimiter sets commit_error and keeps draft + field focused.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let bar = p.math_bar.as_ref().unwrap();
        assert_eq!(bar.commit_error.as_ref().map(|e| e.0), Some(CapsuleError::InvalidFormulaDelimiter { display: false }));
        assert_eq!(bar.field.read(cx).text(), "a + $b");
    });

    // 3. Chinese IME composition inside MathBar: Enter during composition must not commit,
    // and committing `\text{你好}` updates in ONE undo step.
    field.update_in(cx, |f, window, cx| {
        f.set_text("\\text{", false, cx);
        f.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
        assert!(f.is_composing());
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.read_with(cx, |p, _| assert!(p.math_bar.is_some(), "Enter during IME must not close bar"));
    field.update_in(cx, |f, window, cx| {
        f.replace_text_in_range(None, "你好", window, cx);
        let end = f.text().len();
        f.replace_text_in_range(Some(end..end), "}", window, cx);
        assert!(!f.is_composing());
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.math_bar.is_none());
        assert!(p.focus.is_focused(window));
        assert_eq!(p.edit_text(cx), "公式 $\\text{你好}$ 与 $unclosed");
    });
    session.update(cx, |s, cx| s.undo(cx));
    session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(inline_row).text, "公式 $x^2$ 与 $unclosed"));

    // 4. Right-click opens math context menu (`Unwrap` strips delimiters in one undo step).
    cx.simulate_mouse_down(m_mid, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(m_mid, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |p, _| {
        assert!(p.math_menu.is_some(), "right click on math opens context menu");
        assert!(p.math_bar.is_none());
    });
    page.update_in(cx, |p, window, cx| p.run_math_menu_action(MathMenuAction::Unwrap, window, cx));
    cx.run_until_parked();
    session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(inline_row).text, "公式 x^2 与 $unclosed"));
    session.update(cx, |s, cx| s.undo(cx));
    session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(inline_row).text, "公式 $x^2$ 与 $unclosed"));

    // 5. Alt-click selects display math; Enter opens MathBar; long formula & narrow window 320x320 stay bounded.
    cx.simulate_resize(size(px(320.), px(320.)));
    page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(display_row), 0, window, cx));
    cx.run_until_parked();
    let (dl, dr, dlh) = math_bounds(&page, cx, 0);
    let d_pt = point((dl.x + dr.x) * 0.5, dl.y + dlh * 0.5);
    cx.simulate_mouse_down(d_pt, MouseButton::Left, Modifiers::alt());
    cx.simulate_mouse_up(d_pt, MouseButton::Left, Modifiers::alt());
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.math_bar.is_none());
        assert_eq!(p.edit.as_ref().unwrap().sel, 0.."$$\\int_0^1 x\\,dx$$".len());
        p.newline(window, cx);
    });
    cx.run_until_parked();
    let d_field = page.read_with(cx, |p, _| {
        let bar = p.math_bar.as_ref().expect("Enter on selected math opens MathBar");
        assert!(bar.display);
        bar.field.clone()
    });
    let long_src = "a_1 + a_2 + a_3 + a_4 + a_5 + \\frac{\\sum_{i=1}^n x_i}{\\sqrt{1 + x_i^2}} + \\alpha + \\beta + \\gamma";
    d_field.update_in(cx, |f, window, cx| {
        let len = f.text().len();
        f.replace_text_in_range(Some(0..len), long_src, window, cx);
    });
    cx.run_until_parked();
    let narrow = MathBarMetrics::compute(px(900.), true, px(320.), px(320.), 1.0);
    assert!(narrow.width <= px(304.));
    assert!(narrow.max_field_height <= px(112.));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(display_row).text, format!("$${long_src}$$")));

    // 6. `format.wrap("$", "$")` on selection creates new math via MathBar; Esc restores plain text cleanly.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(create_row), 0, window, cx);
        if let Some(e) = p.edit.as_mut() {
            let start = "推导 ".len();
            e.sel = start..start + "y^2".len();
        }
        p.math_or_edit_capsule(false, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(create_row).text, "推导 y^2"));

    // 7. Code block / escaped \$ / paste preserve literal `$` cleanly without hijacking to MathBar.
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(code_row), 0, window, cx);
        p.replace_text_in_range(None, "$", window, cx);
        assert!(p.math_bar.is_none(), "code block must keep `$` literal");
        p.start_edit(Target::Text(create_row), "推导 y^2".len(), window, cx);
        <_ as EntityInputHandler>::paste(&mut *p, ClipboardItem::new_string(" $5".into()), window, cx);
        assert!(p.math_bar.is_none(), "paste must keep `$5` literal");
    });
    session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(create_row).text, "推导 y^2 $5"));
}

#[gpui::test]
fn math_menu_checks_mirror_source_before_unwrapping_text_and_notes(cx: &mut TestAppContext) {
    use super::math_bar::MathMenuAction;
    use flowie_core::tree::Remote;
    use gpui::{point, px, size, Modifiers, MouseButton};

    let host = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&AppConfig::default(), host.as_ref(), cx);
    });
    let raw = "ab $x$";
    let mut tree = Tree::new();
    let a = tree.create_at(ROOT, 0, raw);
    let b = tree.create_at(ROOT, 1, raw);
    tree.set_note(a, raw);
    tree.set_note(b, raw);
    let mirror = tree.create_mirror(a, ROOT, 2).unwrap();
    let _ = tree.take_journal();
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();

    for (target, source, other) in [(Target::Text(mirror), a, b), (Target::Note(mirror), b, a)] {
        page.update_in(cx, |p, window, cx| p.start_edit(target, 0, window, cx));
        cx.run_until_parked();
        let pos = page.read_with(cx, |p, cx| {
            let layout = p.edit.as_ref().unwrap().layout.as_ref().unwrap();
            let map = p.edit_map(cx);
            let (left, height) = layout.position_for_raw(3, &map).unwrap();
            let (right, _) = layout.position_for_raw(raw.len(), &map).unwrap();
            point((left.x + right.x) * 0.5, left.y + height * 0.5)
        });
        cx.simulate_mouse_down(pos, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(pos, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            assert!(p.math_bar.is_none());
            let cap = p.math_menu.as_ref().unwrap().capsule.clone();
            assert_eq!(cap.target, target);

            // The formula, byte range and occurrence still match, but not the source.
            session.update(cx, |s, _| {
                let mut changed = s.ws.tree.node(mirror).clone();
                assert_eq!(changed.mirror, source);
                changed.mirror = other;
                s.ws.tree.apply_remote([Remote::Put(changed)]);
                assert_eq!(s.ws.tree.source(mirror), other);
            });
            p.run_math_menu_action(MathMenuAction::Unwrap, window, cx);
            assert!(p.math_menu.is_none());
            for id in [a, b] {
                let node = session.read(cx).ws.tree.node(id);
                assert_eq!(node.text, raw, "do not unwrap another source's text");
                assert_eq!(node.note, raw, "do not unwrap another source's note");
            }
            assert!(!session.read(cx).ws.history.can_undo());
        });
        cx.run_until_parked();
    }

    // A fresh menu may still edit its own note after the title changes.
    page.update_in(cx, |p, window, cx| {
        let cap = p.capsule_for_raw(Target::Note(mirror), 3, cx).unwrap();
        p.open_math_context_menu(cap, point(px(40.), px(40.)), false, cx);
        session.update(cx, |s, _| {
            let mut changed = s.ws.tree.node(a).clone();
            changed.text = "new title".into();
            s.ws.tree.apply_remote([Remote::Put(changed)]);
        });
        p.run_math_menu_action(MathMenuAction::Unwrap, window, cx);
        assert_eq!(p.edit_text(cx), "ab x");
    });
    session.update(cx, |s, cx| s.undo(cx));
    session.read_with(cx, |s, _| {
        assert!(!s.ws.history.can_undo());
        let node = s.ws.tree.node(a);
        assert_eq!((node.text.as_str(), node.note.as_str()), ("new title", raw));
    });
}

#[gpui::test]
fn math_menu_keeps_bar_drafts_when_the_mirror_source_changes(cx: &mut TestAppContext) {
    use super::math_bar::MathMenuAction;
    use flowie_core::tree::Remote;
    use gpui::EntityInputHandler as _;

    cx.update(|cx| flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx));
    let h = Harness::new(cx);
    let raw = "ab $x$";
    let mirror = h.session.update(cx, |s, cx| {
        s.ws.tree.set_note(h.a, raw);
        s.ws.tree.set_note(h.b, raw);
        let mirror = s.ws.tree.create_mirror(h.a, h.zoomed, 2).unwrap();
        s.commit_structure(None, None, None, false, false, cx);
        mirror
    });
    cx.run_until_parked();
    h.window
        .update(cx, |_, window, cx| {
            h.page.update(cx, |p, cx| {
                let target = Target::Note(mirror);
                for (action, other) in [(MathMenuAction::Unwrap, h.b), (MathMenuAction::KeepLiteralDollar, h.a)] {
                    p.start_edit(target, 0, window, cx);
                    if action == MathMenuAction::Unwrap {
                        p.open_math_bar(p.capsule_for_raw(target, 3, cx).unwrap(), window, cx);
                    } else {
                        p.replace_text_in_range(None, "$", window, cx);
                    }
                    p.replace_text_in_range(None, "9", window, cx);
                    let cap = p.math_bar.as_ref().unwrap().capsule.clone();
                    p.open_math_context_menu(cap, Default::default(), true, cx);
                    h.session.update(cx, |s, _| {
                        let mut changed = s.ws.tree.node(mirror).clone();
                        changed.mirror = other;
                        s.ws.tree.apply_remote([Remote::Put(changed)]);
                    });
                    p.run_math_menu_action(action, window, cx);
                    for id in [h.a, h.b] {
                        assert_eq!(h.session.read(cx).ws.tree.node(id).note, raw);
                    }
                    assert_eq!(p.math_bar.as_ref().unwrap().field.read(cx).text(), if other == h.b { "x9" } else { "9" });
                    p.cancel_math_bar(window, cx);
                }
            });
        })
        .unwrap();
}

#[gpui::test]
fn stale_math_bar_refuses_changed_text_but_preserves_the_draft(cx: &mut TestAppContext) {
    use gpui::{px, size, EntityInputHandler};
    let host = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&AppConfig::default(), host.as_ref(), cx);
    });
    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let (row, other) = session.update(cx, |s, cx| {
        let row = s.ws.tree.create_at(ROOT, 0, "ab $x$");
        let other = s.ws.tree.create_at(ROOT, 1, "other");
        s.commit_structure(None, None, None, false, false, cx);
        (row, other)
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(960.), px(700.)));
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let target = Target::Text(row);
        p.start_edit(target, 3, window, cx);
        p.open_math_bar(p.capsule_for_raw(target, 3, cx).unwrap(), window, cx);
        p.replace_text_in_range(None, "y", window, cx);
        // A different writer replaced the row before its session event arrived.
        // The old 3..6 is still valid UTF-8, but now addresses the middle character.
        session.update(cx, |s, _| s.ws.tree.set_text(row, "新数据"));
        assert!(p.live_math_preview(cx).is_none(), "do not hide the new text behind an old preview");
        p.commit_math_bar(window, cx);
        assert_eq!(p.edit_text(cx), "新数据", "a stale formula must not overwrite unrelated text");
        let bar = p.math_bar.as_ref().expect("keep the draft available to copy");
        assert_eq!(bar.field.read(cx).text(), "xy");
        p.open_math_context_menu(bar.capsule.clone(), gpui::point(px(20.), px(20.)), true, cx);
        p.run_math_menu_action(super::math_bar::MathMenuAction::Unwrap, window, cx);
        assert_eq!(p.edit_text(cx), "新数据");
        assert!(p.cancel_math_bar(window, cx));

        // Cancelling an insertion with a stale byte offset must not strand the caret inside an emoji.
        p.start_edit(target, 3, window, cx);
        p.replace_text_in_range(None, "$", window, cx);
        p.replace_text_in_range(None, "z", window, cx);
        session.update(cx, |s, _| s.ws.tree.set_text(row, "😀 test"));
        p.commit_math_bar(window, cx);
        assert_eq!(p.edit_text(cx), "😀 test");
        assert_eq!(p.math_bar.as_ref().unwrap().field.read(cx).text(), "z");
        p.cancel_math_bar(window, cx);
        assert!(p.edit_text(cx).is_char_boundary(p.edit.as_ref().unwrap().caret()));

        // An unrelated change in the same document is not a conflict.
        p.start_edit(target, "😀".len(), window, cx);
        p.replace_text_in_range(None, "$", window, cx);
        p.replace_text_in_range(None, "v", window, cx);
        session.update(cx, |s, _| s.ws.tree.set_text(other, "changed"));
        p.commit_math_bar(window, cx);
        assert_eq!(p.edit_text(cx), "😀$v$ test");
        assert!(p.math_bar.is_none());
    });
}

#[gpui::test]
fn paper_math_bar_direct_dollar_typing_display_switch_backspace_and_continue_writing(cx: &mut TestAppContext) {
    use super::math_bar::MathMenuAction;
    use gpui::{px, size, EntityInputHandler};

    let cfg = AppConfig::default();
    let host_plat = flowie_ui::platform::create_host();
    cx.update(|cx| {
        flowie_ui::platform::install_platform(host_plat.clone(), cx);
        crate::actions::keymap::KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
    });

    let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
    let row = session.update(cx, |s, cx| {
        let row = s.ws.tree.create_at(ROOT, 0, "设 ");
        s.commit_structure(None, None, None, false, false, cx);
        row
    });
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) =
        cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();

    // 1. Typing single `$` directly in bullet text opens MathBar without dropping burst-typed characters;
    // pressing Enter commits `$x^2$` without splitting the bullet, puts caret AFTER capsule, and continues typing!
    page.update_in(cx, |p, window, cx| {
        p.start_edit(Target::Text(row), "设 ".len(), window, cx);
        p.replace_text_in_range(None, "$", window, cx);
        // Immediate keystrokes arriving even before next paint frame must go straight into MathBar!
        p.replace_text_in_range(None, "x^2", window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let bar = p.math_bar.as_ref().expect("typing `$` opened MathBar");
        assert!(!bar.display);
        assert!(bar.is_new);
        assert_eq!(bar.field.read(cx).text(), "x^2");
        assert_eq!(bar.live_source.as_ref(), "x^2");
    });

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        assert!(p.math_bar.is_none());
        assert!(p.focus.is_focused(window));
        assert_eq!(p.edit_text(cx), "设 $x^2$");
        let after = "设 $x^2$".len();
        assert_eq!(p.edit.as_ref().unwrap().sel, after..after);
        // Continue writing normal prose immediately after capsule without reopening MathBar!
        p.replace_text_in_range(None, " 成立", window, cx);
        assert!(p.math_bar.is_none());
    });
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "设 $x^2$ 成立");

    // 2. Typing `$` then a second `$` when bar is empty switches to block `$$` formula.
    page.update_in(cx, |p, window, cx| {
        let len = p.edit_text(cx).len();
        p.start_edit(Target::Text(row), len, window, cx);
        p.replace_text_in_range(None, "$", window, cx);
        p.replace_text_in_range(None, "$", window, cx);
        p.replace_text_in_range(None, "a = b", window, cx);
    });
    cx.run_until_parked();
    page.read_with(cx, |p, cx| {
        let bar = p.math_bar.as_ref().expect("second `$` stayed open in MathBar");
        assert!(bar.display, "second `$` on empty input switches to block display math");
        assert_eq!(bar.field.read(cx).text(), "a = b");
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "设 $x^2$ 成立$$a = b$$");

    // Now let the field mount before pressing the second dollar. This dispatches
    // via GPUI rather than forwarding two updates through a still-active NodePage.
    page.update_in(cx, |p, window, cx| {
        p.replace_text_in_range(None, "$", window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("$");
    cx.run_until_parked();
    page.update_in(cx, |p, window, cx| {
        let bar = p.math_bar.as_ref().expect("formula field survives a second dollar after paint");
        assert!(bar.display && bar.field.read(cx).allow_newlines);
        assert!(bar.field.read(cx).text().is_empty(), "the mode key is not part of the source");
        assert!(bar.field.read(cx).is_focused(window));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "设 $x^2$ 成立$$a = b$$");

    // 3. Backspace on empty newly-opened MathBar exits cleanly back to bullet without leaving `$`.
    page.update_in(cx, |p, window, cx| {
        let len = p.edit_text(cx).len();
        p.start_edit(Target::Text(row), len, window, cx);
        p.replace_text_in_range(None, "$", window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("backspace");
    cx.run_until_parked();
    page.update_in(cx, |p, window, _cx| {
        assert!(p.math_bar.is_none());
        assert!(p.focus.is_focused(window));
    });
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "设 $x^2$ 成立$$a = b$$");

    // 4. Escaped `\$` and Keep-literal-`$` fallback preserve literal prices (`\$5`).
    page.update_in(cx, |p, window, cx| {
        let len = p.edit_text(cx).len();
        p.start_edit(Target::Text(row), len, window, cx);
        p.replace_text_in_range(None, " \\", window, cx);
        p.replace_text_in_range(None, "$", window, cx);
        assert!(p.math_bar.is_none(), "escaped \\$ must stay literal");
        p.replace_text_in_range(None, "5 ", window, cx);
        // Also verify context menu KeepLiteralDollar converts typed `$9` -> `\$9`.
        p.replace_text_in_range(None, "$", window, cx);
        p.replace_text_in_range(None, "9", window, cx);
        let cap = p.math_bar.as_ref().unwrap().capsule.clone();
        p.open_math_context_menu(cap, gpui::point(gpui::px(40.), gpui::px(40.)), true, cx);
        p.run_math_menu_action(MathMenuAction::KeepLiteralDollar, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "设 $x^2$ 成立$$a = b$$ \\$5 \\$9");
}

#[gpui::test]
fn row_summaries_follow_edits_folds_and_search(cx: &mut TestAppContext) {
    use flowie_core::{BlockKind, Tree};
    use flowie_ui::components::outline::SummaryCount;
    use gpui::{px, size};
    let mut tree = Tree::new();
    let page_id = NodeId(1);
    let mut node = flowie_core::Node::new(page_id, ROOT, "a0".into());
    // Long enough that the room for a summary changes how many lines it takes.
    node.text = "A heading that fills its line and then some more of it. ".repeat(12);
    tree.put(node);
    let todos: Vec<_> = (0..120)
        .map(|i| {
            let id = tree.create_at(page_id, i, "todo");
            tree.set_kind(id, BlockKind::Todo);
            id
        })
        .collect();
    tree.set_kind(todos[1], BlockKind::Bullet);
    for &id in &todos[2..] {
        tree.set_kind(id, BlockKind::Bullet);
    }
    let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
    let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
    cx.simulate_resize(size(px(700.), px(500.)));
    cx.run_until_parked();
    let summary = |cx: &mut gpui::VisualTestContext| page.read_with(cx, |p, cx| p.row_summary(page_id, 0, cx));
    assert_eq!(summary(cx), None, "one to-do is not progress");

    // Away from the heading, make it count: its height must follow before it is drawn again.
    page.update(cx, |p, cx| {
        p.list.scroll_to_end();
        cx.notify();
    });
    cx.run_until_parked();
    let height = |cx: &mut gpui::VisualTestContext| page.read_with(cx, |p, _| p.heights.item_span(super::HEAD).unwrap().1);
    let plain = height(cx);
    page.update(cx, |p, cx| {
        assert!(!p.row_on_screen(page_id));
        p.set_kind_of_ids(&todos[100..=100], BlockKind::Todo, cx);
    });
    cx.run_until_parked();
    assert_eq!(summary(cx), Some(SummaryCount::Todos { done: 0, total: 2 }));
    assert!(height(cx) > plain, "the heading wraps earlier beside its progress");
    page.update(cx, |p, cx| {
        p.list.scroll_to(gpui::ListOffset::default());
        cx.notify();
    });
    cx.run_until_parked();

    // Folded, it offers its children, and a click on them opens it.
    page.update(cx, |p, cx| p.toggle_fold(page_id, cx));
    cx.run_until_parked();
    assert_eq!(summary(cx), Some(SummaryCount::Children(120)));
    let pill = cx.debug_bounds("row-summary-1").expect("the pill is drawn");
    cx.simulate_click(pill.center(), gpui::Modifiers::default());
    cx.run_until_parked();
    assert_eq!(summary(cx), Some(SummaryCount::Todos { done: 0, total: 2 }));
    page.update_in(cx, |p, window, cx| p.search_for("todo", window, cx));
    cx.run_until_parked();
    assert_eq!(summary(cx), None, "a search shows part of a branch");
}
