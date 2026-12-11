//! The tutorial outline's tree work, shared by the desktop and the browser: its sources
//! (`crates/flowie-app/tutorial/<locale>.md`) are Outline MD — see `crates/outlinemd/SPEC.md` —
//! so bullets carry their identity, fold state and mirrors in `[…]` tag blocks.
//! Placeholders such as `{{key:…}}` are platform text, filled in by the caller before parsing,
//! and `{{date}}`-style template variables stay for the template pass.
//!
//! Two things are still resolved here: `[label](flowie:@name)` links (a name stands for the bullet
//! carrying `[id:name]`) and `![caption](name)` image bullets (a name stands for a bundled asset
//! the caller stores as a blob).

use std::collections::HashMap;

use flowie_core::io::Item;
use flowie_core::{io::parse_document, BlockKind, NodeId, ROOT};

use crate::Workspace;

/// The meta key holding the id of the tutorial's top bullet on this device.
pub const TUTORIAL_META: &str = "tutorial";

/// The saved search the "Finding things" lesson points at.
pub const SAVED_SEARCH: &str = "is:todo is:open";

/// A tutorial with no write later than this (ms) after it was added is untouched.
const SEEDING: u64 = 10_000;

/// Insert the tutorial `text` (placeholders filled) at `index` under Home; returns its top
/// bullet, remembered under [`TUTORIAL_META`]. `image(name)` stores the bundled picture an
/// `![caption](name)` bullet names and returns its stored file name; without one the bullet
/// keeps the name as plain text. Not committed: the caller decides whether it is an undo step.
pub fn insert(ws: &mut Workspace, index: usize, text: &str, mut image: impl FnMut(&str) -> Option<String>) -> NodeId {
    let mut doc = parse_source(text);
    for item in &mut doc.items {
        resolve_images(item, &mut image);
    }
    let mut resolve = |reference: &str| Err(format!("the tutorial references unknown bullet {reference}"));
    let out = ws.tree.insert_outline(ROOT, index, &doc.items, &mut resolve).expect("the tutorial sources are well-formed Outline MD");
    let root = out.roots.first().copied().unwrap_or(ROOT);
    let mut created: Vec<NodeId> = out.roots.iter().chain(out.anchored.iter()).copied().collect();
    for &id in &created.clone() {
        created.extend(ws.tree.descendants(id));
    }
    if !out.labels.is_empty() {
        let names: HashMap<&str, NodeId> = out.labels.iter().map(|(name, id)| (name.as_str(), *id)).collect();
        for id in created {
            let src = ws.tree.source(id);
            let text = ws.tree.node(src).text.clone();
            if !text.contains("(flowie:@") {
                continue;
            }
            let mut next = text;
            for (name, target) in &names {
                next = next.replace(&format!("(flowie:@{name})"), &format!("(flowie:{target})"));
            }
            ws.tree.set_text(src, &next);
        }
    }
    // The tutorial keeps random ids (its text depends on the language and the platform's
    // shortcuts); this device remembers its latest copy by id, so a first sync can tell an
    // untouched tutorial from the user's own outline.
    ws.set_meta(TUTORIAL_META, &root.to_string());
    root
}

/// Parse a tutorial source: leading `<!-- … -->` lines that document the format are dropped.
pub fn parse_source(text: &str) -> flowie_core::io::Document<NodeId> {
    parse_document(&strip_comments(text))
}

/// Drop the leading `<!-- … -->` lines that document the source format.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_comment = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if in_comment {
            in_comment = !trimmed.ends_with("-->");
            continue;
        }
        if trimmed.starts_with("<!--") {
            in_comment = !trimmed.ends_with("-->");
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Swap bundled asset names for the stored blob names the caller returns.
fn resolve_images(item: &mut Item, image: &mut impl FnMut(&str) -> Option<String>) {
    if item.kind == BlockKind::Image {
        if let Some(stored) = image(&item.image) {
            item.image = stored;
        }
    }
    for child in &mut item.children {
        resolve_images(child, image);
    }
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

#[cfg(test)]
mod tests {
    use flowie_core::{BlockKind, Tree};

    use super::*;

    #[test]
    fn insert_applies_tag_blocks_and_resolves_links_and_images() {
        let md = "\
<!-- Outline MD: bullets end with […] tags -->
- Tutorial  [id:root, star]
  - Templates support `{{date}}`, `{{time}}`, `{{datetime}}`, `{{tomorrow}}`, `{{weekday}}`  [collapsed, id:tpl]
    - {{query is:todo}}
  - {{unclosed stay intact
  - Paragraph  [kind:paragraph]
  - fn main() {}  [kind:code]
  - Link [home](flowie:@root)
  - [mirror:tpl]
  - Stored icon  [image:icon]
  - Missing icon  [image:missing]
";
        let mut ws = Workspace::new(Tree::new());
        let root = insert(&mut ws, 0, md, |name| (name == "icon").then(|| "icon.png".to_string()));

        assert_eq!(ws.tree.node(root).text, "Tutorial");
        assert!(ws.tree.is_starred(root));

        let kids = ws.tree.children(root).to_vec();
        assert_eq!(kids.len(), 8);

        let tpl = ws.tree.node(kids[0]);
        assert!(tpl.collapsed);
        assert_eq!(tpl.text, "Templates support `{{date}}`, `{{time}}`, `{{datetime}}`, `{{tomorrow}}`, `{{weekday}}`");

        let query_id = ws.tree.children(kids[0])[0];
        assert_eq!(ws.tree.node(query_id).text, "{{query is:todo}}");

        assert_eq!(ws.tree.node(kids[1]).text, "{{unclosed stay intact");
        assert_eq!((ws.tree.node(kids[2]).text.as_str(), ws.tree.node(kids[2]).kind), ("Paragraph", BlockKind::Paragraph));
        assert_eq!((ws.tree.node(kids[3]).text.as_str(), ws.tree.node(kids[3]).kind), ("fn main() {}", BlockKind::Code));
        assert_eq!(ws.tree.node(kids[4]).text, format!("Link [home](flowie:{root})"));
        assert_eq!(ws.tree.node(kids[5]).mirror, kids[0]);
        assert_eq!(
            (ws.tree.node(kids[6]).text.as_str(), ws.tree.node(kids[6]).kind, ws.tree.node(kids[6]).image.as_str()),
            ("Stored icon", BlockKind::Image, "icon.png")
        );
        assert_eq!(
            (ws.tree.node(kids[7]).text.as_str(), ws.tree.node(kids[7]).kind, ws.tree.node(kids[7]).image.as_str()),
            ("Missing icon", BlockKind::Image, "missing"),
            "an unknown asset keeps its name; the caller decides whether it exists"
        );
    }
}
