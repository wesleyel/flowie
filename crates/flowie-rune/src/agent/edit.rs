//! A public write is one rollback boundary and one structural undo entry.
use super::{State, images::Files};
use flowie_agent::{
    document::Document,
    write::{self, Batch, Plan},
};
use flowie_core::{BlockKind, Caret, NodeId, ROOT, io, journal, search::today};
use rune::Tx;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) fn apply(s: &mut State, method: &str, args: &Value, files: Files, tx: &mut Tx) -> Result<String, String> {
    if s.doc.ws.in_transaction() {
        return Err("The document is busy. Read it again.".into());
    }
    let mut batch = Batch::default();
    let plan = if method == "write" { Some(write::plan(args, &s.doc.ws)?) } else { None };
    let caret = s.editing.as_deref().and_then(|id| {
        let edit = s.fields.get(s.field_key.as_ref()?)?;
        Some(Caret { node: id.parse().ok()?, offset: edit.focus, in_note: s.note_mode })
    });
    let transaction = s.doc.ws.begin_manual_transaction();
    let result = match &plan {
        Some(plan) => apply_batch(s, plan, &mut batch, &files).map(|()| String::new()),
        None => attach(s, args, &files),
    };
    let changed = result.is_ok() && s.doc.ws.tree.journal_mark() != transaction.mark();
    let after = caret.filter(|c| s.doc.ws.tree.contains(c.node)).map(|mut c| {
        let node = s.doc.ws.tree.content(c.node);
        let raw = if c.in_note { &node.note } else { &node.text };
        c.offset = raw.floor_char_boundary(c.offset.min(raw.len()));
        c
    });
    let closed = s.doc.ws.finish_manual_transaction(transaction, result.is_err(), caret, after);
    debug_assert!(closed);
    let message = result?;
    if changed {
        files.record(s);
        tx.instant();
        s.refresh(true);
        // Do not steal focus from an overlay or discard an unrelated selection.
        if let (Some(old), Some(c), Some(key)) = (caret, after, &s.field_key)
            && let Some(field) = s.fields.get_mut(key)
            && field.focus != old.offset
        {
            field.set_caret(c.offset);
        }
        s.persist();
    }
    Ok(match plan {
        Some(plan) => batch.receipt(s, plan.ops.len(), plan.fields),
        None => message,
    })
}

fn apply_batch(s: &mut State, plan: &Plan<'_>, batch: &mut Batch, files: &Files) -> Result<(), String> {
    if plan.updates_only {
        let changes = batch.updates(s, plan.ops)?;
        batch.changed = changes.touched.len();
        return edits(s, &changes.edits);
    }
    for (i, op) in plan.ops.iter().enumerate() {
        let fail = |e: String| format!("op {} failed: {e}", i + 1);
        let args = write::substitute_keys(op, &batch.keys).map_err(fail)?;
        let mark = s.doc.ws.tree.journal_mark();
        let created = apply_one(s, &args, batch, files).map_err(fail)?;
        if let Some(key) = op["key"].as_str() {
            let first = created.first().copied().ok_or_else(|| fail("A key needs a new top-level bullet.".into()))?;
            batch.keys.push((key.into(), first));
        }
        if s.doc.ws.tree.journal_mark() != mark {
            batch.changed += 1;
            batch.created.extend(created);
        }
    }
    Ok(())
}

fn edits(s: &mut State, items: &[io::Item]) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    s.doc
        .ws
        .tree
        .apply_edits(items, &mut |raw| {
            raw.parse::<NodeId>().ok().filter(|id| raw.len() == 32 && !id.is_virtual()).ok_or_else(|| "Expected a stored id.".into())
        })
        .map(|_| ())
}

fn place_id(s: &mut State, raw: &str) -> Result<NodeId, String> {
    if raw == "today" || journal::is_date(raw) {
        let day = if raw == "today" { today() } else { raw.to_owned() };
        Ok(journal::ensure_day(&mut s.doc.ws.tree, &day, false))
    } else {
        s.existing(raw)
    }
}

fn place(s: &mut State, args: &Value) -> Result<(NodeId, usize), String> {
    if let Some(after) = args["after"].as_str() {
        let after = place_id(s, after)?;
        if after == ROOT {
            return Err("Cannot place a bullet after Home.".into());
        }
        let tree = &s.doc.ws.tree;
        return Ok((tree.parent(after), tree.index_in_parent(after) + 1));
    }
    let parent = place_id(s, args["parent"].as_str().unwrap_or("home"))?;
    let tree = &s.doc.ws.tree;
    let parent = tree.source(parent);
    let size = tree.children(parent).len();
    let index = args["index"].as_u64().and_then(|v| usize::try_from(v).ok()).unwrap_or(size).min(size);
    Ok((parent, index))
}

fn apply_one(s: &mut State, op: &Value, batch: &mut Batch, files: &Files) -> Result<Vec<NodeId>, String> {
    let kind = op["op"].as_str().ok_or("Missing op.")?;
    match kind {
        "update" => {
            let updates = batch.updates(s, std::slice::from_ref(op))?;
            edits(s, &updates.edits)?;
        }
        "create" | "journal" | "patch" => return markdown(s, kind, op, files),
        "complete" | "move" | "delete" => {
            let raw = op["ids"].as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(&op["id"]));
            let mut seen = HashSet::new();
            let mut ids = Vec::with_capacity(raw.len());
            for target in raw {
                let id = s.existing(target.as_str().ok_or("Expected a stored id.")?)?;
                if id == ROOT || !seen.insert(id) {
                    return Err("Invalid or repeated bullet id.".into());
                }
                ids.push(id);
            }
            if kind == "delete" {
                for id in ids {
                    if s.doc.ws.tree.contains(id) {
                        s.doc.ws.tree.trash(id);
                    }
                }
            } else if kind == "complete" {
                let mut item = io::Item::default();
                item.tags.at = Some(ids[0].to_string());
                item.tags.done = op["completed"].as_bool().unwrap_or(true);
                item.tags.open = !item.tags.done;
                edits(s, &[item])?;
            } else {
                let (parent, index) = place(s, op)?;
                for (i, id) in ids.iter().enumerate() {
                    let mut item = io::Item::default();
                    item.tags.at = Some(id.to_string());
                    if i == 0 {
                        item.tags.parent = Some(parent.to_string());
                        item.tags.index = Some(index);
                    } else {
                        item.tags.after = Some(ids[i - 1].to_string());
                    }
                    edits(s, &[item])?;
                }
                reveal(s, parent);
            }
        }
        _ => return Err(format!("Unsupported operation {kind}.")),
    }
    Ok(Vec::new())
}

fn markdown(s: &mut State, kind: &str, op: &Value, files: &Files) -> Result<Vec<NodeId>, String> {
    let text = s.expand_links(op["markdown"].as_str().ok_or("Missing markdown.")?)?;
    let editing = s.editing.as_deref().and_then(|id| id.parse().ok());
    if kind == "journal" {
        let mut items = io::parse_any(&text);
        if items.is_empty() {
            return Err("No journal entries in markdown.".into());
        }
        files.apply(s, &mut items)?;
        let date = op["date"].as_str().map(String::from).unwrap_or_else(today);
        return Ok(journal::journal_append(&mut s.doc.ws.tree, &date, &items, editing));
    }
    let mut doc = io::parse_document(&text);
    if doc.items.is_empty() {
        return Err("The document has no bullets.".into());
    }
    if (doc.mode == io::Mode::Patch) != (kind == "patch") {
        return Err("Use the patch operation with Outline MD mode: patch front matter.".into());
    }
    files.apply(s, &mut doc.items)?;
    let (parent, index) = if kind == "create" { place(s, op)? } else { (ROOT, 0) };
    // Only snapshot references that the document uses. The core resolves
    // in-document labels before falling back to the original tree.
    let mut resolved = HashMap::new();
    let mut stack: Vec<_> = doc.items.iter().collect();
    while let Some(item) = stack.pop() {
        for raw in [&item.tags.at, &item.tags.after, &item.tags.parent, &item.tags.mirror].into_iter().flatten() {
            resolved.entry(raw.clone()).or_insert_with(|| place_id(s, raw));
        }
        stack.extend(&item.children);
    }
    let mut resolve = |raw: &str| resolved.get(raw).cloned().unwrap_or_else(|| Err(format!("Unknown reference {raw:?}.")));
    let tree = &mut s.doc.ws.tree;
    if kind == "patch" {
        tree.apply_edits(&doc.items, &mut resolve)?;
        return Ok(Vec::new());
    }
    let placeholder = match tree.children(parent) {
        &[id] if editing != Some(id) && journal::is_blank_placeholder(tree, id) => Some(id),
        _ => None,
    };
    let mut inserted = tree.insert_outline(parent, index, &doc.items, &mut resolve)?;
    if let Some(id) = placeholder {
        tree.delete(id);
    }
    reveal(s, parent);
    inserted.roots.extend(inserted.anchored);
    Ok(inserted.roots)
}

fn reveal(s: &mut State, parent: NodeId) {
    if parent != ROOT && s.doc.ws.tree.node(parent).collapsed {
        s.doc.ws.tree.set_collapsed(parent, false);
    }
}

fn attach(s: &mut State, args: &Value, files: &Files) -> Result<String, String> {
    let name = files.name(s, args["path"].as_str().ok_or("Expected an image path.")?)?;
    let caption = s.expand_links(args["caption"].as_str().unwrap_or(""))?.replace('\n', " ");
    let (parent, index) = place(s, args)?;
    let tree = &mut s.doc.ws.tree;
    let id = tree.create_at(parent, index, &caption);
    let mut node = tree.node(id).clone();
    node.kind = BlockKind::Image;
    node.image = name;
    tree.put(node);
    reveal(s, parent);
    Ok(format!("Added image [id:{}]", s.sid(id)))
}
