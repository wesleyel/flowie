//! `NodePage` + `DocumentSession` together in a headless `TestAppContext`: the page must stay
//! consistent with the tree when it changes underneath it (undo/redo, sync, an agent), including
//! in the window between the change and the session event reaching the page.

use flowie_core::{NodeId, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window};
use serde_json::json;

use super::{BlockSel, Edit, NodePage, Target};
use crate::command_schema::CommandId;
use crate::config::{AppConfig, ConfigStore};
use crate::pages::Page;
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

/// The 1.1.5 crash: undo the step that created the page you are zoomed into and editing in.
#[gpui::test]
fn undoing_the_zoomed_page_returns_home_without_crashing(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.edit(cx, Target::Text(h.a), 2..5);

    h.command(cx, "edit.undo");
    cx.update(|cx| Harness::query_like_menus(h.page.read(cx), h.session.read(cx), cx));
    cx.run_until_parked();

    h.page.read_with(cx, |p, cx| {
        assert_eq!(p.zoom, ROOT);
        assert!(p.edit.is_none());
        assert_eq!(h.session.read(cx).editing_node(), None);
        assert!(p.rows.iter().all(|r| r.id != h.a), "rows no longer list removed bullets");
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
            h.page.update(cx, |p, _| p.block = Some(BlockSel { anchor: h.a, head: h.b }));
        }

        cx.update(|cx| {
            h.session.update(cx, |s, cx| s.undo(cx));
            Harness::query_like_menus(h.page.read(cx), h.session.read(cx), cx);
        });
        cx.run_until_parked();
        h.page.read_with(cx, |p, _| {
            assert_eq!(p.zoom, ROOT);
            assert!(p.block.is_none() && p.edit.is_none());
        });
    }
}

/// An outside change (an agent, sync) removing selected bullets and then the zoomed page.
#[gpui::test]
fn outside_removals_clear_the_selection_and_then_the_zoom(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    h.page.update(cx, |p, _| p.block = Some(BlockSel { anchor: h.a, head: h.b }));

    h.session.update(cx, |s, cx| {
        s.ws.tree.trash(h.b);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, _| {
        assert!(p.block.is_none());
        assert_eq!(p.zoom, h.zoomed);
    });

    h.edit(cx, Target::Text(h.a), 1..1);
    h.session.update(cx, |s, cx| {
        s.ws.tree.trash(h.zoomed);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    h.page.read_with(cx, |p, cx| {
        assert_eq!(p.zoom, ROOT);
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
    let before = [h.page.clone(), other.clone()].map(|p| p.read_with(cx, |p, _| p.rows_gen));
    h.page.update(cx, |p, cx| p.show_subtree_levels(&[h.a], 1, cx));
    cx.run_until_parked();
    for (p, old) in [h.page.clone(), other].into_iter().zip(before) {
        p.read_with(cx, |p, _| {
            assert_eq!(p.rows_gen, old + 1);
            assert!(p.row_index(kids[0]).is_none() && p.row_index(kids[1]).is_some());
        });
    }
    h.command(cx, "edit.undo");
    assert!(h.page.read_with(cx, |p, _| p.row_index(kids[0]).is_some()));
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

    h.page.update(cx, |p, _| p.block = Some(BlockSel { anchor: h.a, head: h.b }));
    assert!(!h1(cx));
    h.session.update(cx, |s, _| s.ws.tree.set_kind(h.a, flowie_core::BlockKind::H1));
    assert!(!h1(cx), "only one of the two selected bullets is a heading");
    h.session.update(cx, |s, _| s.ws.tree.set_kind(h.b, flowie_core::BlockKind::H1));
    assert!(h1(cx), "a tree edit alone refreshes the cached answer");

    h.page.update(cx, |p, _| p.block = Some(BlockSel { anchor: h.a, head: h.a }));
    assert!(h1(cx));
    assert!(!red(cx));
    h.session.update(cx, |s, _| s.ws.tree.set_text(h.a, "{red}all red{/}"));
    assert!(red(cx));
    h.session.update(cx, |s, _| s.ws.tree.set_text(h.a, "{red}half{/} plain"));
    assert!(!red(cx), "partly colored text is not checked");

    // From a block selection to editing `b`: the target follows the edit.
    h.page.update(cx, |p, _| p.block = None);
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
        |cx: &mut TestAppContext| h.page.read_with(cx, |p, _| p.heights.item_span(p.display.len() + super::HEAD).map(|(top, _)| top));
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
fn editing_only_expands_the_active_markup_and_keeps_external_links_folded_until_entered(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let raw = "see **bold** and [docs](https://example.com/guide) end";
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, raw);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();

    // Caret at start: both bold markers and external link URL are folded.
    h.edit(cx, Target::Text(h.a), 0..0);
    let disp_len = h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len()));
    assert_eq!(disp_len, "see bold and docs end".len());

    // A caret right before `[` already touches the link, so its address shows.
    let link_start = raw.find("[docs]").unwrap();
    h.edit(cx, Target::Text(h.a), link_start - 1..link_start - 1);
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), "see bold and docs end".len());
    h.command(cx, "edit.right");
    assert_eq!(
        h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())),
        "see bold and [docs](https://example.com/guide) end".len()
    );

    // Moving past the end of the line folds the external link back; word-left skips the hidden URL.
    h.edit(cx, Target::Text(h.a), raw.len()..raw.len());
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), "see bold and docs end".len());
    h.command(cx, "edit.word_left"); // before "end"
    h.command(cx, "edit.word_left"); // skips folded external link to link_start
    h.page.read_with(cx, |p, _| {
        assert_eq!(p.edit.as_ref().map(|e| e.sel.clone()), Some(link_start..link_start));
    });

    // Inserting a markdown link via ⌘K selects `https://`, keeping the new link expanded for editing.
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, "read docs");
        s.commit_structure(None, None, None, false, false, cx);
    });
    h.edit(cx, Target::Text(h.a), 5..9);
    h.page.update(cx, |p, cx| p.insert_markdown_link(cx));
    h.page.read_with(cx, |p, cx| {
        let text = p.edit_text(cx);
        assert_eq!(text, "read [docs](https://)");
        assert_eq!(p.edit_map(cx).to_display(text.len()), text.len());
    });
}

#[gpui::test]
fn backspace_at_a_spans_outer_edge_deletes_visible_syntax(cx: &mut TestAppContext) {
    let h = Harness::new(cx);
    let raw = "and [docs](https://example.com) end";
    h.session.update(cx, |s, cx| {
        s.ws.tree.set_text(h.a, raw);
        s.commit_structure(None, None, None, false, false, cx);
    });
    cx.run_until_parked();
    let link_end = raw.find(" end").unwrap();
    h.edit(cx, Target::Text(h.a), link_end..link_end);
    // The caret sits on the link's outer edge, so the `)` about to be deleted is shown.
    assert_eq!(h.page.read_with(cx, |p, cx| p.edit_map(cx).to_display(raw.len())), raw.len());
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
    cx.update(|cx| crate::platform::install_platform(crate::platform::create_host(), cx));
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
            assert_eq!(p.caret(), Some(flowie_core::Caret { node: h.a, offset }));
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
    cx.update(|cx| crate::platform::install_platform(crate::platform::create_host(), cx));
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

    let mut map = flowie_editor::heights::HeightMap::default();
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
fn zoom_out_after_zoom_in_keeps_target_node_in_viewport(cx: &mut TestAppContext) {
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
    let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, wiki, Default::default(), cx));
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    cx.run_until_parked();

    // Scroll right past the Wikipedia header so item 1 (row 0) is at the top of the viewport,
    // and pick the last visible child near the bottom of the viewport.
    page.update(cx, |p, cx| {
        p.list.scroll_to(gpui::ListOffset { item_ix: super::HEAD, offset_in_item: gpui::px(0.) });
        cx.notify();
    });
    cx.run_until_parked();

    let target =
        page.read_with(cx, |p, _| kids.iter().copied().rev().find(|&id| p.row_on_screen(id)).expect("some child visible on screen"));
    assert!(page.read_with(cx, |p, _| p.row_on_screen(target)));

    // Zoom into target, then zoom back out to Wikipedia.
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.prepare_zoom(target, cx);
            p.open_zoom(target, true, window, cx);
        });
    });
    cx.run_until_parked();

    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.prepare_zoom(wiki, cx);
            p.open_zoom(wiki, true, window, cx);
        });
    });
    cx.run_until_parked();

    let on_screen = page.read_with(cx, |p, _| p.row_on_screen(target));
    let below = page.read_with(cx, |p, _| {
        let ix = p.list_item(target).unwrap();
        let b = p.list.bounds_for_item(ix);
        let view = p.list.viewport_bounds();
        (p.list.logical_scroll_top(), ix, b, view)
    });
    assert!(
        on_screen,
        "BUG confirmed: after zooming out to Wikipedia, target node dropped out of viewport (scroll_top={:?}, target_ix={}, item_bounds={:?}, viewport={:?})",
        below.0, below.1, below.2, below.3
    );
}
