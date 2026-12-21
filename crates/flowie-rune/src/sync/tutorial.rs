//! The document's untouched check deliberately tolerates the first few seconds of
//! seeding. A note typed in that interval is user content. Check the actual subtree
//! against this build's bundled tutorial before discarding anything on first pull.
use flowie_core::NodeId;
use flowie_doc::api::Outline;

pub(super) fn matches_seed(doc: &Outline, zh: bool, id: &str) -> bool {
    let tree = &doc.ws.tree;
    let Ok(root) = id.parse::<NodeId>() else { return false };
    if !tree.contains(root) {
        return false;
    }
    let source = if zh { include_str!("../../tutorial/zh-CN.md") } else { include_str!("../../tutorial/en.md") };
    let source = if cfg!(any(target_os = "macos", target_os = "ios")) { source.replace("Ctrl +", "⌘ +") } else { source.to_owned() };
    let mut reference = Outline::in_memory();
    let Ok(seed) = reference.insert_tutorial(&source, None, true).parse::<NodeId>() else { return false };
    let expected = &reference.ws.tree;
    let actual_ids = tree.descendants(root);
    let seed_ids = expected.descendants(seed);
    if actual_ids.len() != seed_ids.len() {
        return false;
    }
    // Seeded links point at random, device-local ids. Pair nodes by document order.
    let pairs = std::iter::once((root, seed)).chain(actual_ids.into_iter().zip(seed_ids)).collect::<Vec<_>>();
    pairs.iter().all(|&(id, sample)| {
        let a = tree.node(id);
        let b = expected.node(sample);
        let mut text = b.text.clone();
        if text.contains("(flowie:") {
            for (actual, original) in &pairs {
                text = text.replace(&format!("(flowie:{original})"), &format!("(flowie:{actual})"));
            }
        }
        a.text == text
            && a.note == b.note
            && a.kind == b.kind
            && a.completed == b.completed
            && a.image == b.image
            && a.collapsed == b.collapsed
            && a.mirror == b.mirror
            && a.star.is_empty() == b.star.is_empty()
            && a.deleted_at.is_none()
            && tree.children(id).len() == expected.children(sample).len()
    })
}
