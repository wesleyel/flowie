//! Quick capture into the journal, for the native apps:
//! "Add to Today's Journal" appends text to a day, and the capture entries (the home-screen
//! quick action, the Control Center control, the Action Button) open a day with the caret on
//! an empty row. Days are found and made as the desktop does (`flowie_core::journal`, the same
//! ids on every device), so capturing into a day on two devices makes one page. The share
//! extension's shares ([`share`]) go in the same way, once each.

use flowie_core::io::{self, Item};
use flowie_core::journal;
use flowie_core::template::{self, TemplateVars};
use flowie_core::{BlockKind, Caret, NodeId, Tree, ROOT};

use crate::Workspace;

/// Destination for a Quick Capture submission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureTarget {
    /// Today's journal page (`YYYY-MM-DD`, resolved dynamically at commit time).
    #[default]
    TodayJournal,
    /// Home (`ROOT`) or any existing non-trashed bullet / starred page.
    Parent(NodeId),
}

/// Result of appending captured items into a [`CaptureTarget`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureOutcome {
    /// Actual parent node written to (`day_id(today)` or resolved `tree.source(id)`).
    pub parent: NodeId,
    /// First and last top-level inserted node IDs.
    pub first: NodeId,
    pub last: NodeId,
    pub caret: Caret,
}

/// Parse Quick Capture `body` (supporting Markdown block markers like `- [ ]`, `> `, `# `,
/// indented sub-bullets, and inline markup), attach an optional `note` onto the first item,
/// optionally promote plain items to `BlockKind::Todo`, and expand `{{date}}` / `{{time}}`
/// template variables.
pub fn parse_capture_items(body: &str, note: Option<&str>, force_todo: bool, vars: Option<&TemplateVars>) -> Vec<Item> {
    if body.trim().is_empty() {
        return Vec::new();
    }
    let mut parsed = io::parse_text(body);
    if parsed.is_empty() {
        return Vec::new();
    }
    if force_todo {
        for item in &mut parsed {
            if matches!(item.kind, BlockKind::Bullet | BlockKind::Paragraph) {
                item.kind = BlockKind::Todo;
            }
        }
    }
    if let Some(raw_note) = note {
        let trimmed = raw_note.trim_matches(['\r', '\n']);
        if !trimmed.trim().is_empty() {
            let clean = trimmed.replace("\r\n", "\n").replace('\r', "\n");
            if parsed[0].note.is_empty() {
                parsed[0].note = clean;
            } else {
                parsed[0].note.push('\n');
                parsed[0].note.push_str(&clean);
            }
        }
    }
    if let Some(v) = vars {
        for item in &mut parsed {
            template::apply_vars(item, v);
        }
    }
    parsed
}

/// Append `items` into `target` using today's local date (`flowie_core::search::today()`).
pub fn append_items_into(
    tree: &mut Tree,
    target: CaptureTarget,
    items: &[Item],
    keep: Option<NodeId>,
) -> Result<Option<CaptureOutcome>, String> {
    let today = flowie_core::search::today();
    append_items_into_at(tree, target, &today, items, keep)
}

/// Append `items` into `target` using `today_date` (`YYYY-MM-DD`) when `target` is [`CaptureTarget::TodayJournal`].
pub fn append_items_into_at(
    tree: &mut Tree,
    target: CaptureTarget,
    today_date: &str,
    items: &[Item],
    keep: Option<NodeId>,
) -> Result<Option<CaptureOutcome>, String> {
    if items.is_empty() {
        return Ok(None);
    }
    let keep_src = keep.map(|id| tree.source(id));
    let is_kept = |id: NodeId| keep == Some(id) || keep_src == Some(id);

    match target {
        CaptureTarget::TodayJournal => {
            let trailing = journal::find_day(tree, today_date).and_then(|day| empty_last(tree, day)).filter(|&id| !is_kept(id));
            let inserted = journal::journal_append(tree, today_date, items, keep_src.or(keep));
            let Some(&first) = inserted.first() else {
                return Ok(None);
            };
            let last = *inserted.last().unwrap_or(&first);
            if let Some(id) = trailing.filter(|&id| tree.contains(id)) {
                tree.delete(id);
            }
            let parent = journal::find_day(tree, today_date).unwrap_or_else(|| tree.parent(first));
            let caret = Caret { node: last, offset: tree.node(last).text.len() };
            Ok(Some(CaptureOutcome { parent, first, last, caret }))
        }
        CaptureTarget::Parent(raw_parent) => {
            let parent = if raw_parent == ROOT { ROOT } else { tree.source(raw_parent) };
            if parent != ROOT && !tree.contains(parent) {
                return Err("capture target no longer exists".to_string());
            }
            let placeholder = {
                let kids = tree.children(parent);
                (kids.len() == 1 && journal::is_blank_placeholder(tree, kids[0]) && !tree.node(kids[0]).completed && !is_kept(kids[0]))
                    .then(|| kids[0])
            };
            if parent != ROOT && tree.node(parent).collapsed {
                tree.set_collapsed(parent, false);
            }
            let at = tree.children(parent).len();
            let inserted = tree.insert_items(parent, at, items);
            if let Some(ph) = placeholder.filter(|&id| tree.contains(id)) {
                tree.delete(ph);
            }
            let Some(&first) = inserted.first() else {
                return Ok(None);
            };
            let last = *inserted.last().unwrap_or(&first);
            let caret = Caret { node: last, offset: tree.node(last).text.len() };
            Ok(Some(CaptureOutcome { parent, first, last, caret }))
        }
    }
}

/// The bullets `text` makes: one per line with something on it, trimmed and taken literally
/// (no Markdown), since a bullet's text is one line.
pub fn items(text: &str) -> Vec<Item> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(Item::new).collect()
}

/// Append `text` ([`items`]) to the end of the journal page for `date` (YYYY-MM-DD), making
/// the page if needed (`journal::journal_append`). An empty last row (a new page's blank line,
/// or one a capture left: [`capture_row`]) is replaced, unless it is `keep`, a bullet being
/// typed in. Returns the caret at the end of the last bullet added, or `None` (nothing
/// changed) when `text` has nothing in it.
pub fn append(tree: &mut Tree, date: &str, text: &str, keep: Option<NodeId>) -> Option<Caret> {
    append_items(tree, date, items(text), keep)
}

/// [`append`] with the bullets made already.
fn append_items(tree: &mut Tree, date: &str, items: Vec<Item>, keep: Option<NodeId>) -> Option<Caret> {
    if items.is_empty() {
        return None;
    }
    let trailing = journal::find_day(tree, date).and_then(|day| empty_last(tree, day)).filter(|&id| Some(id) != keep);
    let last = *journal::journal_append(tree, date, &items, keep).last()?;
    if let Some(id) = trailing.filter(|&id| tree.contains(id)) {
        tree.delete(id);
    }
    Some(Caret { node: last, offset: tree.node(last).text.len() })
}

/// The bullets a share makes (the share extension): one per line
/// of `text`, as [`items`], with `url`, when there is one, as a link on the first,
/// `[first line](url)`, or on its own when there's no text. A line that is just the url
/// (apps often share it as text too) isn't kept twice.
pub fn share_items(text: &str, url: &str) -> Vec<Item> {
    let url = url.trim();
    let mut items = items(text);
    if url.is_empty() {
        return items;
    }
    items.retain(|item| item.text != url);
    // `[label](url)` ends at the label's first `]` and the url's first `)`, and a url has no
    // spaces: brackets in the label become parentheses, the url's are percent-encoded.
    let target: String = url
        .chars()
        .map(|c| match c {
            '(' => "%28".to_string(),
            ')' => "%29".to_string(),
            c if c.is_whitespace() => "%20".to_string(),
            c => c.to_string(),
        })
        .collect();
    let link = match items.first() {
        Some(first) => {
            let label = first.text.replace('[', "(").replace(']', ")");
            format!("[{label}]({target})")
        }
        // A bare web address is a link already.
        None if (url.starts_with("https://") || url.starts_with("http://")) && target == url => url.to_string(),
        None => format!("[{url}]({target})", url = url.replace('[', "(").replace(']', ")")),
    };
    match items.first_mut() {
        Some(first) => first.text = link,
        None => items.push(Item::new(&link)),
    }
    items
}

/// Add the share `key` ([`share_items`] of `text` and `url`) to the end of the journal page for
/// `date` (YYYY-MM-DD), as [`append`] does, unless it is in the outline already. Its first
/// bullet's id comes from `key` (`journal::share_id`) and goes in with it, in one commit, so
/// importing a share again (say the app was ended after saving it but before deleting its
/// inbox file) finds it, in the Trash too, and adds nothing. `None` then, and when there is
/// nothing in it.
pub fn share(tree: &mut Tree, date: &str, key: &str, text: &str, url: &str, keep: Option<NodeId>) -> Option<Caret> {
    let id = journal::share_id(key);
    if tree.has_record(id) {
        return None;
    }
    let mut items = share_items(text, url);
    items.first_mut()?.id = Some(id);
    append_items(tree, date, items, keep)
}

/// The last top-level row of `day` when it is empty and unfinished, to write in.
fn empty_last(tree: &Tree, day: NodeId) -> Option<NodeId> {
    let last = *tree.children(day).last()?;
    (journal::is_blank_placeholder(tree, last) && !tree.node(last).completed).then_some(last)
}

/// Where to start writing in the journal page for `date` (YYYY-MM-DD): its last top-level
/// bullet when that is an empty, unfinished one (as the blank first line a new page is made
/// with, whose id is the same on every device), otherwise a new empty bullet at the end. Makes
/// the page if needed, as the desktop opens a day. Opening it again reuses the same row, so
/// capturing without typing leaves at most one empty row.
pub fn capture_row(tree: &mut Tree, date: &str) -> Caret {
    let day = journal::ensure_day(tree, date, true);
    if tree.node(day).collapsed {
        tree.set_collapsed(day, false);
    }
    let node = empty_last(tree, day).unwrap_or_else(|| {
        let index = tree.children(day).len();
        tree.create_at(day, index, "")
    });
    Caret { node, offset: 0 }
}

impl Workspace {
    /// [`append`], keeping the bullet being typed in, as one undo step.
    pub fn journal_append(&mut self, date: &str, text: &str) -> Option<Caret> {
        let keep = self.editing();
        let after = append(&mut self.tree, date, text, keep)?;
        self.commit_with_imports(None, Some(after), None);
        Some(after)
    }

    /// [`share`], keeping the bullet being typed in, as one undo step.
    pub fn journal_share(&mut self, date: &str, key: &str, text: &str, url: &str) -> Option<Caret> {
        let keep = self.editing();
        let after = share(&mut self.tree, date, key, text, url, keep)?;
        self.commit_with_imports(None, Some(after), None);
        Some(after)
    }

    /// [`capture_row`], as one undo step when it made something.
    pub fn journal_capture(&mut self, date: &str) -> Caret {
        let after = capture_row(&mut self.tree, date);
        if !self.tree.journal_is_empty() {
            self.commit_with_imports(None, Some(after), None);
        }
        after
    }

    /// Append parsed Quick Capture items into `target` as a single undo step, preserving any
    /// empty bullet currently being edited (`self.editing()`).
    pub fn capture_into(&mut self, target: CaptureTarget, items: &[Item]) -> Result<Option<CaptureOutcome>, String> {
        if items.is_empty() {
            return Ok(None);
        }
        let keep = self.editing();
        let Some(outcome) = append_items_into(&mut self.tree, target, items, keep)? else {
            return Ok(None);
        };
        self.commit_with_imports(None, Some(outcome.caret), None);
        Ok(Some(outcome))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_core::journal::{day_blank_id, day_id, journal_root_id};
    use flowie_core::ROOT;

    const DAY: &str = "2026-11-27";

    fn ws() -> Workspace {
        Workspace::new(Tree::new())
    }

    fn texts(ws: &Workspace, parent: NodeId) -> Vec<String> {
        ws.tree.children(parent).iter().map(|id| ws.tree.node(*id).text.clone()).collect()
    }

    #[test]
    fn appending_makes_the_desktops_day_once_and_undoes_in_one_step() {
        let mut ws = ws();
        let caret = ws.journal_append(DAY, "  - 日😀 **two**  ").unwrap();
        assert_eq!(ws.tree.children(ROOT), &[journal_root_id()]);
        assert_eq!(ws.tree.children(journal_root_id()), &[day_id(DAY)]);
        assert_eq!(texts(&ws, day_id(DAY)), ["- 日😀 **two**"], "taken literally, trimmed");
        assert_eq!(caret, Caret { node: ws.tree.children(day_id(DAY))[0], offset: "- 日😀 **two**".len() });

        ws.journal_append(DAY, "second\n\n  third \r\n").unwrap();
        assert_eq!(texts(&ws, day_id(DAY)), ["- 日😀 **two**", "second", "third"], "one bullet a line");
        assert_eq!(ws.tree.children(journal_root_id()), &[day_id(DAY)], "still one page for the day");

        assert!(ws.undo().is_some());
        assert_eq!(texts(&ws, day_id(DAY)), ["- 日😀 **two**"], "both lines go in one step");
        assert!(ws.undo().is_some());
        assert!(ws.tree.children(ROOT).is_empty(), "the page made goes with the first capture");
        assert!(ws.redo().is_some());
        assert_eq!(texts(&ws, day_id(DAY)), ["- 日😀 **two**"]);
    }

    #[test]
    fn nothing_to_append_changes_nothing() {
        let mut ws = ws();
        assert_eq!(ws.journal_append(DAY, " \n\t\n"), None);
        assert!(ws.tree.children(ROOT).is_empty());
        assert_eq!(ws.undo(), None);
    }

    #[test]
    fn appending_replaces_a_new_pages_blank_line_unless_it_is_being_typed_in() {
        let mut ws = ws();
        let row = ws.journal_capture(DAY);
        assert_eq!(row.node, day_blank_id(DAY));
        ws.journal_append(DAY, "a").unwrap();
        assert_eq!(texts(&ws, day_id(DAY)), ["a"]);

        let other = "2026-11-28";
        let row = ws.journal_capture(other);
        ws.begin_edit(row.node);
        ws.journal_append(other, "b").unwrap();
        assert_eq!(texts(&ws, day_id(other)), ["", "b"], "the row being typed in stays");
    }

    #[test]
    fn capture_reuses_an_empty_last_row_and_makes_the_same_ids_on_every_device() {
        let mut a = ws();
        let mut b = ws();
        let on_a = a.journal_capture(DAY);
        let on_b = b.journal_capture(DAY);
        assert_eq!(on_a, Caret { node: day_blank_id(DAY), offset: 0 }, "a new day's first line, as on the desktop");
        assert_eq!(on_a, on_b, "two devices capturing into a new day make the same rows");

        // Opening it again doesn't pile up empty rows, nor make an undo step.
        assert_eq!(a.journal_capture(DAY), on_a);
        assert_eq!(texts(&a, day_id(DAY)), [""]);
        assert!(a.undo().is_some());
        assert!(a.undo().is_none(), "only making the day was a step");
        assert!(a.redo().is_some());

        // After something is written, a new empty row at the end; then that one is reused.
        a.tree.set_text(on_a.node, "written");
        a.commit_typing(on_a.node, None, None);
        let next = a.journal_capture(DAY);
        assert_ne!(next.node, on_a.node);
        assert_eq!(texts(&a, day_id(DAY)), ["written", ""]);
        assert_eq!(a.journal_capture(DAY), next);
        assert!(a.undo().is_some());
        assert_eq!(texts(&a, day_id(DAY)), ["written"], "the new row is one step");

        // A finished empty row isn't reused; a folded day opens.
        a.tree.set_collapsed(day_id(DAY), true);
        let done = a.journal_capture(DAY).node;
        a.tree.set_completed(done, true);
        a.commit_with_imports(None, None, None);
        assert_ne!(a.journal_capture(DAY).node, done);
        assert!(!a.tree.node(day_id(DAY)).collapsed);
    }

    #[test]
    fn appending_fills_an_empty_row_a_capture_left() {
        let mut ws = ws();
        ws.journal_append(DAY, "first").unwrap();
        let left = ws.journal_capture(DAY).node;
        ws.journal_append(DAY, "second").unwrap();
        assert_eq!(texts(&ws, day_id(DAY)), ["first", "second"]);
        assert!(!ws.tree.contains(left));
        assert!(ws.undo().is_some());
        assert_eq!(texts(&ws, day_id(DAY)), ["first", ""], "undo brings the empty row back");
    }

    #[test]
    fn capture_brings_a_deleted_day_back() {
        let mut ws = ws();
        ws.journal_append(DAY, "kept").unwrap();
        ws.tree.trash(day_id(DAY));
        ws.commit_with_imports(None, None, None);
        let row = ws.journal_capture(DAY);
        assert_eq!(texts(&ws, day_id(DAY)), ["kept", ""]);
        assert_eq!(ws.tree.parent(row.node), day_id(DAY));
        assert_eq!(ws.tree.children(journal_root_id()), &[day_id(DAY)]);
    }

    #[test]
    fn a_share_is_a_link_named_by_its_first_line() {
        let texts = |items: Vec<Item>| items.into_iter().map(|i| i.text).collect::<Vec<_>>();
        assert_eq!(
            texts(share_items("Rust [book]\nread later", "https://doc.rust-lang.org/book/")),
            ["[Rust (book)](https://doc.rust-lang.org/book/)", "read later"]
        );
        assert_eq!(texts(share_items("", " https://example.com/a ")), ["https://example.com/a"], "a bare web address");
        assert_eq!(
            texts(share_items("https://en.wikipedia.org/wiki/Rust_(language)", "https://en.wikipedia.org/wiki/Rust_(language)")),
            ["[https://en.wikipedia.org/wiki/Rust_(language)](https://en.wikipedia.org/wiki/Rust_%28language%29)"]
        );
        assert_eq!(texts(share_items("Wiki\nhttps://w.org/x", "https://w.org/x")), ["[Wiki](https://w.org/x)"], "the url isn't kept twice");
        assert_eq!(texts(share_items("  one \n\n two ", "")), ["one", "two"], "text only: one bullet a line");
        assert!(share_items(" \n ", " ").is_empty());
        // The link reads back as one, with its label.
        let runs = flowie_core::markup::parse("[Rust (book)](https://x.org/a%28b%29)");
        assert!(runs.iter().any(|r| r.kind == flowie_core::markup::Kind::Link { url: "https://x.org/a%28b%29".into() }));
    }

    #[test]
    fn a_share_goes_in_once() {
        let mut ws = ws();
        let key = "8B6C2D4E-0F1A-4B3C-9D5E-6F7A8B9C0D1E";
        let caret = ws.journal_share(DAY, key, "Title\nnote", "https://example.com").unwrap();
        assert_eq!(texts(&ws, day_id(DAY)), ["[Title](https://example.com)", "note"]);
        assert_eq!(ws.tree.children(day_id(DAY))[0], journal::share_id(key));
        assert_eq!(caret.node, ws.tree.children(day_id(DAY))[1]);
        // Imported again (its inbox file outlived the save): nothing more, not even an undo step.
        assert_eq!(ws.journal_share(DAY, key, "Title\nnote", "https://example.com"), None);
        assert_eq!(ws.journal_share("2026-11-28", key, "Title", ""), None, "nor on another day");
        assert_eq!(texts(&ws, day_id(DAY)), ["[Title](https://example.com)", "note"]);
        // Deleted, it doesn't come back.
        ws.tree.trash(journal::share_id(key));
        ws.commit_with_imports(None, None, None);
        assert_eq!(ws.journal_share(DAY, key, "Title", ""), None);
        // Another share of the same page is another share.
        ws.journal_share(DAY, "other", "", "https://example.com").unwrap();
        assert_eq!(texts(&ws, day_id(DAY)), ["note", "https://example.com"]);
        assert!(ws.undo().is_some());
        assert_eq!(texts(&ws, day_id(DAY)), ["note"], "a share is one step");
        assert_eq!(ws.journal_share(DAY, "blank", " ", ""), None);
    }

    #[test]
    fn parse_and_append_items_into_supports_todos_notes_vars_and_parent_targets() {
        let mut ws = ws();
        let inbox = ws.tree.create_at(ROOT, 0, "Inbox");
        let placeholder = ws.tree.create_at(inbox, 0, "");
        ws.tree.set_collapsed(inbox, true);
        ws.commit_with_imports(None, None, None);

        let vars = TemplateVars {
            date: "2026-12-08".into(),
            time: "10:15".into(),
            datetime: "2026-12-08 10:15".into(),
            tomorrow: "2026-12-09".into(),
            weekday: "Tuesday".into(),
        };
        let items = parse_capture_items("Review PR #urgent {{date}}", Some("Line 1\nLine 2 {{time}}"), true, Some(&vars));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, BlockKind::Todo);
        assert_eq!(items[0].text, "Review PR #urgent 2026-12-08");
        assert_eq!(items[0].note, "Line 1\nLine 2 10:15");

        // Capturing into `inbox` replaces its lone blank placeholder and unfolds `inbox`.
        let out = append_items_into_at(&mut ws.tree, CaptureTarget::Parent(inbox), DAY, &items, None).unwrap().unwrap();
        ws.commit_with_imports(None, Some(out.caret), None);
        assert_eq!(out.parent, inbox);
        assert!(!ws.tree.contains(placeholder));
        assert!(!ws.tree.node(inbox).collapsed);
        assert_eq!(texts(&ws, inbox), ["Review PR #urgent 2026-12-08"]);
        assert_eq!(ws.tree.node(out.first).note, "Line 1\nLine 2 10:15");

        // Single undo reverts the capture and restores the placeholder cleanly.
        assert!(ws.undo().is_some());
        assert!(ws.tree.contains(placeholder));

        // If the placeholder is actively edited (`keep`), it is preserved instead of deleted.
        let out_kept = append_items_into_at(&mut ws.tree, CaptureTarget::Parent(inbox), DAY, &items, Some(placeholder)).unwrap().unwrap();
        assert!(ws.tree.contains(placeholder));
        assert_eq!(ws.tree.children(inbox), &[placeholder, out_kept.first]);

        // Trashed target parent returns Err without mutating.
        ws.tree.trash(inbox);
        assert!(append_items_into_at(&mut ws.tree, CaptureTarget::Parent(inbox), DAY, &items, None).is_err());
    }
}
