//! One agent write is one document transaction. Validate shapes up front;
//! references to newly created bullets are resolved in request order.
use super::selection::{check_revision, revision, Selection, PAGE_BYTES};
use crate::document::Document;
use flowie_core::{io, journal, short_id::MIN_LOOKUP, BlockKind, NodeId, ROOT};
use serde_json::{json, Value};
use std::collections::HashSet;

const MAX_BATCH: usize = 500;

fn s<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}

fn only(p: &Value, names: &[&str]) -> Result<(), String> {
    for key in p.as_object().ok_or("Expected an object.")?.keys() {
        if !names.contains(&key.as_str()) {
            return Err(format!("Unexpected field {key:?}."));
        }
    }
    Ok(())
}

fn reference(v: &Value, page: bool, keys: &HashSet<&str>) -> Result<(), String> {
    let raw = v.as_str().ok_or("Expected a bullet id string.")?;
    if let Some(key) = raw.strip_prefix('$') {
        return if keys.contains(key) { Ok(()) } else { Err(format!("No earlier op has key {key:?}.")) };
    }
    if page && (matches!(raw, "home" | "current" | "today") || journal::is_date(raw)) {
        return Ok(());
    }
    let token = raw.strip_prefix("id:").unwrap_or(raw);
    if !(MIN_LOOKUP..=32).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Use a unique 4–32 digit hex bullet id.".into());
    }
    // The general resolver would turn a virtual row into the real node it displays.
    if token.len() == 32 && token.parse::<NodeId>().is_ok_and(|id| id == ROOT || id.is_virtual()) {
        return Err("Use a stored bullet id, not Home or a virtual row.".into());
    }
    Ok(())
}

fn validate<'a>(op: &'a Value, keys: &mut HashSet<&'a str>) -> Result<(), String> {
    let name = s(op, "op").ok_or("Missing op.")?;
    let allowed: &[&str] = match name {
        "update" => &["op", "id", "text", "note", "kind", "completed", "collapsed"],
        "complete" => &["op", "id", "completed"],
        "create" => &["op", "markdown", "key", "parent", "index", "after"],
        "journal" => &["op", "markdown", "key", "date"],
        "patch" => &["op", "markdown"],
        "move" => &["op", "id", "ids", "parent", "index", "after"],
        "delete" => &["op", "id", "ids"],
        _ => return Err(format!("Unknown op {name:?}.")),
    };
    only(op, allowed)?;
    if allowed.contains(&"id") {
        match (op.get("id"), op.get("ids")) {
            (Some(id), None) => reference(id, false, keys)?,
            (None, Some(Value::Array(ids))) if (1..=MAX_BATCH).contains(&ids.len()) => {
                for id in ids {
                    reference(id, false, keys)?;
                }
            }
            _ => return Err("Expected one id, or 1–500 ids for move/delete.".into()),
        }
    }
    if name == "update" && !allowed[2..].iter().any(|key| op.get(*key).is_some()) {
        return Err("An update needs at least one field to change.".into());
    }
    for field in ["text", "note"] {
        if op.get(field).is_some() && s(op, field).is_none_or(str::is_empty) {
            return Err(format!("{field} must be a nonempty string; use a patch with find/replace to remove text."));
        }
    }
    for field in ["completed", "collapsed"] {
        if op.get(field).is_some_and(|v| !v.is_boolean()) {
            return Err(format!("{field} must be a boolean."));
        }
    }
    if op.get("kind").is_some() && matches!(s(op, "kind").and_then(BlockKind::from_name), None | Some(BlockKind::Image)) {
        return Err("Expected bullet, paragraph, h1, h2, h3, todo, numbered, quote or code.".into());
    }
    if allowed.contains(&"markdown") && s(op, "markdown").is_none_or(|md| md.trim().is_empty()) {
        return Err("Expected nonempty markdown.".into());
    }
    if op.get("date").is_some() && !s(op, "date").is_some_and(journal::is_date) {
        return Err("Expected date YYYY-MM-DD.".into());
    }
    if let Some(after) = op.get("after") {
        if op.get("parent").is_some() || op.get("index").is_some() {
            return Err("Use after without parent or index.".into());
        }
        reference(after, true, keys)?;
    } else if let Some(parent) = op.get("parent") {
        reference(parent, true, keys)?;
    } else if name == "move" {
        return Err("Move needs parent or after.".into());
    }
    if op.get("index").is_some_and(|v| v.as_u64().and_then(|n| usize::try_from(n).ok()).is_none()) {
        return Err("Expected a nonnegative integer index.".into());
    }
    if let Some(value) = op.get("key") {
        let key = value.as_str().unwrap_or_default();
        if !(1..=48).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') || !keys.insert(key)
        {
            return Err("Use a unique key of 1–48 ASCII letters, digits, _ or -.".into());
        }
    }
    Ok(())
}

pub struct Plan<'a> {
    pub ops: &'a [Value],
    pub fields: Option<Selection>,
    pub updates_only: bool,
}

/// Validate every operation, including references to earlier operations,
/// before entering either host's document transaction.
pub fn plan<'a>(p: &'a Value, ws: &flowie_doc::Workspace) -> Result<Plan<'a>, String> {
    only(p, &["ops", "if_revision", "fields"])?;
    if ws.in_transaction() {
        return Err("An edit is in progress; read again after it finishes.".into());
    }
    check_revision(p, &revision(&ws.tree))?;
    let ops = p["ops"].as_array().filter(|ops| (1..=MAX_BATCH).contains(&ops.len())).ok_or("Expected 1–500 ops.")?;
    let fields = Selection::updates(p)?;
    let updates_only = ops.iter().all(|op| s(op, "op") == Some("update"));
    if !updates_only && fields.is_some() {
        return Err("fields requires an update-only write.".into());
    }
    let mut keys = HashSet::new();
    for (i, op) in ops.iter().enumerate() {
        validate(op, &mut keys).map_err(|e| format!("op {}: {e}", i + 1))?;
    }
    Ok(Plan { ops, fields, updates_only })
}

pub struct Updates {
    pub edits: Vec<io::Item>,
    pub touched: Vec<NodeId>,
    pub completed: Vec<NodeId>,
}

#[derive(Default)]
pub struct Batch {
    pub changed: usize,
    pub keys: Vec<(String, NodeId)>,
    pub created: Vec<NodeId>,
    updated: Vec<NodeId>,
    sources: HashSet<NodeId>,
}

impl Batch {
    /// Resolve every target and expand links against the same snapshot before
    /// applying the first edit. Mirror content is shared; folds are local.
    pub fn updates(&mut self, doc: &dyn Document, ops: &[Value]) -> Result<Updates, String> {
        let mut done = Updates { edits: Vec::new(), touched: Vec::new(), completed: Vec::new() };
        for op in ops {
            let id = doc.existing(s(op, "id").ok_or("Expected an update target.")?)?;
            let tree = &doc.workspace().tree;
            let node = tree.node(id);
            let src = tree.content(id);
            if node.mirror != ROOT && node.mirror != src.id {
                return Err("The mirror source is missing.".into());
            }
            if !self.sources.insert(src.id) {
                return Err("Repeated update target or mirror source; combine fields in one update.".into());
            }
            self.updated.push(id);
            let mut edit = io::Item::default();
            if let Some(text) = s(op, "text") {
                let text = doc.expand_links(&text.replace('\n', " "))?;
                if text != src.text {
                    edit.text = text;
                }
            }
            if let Some(note) = s(op, "note") {
                let note = doc.expand_links(note)?;
                if note != src.note {
                    edit.note = note;
                }
            }
            edit.tags.kind = s(op, "kind").and_then(BlockKind::from_name).filter(|&kind| kind != src.kind);
            edit.tags.collapsed = op["collapsed"].as_bool().filter(|&c| c != node.collapsed);
            if let Some(completed) = op["completed"].as_bool().filter(|&c| c != src.completed) {
                edit.tags.done = completed;
                edit.tags.open = !completed;
                done.completed.push(id);
            }
            if edit.tags == Default::default() && edit.text.is_empty() && edit.note.is_empty() {
                continue;
            }
            edit.tags.at = Some(id.to_string());
            done.touched.push(id);
            done.edits.push(edit);
        }
        Ok(done)
    }

    pub fn receipt(&self, doc: &dyn Document, requested: usize, fields: Option<Selection>) -> String {
        let tree = &doc.workspace().tree;
        let mut out = json!({"revision":revision(tree),"requested":requested,"changed":self.changed});
        // At most 500 unescaped 48-byte keys and 32-digit ids, leaving room for the summary.
        for (key, id) in &self.keys {
            if tree.contains(*id) {
                out["keys"][key.as_str()] = Value::String(doc.compact_id(*id));
            }
        }
        let (name, ids) = if fields.is_some() {
            ("rows", &self.updated)
        } else if !self.created.is_empty() {
            ("created", &self.created)
        } else {
            return out.to_string();
        };
        out[name] = json!([]);
        let mut bytes = out.to_string().len() + format!(",\"omitted\":{}", ids.len()).len();
        let mut rows = Vec::new();
        for &id in ids {
            if !tree.contains(id) {
                continue;
            }
            let row = match &fields {
                Some(fields) => match fields.row(doc, id) {
                    Some(row) => row,
                    None => break,
                },
                None => Value::String(doc.compact_id(id)),
            };
            bytes += row.to_string().len() + usize::from(!rows.is_empty());
            if bytes > PAGE_BYTES {
                break;
            }
            rows.push(row);
        }
        if rows.len() < ids.len() {
            out["omitted"] = json!(ids.len() - rows.len());
        }
        out[name] = Value::Array(rows);
        out.to_string()
    }
}

pub fn substitute_keys(op: &Value, keys: &[(String, NodeId)]) -> Result<Value, String> {
    let resolve = |v: &Value| -> Result<Value, String> {
        match v.as_str().and_then(|s| s.strip_prefix('$')) {
            Some(key) => keys
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, id)| json!(id.to_string()))
                .ok_or_else(|| format!("no earlier op in this batch has key {key:?}")),
            None => Ok(v.clone()),
        }
    };
    let mut out = op.clone();
    for field in ["id", "parent", "after"] {
        if let Some(v) = op.get(field) {
            out[field] = resolve(v)?;
        }
    }
    if let Some(Value::Array(ids)) = op.get("ids") {
        out["ids"] = Value::Array(ids.iter().map(resolve).collect::<Result<_, _>>()?);
    }
    Ok(out)
}
