//! `NodePage` + `DocumentSession` together in a headless `TestAppContext`: the page must stay
//! consistent with the tree when it changes underneath it (undo/redo, sync, an agent), including
//! in the window between the change and the session event reaching the page.

use flowie_core::{NodeId, Tree, ROOT};
use flowie_doc::Workspace;
use gpui::{AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window};
use serde_json::json;

use super::{BlockSel, Edit, NodePage, Target};
use crate::commands::schema::CommandId;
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
