//! Read projections and the shared revision/receipt contract for MCP writes.

use std::sync::OnceLock;

use flowie_core::{short_id::MIN_LOOKUP, NodeIdMap, Tree};
use uuid::Uuid;

use super::{journal, json, App, AppShell, Context, NodeId, Value, ROOT};

pub(super) const PAGE_BYTES: usize = 64 * 1024;
const MAX_ROWS: usize = 500;

/// A per-tree counter alone collides after reloading a workspace or restarting the app.
pub(super) fn revision(tree: &Tree) -> String {
    static SESSION: OnceLock<Uuid> = OnceLock::new();
    let session = SESSION.get_or_init(Uuid::new_v4).simple();
    format!("{session}:{:x}:{:x}", tree.instance_id(), tree.revision())
}

pub(super) fn check_revision(p: &Value, current: &str) -> Result<(), String> {
    if let Some(expected) = p.get("if_revision") {
        if expected.as_str() != Some(current) {
            return Err("Stale or invalid if_revision; read again from offset 0.".into());
        }
    }
    Ok(())
}

/// The field list is small, deduplicated and validated before any work on the tree.
pub(super) struct Selection {
    fields: Vec<String>,
    suffix: &'static str,
}

impl Selection {
    pub(super) fn updates(p: &Value) -> Result<Option<Self>, String> {
        p.get("fields").map(|fields| Self::parse(fields, true)).transpose()
    }

    fn read(p: &Value) -> Result<Self, String> {
        let mut selected = match p.get("fields") {
            Some(fields) => Self::parse(fields, false)?,
            None => Self { fields: vec!["text".into()], suffix: "" },
        };
        if let Some(expand) = p.get("expand") {
            if !selected.fields.iter().any(|key| key == "url") {
                return Err("expand requires the url field.".into());
            }
            selected.suffix = match expand.as_str() {
                Some("keep") => "",
                Some("all") => "?expand=all",
                Some("none") => "?expand=none",
                _ => return Err("expand must be keep, all or none.".into()),
            };
        }
        Ok(selected)
    }

    fn parse(fields: &Value, writing: bool) -> Result<Self, String> {
        let mut selected = Vec::new();
        for raw in fields.as_array().ok_or("fields must be an array of names.")? {
            let name = raw.as_str().ok_or("Expected a field name.")?;
            match name {
                "text" | "note" | "kind" | "completed" | "collapsed" => {}
                "children" | "parent" | "path" | "url" if !writing => {}
                _ => return Err(format!("Unsupported field {name:?}; id is always included.")),
            }
            if selected.iter().any(|key| key == name) {
                return Err(format!("Repeated field {name:?}."));
            }
            selected.push(name.to_string());
        }
        Ok(Self { fields: selected, suffix: "" })
    }

    /// Keep a mirror's stored identity and location. Only content comes from its source.
    /// None means a requested field alone cannot fit; callers also account for JSON escaping.
    pub(super) fn row(&self, shell: &AppShell, id: NodeId, cx: &App) -> Option<Value> {
        let tree = &shell.session.read(cx).ws.tree;
        let src = tree.content(id);
        let mut row = json!({"id":shell.compact_id(id, cx)});
        for key in &self.fields {
            row[key.as_str()] = match key.as_str() {
                "text" | "note" => {
                    let value = if key == "text" { &src.text } else { &src.note };
                    if value.len() > PAGE_BYTES {
                        return None;
                    }
                    Value::String(shell.shorten_links(value, cx))
                }
                "kind" => json!(src.kind.name()),
                "completed" => json!(src.completed),
                "collapsed" => json!(tree.node(id).collapsed),
                "children" => json!(tree.children(src.id).len()),
                "parent" => match tree.parent(id) {
                    ROOT => json!("home"),
                    parent => Value::String(shell.compact_id(parent, cx)),
                },
                "path" => Value::String(shell.path_of(id, cx)),
                "url" => Value::String(format!("flowie://node/{id}{}", self.suffix)),
                _ => unreachable!("validated selection"),
            };
        }
        Some(row)
    }
}

fn number(p: &Value, key: &str, default: usize, min: usize, max: usize) -> Result<usize, String> {
    let Some(v) = p.get(key) else { return Ok(default) };
    v.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{key} must be an integer in {min}..={max}."))
}

fn target(shell: &mut AppShell, value: &Value, cx: &mut Context<AppShell>) -> Result<NodeId, String> {
    let raw = value.as_str().ok_or("Expected a bullet id string.")?;
    if !matches!(raw, "home" | "current" | "today") && !journal::is_date(raw) {
        let token = raw.strip_prefix("id:").unwrap_or(raw);
        if !(MIN_LOOKUP..=32).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Use a unique 4–32 digit hex bullet id, home, current, today or YYYY-MM-DD.".into());
        }
        // Check before agent_existing_node resolves a virtual mirror row to its source.
        if token.len() == 32 && token.parse::<NodeId>().is_ok_and(|id| id == ROOT || id.is_virtual()) {
            return Err("Use a stored bullet id, not the root or a virtual row.".into());
        }
    }
    shell.agent_existing_node(&json!({"id":raw}), "id", cx)
}

fn roots(shell: &mut AppShell, p: &Value, cx: &mut Context<AppShell>) -> Result<Vec<NodeId>, String> {
    match (p.get("id"), p.get("ids"), p.get("query"), p.get("starred")) {
        (None, None, None, None) => Ok(vec![ROOT]),
        (Some(id), None, None, None) => Ok(vec![target(shell, id, cx)?]),
        (None, Some(ids), None, None) => {
            let ids = ids.as_array().filter(|ids| (1..=MAX_ROWS).contains(&ids.len())).ok_or("Expected 1–500 ids.")?;
            ids.iter().map(|id| target(shell, id, cx)).collect()
        }
        (None, None, Some(query), None) => {
            let sess = shell.session.read(cx);
            let query = sess.parse_query(query.as_str().ok_or("Expected a query string.")?);
            if query.is_empty() {
                return Err("Empty query.".into());
            }
            Ok(flowie_doc::find::search(&sess.ws.tree, &query))
        }
        (None, None, None, Some(Value::Bool(true))) => Ok(shell.session.read(cx).ws.tree.starred().collect()),
        _ => Err("Choose at most one of id, ids, query or starred: true.".into()),
    }
}

/// Depth-first in request order. A later root may reach deeper into an already seen
/// branch. Visit it with the larger budget without emitting the same row twice.
fn walk<'a>(tree: &'a Tree, roots: &'a [NodeId], depth: usize) -> impl Iterator<Item = NodeId> + 'a {
    let mut seen = NodeIdMap::default();
    let mut stack = vec![(roots.iter(), depth)];
    std::iter::from_fn(move || loop {
        let (siblings, depth) = stack.last_mut()?;
        let Some(&id) = siblings.next() else {
            stack.pop();
            continue;
        };
        let remaining = *depth;
        if seen.get(&id).is_some_and(|budget| *budget >= remaining) {
            continue;
        }
        let first = seen.insert(id, remaining).is_none();
        if id == ROOT || remaining > 0 {
            let children = tree.children(tree.source(id));
            if !children.is_empty() {
                stack.push((children.iter(), if id == ROOT { remaining } else { remaining - 1 }));
            }
        }
        if first && id != ROOT {
            return Some(id);
        }
    })
}

impl AppShell {
    pub(super) fn compact_id(&self, id: NodeId, cx: &App) -> String {
        let session = self.session.read(cx);
        let mut ids = session.short_ids.borrow_mut();
        ids.update(&session.ws.tree);
        ids.compact(id)
    }
}

pub(super) fn read(shell: &mut AppShell, p: &Value, cx: &mut Context<AppShell>) -> Result<String, String> {
    let outline = match p.get("format").map(Value::as_str) {
        None | Some(Some("json")) => false,
        Some(Some("outline")) => true,
        _ => return Err("format must be json or outline.".into()),
    };
    for key in p.as_object().ok_or("Expected read arguments.")?.keys() {
        match key.as_str() {
            "id" | "ids" | "depth" | "format" => {}
            "query" | "starred" | "fields" | "expand" | "limit" | "offset" | "if_revision" if !outline => {}
            _ => return Err(format!("Unexpected read option {key:?} for this format.")),
        }
    }
    if outline {
        let depth = number(p, "depth", 3, 1, 20)?;
        let ids = roots(shell, p, cx)?;
        return Ok(ids.into_iter().map(|id| shell.read_outline(id, depth, cx)).collect::<Vec<_>>().join("\n---\n\n"));
    }
    let selection = Selection::read(p)?;
    let depth = number(p, "depth", 0, 0, 20)?;
    let limit = number(p, "limit", 100, 1, MAX_ROWS)?;
    let offset = number(p, "offset", 0, 0, usize::MAX)?;
    if offset > 0 && p.get("if_revision").is_none() {
        return Err("Use if_revision from the first page with a nonzero offset.".into());
    }
    let version = revision(&shell.session.read(cx).ws.tree);
    check_revision(p, &version)?;
    let ids = roots(shell, p, cx)?;
    let session = shell.session.read(cx);
    let mut response = json!({"revision":version, "rows":[]});
    if p.get("starred").is_some() {
        response["saved_searches"] = json!(session.saved_searches);
    }
    let mut bytes = response.to_string().len();
    if bytes > PAGE_BYTES {
        return Err("The saved searches exceed the 64 KiB page limit.".into());
    }
    let mut rows = Vec::new();
    let mut hits = walk(&session.ws.tree, &ids, depth).skip(offset).peekable();
    while let Some(id) = hits.next() {
        let index = offset + rows.len();
        if rows.len() == limit {
            response["next_offset"] = json!(index);
            break;
        }
        // Reserve the exact continuation size only if another row exists.
        let trailer = if hits.peek().is_some() { format!(",\"next_offset\":{}", index + 1).len() } else { 0 };
        let row = selection.row(shell, id, cx).filter(|row| {
            bytes += row.to_string().len() + usize::from(!rows.is_empty());
            bytes + trailer <= PAGE_BYTES
        });
        let Some(row) = row else {
            if rows.is_empty() {
                return Err(format!(
                    "id:{} exceeds 64 KiB; choose fewer fields or read that id with format: outline.",
                    shell.compact_id(id, cx)
                ));
            }
            response["next_offset"] = json!(index);
            break;
        };
        rows.push(row);
    }
    response["rows"] = Value::Array(rows);
    Ok(response.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_compact_revision_distinguishes_two_trees_at_the_same_counter() {
        let a = Tree::new();
        let b = Tree::new();
        assert_eq!(a.revision(), b.revision());
        assert_ne!(revision(&a), revision(&b));
        assert!(check_revision(&json!({"if_revision":revision(&a)}), &revision(&b)).is_err());
    }
}
