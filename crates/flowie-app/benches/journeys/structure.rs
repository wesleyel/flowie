//! Exercise the same leaf from Home and inside its twelve-row article.
//! Draw one frame after the command, then check the result and history.
use super::{draw, Edit, NodePage, Target, Trace};
use flowie_app::{command_schema::CommandId, page::Page};
use flowie_core::NodeId;
use gpui::{AppContext as _, Entity, TestAppContext, WindowHandle};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub(super) struct TargetRow {
    slot: usize,
    id: NodeId,
    next: NodeId,
    label: String,
    rows: usize,
    can_undo: bool,
}

impl TargetRow {
    pub(super) fn prepare(
        cx: &mut TestAppContext,
        window: WindowHandle<NodePage>,
        page: &Entity<NodePage>,
        zoom: bool,
        header: &mut Value,
    ) -> Self {
        let (root, id) = page.read_with(cx, |p, _| (p.model.rows[1].id, p.model.rows[4].id));
        if zoom {
            // The benchmark owns the page directly. No PageHost is listening
            // for the navigation event that zoom_to would send.
            cx.update_window(window.into(), |_, w, cx| page.update(cx, |p, cx| p.open_zoom(root, false, w, cx))).unwrap();
            cx.run_until_parked();
            draw(cx, window);
        }
        page.read_with(cx, |p, cx| {
            let slot = if zoom { 2 } else { 4 };
            let rows = p.model.rows.len();
            assert_eq!(p.model.rows[slot].id, id);
            if zoom {
                assert_eq!(rows, 12);
            }
            let next = p.model.rows[slot + 1].id;
            let ws = &p.session.read(cx).ws;
            let can_undo = ws.history.can_undo();
            let label = ws.tree.node(id).text.clone();
            header["edit_row"] = json!(slot);
            header["page_rows"] = json!(rows);
            header["target_sha256"] = json!(format!("{:x}", Sha256::digest(label.as_bytes())));
            Self { slot, id, next, label, rows, can_undo }
        })
    }

    pub(super) fn round(&self, cx: &mut TestAppContext, window: WindowHandle<NodePage>, page: &Entity<NodePage>) -> Vec<Value> {
        let Self { slot: i, id, next, rows, .. } = *self;
        page.update(cx, |p, cx| p.set_edit_only(Some(Edit::new(Target::Text(id), self.label.len())), cx));
        cx.run_until_parked();
        draw(cx, window);
        assert!(page.read_with(cx, |p, _| p.row_on_screen(id)));
        let mut results = Vec::with_capacity(4);
        for (action, command) in
            [("enter", "edit.newline"), ("undo_enter", "edit.undo"), ("move_down", "outline.move_down"), ("undo_move", "edit.undo")]
        {
            let command = CommandId::new(command);
            let args = json!({});
            let mut trace = Trace::start();
            let handled = cx
                .update_window(window.into(), |_, w, cx| page.update(cx, |p, cx| p.handle_command(&command, &args, w, cx).unwrap()))
                .unwrap();
            trace.mark("apply");
            draw(cx, window);
            trace.mark("draw");
            results.push(trace.finish(action));
            assert!(handled);
            page.read_with(cx, |p, cx| {
                let page = &p.model.rows;
                let ws = &p.session.read(cx).ws;
                assert_eq!(page.len(), rows + usize::from(action == "enter"));
                assert_eq!(ws.tree.node(id).text, self.label);
                if action == "enter" {
                    let added = page[i + 1].id;
                    assert_eq!(page[i].id, id);
                    assert_eq!(page[i + 2].id, next);
                    assert_eq!(p.editing_node(), Some(added));
                    assert!(ws.tree.node(added).text.is_empty() && p.row_on_screen(added));
                } else if action == "move_down" {
                    assert_eq!((page[i].id, page[i + 1].id), (next, id));
                } else {
                    assert_eq!((page[i].id, page[i + 1].id), (id, next));
                    assert_eq!(ws.history.can_undo(), self.can_undo);
                    assert!(ws.tree.journal_is_empty());
                }
                assert!(p.row_on_screen(id));
            });
            cx.run_until_parked();
            draw(cx, window);
        }
        results
    }
}
