//! Inline autocomplete popup at the caret inside `NodePage`:
//! `/` slash commands, `#tag` / `@mention` completion, and `[[` bullet links.

use std::cell::RefCell;
use std::rc::Rc;

use flowie_core::{search::today, template::TemplateVars, NodeId, TemplateEntry, ROOT};
use flowie_doc::find::QuickFind;
use gpui::{point, AnyElement, App, Context, Pixels, ScrollStrategy, Task, UniformListScrollHandle, Window};

use crate::actions::actions::{ActionId, SLASH_ACTIONS};
use crate::actions::{color_target, icons, keymap};
use crate::command_schema::BindingTarget;
use crate::page::{OverlayRequest, PageEvent, PageRoute, PaletteRequest};
use flowie_ui::components::outline::inline::{
    inline_completion_popover_with_motion, InlineCompletionItem, InlineCompletionProps, InlineFrame,
};
use flowie_ui::components::VisualIcon;
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::ui::anim::EnterAnim;
use flowie_ui::ui::theme::ActiveTheme;

use flowie_editor::slash::{format_tag_completions, slash_match_rank, slash_trigger, trigger_len};

use super::{NodePage, Target};

pub use flowie_editor::{Inline, InlineKind};

#[derive(Clone, Debug)]
pub enum InlineExec {
    Dispatch(BindingTarget),
    ColorTyping(&'static str),
    InsertText(String),
    InsertTemplate(NodeId),
    LinkNode(NodeId),
    LinkNewPage(String),
}

#[derive(Clone, Debug)]
pub struct InlineEntry {
    pub prefix: String,
    pub label: String,
    pub detail: String,
    pub indent: u8,
    pub icon: VisualIcon,
    pub exec: InlineExec,
}

impl InlineEntry {
    fn plain(label: String, detail: String, icon: VisualIcon, exec: InlineExec) -> Self {
        Self { prefix: String::new(), label, detail, indent: 0, icon, exec }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InlineKey {
    tree_id: u64,
    content_rev: u64,
    lookup_tree_id: u64,
    lookup_content_rev: u64,
    compact_capture: bool,
    templates: Vec<TemplateEntry>,
    kind: InlineKind,
    node: NodeId,
    start: usize,
    query: String,
}

#[derive(Default)]
pub(super) struct InlineCache {
    memo: Option<(InlineKey, Rc<[InlineEntry]>)>,
    pub(super) computes: u64,
    list: UniformListScrollHandle,
    viewport: Option<(Pixels, Pixels)>,
    session_key: Option<(InlineKind, NodeId, usize)>,
    pub(super) entrance: EnterAnim,
    #[cfg(test)]
    largest_slice: usize,
}

impl InlineCache {
    fn reveal(&self, index: usize) {
        self.list.scroll_to_item(index, ScrollStrategy::Nearest);
    }

    pub(super) fn clear(&mut self) {
        self.memo = None;
        self.session_key = None;
        self.entrance.finish();
    }
}

pub(super) struct InlineLinkSearch {
    tree_id: u64,
    revision: u64,
    node: NodeId,
    start: usize,
    query: String,
    scan: Rc<RefCell<Option<QuickFind>>>,
    _task: Task<()>,
}

fn allowed_in_compact_capture(act: ActionId) -> bool {
    !matches!(
        act,
        ActionId::EmbeddedQuery
            | ActionId::Link
            | ActionId::Mirror
            | ActionId::MoveTo
            | ActionId::WhatsNew
            | ActionId::ExportPackage
            | ActionId::ManageTemplates
    )
}

fn build_link_entries(
    s: &crate::services::session::DocumentSession,
    exclude_node: Option<NodeId>,
    q_raw: &str,
    hits: Vec<NodeId>,
    has_exact_label: bool,
    allow_new_page: bool,
) -> Vec<InlineEntry> {
    let exclude_src = exclude_node.filter(|&id| s.ws.tree.contains(id)).map(|id| s.ws.tree.source(id));
    let mut entries: Vec<InlineEntry> = hits
        .into_iter()
        .filter(|id| Some(*id) != exclude_node && Some(*id) != exclude_src)
        .take(8)
        .map(|id| InlineEntry::plain(s.node_label(id), String::new(), icons::INTERNAL_LINK, InlineExec::LinkNode(id)))
        .collect();
    let name = q_raw.trim();
    if allow_new_page && !name.is_empty() && !has_exact_label {
        entries.push(InlineEntry::plain(
            t!("palette.new_page", name = name),
            t!("palette.on_home").into(),
            icons::NEW_PAGE,
            InlineExec::LinkNewPage(name.to_string()),
        ));
    }
    entries
}

/// The query between a menu's trigger at `start` and the caret, or `None` once the text there
/// no longer belongs to that menu.
fn live_query(kind: InlineKind, start: usize, text: &str, caret: usize) -> Option<&str> {
    let from = start + trigger_len(kind);
    let trigger = text.get(start..from)?;
    let query = text.get(from..caret)?;
    let live = match kind {
        InlineKind::Slash(c) | InlineKind::Tag(c) => trigger.starts_with(c) && !query.contains(char::is_whitespace),
        InlineKind::Link => trigger == "[[" && !query.chars().any(flowie_core::markup::is_link_close_bracket),
    };
    live.then_some(query)
}

fn slash_entry_shortcut(exec: &InlineExec, cfg: &crate::config::AppConfig) -> Option<String> {
    match exec {
        InlineExec::Dispatch(bt) => {
            if bt.simple_command_id() == Some("nav.today") {
                None
            } else {
                keymap::primary_key_for_target(bt, cfg)
            }
        }
        InlineExec::ColorTyping(color_name) => keymap::primary_key_for_target(&color_target(color_name), cfg),
        _ => None,
    }
}

fn local_template_vars() -> TemplateVars {
    crate::services::session::local_template_vars()
}

impl NodePage {
    pub(crate) fn close_inline(&mut self) {
        self.inline_hidden = None;
        let was_link = self.inline.take().is_some_and(|i| i.kind == InlineKind::Link);
        self.inline_link_search = None;
        let mut cache = self.inline_cache.borrow_mut();
        cache.session_key = None;
        cache.entrance.finish();
        if was_link {
            cache.clear();
        }
    }

    /// Hide a menu with no matches, remembering its trigger so [`Self::check_inline`] can restore it.
    fn hide_inline(&mut self, cx: &App) {
        let hidden = self.inline.clone().zip(self.inline_query(cx));
        self.close_inline();
        self.inline_hidden = hidden;
    }

    fn inline_query(&self, cx: &App) -> Option<String> {
        let i = self.inline.as_ref()?;
        let e = self.edit.as_ref()?;
        let s = self.session.read(cx);
        if !s.ws.tree.contains(i.node) {
            return None;
        }
        let text = match &e.preedit {
            Some(p) if e.target == Target::Text(i.node) => p.text.as_str(),
            _ => s.ws.tree.content(i.node).text.as_str(),
        };
        let from = i.start + trigger_len(i.kind);
        let caret = e.marked.as_ref().map_or_else(|| e.caret(), |m| m.start.min(e.caret()));
        text.get(from..caret).map(str::to_owned)
    }

    fn cached_inline_entries(&self, cx: &App) -> Rc<[InlineEntry]> {
        let Some(i) = self.inline.as_ref() else { return Rc::from([]) };
        let q_raw = self.inline_query(cx).unwrap_or_default();
        let compact_capture = self.compact_capture;
        let (tree_id, content_rev) = {
            let s = self.session.read(cx);
            (s.ws.tree.instance_id(), s.ws.tree.content_rev())
        };
        let lookup = self.lookup_session().read(cx);
        let (lookup_tree_id, lookup_content_rev) = (lookup.ws.tree.instance_id(), lookup.ws.tree.content_rev());
        // Compare the borrowed metadata on redraws. Tree revisions already invalidate liveness.
        let templates: &[TemplateEntry] = if matches!(i.kind, InlineKind::Slash(_)) { &lookup.templates } else { &[] };
        if let Some((key, entries)) = &self.inline_cache.borrow().memo {
            if key.tree_id == tree_id
                && key.content_rev == content_rev
                && key.lookup_tree_id == lookup_tree_id
                && key.lookup_content_rev == lookup_content_rev
                && key.compact_capture == compact_capture
                && key.templates == templates
                && key.kind == i.kind
                && key.node == i.node
                && key.start == i.start
                && key.query == q_raw
            {
                return Rc::clone(entries);
            }
        }

        let q = q_raw.to_lowercase();
        let computed: Vec<InlineEntry> = match i.kind {
            InlineKind::Slash(_) => {
                let tpl_badge = t!("outline.template_badge");
                let tpl_aliases = format!("template {}", tpl_badge.to_lowercase());
                let make_slash = |&act: &ActionId| {
                    let bt = act.target();
                    let exec = match &bt {
                        BindingTarget::Command { id, args } if id.as_str() == "format.color" => {
                            let color_name = match args.get("color").and_then(|v| v.as_str()) {
                                Some("red") => "red",
                                Some("orange") => "orange",
                                Some("yellow") => "yellow",
                                Some("green") => "green",
                                Some("blue") => "blue",
                                Some("purple") => "purple",
                                Some("gray") => "gray",
                                _ => "none",
                            };
                            InlineExec::ColorTyping(color_name)
                        }
                        _ => InlineExec::Dispatch(bt),
                    };
                    InlineEntry::plain(act.slash_label().into(), String::new(), act.icon(), exec)
                };
                let s = lookup;
                let active = templates.iter().filter(|t| t.id != ROOT && s.ws.tree.contains(t.id));
                // Ordinary template entries are already in hand. Only a mirror needs a lookup
                // for its source's custom name rather than its own.
                let title = |entry: &TemplateEntry, fallback: Option<&str>| {
                    if s.ws.tree.source(entry.id) != entry.id {
                        s.template_display_name(entry.id)
                    } else if entry.name.is_empty() {
                        fallback.map_or_else(|| s.node_label(entry.id), str::to_owned)
                    } else {
                        entry.name.clone()
                    }
                };
                let make_tpl_detail = |entry: &TemplateEntry| -> String {
                    if entry.abbr.is_empty() {
                        tpl_badge.to_string()
                    } else {
                        format!("/{} · {}", entry.abbr, tpl_badge)
                    }
                };
                if q.is_empty() {
                    let mut entries: Vec<InlineEntry> =
                        SLASH_ACTIONS.iter().filter(|&&act| !compact_capture || allowed_in_compact_capture(act)).map(make_slash).collect();
                    for entry in active {
                        let label = title(entry, None);
                        entries.push(InlineEntry::plain(
                            label,
                            make_tpl_detail(entry),
                            icons::TEMPLATE,
                            InlineExec::InsertTemplate(entry.id),
                        ));
                    }
                    entries
                } else {
                    let mut ranked: Vec<((u8, u8), InlineEntry)> = Vec::new();
                    for &act in SLASH_ACTIONS {
                        if compact_capture && !allowed_in_compact_capture(act) {
                            continue;
                        }
                        let spec = act.spec();
                        let slash_id = spec.slash.map_or("", |sm| sm.id);
                        let label_lower = act.slash_label().to_lowercase();
                        if let Some(rank) = slash_match_rank(&label_lower, slash_id, spec.aliases(), &q) {
                            ranked.push(((rank, 1), make_slash(&act)));
                        }
                    }
                    for entry in active {
                        let fallback = s.node_label(entry.id);
                        let label = title(entry, Some(&fallback));
                        let label_lower = label.to_lowercase();
                        let abbr_lower = entry.abbr.to_lowercase();
                        let full_aliases = format!("{} {tpl_aliases}", fallback.to_lowercase());
                        if let Some(rank) = slash_match_rank(&label_lower, &abbr_lower, &full_aliases, &q) {
                            let sub = u8::from(!(!abbr_lower.is_empty() && abbr_lower == q));
                            ranked.push((
                                (rank, sub),
                                InlineEntry::plain(label, make_tpl_detail(entry), icons::TEMPLATE, InlineExec::InsertTemplate(entry.id)),
                            ));
                        }
                    }
                    ranked.sort_by_key(|(rank, _)| *rank);
                    ranked.into_iter().map(|(_, entry)| entry).collect()
                }
            }
            InlineKind::Tag(sigil) => {
                let hits = if self.reference_session.is_some() {
                    let mut merged: Vec<(String, usize)> = self.lookup_session().read(cx).ws.complete_tags(sigil, &q_raw, usize::MAX);
                    for (tag, n) in self.session.read(cx).ws.complete_tags(sigil, &q_raw, usize::MAX) {
                        if let Some((_, existing)) = merged.iter_mut().find(|(t, _)| *t == tag) {
                            *existing += n;
                        } else {
                            merged.push((tag, n));
                        }
                    }
                    let mut merged: Vec<(String, usize)> = if sigil == '#' {
                        flowie_doc::find::order_tags_hierarchically(merged)
                    } else {
                        merged.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                        merged
                    };
                    merged.truncate(10);
                    merged
                } else {
                    self.session.read(cx).ws.complete_tags(sigil, &q_raw, 10)
                };
                format_tag_completions(sigil, &hits)
                    .into_iter()
                    .map(|row| InlineEntry {
                        prefix: row.prefix,
                        label: row.leaf,
                        detail: format!("{}", row.count),
                        indent: row.indent,
                        icon: if sigil == '@' { icons::MENTION } else { icons::TAG },
                        exec: InlineExec::InsertText(format!("{} ", row.tag)),
                    })
                    .collect()
            }
            InlineKind::Link => {
                let s = self.lookup_session().read(cx);
                if s.ws.tree.len() >= crate::outline::search_work::LARGE_OUTLINE {
                    // Keep the previous entries for this `[[` trigger visible while the async scan runs.
                    if let Some((key, entries)) = &self.inline_cache.borrow().memo {
                        if key.lookup_tree_id == lookup_tree_id
                            && key.compact_capture == compact_capture
                            && key.kind == InlineKind::Link
                            && key.node == i.node
                            && key.start == i.start
                        {
                            return Rc::clone(entries);
                        }
                    }
                    return Rc::from([]);
                }
                let name = q_raw.trim();
                let allow_new_page = !compact_capture;
                let mut scan = QuickFind::new(&s.ws.tree, &q_raw, 9, &[], allow_new_page && !name.is_empty());
                scan.advance(&s.ws.tree, usize::MAX);
                let (hits, has_exact_label) = scan.finish();
                let exclude = self.reference_session.is_none().then_some(i.node);
                build_link_entries(s, exclude, &q_raw, hits, has_exact_label, allow_new_page)
            }
        };

        let entries: Rc<[InlineEntry]> = computed.into();
        let key = InlineKey {
            tree_id,
            content_rev,
            lookup_tree_id,
            lookup_content_rev,
            compact_capture,
            templates: templates.to_vec(),
            kind: i.kind,
            node: i.node,
            start: i.start,
            query: q_raw,
        };
        let mut cache = self.inline_cache.borrow_mut();
        cache.computes += 1;
        cache.memo = Some((key, Rc::clone(&entries)));
        entries
    }

    pub fn inline_entries(&self, cx: &App) -> Vec<InlineEntry> {
        self.cached_inline_entries(cx).to_vec()
    }

    fn ensure_inline_link_search(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.inline.as_ref().filter(|i| i.kind == InlineKind::Link).cloned() else {
            self.inline_link_search = None;
            return;
        };
        if !self.session.read(cx).ws.tree.contains(i.node) {
            self.inline_link_search = None;
            return;
        }
        let q_raw = self.inline_query(cx).unwrap_or_default();
        let compact_capture = self.compact_capture;
        let (tree_id, content_rev) = {
            let tree = &self.session.read(cx).ws.tree;
            (tree.instance_id(), tree.content_rev())
        };
        let (lookup_tree_id, lookup_revision, lookup_content_rev, tree_len) = {
            let tree = &self.lookup_session().read(cx).ws.tree;
            (tree.instance_id(), tree.revision(), tree.content_rev(), tree.len())
        };
        if tree_len < crate::outline::search_work::LARGE_OUTLINE {
            self.inline_link_search = None;
            return;
        }
        if let Some((key, _)) = &self.inline_cache.borrow().memo {
            if key.tree_id == tree_id
                && key.content_rev == content_rev
                && key.lookup_tree_id == lookup_tree_id
                && key.lookup_content_rev == lookup_content_rev
                && key.compact_capture == compact_capture
                && key.kind == InlineKind::Link
                && key.node == i.node
                && key.start == i.start
                && key.query == q_raw
            {
                self.inline_link_search = None;
                return;
            }
        }
        if let Some(cur) = &self.inline_link_search {
            if cur.tree_id == lookup_tree_id
                && cur.revision == lookup_revision
                && cur.node == i.node
                && cur.start == i.start
                && cur.query == q_raw
            {
                return;
            }
        }
        self.inline_link_search = None;
        let mut qf = {
            let s = self.lookup_session().read(cx);
            let name = q_raw.trim();
            let mut qf = QuickFind::new(&s.ws.tree, &q_raw, 9, &[], !compact_capture && !name.is_empty());
            qf.prepare(&s.ws.tree);
            qf
        };
        let node = i.node;
        let start = i.start;
        let q_owned = q_raw.clone();
        let (scan, task) = if qf.is_detached() {
            // The prepared corpus is all it reads, so scan it off the main thread.
            let found = cx.background_executor().spawn(async move {
                qf.advance_detached(usize::MAX);
                qf.finish()
            });
            let task = cx.spawn(async move |this, cx| {
                let found = found.await;
                this.update(cx, |this, cx| {
                    if this.inline_link_search_current(node, start, &q_owned, lookup_tree_id, lookup_revision, cx) {
                        this.land_inline_link_search(node, start, q_owned, lookup_tree_id, found, cx);
                    }
                })
                .ok();
            });
            (Rc::new(RefCell::new(None)), task)
        } else {
            let scan = Rc::new(RefCell::new(Some(qf)));
            let scan_task = Rc::clone(&scan);
            let task = crate::outline::search_work::schedule(cx, move |this, cx| {
                if !this.inline_link_search_current(node, start, &q_owned, lookup_tree_id, lookup_revision, cx) {
                    return true;
                }
                let done = {
                    let tree = &this.lookup_session().read(cx).ws.tree;
                    let mut slot = scan_task.borrow_mut();
                    let Some(qf) = slot.as_mut() else { return true };
                    crate::outline::search_work::run_slice(|n| qf.advance(tree, n))
                };
                if !done {
                    return false;
                }
                let Some(qf) = scan_task.borrow_mut().take() else { return true };
                this.land_inline_link_search(node, start, q_owned.clone(), lookup_tree_id, qf.finish(), cx);
                true
            });
            (scan, task)
        };
        self.inline_link_search = Some(InlineLinkSearch {
            tree_id: lookup_tree_id,
            revision: lookup_revision,
            node: i.node,
            start: i.start,
            query: q_raw,
            scan,
            _task: task,
        });
    }

    /// Whether the `[[` search started for `query` at `node`/`start` on that revision of the
    /// lookup outline still applies. One that doesn't is dropped, or started again when only
    /// the outline changed.
    fn inline_link_search_current(
        &mut self,
        node: NodeId,
        start: usize,
        query: &str,
        lookup_tree_id: u64,
        lookup_revision: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let still_matches = self.inline.as_ref().is_some_and(|cur| cur.kind == InlineKind::Link && cur.node == node && cur.start == start)
            && self.inline_query(cx).as_deref() == Some(query);
        if !still_matches {
            self.inline_link_search = None;
            return false;
        }
        let tree = &self.lookup_session().read(cx).ws.tree;
        if tree.instance_id() != lookup_tree_id || tree.revision() != lookup_revision {
            self.inline_link_search = None;
            self.ensure_inline_link_search(cx);
            return false;
        }
        true
    }

    /// Show a finished `[[` search's results.
    fn land_inline_link_search(
        &mut self,
        node: NodeId,
        start: usize,
        query: String,
        lookup_tree_id: u64,
        (hits, has_exact_label): (Vec<NodeId>, bool),
        cx: &mut Context<Self>,
    ) {
        let allow_new_page = !self.compact_capture;
        let exclude = self.reference_session.is_none().then_some(node);
        let (entries, lookup_content_rev): (Rc<[InlineEntry]>, u64) = {
            let s = self.lookup_session().read(cx);
            (build_link_entries(s, exclude, &query, hits, has_exact_label, allow_new_page).into(), s.ws.tree.content_rev())
        };
        let (tree_id, content_rev) = {
            let tree = &self.session.read(cx).ws.tree;
            (tree.instance_id(), tree.content_rev())
        };
        let key = InlineKey {
            tree_id,
            content_rev,
            lookup_tree_id,
            lookup_content_rev,
            compact_capture: self.compact_capture,
            templates: Vec::new(),
            kind: InlineKind::Link,
            node,
            start,
            query,
        };
        {
            let mut cache = self.inline_cache.borrow_mut();
            cache.computes += 1;
            cache.memo = Some((key, Rc::clone(&entries)));
        }
        self.inline_entries_len = entries.len();
        if let Some(cur) = self.inline.as_mut() {
            if cur.selected >= entries.len() {
                cur.selected = 0;
            }
            self.inline_cache.borrow().reveal(cur.selected);
        }
        self.inline_link_search = None;
        cx.notify();
    }

    fn finish_inline_link_search_now(&mut self, cx: &App) {
        let Some(i) = self.inline.as_ref().filter(|i| i.kind == InlineKind::Link).cloned() else {
            self.inline_link_search = None;
            return;
        };
        let in_flight = self.inline_link_search.take();
        if !self.session.read(cx).ws.tree.contains(i.node) {
            return;
        }
        let q_raw = self.inline_query(cx).unwrap_or_default();
        let compact_capture = self.compact_capture;
        let (tree_id, content_rev) = {
            let tree = &self.session.read(cx).ws.tree;
            (tree.instance_id(), tree.content_rev())
        };
        let s = self.lookup_session().read(cx);
        let tree = &s.ws.tree;
        let lookup_tree_id = tree.instance_id();
        let lookup_revision = tree.revision();
        let lookup_content_rev = tree.content_rev();
        if let Some((key, _)) = &self.inline_cache.borrow().memo {
            if key.tree_id == tree_id
                && key.content_rev == content_rev
                && key.lookup_tree_id == lookup_tree_id
                && key.lookup_content_rev == lookup_content_rev
                && key.compact_capture == compact_capture
                && key.kind == InlineKind::Link
                && key.node == i.node
                && key.start == i.start
                && key.query == q_raw
            {
                return;
            }
        }
        let allow_new_page = !compact_capture;
        let mut scan = in_flight
            .filter(|f| {
                f.tree_id == lookup_tree_id && f.revision == lookup_revision && f.node == i.node && f.start == i.start && f.query == q_raw
            })
            .and_then(|f| f.scan.borrow_mut().take())
            .unwrap_or_else(|| {
                let name = q_raw.trim();
                QuickFind::new(tree, &q_raw, 9, &[], allow_new_page && !name.is_empty())
            });
        scan.advance(tree, usize::MAX);
        let (hits, has_exact_label) = scan.finish();
        let exclude = self.reference_session.is_none().then_some(i.node);
        let entries: Rc<[InlineEntry]> = build_link_entries(s, exclude, &q_raw, hits, has_exact_label, allow_new_page).into();
        let key = InlineKey {
            tree_id,
            content_rev,
            lookup_tree_id,
            lookup_content_rev,
            compact_capture,
            templates: Vec::new(),
            kind: InlineKind::Link,
            node: i.node,
            start: i.start,
            query: q_raw,
        };
        let mut cache = self.inline_cache.borrow_mut();
        cache.computes += 1;
        cache.memo = Some((key, Rc::clone(&entries)));
        self.inline_entries_len = entries.len();
    }

    fn rewrite_inline_buffer(
        &mut self,
        node: NodeId,
        range: std::ops::Range<usize>,
        replacement: &str,
        caret: usize,
        cx: &mut Context<Self>,
    ) {
        let before = self.caret();
        let src = self.session.update(cx, |s, _| {
            let src = s.ws.tree.source(node);
            let old = s.ws.tree.node(src).text.clone();
            let next = format!("{}{replacement}{}", &old[..range.start], &old[range.end..]);
            s.ws.tree.set_text(src, &next);
            src
        });
        if let Some(e) = self.edit.as_mut() {
            e.sel = caret..caret;
            e.reversed = false;
            e.marked = None;
        }
        self.commit_typing(src, before, cx);
    }

    fn open_inline_at(&mut self, kind: InlineKind, node: NodeId, start: usize, cx: &mut Context<Self>) {
        self.inline_link_search = None;
        self.inline_hidden = None;
        if kind == InlineKind::Link {
            self.inline_cache.borrow_mut().clear();
        }
        self.inline = Some(Inline { kind, node, start, selected: 0 });
        self.inline_cache.borrow().reveal(0);
        self.ensure_inline_link_search(cx);
        self.inline_entries_len = self.cached_inline_entries(cx).len();
        if self.inline_entries_len == 0 && kind != InlineKind::Link {
            self.hide_inline(cx);
        }
    }

    pub fn check_inline(&mut self, inserted: &str, cx: &mut Context<Self>) {
        let Some((node, caret)) = self.edit.as_ref().and_then(|e| match e.target {
            Target::Text(node) => Some((node, e.caret())),
            _ => None,
        }) else {
            self.close_inline();
            return;
        };
        let text = self.session.read(cx).ws.tree.content(node).text.clone();
        if let Some(i) = &self.inline {
            let (kind, i_node, i_start) = (i.kind, i.node, i.start);
            let from = i_start + trigger_len(kind);
            // Swallow closing brackets typed reflexively (`【【】` / `【【】】`) right after opening
            // `[[` when the query is still empty, normalizing to `]` and keeping the caret inside.
            if kind == InlineKind::Link
                && i_node == node
                && from < caret
                && caret <= text.len()
                && !inserted.is_empty()
                && from + inserted.len() == caret
                && inserted.chars().all(flowie_core::markup::is_link_close_bracket)
            {
                let inserted_chars = inserted.chars().count();
                let close_after = flowie_core::markup::link_trigger_close_bytes(&text[caret..]);
                let after_chars = text[caret..caret + close_after].chars().count();
                if inserted_chars + after_chars <= 2 {
                    let replacement = "]".repeat(inserted_chars + after_chars);
                    self.rewrite_inline_buffer(node, from..caret + close_after, &replacement, from, cx);
                    if let Some(i) = self.inline.as_mut() {
                        i.selected = 0;
                    }
                    self.inline_cache.borrow().reveal(0);
                    self.ensure_inline_link_search(cx);
                    self.inline_entries_len = self.cached_inline_entries(cx).len();
                    return;
                }
            }
            if i_node == node && live_query(kind, i_start, &text, caret).is_some() {
                if let Some(i) = self.inline.as_mut() {
                    i.selected = 0;
                }
                self.inline_cache.borrow().reveal(0);
                self.ensure_inline_link_search(cx);
                self.inline_entries_len = self.cached_inline_entries(cx).len();
                if self.inline_entries_len == 0 && !matches!(self.inline.as_ref().map(|i| i.kind), Some(InlineKind::Link)) {
                    self.hide_inline(cx);
                }
                return;
            }
            self.close_inline();
        } else if let Some((i, emptied_by)) = &self.inline_hidden {
            let (kind, start) = (i.kind, i.start);
            match live_query(kind, start, &text, caret).filter(|_| i.node == node) {
                // Entries match by substring, so a longer query can't match either.
                Some(query) if query.starts_with(emptied_by.as_str()) => {}
                Some(_) => {
                    self.open_inline_at(kind, node, start, cx);
                    if self.inline.is_some() {
                        return;
                    }
                }
                None => self.inline_hidden = None,
            }
        }
        let inserted_chars = inserted.chars().count();
        if inserted_chars == 0 || caret == 0 || caret > text.len() {
            return;
        }
        let before = &text[..caret];
        let after = &text[caret..];
        if inserted_chars <= 4 {
            const PAIR_TRIGGERS: [(&str, usize); 5] = [("【【】】", 2), ("【【】", 1), ("【[】", 1), ("[【】", 1), ("[[]]", 2)];
            if let Some((pat, close_count)) = PAIR_TRIGGERS
                .iter()
                .copied()
                .find(|(pat, _)| before.ends_with(pat) && inserted.chars().any(flowie_core::markup::is_link_close_bracket))
            {
                let start = caret - pat.len();
                let replacement = format!("[[{}", "]".repeat(close_count));
                self.rewrite_inline_buffer(node, start..caret, &replacement, start + 2, cx);
                self.open_inline_at(InlineKind::Link, node, start, cx);
                return;
            }
            if let Some(trig) = flowie_core::markup::LINK_OPEN_TRIGGERS.iter().copied().find(|t| before.ends_with(t)) {
                let start = caret - trig.len();
                let close_bytes = flowie_core::markup::link_trigger_close_bytes(after);
                if trig != "[[" || after[..close_bytes].contains('】') {
                    let close_count = after[..close_bytes].chars().count();
                    let replacement = format!("[[{}", "]".repeat(close_count));
                    self.rewrite_inline_buffer(node, start..caret + close_bytes, &replacement, start + 2, cx);
                }
                self.open_inline_at(InlineKind::Link, node, start, cx);
                return;
            }
        }
        if inserted_chars != 1 {
            return;
        }
        let at_word_start = |pos: usize| pos == 0 || text[..pos].ends_with(char::is_whitespace);
        let kind = if let Some((c, start)) = slash_trigger(&text, caret) {
            Some((InlineKind::Slash(c), start))
        } else if before.ends_with('#') && at_word_start(caret - 1) {
            Some((InlineKind::Tag('#'), caret - 1))
        } else if before.ends_with('@') && at_word_start(caret - 1) {
            Some((InlineKind::Tag('@'), caret - 1))
        } else {
            None
        };
        if let Some((kind, start)) = kind {
            self.open_inline_at(kind, node, start, cx);
        }
    }

    pub fn inline_move(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.inline.as_mut() else { return false };
        let len = self.inline_entries_len;
        if len > 0 {
            i.selected = (i.selected as isize + delta).rem_euclid(len as isize) as usize;
            self.inline_cache.borrow().reveal(i.selected);
        }
        cx.notify();
        true
    }

    pub fn inline_page(&mut self, dir: isize, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.inline.as_mut() else { return false };
        let len = self.inline_entries_len;
        if len > 0 {
            i.selected = (i.selected as isize + dir * 8).clamp(0, (len - 1) as isize) as usize;
            self.inline_cache.borrow().reveal(i.selected);
        }
        cx.notify();
        true
    }

    /// A pointer addresses an item in the immutable batch it actually saw. While a new
    /// `[[` scan runs we keep the old rows painted, but never reinterpret their offsets
    /// against a fresh batch (in particular, an existing link could become New Page).
    fn pick_inline_row(&mut self, shown: &Rc<[InlineEntry]>, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.inline.as_ref() else { return false };
        if ix >= shown.len() || self.edit_target() != Some(Target::Text(i.node)) || self.inline_query(cx).is_none() {
            return false;
        }
        self.ensure_inline_link_search(cx);
        if self.inline_link_search.is_some() || !Rc::ptr_eq(shown, &self.cached_inline_entries(cx)) {
            cx.notify();
            return false;
        }
        self.inline_confirm(Some(ix), window, cx)
    }

    pub fn inline_confirm(&mut self, ix: Option<usize>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.inline.clone() else { return false };
        self.cancel_composition(Some(window), cx);
        if i.kind == InlineKind::Link {
            self.finish_inline_link_search_now(cx);
        }
        let entries = self.cached_inline_entries(cx);
        let chosen_ix = ix.unwrap_or_else(|| i.selected.min(entries.len().saturating_sub(1)));
        let Some(entry) = entries.get(chosen_ix).cloned() else {
            self.close_inline();
            cx.notify();
            return false;
        };
        let before = self.caret();
        let caret = self.edit.as_ref().map(|e| e.caret()).unwrap_or(i.start);
        let edit_text = self.edit_text(cx);
        let close_bytes = if i.kind == InlineKind::Link && caret <= edit_text.len() {
            flowie_core::markup::link_trigger_close_bytes(&edit_text[caret..])
        } else {
            0
        };
        let replace_range = i.start..(caret + close_bytes).min(edit_text.len()).max(i.start);
        self.close_inline();

        if let InlineExec::InsertTemplate(template_id) = entry.exec {
            let zoom = self.model.zoom;
            let vars = local_template_vars();
            let start = self.session.update(cx, |s, _| {
                if !s.ws.tree.contains(i.node) {
                    return None;
                }
                let src = s.ws.tree.source(i.node);
                let old = s.ws.tree.node(src).text.clone();
                let start = old.floor_char_boundary(i.start.min(old.len()));
                let end = old.floor_char_boundary(caret.min(old.len())).max(start);
                let stripped = format!("{}{}", &old[..start], &old[end..]);
                s.ws.tree.set_text(src, &stripped);
                Some(start)
            });
            let mut snap = start.and_then(|_| {
                let ref_s = self.lookup_session().read(cx);
                let src_t = ref_s.ws.tree.source(template_id);
                (src_t != ROOT && ref_s.ws.tree.contains(src_t)).then(|| ref_s.ws.tree.to_items(&[src_t]).into_iter().next()).flatten()
            });
            if self.reference_session.is_some() {
                if let Some(item) = snap.as_mut() {
                    flowie_core::template::detach_item(item);
                }
            }
            let new_caret = match (start, snap) {
                (Some(start), Some(item)) => self
                    .session
                    .update(cx, |s, _| flowie_core::template::insert_template_item(&mut s.ws.tree, item, i.node, start, zoom, &vars)),
                _ => None,
            };
            if let Some(c) = new_caret {
                if !self.model.query.is_empty() {
                    let parent = self.session.read(cx).ws.tree.parent(c.node);
                    if parent != ROOT && parent != zoom {
                        self.model.search_expanded.insert(parent);
                    }
                }
                self.set_edit_only(Some(super::Edit::new(Target::Text(c.node), c.offset)), cx);
            } else if let Some(e) = self.edit.as_mut() {
                e.sel = i.start..i.start;
                e.reversed = false;
                e.marked = None;
            }
            self.commit_structure(before, false, cx);
            cx.notify();
            return true;
        }

        match entry.exec {
            InlineExec::InsertTemplate(_) => unreachable!(),
            InlineExec::LinkNode(target) => self.insert_link_to_replacing(i.node, replace_range, target, window, cx),
            InlineExec::LinkNewPage(name) => self.link_to_new_page_replacing(i.node, replace_range, &name, window, cx),
            InlineExec::InsertText(t_str) => {
                self.replace_edit_text_sealed(replace_range, &t_str, None, false, cx);
            }
            InlineExec::ColorTyping(name) => {
                if !self.edit_allows_inline_formatting(cx) {
                    cx.notify();
                    return false;
                }
                let open = format!("{{{name}}}");
                let pos = replace_range.start + open.len();
                self.replace_edit_text_sealed(replace_range, &format!("{open}{{/}}"), Some(pos..pos), false, cx);
            }
            InlineExec::Dispatch(target) => {
                if let BindingTarget::Command { ref id, ref args } = target {
                    match id.as_str() {
                        "nav.today" => {
                            self.replace_edit_text_sealed(replace_range, &format!("{} ", today()), None, false, cx);
                        }
                        "format.wrap" => {
                            if !self.edit_allows_inline_formatting(cx) {
                                cx.notify();
                                return false;
                            }
                            let open = args.get("open").and_then(|v| v.as_str()).unwrap_or("");
                            let close = args.get("close").and_then(|v| v.as_str()).unwrap_or("");
                            if matches!((open, close), ("$", "$") | ("$$", "$$")) {
                                self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                                let caret = self.edit.as_ref().map_or(0, |e| e.caret());
                                self.open_new_math_bar(open == "$$", caret..caret, String::new(), false, window, cx);
                            } else {
                                let pos = replace_range.start + open.len();
                                self.replace_edit_text_sealed(replace_range, &format!("{open}{close}"), Some(pos..pos), false, cx);
                            }
                        }
                        "format.block_kind" => {
                            if let Some(kind) = args.get("kind").and_then(|v| v.as_str()).and_then(crate::actions::parse_block_kind) {
                                let start = self.session.update(cx, |s, _| {
                                    let src = s.ws.tree.source(i.node);
                                    let old = s.ws.tree.node(src).text.clone();
                                    let start = old.floor_char_boundary(replace_range.start.min(old.len()));
                                    let end = old.floor_char_boundary(replace_range.end.min(old.len())).max(start);
                                    let next = format!("{}{}", &old[..start], &old[end..]);
                                    s.ws.tree.set_text(src, &next);
                                    s.ws.tree.set_kind(i.node, kind);
                                    start
                                });
                                if let Some(e) = self.edit.as_mut() {
                                    e.sel = start..start;
                                    e.reversed = false;
                                    e.marked = None;
                                }
                                self.commit_structure(before, false, cx);
                            } else {
                                self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            }
                        }
                        "format.link" => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            cx.emit(PageEvent::OpenPalette(PaletteRequest::Link { editing_node: Some(i.node) }));
                        }
                        "outline.mirror" => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            cx.emit(PageEvent::OpenPalette(PaletteRequest::Mirror));
                        }
                        "outline.move_to" => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            cx.emit(PageEvent::OpenPalette(PaletteRequest::Move));
                        }
                        "nav.whats_new" => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            cx.emit(PageEvent::Navigate(PageRoute::WhatsNew));
                        }
                        "file.insert_image" => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            self.pick_and_insert_images(None, cx);
                        }
                        "file.export_package" => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            cx.emit(PageEvent::OpenOverlay(OverlayRequest::ExportPackage));
                        }
                        "outline.manage_templates" => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            cx.emit(PageEvent::OpenOverlay(OverlayRequest::Templates(None)));
                        }
                        _ => {
                            self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                            cx.emit(PageEvent::Dispatch(target));
                        }
                    }
                } else {
                    self.replace_edit_text_sealed(replace_range, "", None, false, cx);
                    cx.emit(PageEvent::Dispatch(target));
                }
            }
        }
        cx.notify();
        true
    }

    pub fn insert_link_to(&mut self, node: NodeId, at: usize, target: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let len = {
            let s = self.session.read(cx);
            if !s.ws.tree.contains(node) {
                return;
            }
            s.ws.tree.content(node).text.len()
        };
        let at = at.min(len);
        self.insert_link_to_replacing(node, at..at, target, window, cx);
    }

    fn insert_link_to_replacing(
        &mut self,
        node: NodeId,
        replace: std::ops::Range<usize>,
        target: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = {
            if !self.session.read(cx).ws.tree.contains(node) {
                return;
            }
            let s = self.lookup_session().read(cx);
            let raw_label = s.node_label(target);
            let extracted = flowie_core::markup::default_link_label(&raw_label);
            let label = if extracted.is_empty() { raw_label.replace(['[', ']'], "") } else { extracted };
            format!("[{label}](flowie:{target})")
        };
        if self.edit_target() != Some(Target::Text(node)) {
            self.start_edit(Target::Text(node), replace.start, window, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        self.replace_edit_text_sealed(replace, &link, None, false, cx);
    }

    pub fn link_to_new_page(&mut self, node: NodeId, at: usize, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.link_to_new_page_replacing(node, at..at, name, window, cx);
    }

    fn link_to_new_page_replacing(
        &mut self,
        node: NodeId,
        replace: std::ops::Range<usize>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.caret();
        let in_note = matches!(self.edit_target(), Some(Target::Note(n)) if n == node);
        let created = self.session.update(cx, |s, _| {
            if !s.ws.tree.contains(node) {
                return None;
            }
            let n = s.ws.tree.children(ROOT).len();
            let page = s.ws.tree.create_at(ROOT, n, name);
            let page_name = s.node_label(page);
            let extracted = flowie_core::markup::default_link_label(&page_name);
            let label = if extracted.is_empty() { page_name.replace(['[', ']'], "") } else { extracted };
            let link = format!("[{label}](flowie:{page})");
            let src = s.ws.tree.source(node);
            let old = if in_note { s.ws.tree.node(src).note.clone() } else { s.ws.tree.node(src).text.clone() };
            let start = old.floor_char_boundary(replace.start.min(old.len()));
            let end = old.floor_char_boundary(replace.end.min(old.len())).max(start);
            let next = format!("{}{link}{}", &old[..start], &old[end..]);
            if in_note {
                s.ws.tree.set_note(src, &next);
            } else {
                s.ws.tree.set_text(src, &next);
            }
            Some((page_name, start + link.len()))
        });
        let Some((page_name, new_caret)) = created else { return };
        let target = if in_note { Target::Note(node) } else { Target::Text(node) };
        self.set_edit_only(Some(super::Edit::new(target, new_caret)), cx);
        window.focus(&self.focus, cx);
        self.commit_structure(before, false, cx);
        cx.emit(PageEvent::Toast(t!("toast.page_created", name = page_name)));
    }

    pub fn render_inline(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let i = self.inline.clone()?;
        let edit = self.edit.as_ref()?;
        let layout = edit.layout.clone()?;
        let caret = edit.caret();
        let map = self.ensure_edit_map(cx);
        let (trigger, line) = layout.position_for_raw(i.start.min(caret), map)?;
        // Keep the left edge steady as the query grows, but avoid covering a wrapped caret.
        let (cursor, line) = layout.position_for_raw(caret, map).unwrap_or((trigger, line));
        let anchor = point(trigger.x, cursor.y);
        self.ensure_inline_link_search(cx);
        let entries = self.cached_inline_entries(cx);
        if entries.is_empty() {
            return None;
        }
        let slash = matches!(i.kind, InlineKind::Slash(_));
        let frame = InlineFrame::measure(window.viewport_size(), anchor, line, cx.theme().ui_scale, entries.len(), slash);
        let selected = i.selected.min(entries.len() - 1);
        let (handle, motion) = {
            let mut cache = self.inline_cache.borrow_mut();
            let key = (i.kind, i.node, i.start);
            if cache.session_key != Some(key) {
                cache.session_key = Some(key);
                cache.entrance = EnterAnim::start(cx);
            }
            let motion = cache.entrance.sample(window, cx);
            // Only an explicit cursor move or a changed viewport should follow the cursor.
            // An ordinary redraw must leave wheel / touch scrolling alone.
            if cache.viewport.replace((frame.height, frame.row)) != Some((frame.height, frame.row)) {
                cache.reveal(selected);
            }
            (cache.list.clone(), motion)
        };
        let page_for_range = cx.entity();
        let page_for_pick = cx.entity();
        let entries_for_range = Rc::clone(&entries);
        let entries_for_pick = Rc::clone(&entries);
        Some(inline_completion_popover_with_motion(
            InlineCompletionProps { frame, count: entries.len(), selected, list_handle: handle, bar_handle: self.popup_scroll.clone() },
            motion,
            move |visible, app| {
                page_for_range.update(app, |page, cx| {
                    #[cfg(test)]
                    {
                        let mut cache = page.inline_cache.borrow_mut();
                        cache.largest_slice = cache.largest_slice.max(visible.len());
                    }
                    visible
                        .map(|ix| {
                            let entry = &entries_for_range[ix];
                            let shortcut = slash.then(|| slash_entry_shortcut(&entry.exec, page.config.read(cx).config())).flatten();
                            let detail = shortcut.as_deref().map(platform::key_text);
                            let detail = detail.as_deref().unwrap_or(&entry.detail);
                            InlineCompletionItem {
                                icon: entry.icon,
                                prefix: entry.prefix.clone().into(),
                                label: entry.label.clone().into(),
                                detail: detail.to_owned().into(),
                                indent: entry.indent,
                            }
                        })
                        .collect()
                })
            },
            move |ix, window, app| {
                let shown = Rc::clone(&entries_for_pick);
                page_for_pick.update(app, |this, cx| {
                    this.pick_inline_row(&shown, ix, window, cx);
                });
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use crate::services::session::DocumentSession;
    use flowie_core::Tree;
    use flowie_doc::Workspace;
    use gpui::{px, size, AppContext, TestAppContext};

    #[gpui::test]
    fn stale_link_row_cannot_create_a_page_or_steal_the_next_enter(cx: &mut TestAppContext) {
        let mut tree = crate::outline::search_work::large_test_tree();
        let draft = tree.create_at(ROOT, 0, "");
        let roots = tree.children(ROOT).len();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        cx.run_until_parked();
        page.update_in(cx, |page, window, cx| {
            page.start_edit(Target::Text(draft), 0, window, cx);
            page.replace_edit_text(0..0, "[", false, cx);
            page.replace_edit_text(1..1, "[", false, cx);
            page.replace_edit_text(2..2, "item 4096", false, cx);
        });
        cx.run_until_parked();
        let old = page.read_with(cx, |page, cx| page.cached_inline_entries(cx));
        assert!(matches!(old[0].exec, InlineExec::LinkNode(NodeId(4096))));
        page.update_in(cx, |page, window, cx| {
            let end = page.edit_text(cx).len();
            page.replace_edit_text(end..end, " fresh", false, cx);
            assert!(Rc::ptr_eq(&old, &page.cached_inline_entries(cx)));
            assert!(!page.pick_inline_row(&old, 0, window, cx));
            assert!(page.inline_link_search.is_some(), "a stale click must not force a synchronous scan");
        });
        cx.run_until_parked();
        page.update_in(cx, |page, window, cx| {
            let create = page.cached_inline_entries(cx);
            assert!(matches!(create[0].exec, InlineExec::LinkNewPage(_)));
            assert!(!page.pick_inline_row(&old, 0, window, cx));
            assert_eq!(page.edit_text(cx), "[[item 4096 fresh");
            page.replace_edit_text(2.."[[item 4096 fresh".len(), "item 4095", false, cx);
            assert!(!page.pick_inline_row(&create, 0, window, cx));
            assert!(page.inline_confirm(None, window, cx), "Enter resolves only the newest query");
        });
        cx.run_until_parked();
        session.read_with(cx, |s, _| {
            assert_eq!(s.ws.tree.children(ROOT).len(), roots);
            assert_eq!(s.ws.tree.node(draft).text, format!("[item 4095](flowie:{})", NodeId(4095)));
        });
    }

    #[gpui::test]
    fn inline_templates_window_follow_filter_and_pick_the_same_row(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let draft = tree.create_at(ROOT, 0, "");
        let mut templates = Vec::new();
        let long = "W".repeat(40);
        for ix in 1..=96 {
            let id = tree.create_at(ROOT, ix, &format!("Source {ix}"));
            let abbr = if ix == 96 { long.clone() } else { format!("q{ix}") };
            templates.push(TemplateEntry::with_meta(id, &format!("Heading {ix}"), &abbr));
        }
        let session = cx.new(|_| {
            let mut s = DocumentSession::new(Workspace::new(tree), None, &[], None);
            s.templates = templates;
            s
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        cx.simulate_resize(size(px(320.), px(600.)));
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(draft), 0, window, cx));
        cx.run_until_parked();
        page.update(cx, |p, cx| p.replace_edit_text(0..0, "/", false, cx));
        cx.run_until_parked();
        page.update(cx, |p, cx| assert!(p.inline_move(-1, cx)));
        cx.run_until_parked();
        let tail = SLASH_ACTIONS.len() + 95;
        let visible = |p: &NodePage, index: usize| {
            let cache = p.inline_cache.borrow();
            let size = cache.list.0.borrow().last_item_size.expect("inline list was measured");
            let height = px(f32::from(size.contents.height) / p.inline_entries_len as f32);
            let top = p.popup_scroll.offset().y + height * index as f32;
            assert_eq!(p.inline.as_ref().unwrap().selected, index);
            assert!(height > px(0.) && top >= px(0.) && top + height <= p.popup_scroll.bounds().size.height);
            assert!((1..=11).contains(&cache.largest_slice));
        };
        page.read_with(cx, |p, _| visible(p, tail));
        page.update(cx, |p, cx| assert!(p.inline_page(-1, cx)));
        cx.run_until_parked();
        page.read_with(cx, |p, _| visible(p, tail - 8));
        page.update(cx, |p, cx| {
            p.popup_scroll.set_offset(point(px(0.), px(-40.)));
            cx.notify();
        });
        cx.run_until_parked();
        page.update(cx, |p, cx| {
            assert_eq!(p.popup_scroll.offset().y, px(-40.), "a redraw must not snap back to the keyboard cursor");
            assert_eq!(p.inline_cache.borrow().computes, 1);
            p.replace_edit_text(1..1, &long, false, cx);
        });
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            visible(p, 0);
            assert_eq!(p.popup_scroll.offset().y, px(0.));
            let current = p.cached_inline_entries(cx);
            assert_eq!(current.len(), 1);
            assert_eq!(current[0].label, "Heading 96");
            assert!(current[0].detail.starts_with(&format!("/{long}")));
            assert!(p.pick_inline_row(&current, 0, window, cx));
        });
        session.read_with(cx, |s, _| assert_eq!(s.ws.tree.node(draft).text, "Source 96"));
    }

    #[test]
    fn slash_menu_resolves_bound_and_user_overridden_shortcuts() {
        use super::{slash_entry_shortcut, InlineExec};
        use crate::actions::{kind_target, wrap_target};
        use crate::config::AppConfig;
        use flowie_core::BlockKind;

        let mut cfg = AppConfig::default();
        assert!(slash_entry_shortcut(&InlineExec::Dispatch(wrap_target("**", "**")), &cfg).is_some());
        assert!(slash_entry_shortcut(&InlineExec::Dispatch(wrap_target("$", "$")), &cfg).is_some());
        assert!(slash_entry_shortcut(&InlineExec::Dispatch(BindingTarget::simple("nav.today")), &cfg).is_none());
        assert!(slash_entry_shortcut(&InlineExec::Dispatch(kind_target(BlockKind::H1)), &cfg).is_none());

        cfg.set_shortcut_override("kind-h1", vec!["alt-1".into()]);
        assert_eq!(slash_entry_shortcut(&InlineExec::Dispatch(kind_target(BlockKind::H1)), &cfg).as_deref(), Some("alt-1"));
    }
}
