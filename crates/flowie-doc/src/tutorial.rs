//! The tutorial outline's tree work, shared by the desktop and the browser: its sources
//! (`crates/flowie-app/tutorial/<locale>.md`, Markdown lists with `{{…}}` directives at the
//! end of a line) become bullets here, and a first sync asks whether the copy is untouched.
//! Placeholders such as `{{key:…}}` are platform text, filled in by the caller first.
//!
//! - `{{#name}}` names the bullet; `[label](flowie:@name)` links to it
//! - `{{mirror name}}` (alone on a bullet) becomes a mirror of that bullet
//! - `{{collapsed}}`, `{{text}}`, `{{code}}`, `{{star}}`
//! - `{{image <name>}}` makes the bullet an image bullet showing the file `image(name)`
//!   stored, with the bullet's text as its caption

use std::collections::HashMap;

use flowie_core::{io::parse_text, BlockKind, NodeId, ROOT};

use crate::Workspace;

/// The meta key holding the id of the tutorial's top bullet on this device.
pub const TUTORIAL_META: &str = "tutorial";

/// The saved search the "Finding things" lesson points at.
pub const SAVED_SEARCH: &str = "is:todo is:open";

/// A tutorial with no write later than this (ms) after it was added is untouched.
const SEEDING: u64 = 10_000;

/// Insert the tutorial `text` (placeholders filled) at `index` under Home; returns its top
/// bullet, remembered under [`TUTORIAL_META`]. `image(name)` stores a `{{image name}}`
/// picture and gives its file name; without one the bullet stays a plain bullet. Not
/// committed: the caller decides whether it is an undo step.
pub fn insert(ws: &mut Workspace, index: usize, text: &str, mut image: impl FnMut(&str) -> Option<String>) -> NodeId {
    let items = parse_text(text);
    let top = ws.tree.insert_items(ROOT, index, &items);
    let mut all: Vec<NodeId> = Vec::new();
    for &t in &top {
        all.push(t);
        all.extend(ws.tree.descendants(t));
    }
    // Pass 1: directives on each bullet.
    let mut names: HashMap<String, NodeId> = HashMap::new();
    let mut mirrors: Vec<(NodeId, String)> = Vec::new();
    for &id in &all {
        let mut node = ws.tree.node(id).clone();
        let mut text = node.text.clone();
        while let Some(start) = text.rfind("{{") {
            let Some(len) = text[start..].find("}}") else { break };
            let directive = text[start + 2..start + len].trim().to_string();
            text.replace_range(start..start + len + 2, "");
            match directive.as_str() {
                "collapsed" => node.collapsed = true,
                "text" => node.kind = BlockKind::Paragraph,
                "code" => node.kind = BlockKind::Code,
                "star" => {
                    if node.star.is_empty() {
                        let last = ws.tree.starred().last().map(|s| ws.tree.node(s).star.clone());
                        node.star = flowie_core::rank::between(last.as_deref(), None);
                    }
                }
                d => {
                    if let Some(name) = d.strip_prefix('#') {
                        names.insert(name.to_string(), id);
                    } else if let Some(name) = d.strip_prefix("mirror ") {
                        mirrors.push((id, name.trim().to_string()));
                    } else if let Some(name) = d.strip_prefix("image ") {
                        if let Some(stored) = image(name.trim()) {
                            node.kind = BlockKind::Image;
                            node.image = stored;
                        }
                    }
                }
            }
        }
        node.text = text.trim_end().to_string();
        ws.tree.put(node);
    }
    // Pass 2: links and mirrors to named bullets.
    for &id in &all {
        let text = &ws.tree.node(id).text;
        if text.contains("(flowie:@") {
            let mut text = text.clone();
            for (name, target) in &names {
                text = text.replace(&format!("(flowie:@{name})"), &format!("(flowie:{target})"));
            }
            ws.tree.set_text(id, &text);
        }
    }
    for (id, name) in mirrors {
        let Some(&src) = names.get(&name) else { continue };
        let (parent, at) = (ws.tree.parent(id), ws.tree.index_in_parent(id));
        ws.tree.delete(id);
        ws.tree.create_mirror(src, parent, at);
    }
    let root = top.first().copied().unwrap_or(ROOT);
    // The tutorial keeps random ids (its text depends on the language and the platform's
    // shortcuts); this device remembers its latest copy by id, so a first sync can tell an
    // untouched tutorial from the user's own outline.
    ws.set_meta(TUTORIAL_META, &root.to_string());
    root
}

/// Nothing in the subtree at `root` was written later than `SEEDING` after it was added.
pub fn untouched(ws: &Workspace, root: NodeId) -> bool {
    let tree = &ws.tree;
    let Some(added) = tree.record(root).map(|n| n.sync.clocks.created.wall) else { return false };
    let mut ids = tree.descendants(root);
    ids.push(root);
    ids.iter().all(|&id| tree.record(id).is_some_and(|n| n.sync.clocks.max().wall <= added + SEEDING))
}

/// The tutorial at `root`, if it is all the outline holds and nobody has touched it (see
/// [`untouched`]) and nothing is in the Trash: one a first sync may leave out.
pub fn untouched_alone(ws: &Workspace, root: NodeId) -> bool {
    ws.tree.children(ROOT) == [root] && ws.tree.trashed().is_empty() && untouched(ws, root)
}
