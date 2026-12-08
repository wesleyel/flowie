//! Reusable subtree templates with lightweight local date/time variable substitution.

use chrono::{DateTime, Duration, Local};

use crate::history::Caret;
use crate::io::Item;
use crate::tree::{BlockKind, NodeId, Tree, ROOT};

/// Saved template entry stored in the synced `"templates"` preference (`<id>` or `<id>\t<name>\t<abbr>`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TemplateEntry {
    pub id: NodeId,
    /// Custom display name shown in `/` and the template manager; empty falls back to the bullet's label.
    pub name: String,
    /// Optional `/` trigger abbreviation without leading `/` (e.g. `"align"` for `/align`).
    pub abbr: String,
}

impl TemplateEntry {
    pub fn new(id: NodeId) -> Self {
        Self { id, name: String::new(), abbr: String::new() }
    }

    pub fn with_meta(id: NodeId, name: &str, abbr: &str) -> Self {
        Self { id, name: sanitize_template_name(name), abbr: sanitize_template_abbr(abbr) }
    }
}

/// Strip tabs/newlines/carriage-returns and outer whitespace from a template's custom name.
pub fn sanitize_template_name(raw: &str) -> String {
    let cleaned: String = raw.chars().map(|c| if matches!(c, '\t' | '\r' | '\n') || c.is_control() { ' ' } else { c }).collect();
    cleaned.trim().to_string()
}

/// Normalize a `/` template abbreviation: strip leading `/` or `、` and remove whitespace/control characters.
pub fn sanitize_template_abbr(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches(['/', '、']);
    trimmed.chars().filter(|c| !c.is_whitespace() && !c.is_control() && *c != '/' && *c != '、').collect()
}

/// Parse the synced `"templates"` preference (`<id>` or `<id>\t<name>\t<abbr>` per line),
/// skipping `ROOT`, malformed IDs, and duplicate `NodeId`s.
pub fn parse_templates(pref: &str) -> Vec<TemplateEntry> {
    let mut out: Vec<TemplateEntry> = Vec::new();
    for line in pref.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let Ok(id) = parts.next().unwrap_or("").trim().parse::<NodeId>() else { continue };
        if id == ROOT || out.iter().any(|e| e.id == id) {
            continue;
        }
        let name = sanitize_template_name(parts.next().unwrap_or(""));
        let abbr = sanitize_template_abbr(parts.next().unwrap_or(""));
        out.push(TemplateEntry { id, name, abbr });
    }
    out
}

/// Format template entries for the synced `"templates"` preference.
/// Emits bare `<id>` lines when both `name` and `abbr` are empty for 100% legacy compatibility.
pub fn format_templates(entries: &[TemplateEntry]) -> String {
    let mut lines = Vec::with_capacity(entries.len());
    let mut seen = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.id == ROOT || seen.contains(&entry.id) {
            continue;
        }
        seen.push(entry.id);
        let name = sanitize_template_name(&entry.name);
        let abbr = sanitize_template_abbr(&entry.abbr);
        if name.is_empty() && abbr.is_empty() {
            lines.push(entry.id.to_string());
        } else {
            lines.push(format!("{}\t{name}\t{abbr}", entry.id));
        }
    }
    lines.join("\n")
}

/// The 5 local date/time variables expanded when inserting a template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateVars {
    pub date: String,
    pub time: String,
    pub datetime: String,
    pub tomorrow: String,
    pub weekday: String,
}

impl TemplateVars {
    /// Build variables for the current local time. Pass a localized weekday name if desired;
    /// `None` uses the English weekday name (`Monday`..`Sunday`).
    pub fn local_now(weekday: Option<String>) -> Self {
        Self::from_local(Local::now(), weekday)
    }

    pub fn from_local(now: DateTime<Local>, weekday: Option<String>) -> Self {
        let date = now.format("%Y-%m-%d").to_string();
        let time = now.format("%H:%M").to_string();
        let datetime = now.format("%Y-%m-%d %H:%M").to_string();
        let tomorrow = (now + Duration::days(1)).format("%Y-%m-%d").to_string();
        let weekday = weekday.unwrap_or_else(|| now.format("%A").to_string());
        Self { date, time, datetime, tomorrow, weekday }
    }
}

/// Expand the 5 case-insensitive template variables (`{{date}}`/`{{today}}`, `{{time}}`,
/// `{{datetime}}`, `{{tomorrow}}`, `{{weekday}}`). Any unknown `{{...}}` tokens such as
/// `{{query ...}}` are preserved verbatim.
pub fn substitute(input: &str, vars: &TemplateVars) -> String {
    if !input.contains("{{") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        let after_open = &rest[start + 2..];
        let Some(rel_end) = after_open.find("}}") else {
            break;
        };
        // If another `{{` opens before the next `}}`, keep the first `{{` literal and retry from it.
        if let Some(nested) = after_open[..rel_end].find("{{") {
            out.push_str(&rest[..start + 2 + nested]);
            rest = &rest[start + 2 + nested..];
            continue;
        }
        let inner = &after_open[..rel_end];
        let replaced = match inner.to_ascii_lowercase().as_str() {
            "date" | "today" => Some(vars.date.as_str()),
            "time" => Some(vars.time.as_str()),
            "datetime" => Some(vars.datetime.as_str()),
            "tomorrow" => Some(vars.tomorrow.as_str()),
            "weekday" => Some(vars.weekday.as_str()),
            _ => None,
        };
        out.push_str(&rest[..start]);
        match replaced {
            Some(val) => out.push_str(val),
            None => out.push_str(&rest[start..start + 2 + rel_end + 2]),
        }
        rest = &rest[start + 2 + rel_end + 2..];
    }
    out.push_str(rest);
    out
}

/// Recursively substitute template variables across `text` and `note` of an `Item` subtree.
pub fn apply_vars(item: &mut Item, vars: &TemplateVars) {
    item.text = substitute(&item.text, vars);
    item.note = substitute(&item.note, vars);
    for child in &mut item.children {
        apply_vars(child, vars);
    }
}

/// Clear node IDs and mirror pointers recursively before expanding or copying an [`Item`]
/// across separate outlines, keeping external `flowie:<id>` links intact without colliding
/// with destination tree IDs.
pub fn detach_item(item: &mut Item) {
    item.id = None;
    item.mirror_of = None;
    for child in &mut item.children {
        detach_item(child);
    }
}

/// Insert a snapshot of `template_id` at `target_id` (caret at `caret_offset`, after any `/`
/// trigger text has already been stripped from `target_id`).
///
/// - Snapshots `template_id` before mutating so inserting a template inside itself is safe.
/// - If `template_id` has children, inserts its cloned children (treating the template root's
///   text strictly as its name):
///   - Empty non-zoom bullet -> replaces in-place with the 1st cloned child and inserts the
///     remaining cloned children as siblings right below.
///   - Non-empty bullet (or zoom root) -> keeps the current bullet and inserts the cloned
///     children underneath it (unfolding it).
/// - If `template_id` has no children (leaf snippet):
///   - Empty bullet -> adopts the substituted text, `BlockKind`, and note.
///   - Non-empty bullet -> inserts the substituted text inline at `caret_offset`.
///
/// Returns the resulting caret: the first empty inserted bullet (if any), or the end of the
/// first inserted bullet / inline insertion.
pub fn insert_template(
    tree: &mut Tree,
    template_id: NodeId,
    target_id: NodeId,
    caret_offset: usize,
    zoom: NodeId,
    vars: &TemplateVars,
) -> Option<Caret> {
    let src_t = tree.source(template_id);
    if src_t == ROOT || !tree.contains(src_t) || !tree.contains(target_id) {
        return None;
    }
    let snap = tree.to_items(&[src_t]).into_iter().next()?;
    insert_template_item(tree, snap, target_id, caret_offset, zoom, vars)
}

/// Expand a pre-snapshotted template [`Item`] (from this outline or a reference outline) into
/// `tree` at `(target_id, caret_offset)` within `zoom`.
pub fn insert_template_item(
    tree: &mut Tree,
    mut snap: Item,
    target_id: NodeId,
    caret_offset: usize,
    zoom: NodeId,
    vars: &TemplateVars,
) -> Option<Caret> {
    if !tree.contains(target_id) {
        return None;
    }
    apply_vars(&mut snap, vars);

    let target_src = tree.source(target_id);
    let current_text = tree.node(target_src).text.clone();
    let is_empty = current_text.is_empty();

    if snap.children.is_empty() {
        if is_empty {
            adopt_leaf(tree, target_id, target_src, &snap);
            return Some(Caret::text(target_id, snap.text.len()));
        }
        let pos = current_text.floor_char_boundary(caret_offset.min(current_text.len()));
        let mut next_text = String::with_capacity(current_text.len() + snap.text.len());
        next_text.push_str(&current_text[..pos]);
        next_text.push_str(&snap.text);
        next_text.push_str(&current_text[pos..]);
        tree.set_text(target_src, &next_text);
        return Some(Caret::text(target_id, pos + snap.text.len()));
    }

    let inserted_roots = if is_empty && target_id != zoom {
        let mut children = snap.children;
        let first = children.remove(0);
        adopt_leaf(tree, target_id, target_src, &first);
        if !first.children.is_empty() {
            tree.insert_items(target_id, 0, &first.children);
        }
        tree.set_collapsed(target_id, first.collapsed && tree.has_children(target_src));

        let mut roots = vec![target_id];
        if !children.is_empty() {
            let parent = tree.parent(target_id);
            let index = tree.index_in_parent(target_id) + 1;
            roots.extend(tree.insert_items(parent, index, &children));
        }
        roots
    } else {
        tree.set_collapsed(target_id, false);
        let index = tree.children(target_src).len();
        tree.insert_items(target_id, index, &snap.children)
    };

    let first_root = *inserted_roots.first()?;
    if let Some(empty_id) = first_empty_in_subtrees(tree, &inserted_roots) {
        unfold_ancestors(tree, empty_id, zoom);
        Some(Caret::text(empty_id, 0))
    } else {
        let len = tree.node(tree.source(first_root)).text.len();
        Some(Caret::text(first_root, len))
    }
}

fn adopt_leaf(tree: &mut Tree, target_id: NodeId, target_src: NodeId, item: &Item) {
    tree.set_text(target_src, &item.text);
    tree.set_note(target_src, &item.note);
    tree.set_completed(target_src, item.completed);
    tree.set_kind(target_id, item.kind);
    if item.kind == BlockKind::Image && !item.image.is_empty() {
        let mut node = tree.node(target_src).clone();
        node.image = item.image.clone();
        tree.put(node);
    }
}

fn first_empty_in_subtrees(tree: &Tree, roots: &[NodeId]) -> Option<NodeId> {
    let mut stack: Vec<NodeId> = roots.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let src = tree.source(id);
        if tree.node(src).text.is_empty() {
            return Some(id);
        }
        for &child in tree.children(src).iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn unfold_ancestors(tree: &mut Tree, id: NodeId, zoom: NodeId) {
    let mut cur = tree.parent(id);
    while cur != ROOT && cur != zoom && tree.contains(cur) {
        tree.set_collapsed(cur, false);
        cur = tree.parent(cur);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_vars() -> TemplateVars {
        TemplateVars {
            date: "2026-12-07".into(),
            time: "09:30".into(),
            datetime: "2026-12-07 09:30".into(),
            tomorrow: "2026-12-08".into(),
            weekday: "Monday".into(),
        }
    }

    #[test]
    fn substitute_expands_only_the_five_variables_case_insensitively() {
        let v = sample_vars();
        assert_eq!(
            substitute("{{date}} / {{TODAY}} {{Time}} {{DateTime}} {{TOMORROW}} {{WeekDay}}", &v),
            "2026-12-07 / 2026-12-07 09:30 2026-12-07 09:30 2026-12-08 Monday"
        );
        // Unknown tokens including inline queries stay verbatim.
        assert_eq!(substitute("{{query is:todo}} {{unknown}} {{date}}", &v), "{{query is:todo}} {{unknown}} 2026-12-07");
        // Unclosed braces before a valid variable do not swallow the variable.
        assert_eq!(substitute("prefix {{ {{date}}", &v), "prefix {{ 2026-12-07");
    }

    #[test]
    fn insert_template_with_children_replaces_empty_bullet_and_targets_first_empty_child() {
        let mut tree = Tree::new();
        let tpl = tree.create_at(ROOT, 0, "Daily Note");
        let h = tree.create_at(tpl, 0, "## {{date}} ({{weekday}})");
        tree.set_kind(h, BlockKind::H2);
        tree.set_note(h, "Started at {{time}}");
        let t1 = tree.create_at(h, 0, "");
        tree.set_kind(t1, BlockKind::Todo);
        let sib = tree.create_at(tpl, 1, "Tomorrow: {{tomorrow}}");
        let _ = sib;

        let target = tree.create_at(ROOT, 1, "");
        let caret = insert_template(&mut tree, tpl, target, 0, ROOT, &sample_vars()).unwrap();

        // `target` was replaced in-place with the 1st cloned child; 2nd cloned child is sibling right below.
        let top = tree.children(ROOT).to_vec();
        assert_eq!(top.len(), 3);
        assert_eq!(top[1], target);
        assert_eq!(tree.node(target).text, "## 2026-12-07 (Monday)");
        assert_eq!(tree.node(target).kind, BlockKind::H2);
        assert_eq!(tree.node(target).note, "Started at 09:30");
        assert_eq!(tree.node(top[2]).text, "Tomorrow: 2026-12-08");

        let new_todo = tree.children(target)[0];
        assert_eq!(tree.node(new_todo).kind, BlockKind::Todo);
        assert_eq!(caret, Caret::text(new_todo, 0));
    }

    #[test]
    fn insert_template_with_children_into_non_empty_bullet_appends_children_and_unfolds() {
        let mut tree = Tree::new();
        let tpl = tree.create_at(ROOT, 0, "Standup");
        tree.create_at(tpl, 0, "Yesterday {{date}}");
        tree.create_at(tpl, 1, "Today {{time}}");

        let target = tree.create_at(ROOT, 1, "Team Sync");
        let existing = tree.create_at(target, 0, "Existing");
        tree.set_collapsed(target, true);

        let caret = insert_template(&mut tree, tpl, target, 9, ROOT, &sample_vars()).unwrap();
        assert!(!tree.node(target).collapsed);
        assert_eq!(tree.node(target).text, "Team Sync");
        let kids = tree.children(target).to_vec();
        assert_eq!(kids.len(), 3);
        assert_eq!(kids[0], existing);
        assert_eq!(tree.node(kids[1]).text, "Yesterday 2026-12-07");
        assert_eq!(tree.node(kids[2]).text, "Today 09:30");
        assert_eq!(caret, Caret::text(kids[1], "Yesterday 2026-12-07".len()));
    }

    #[test]
    fn insert_leaf_template_adopts_on_empty_and_inlines_on_non_empty() {
        let mut tree = Tree::new();
        let snippet = tree.create_at(ROOT, 0, "[{{datetime}}]");
        tree.set_kind(snippet, BlockKind::Todo);
        tree.set_note(snippet, "Note on {{date}}");

        let empty = tree.create_at(ROOT, 1, "");
        let c1 = insert_template(&mut tree, snippet, empty, 0, ROOT, &sample_vars()).unwrap();
        assert_eq!(tree.node(empty).text, "[2026-12-07 09:30]");
        assert_eq!(tree.node(empty).kind, BlockKind::Todo);
        assert_eq!(tree.node(empty).note, "Note on 2026-12-07");
        assert_eq!(c1, Caret::text(empty, "[2026-12-07 09:30]".len()));

        let inline = tree.create_at(ROOT, 2, "Hello  world");
        let c2 = insert_template(&mut tree, snippet, inline, 6, ROOT, &sample_vars()).unwrap();
        assert_eq!(tree.node(inline).text, "Hello [2026-12-07 09:30] world");
        assert_eq!(tree.node(inline).kind, BlockKind::Bullet);
        assert_eq!(c2, Caret::text(inline, 6 + "[2026-12-07 09:30]".len()));
    }

    #[test]
    fn insert_template_inside_itself_is_safe() {
        let mut tree = Tree::new();
        let tpl = tree.create_at(ROOT, 0, "Recursive");
        let c = tree.create_at(tpl, 0, "Item {{date}}");
        let caret = insert_template(&mut tree, tpl, c, 0, ROOT, &sample_vars()).unwrap();
        let kids = tree.children(c);
        assert_eq!(kids.len(), 1);
        assert_eq!(tree.node(kids[0]).text, "Item 2026-12-07");
        assert_eq!(caret.node, kids[0]);
    }

    #[test]
    fn template_prefs_round_trip_legacy_ids_and_tab_metadata() {
        let a = NodeId(0x1111);
        let b = NodeId(0x2222);
        let c = NodeId(0x3333);

        // Bare legacy UUIDs round-trip byte-for-byte with zero trailing tabs.
        let legacy = format!("{a}\n{b}");
        let parsed_legacy = parse_templates(&legacy);
        assert_eq!(parsed_legacy, vec![TemplateEntry::new(a), TemplateEntry::new(b)]);
        assert_eq!(format_templates(&parsed_legacy), legacy);

        // Custom names & abbreviations sanitize tabs/newlines/slashes and deduplicate ROOT & repeats.
        let entries = vec![
            TemplateEntry::with_meta(a, "  Aligned\tEquation\nBlock ", " /align "),
            TemplateEntry::new(b),
            TemplateEntry::with_meta(c, "", "、daily review"),
            TemplateEntry::with_meta(a, "Duplicate ignored", "dup"),
            TemplateEntry::new(ROOT),
        ];
        let encoded = format_templates(&entries);
        assert_eq!(encoded, format!("{a}\tAligned Equation Block\talign\n{b}\n{c}\t\tdailyreview"));
        let decoded = parse_templates(&encoded);
        assert_eq!(
            decoded,
            vec![
                TemplateEntry { id: a, name: "Aligned Equation Block".into(), abbr: "align".into() },
                TemplateEntry { id: b, name: String::new(), abbr: String::new() },
                TemplateEntry { id: c, name: String::new(), abbr: "dailyreview".into() },
            ]
        );
    }
}
