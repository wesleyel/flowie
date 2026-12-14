//! The outline operations exposed to agents, run on `AppShell`. The socket itself,
//! which sits below the shell, is `crate::agent`.

use flowie_core::short_id::Lookup;
use flowie_core::{io, journal, search::today, BlockKind, NodeId, ShortIds, ROOT};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{App, Context, Entity};
use serde_json::{json, Value};

use crate::agent::{self as agent, Listener, Prepared, Reply};
use crate::config::AgentMode;
use crate::outline::node_page::Target;
use crate::page::PageRoute;
use crate::shell::app_shell::AppShell;
use flowie_ui::ui::anim::{self, Channel};

/// Answer agent requests on `listener` for `shell`; `show` opens or focuses the window
/// (and, when a `.flowie` package path is passed, opens its import dialog once the window is
/// attached), and `toggle_capture` opens or dismisses Quick Capture (`flowie --capture`).
pub fn start_agent(
    listener: Listener,
    shell: Entity<AppShell>,
    show: Rc<dyn Fn(Option<std::path::PathBuf>, &mut App)>,
    toggle_capture: Rc<dyn Fn(&mut App)>,
    cx: &mut App,
) {
    let prepare = {
        let shell = shell.clone();
        Rc::new(move |req: &agent::Request, cx: &mut App| image_read(req, &shell, cx)) as agent::Prepare
    };
    let shell_for_handler = shell.clone();
    let job_tx = agent::start(
        listener,
        Rc::new(move |req, cx| {
            if req.method == agent::APP_CAPTURE {
                toggle_capture(cx);
                Ok(Reply::Plain("ok".to_string()))
            } else if req.method == agent::APP_ACTIVATE || req.method == agent::APP_OPEN {
                // Only opens the import dialog: nothing changes until the user says so.
                let path =
                    req.params.get("path").and_then(Value::as_str).map(std::path::PathBuf::from).filter(|p| crate::share::is_package(p));
                show(path, cx);
                Ok(Reply::Plain("ok".to_string()))
            } else {
                if let Some(res) = crate::debug_hooks::hooks().and_then(|h| (h.live_rpc)(&shell_for_handler, &req.method, &req.params, cx))
                {
                    return res.map(Reply::Plain);
                }
                shell_for_handler
                    .update(cx, |s, cx| s.handle_agent_reply(&req.method, &req.params, req.file.clone(), req.prepared_reply.clone(), cx))
            }
        }),
        prepare,
        cx,
    );

    // Drive the built-in MCP HTTP server from ConfigStore changes and shut it down on quit.
    let (config_store, db_path, initial_mode, initial_http) = {
        let s = shell.read(cx);
        let cfg = s.config.read(cx).config().clone();
        let db = s.session.read(cx).db_path.clone().unwrap_or_else(|| std::path::PathBuf::from("flowie.sqlite"));
        (s.config.clone(), db, cfg.agent, cfg.agent_http)
    };
    let http_ctrl = agent::http_server::McpHttpController::new(db_path, agent::http_server::dispatch_via_agent_queue(job_tx));
    http_ctrl.apply(initial_mode, &initial_http);
    agent::http_server::register_live_controller(http_ctrl.clone());

    let http_for_sub = http_ctrl.clone();
    cx.subscribe(&config_store, move |store, ev: &crate::services::config_store::ConfigEvent, cx| {
        if matches!(ev, crate::services::config_store::ConfigEvent::Changed { agent: true, .. }) {
            let cfg = store.read(cx).config().clone();
            http_for_sub.apply(cfg.agent, &cfg.agent_http);
        }
    })
    .detach();

    cx.on_app_quit(move |_| {
        http_ctrl.shutdown();
        async {}
    })
    .detach();
}

/// Prepare blocking agent work off the UI thread:
/// - `attach_image {path}` reads an external file inside the user's chosen image folder.
/// - `read_image {id|ids}` reads, downscales and base64-encodes stored outline images.
///
/// Refusals for disabled/read-only modes stay on the main handler path.
pub fn image_read(req: &agent::Request, shell: &Entity<AppShell>, cx: &mut App) -> Option<agent::FileRead> {
    let cfg = shell.read(cx).config.read(cx).config().clone();
    match req.method.as_str() {
        "attach_image" => {
            if cfg.agent != AgentMode::ReadWrite {
                return None;
            }
            let path = s(&req.params, "path")?.to_string();
            let folder = cfg.agent_image_folder;
            Some(Box::new(move || {
                let folder = folder.ok_or(NO_IMAGE_FOLDER)?;
                let root = std::path::PathBuf::from(&folder.path);
                crate::services::folder_access::read_file_in(&root, &folder.bookmark_bytes(), &path, flowie_core::images::MAX_BYTES)
                    .map(Prepared::File)
            }))
        }
        "read_image" => {
            if cfg.agent == AgentMode::Off {
                return None;
            }
            let resolved = shell.update(cx, |s, cx| s.resolve_read_image_targets(&req.params, cx));
            Some(Box::new(move || {
                let (targets, opts) = resolved?;
                agent::image_codec::build_read_image_blocks(&targets, opts).map(Reply::Content).map(Prepared::Reply)
            }))
        }
        _ => None,
    }
}

const NO_IMAGE_FOLDER: &str = "No image folder is set. The user can choose one in Flowie → Settings → Agent → Image folder; attach_image reads files only from there.";

const WRITES: [&str; 9] = ["create", "patch", "update", "move", "delete", "journal", "complete", "attach_image", "batch"];

impl AppShell {
    /// Text-only convenience wrapper around [`Self::handle_agent_reply`].
    pub fn handle_agent(&mut self, method: &str, p: &Value, file: Option<Vec<u8>>, cx: &mut Context<Self>) -> Result<String, String> {
        self.handle_agent_reply(method, p, file, None, cx).and_then(Reply::into_text)
    }

    /// `file` and `prepared_reply` are populated off the UI thread by [`image_read`] when needed.
    pub fn handle_agent_reply(
        &mut self,
        method: &str,
        p: &Value,
        file: Option<Vec<u8>>,
        prepared_reply: Option<Reply>,
        cx: &mut Context<Self>,
    ) -> Result<Reply, String> {
        if let Some(handle_shot) = crate::debug_hooks::hooks().map(|h| h.handle_shot) {
            if method == "shot.idle" {
                return handle_shot(self, "idle", p, cx).map(Reply::Plain);
            }
            flowie_ui::ui::probe::called();
            if let Some(m) = method.strip_prefix("shot.") {
                let result = handle_shot(self, m, p, cx).map(Reply::Plain);
                cx.notify();
                return result;
            }
        }
        match self.config.read(cx).config().agent {
            AgentMode::Off => return Err("Agent access is turned off in Flowie → Settings → Agent.".into()),
            AgentMode::ReadOnly if WRITES.contains(&method) => {
                return Err("Flowie is in read-only mode for agents. The user can allow edits in Flowie → Settings → Agent.".into());
            }
            _ => {}
        }
        let result = match method {
            "current" => Ok(Reply::Plain(self.agent_current(cx))),
            "search" => self.agent_search(p, cx).map(Reply::Plain),
            "read" => self.agent_read(p, cx).map(Reply::Plain),
            "read_image" => match prepared_reply {
                Some(reply) => Ok(reply),
                None => self.agent_read_image(p, cx),
            },
            "starred" => Ok(Reply::Plain(self.agent_starred(cx))),
            "open" => self.agent_open(p, cx).map(Reply::Plain),
            "create" => self.agent_create(p, cx).map(Reply::Plain),
            "patch" => self.agent_patch(p, cx).map(Reply::Plain),
            "update" => self.agent_update(p, cx).map(Reply::Plain),
            "complete" => self.agent_complete(p, cx).map(Reply::Plain),
            "move" => self.agent_move(p, cx).map(Reply::Plain),
            "delete" => self.agent_delete(p, cx).map(Reply::Plain),
            "journal" => self.agent_journal(p, cx).map(Reply::Plain),
            "attach_image" => self.agent_attach_image(p, file, cx).map(Reply::Plain),
            "batch" => self.agent_batch(p, cx).map(Reply::Plain),
            _ => Err(format!("unknown method {method}")),
        };
        cx.notify();
        result
    }
}

fn s<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}

fn n(p: &Value, k: &str) -> Option<u64> {
    p.get(k).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
}

/// Reference lookup taken before a write, so `[…]` tags resolve without borrowing the tree.
struct RefScope {
    short: ShortIds,
    ids: HashSet<NodeId>,
    special: HashMap<String, NodeId>,
}

/// Resolve an Outline MD tag reference: short id, full id, `home`, `current`, `today` or a date.
fn resolve_ref(scope: &RefScope, reference: &str) -> Result<NodeId, String> {
    if let Some(id) = scope.special.get(reference) {
        return Ok(*id);
    }
    if let Ok(id) = reference.parse::<NodeId>() {
        if scope.ids.contains(&id) {
            return Ok(id);
        }
    }
    match scope.short.resolve(reference) {
        Ok(id) => Ok(id),
        Err(Lookup::Invalid) => {
            Err(format!("`{reference}` is not a bullet id; use an id from read/search, home, current, today or a YYYY-MM-DD page"))
        }
        Err(Lookup::NotFound) => Err(format!("no bullet with id {reference}")),
        Err(Lookup::Ambiguous(ids)) => Err(format!(
            "id {reference} is ambiguous; it could be {}",
            ids.iter().map(|id| scope.short.short(*id)).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Every `at:` / `after:` / `parent:` / `mirror:` reference in a document.
fn outline_refs(items: &[io::Item]) -> Vec<String> {
    fn walk(item: &io::Item, out: &mut Vec<String>) {
        for reference in [&item.tags.at, &item.tags.after, &item.tags.parent, &item.tags.mirror].into_iter().flatten() {
            out.push(reference.clone());
        }
        for child in &item.children {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    for item in items {
        walk(item, &mut out);
    }
    out
}

/// Image paths a document asks for.
fn collect_images(items: &[io::Item], out: &mut Vec<String>) {
    for item in items {
        if item.kind == BlockKind::Image && !item.image.is_empty() {
            out.push(item.image.clone());
        }
        collect_images(&item.children, out);
    }
}

/// Swap requested image paths for the stored image names they resolved to.
fn apply_images(items: &mut [io::Item], stored: &HashMap<String, String>) {
    for item in items {
        if item.kind == BlockKind::Image {
            if let Some(name) = stored.get(&item.image) {
                item.image = name.clone();
            }
        }
        apply_images(&mut item.children, stored);
    }
}

impl AppShell {
    /// Agents write links with the short ids they were shown:
    /// `[label](flowie:3f9a1c)` is stored with the full id.
    fn expand_links(&self, text: &str, cx: &App) -> Result<String, String> {
        const MARK: &str = "](flowie:";
        if !text.contains(MARK) {
            return Ok(text.to_string());
        }
        let sess = self.session.read(cx);
        let mut short = sess.short_ids.borrow_mut();
        short.update(&sess.ws.tree);
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(i) = rest.find(MARK) {
            let start = i + MARK.len();
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            let len = rest.find(|c: char| !(c.is_ascii_hexdigit() || c == '-')).unwrap_or(rest.len());
            let (target, after) = rest.split_at(len);
            if target.parse::<NodeId>().is_ok() {
                out.push_str(target);
            } else {
                let id = short.resolve(target).map_err(|e| match e {
                    Lookup::Ambiguous(_) => format!("link target flowie:{target} is ambiguous; use more digits"),
                    _ => format!("link target flowie:{target} is not a bullet id"),
                })?;
                out.push_str(&id.to_string());
            }
            rest = after;
        }
        out.push_str(rest);
        Ok(out)
    }

    fn shorten_links(&self, text: &str, cx: &App) -> String {
        const MARK: &str = "](flowie:";
        if !text.contains(MARK) {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(i) = rest.find(MARK) {
            let start = i + MARK.len();
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            let len = rest.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len());
            let (target, after) = rest.split_at(len);
            match target.parse::<NodeId>() {
                Ok(id) => out.push_str(&self.sid(id, cx)),
                Err(()) => out.push_str(target),
            }
            rest = after;
        }
        out.push_str(rest);
        out
    }

    fn sid(&self, id: NodeId, cx: &App) -> String {
        let sess = self.session.read(cx);
        let mut short = sess.short_ids.borrow_mut();
        short.update(&sess.ws.tree);
        short.short(id)
    }

    pub fn agent_node(&mut self, p: &Value, key: &str, cx: &mut Context<Self>) -> Result<NodeId, String> {
        self.agent_node_with(p, key, true, cx)
    }

    fn agent_existing_node(&mut self, p: &Value, key: &str, cx: &mut Context<Self>) -> Result<NodeId, String> {
        self.agent_node_with(p, key, false, cx)
    }

    fn agent_node_with(&mut self, p: &Value, key: &str, create_day: bool, cx: &mut Context<Self>) -> Result<NodeId, String> {
        let v = p.get(key).ok_or_else(|| format!("missing `{key}`"))?;
        let bad = || format!("`{key}` must be a bullet id (from read/search), \"home\", \"current\", \"today\" or a YYYY-MM-DD day");
        let zoom = self.page_host.read(cx).current_zoom(cx);
        let raw_opt = v.as_str().map(|s| s.trim().trim_start_matches("id:").to_string());
        let resolved = self.session.update(cx, |sess, _| {
            let day = |sess: &mut crate::services::session::DocumentSession, date: &str| {
                if create_day {
                    Ok(journal::ensure_day(&mut sess.ws.tree, date, false))
                } else {
                    journal::find_day(&sess.ws.tree, date).ok_or_else(|| format!("there is no journal page for {date}"))
                }
            };
            let id = match raw_opt.as_deref() {
                Some("home") | Some("root") => ROOT,
                Some("current") => zoom,
                Some("today") => day(sess, &today())?,
                Some(s) if journal::is_date(s) => day(sess, s)?,
                Some(s) => match s.parse::<NodeId>() {
                    Ok(id) => id,
                    Err(()) => {
                        let mut short = sess.short_ids.borrow_mut();
                        short.update(&sess.ws.tree);
                        match short.resolve(s) {
                            Ok(id) => id,
                            Err(Lookup::Invalid) => return Err(bad()),
                            Err(Lookup::NotFound) => return Err(format!("no bullet with id {s}")),
                            Err(Lookup::Ambiguous(ids)) => {
                                let list: Vec<String> = ids.iter().map(|id| short.short(*id)).collect();
                                return Err(format!("id {s} is ambiguous; it could be {}", list.join(", ")));
                            }
                        }
                    }
                },
                None => return Err(bad()),
            };
            let id = sess.ws.tree.resolve(id);
            if id != ROOT && !sess.ws.tree.contains(id) {
                let mut short = sess.short_ids.borrow_mut();
                short.update(&sess.ws.tree);
                return Err(format!("no bullet with id {}", short.short(id)));
            }
            Ok(id)
        })?;
        Ok(resolved)
    }

    fn path_of(&self, id: NodeId, cx: &App) -> String {
        let sess = self.session.read(cx);
        let mut parts = vec!["Home".to_string()];
        for a in sess.ws.tree.ancestors(id) {
            parts.push(sess.node_label(a).chars().take(40).collect());
        }
        parts.join(" › ")
    }

    fn line_for(&self, id: NodeId, cx: &App) -> String {
        self.line_for_with(id, false, cx)
    }

    /// `outline` appends the canonical Outline MD `[…]` tag block so the line can be fed back to
    /// `create` or `patch` without losing identity, mirror, star or fold state.
    fn line_for_with(&self, id: NodeId, outline: bool, cx: &App) -> String {
        let sess = self.session.read(cx);
        let node = sess.ws.tree.node(id);
        let src = sess.ws.tree.node(sess.ws.tree.source(id));
        let kind = sess.ws.tree.kind(id);
        let text = self.shorten_links(&src.text, cx);
        let body = match kind {
            BlockKind::H1 => format!("# {text}"),
            BlockKind::H2 => format!("## {text}"),
            BlockKind::H3 => format!("### {text}"),
            BlockKind::Todo => format!("[{}] {text}", if src.completed { "x" } else { " " }),
            BlockKind::Quote => format!("> {text}"),
            BlockKind::Code => format!("`{text}`"),
            _ if src.completed => format!("~~{text}~~"),
            _ => text,
        };
        let mut tags = vec![format!("id:{}", self.sid(id, cx))];
        if node.mirror != ROOT {
            tags.push(format!("mirror of id:{}", self.sid(node.mirror, cx)));
        }
        if kind == BlockKind::Image {
            if let Some(info) = sess.ws.blobs.get(&src.image).filter(|b| b.width > 0 && b.height > 0) {
                tags.push(format!("image {}×{}", info.width, info.height));
            } else {
                tags.push("image".to_string());
            }
        } else if !matches!(
            kind,
            BlockKind::Bullet | BlockKind::H1 | BlockKind::H2 | BlockKind::H3 | BlockKind::Todo | BlockKind::Quote | BlockKind::Code
        ) {
            tags.push(kind.name().to_string());
        }
        if outline {
            let short = |id: NodeId| self.sid(id, cx);
            let mut block = vec![format!("id:{}", short(id))];
            if node.mirror != ROOT {
                block.push(format!("mirror:{}", short(node.mirror)));
            }
            if node.collapsed && !sess.ws.tree.children(id).is_empty() {
                block.push("collapsed".into());
            }
            if sess.ws.tree.is_starred(id) {
                block.push("star".into());
            }
            if kind == BlockKind::Paragraph {
                block.push("kind:paragraph".into());
            } else if kind == BlockKind::Image && !src.image.is_empty() {
                block.push(format!("image:{}", src.image));
            }
            return format!("{body}  [{}]", block.join(", "));
        }
        format!("{body}  [{}]", tags.join(", "))
    }

    fn write_tree(&self, id: NodeId, depth: usize, max: usize, out: &mut String, cx: &App) {
        self.write_tree_as(id, depth, max, out, false, cx)
    }

    fn write_tree_as(&self, id: NodeId, depth: usize, max: usize, out: &mut String, outline: bool, cx: &App) {
        let sess = self.session.read(cx);
        let pad = "  ".repeat(depth);
        out.push_str(&format!("{pad}- {}\n", self.line_for_with(id, outline, cx)));
        let src = sess.ws.tree.source(id);
        let note = &sess.ws.tree.node(src).note;
        for l in self.shorten_links(note, cx).lines() {
            out.push_str(&format!("{pad}  > {l}\n"));
        }
        let kids = sess.ws.tree.children(src);
        if kids.is_empty() {
            return;
        }
        if depth + 1 >= max {
            out.push_str(&format!("{pad}  - … {} more (read id:{} to expand)\n", sess.ws.tree.descendants(src).len(), self.sid(id, cx)));
            return;
        }
        for &k in kids {
            self.write_tree_as(k, depth + 1, max, out, outline, cx);
        }
    }

    pub(super) fn agent_read(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        if let Some(ids) = p.get("ids") {
            let ids = Self::id_list(&json!({ "ids": ids }))?;
            let mut parts = Vec::new();
            for id in ids {
                let mut one = p.clone();
                if let Some(o) = one.as_object_mut() {
                    o.remove("ids");
                }
                one["id"] = id;
                parts.push(self.agent_read(&one, cx)?);
            }
            return Ok(parts.join("\n---\n\n"));
        }
        let id = if p.get("id").is_some() { self.agent_existing_node(p, "id", cx)? } else { ROOT };
        let depth = n(p, "depth").unwrap_or(3).clamp(1, 20) as usize;
        let outline = matches!(s(p, "format"), Some("outline"));
        let sess = self.session.read(cx);
        let mut out = String::new();
        if id == ROOT {
            out.push_str("# Home  [id:home]\n");
            for &k in sess.ws.tree.children(ROOT) {
                self.write_tree_as(k, 0, depth, &mut out, outline, cx);
            }
        } else {
            out.push_str(&format!("Path: {}\n", self.path_of(id, cx)));
            let src = sess.ws.tree.source(id);
            out.push_str(&format!("# {}\n", self.line_for(id, cx)));
            for l in self.shorten_links(&sess.ws.tree.node(src).note, cx).lines() {
                out.push_str(&format!("> {l}\n"));
            }
            for &k in sess.ws.tree.children(src) {
                self.write_tree_as(k, 0, depth, &mut out, outline, cx);
            }
            let links = sess.ws.tree.backlinks(src);
            if !links.is_empty() {
                out.push_str(&format!(
                    "\nLinked from: {}\n",
                    links.iter().map(|l| format!("id:{}", self.sid(*l, cx))).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        if sess.ws.tree.children(sess.ws.tree.source(id)).is_empty() && id == ROOT {
            out.push_str("(empty)\n");
        }
        Ok(out)
    }

    pub(super) fn resolve_read_image_targets(
        &mut self,
        p: &Value,
        cx: &mut Context<Self>,
    ) -> Result<(Vec<agent::image_codec::ImageTarget>, agent::image_codec::ReadImageOptions), String> {
        let raw_ids = Self::id_list(p)?;
        if raw_ids.len() > agent::image_codec::MAX_IMAGES_PER_CALL {
            return Err(format!(
                "too many images requested ({}); read at most {} per call",
                raw_ids.len(),
                agent::image_codec::MAX_IMAGES_PER_CALL
            ));
        }
        let opts = agent::image_codec::ReadImageOptions {
            max_edge: agent::image_codec::clamp_max_edge(n(p, "max_edge")),
            include_source: p.get("include_source").and_then(Value::as_bool).unwrap_or(false),
        };
        let mut targets = Vec::with_capacity(raw_ids.len());
        for raw in raw_ids {
            let id = self.agent_existing_node(&json!({ "id": raw }), "id", cx)?;
            if id == ROOT {
                return Err("Home is not an image bullet.".into());
            }
            let short_id = self.sid(id, cx);
            let (caption, path) = {
                let sess = self.session.read(cx);
                let src = sess.ws.tree.source(id);
                let kind = sess.ws.tree.kind(src);
                let node = sess.ws.tree.node(src);
                if kind != BlockKind::Image || node.image.is_empty() {
                    return Err(format!("Bullet id:{short_id} is not an image bullet (it is {}).", kind.name()));
                }
                let caption = self.shorten_links(&node.text, cx);
                let path = sess.ws.image_dir.as_ref().and_then(|d| d.path(&node.image));
                (caption, path)
            };
            targets.push(agent::image_codec::ImageTarget { short_id, caption, path });
        }
        Ok((targets, opts))
    }

    pub(super) fn agent_read_image(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Reply, String> {
        let (targets, opts) = self.resolve_read_image_targets(p, cx)?;
        agent::image_codec::build_read_image_blocks(&targets, opts).map(Reply::Content)
    }

    pub(super) fn agent_search(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        let q = s(p, "query").unwrap_or("").to_string();
        let limit = n(p, "limit").unwrap_or(50).clamp(1, 500) as usize;
        let sess = self.session.read(cx);
        let query = sess.parse_query(&q);
        if query.is_empty() {
            return Err("empty query".into());
        }
        let hits = flowie_doc::find::search(&sess.ws.tree, &query);
        let total = hits.len();
        let mut out = format!(
            "{total} match{} for {q:?}{}\n",
            if total == 1 { "" } else { "es" },
            if total > limit { format!(" (showing {limit})") } else { String::new() }
        );
        for id in hits.into_iter().take(limit) {
            out.push_str(&format!("- {}  — in {}\n", self.line_for(id, cx), self.path_of(id, cx)));
        }
        Ok(out)
    }

    pub(super) fn agent_starred(&self, cx: &App) -> String {
        let sess = self.session.read(cx);
        let mut out = String::from("Starred pages:\n");
        let live: Vec<NodeId> = sess.ws.tree.starred().collect();
        if live.is_empty() {
            out.push_str("(none)\n");
        }
        for id in live {
            out.push_str(&format!("- {}  — in {}\n", self.line_for(id, cx), self.path_of(id, cx)));
        }
        if !sess.saved_searches.is_empty() {
            out.push_str("Saved searches:\n");
            for q in &sess.saved_searches {
                out.push_str(&format!("- {q}\n"));
            }
        }
        out
    }

    pub(super) fn agent_current(&self, cx: &App) -> String {
        let sess = self.session.read(cx);
        let ph = self.page_host.read(cx);
        let np = ph.node_page.read(cx);
        let mut out = String::new();
        if np.model.zoom == ROOT {
            out.push_str("Page: Home  [id:home]\n");
        } else {
            out.push_str(&format!("Path: {}\n", self.path_of(np.model.zoom, cx)));
            out.push_str(&format!("Page: {}\n", self.line_for(np.model.zoom, cx)));
        }
        if !np.model.query.is_empty() {
            out.push_str(&format!("Search: {}\n", np.model.query));
        }
        match ph.active_route(cx) {
            PageRoute::Trash => out.push_str("View: Trash\n"),
            PageRoute::WhatsNew => out.push_str("View: What's New\n"),
            PageRoute::Settings(_) => out.push_str("View: Settings\n"),
            PageRoute::Node(_) => {}
        }
        let edit_target = np.edit.as_ref().map(|e| e.target);
        match edit_target {
            Some(Target::Text(id)) => {
                let real = sess.ws.tree.resolve(id);
                if real != ROOT && sess.ws.tree.contains(real) {
                    out.push_str(&format!("Focused bullet: {}  — in {}\n", self.line_for(real, cx), self.path_of(real, cx)));
                }
            }
            Some(Target::Note(id)) => {
                let real = sess.ws.tree.resolve(id);
                if real != ROOT && sess.ws.tree.contains(real) {
                    out.push_str(&format!("Focused bullet (note): {}  — in {}\n", self.line_for(real, cx), self.path_of(real, cx)));
                }
            }
            _ => {
                if let Some(ids) = np.block_roots(cx) {
                    let live: Vec<NodeId> =
                        ids.into_iter().map(|id| sess.ws.tree.resolve(id)).filter(|&id| id != ROOT && sess.ws.tree.contains(id)).collect();
                    if !live.is_empty() {
                        out.push_str("Selected bullets:\n");
                        for id in live {
                            out.push_str(&format!("- {}  — in {}\n", self.line_for(id, cx), self.path_of(id, cx)));
                        }
                    }
                }
            }
        }
        out.push_str(&self.image_folder_line(cx));
        if let Some(custom) = crate::config::normalized_agent_instructions(&self.config.read(cx).config().agent_instructions) {
            out.push_str("\nUser instructions:\n");
            out.push_str(&custom);
            out.push('\n');
        }
        out
    }

    /// One line telling the agent whether it can attach images, and from where.
    fn image_folder_line(&self, cx: &App) -> String {
        let cfg = self.config.read(cx).config();
        match &cfg.agent_image_folder {
            Some(folder) => format!("Images: reading from {}\n", folder.path),
            None => "Images: no folder set; attach_image and image tags are unavailable until the user picks one in Settings → Agent.\n"
                .to_string(),
        }
    }

    pub(super) fn agent_open(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        let id = self.agent_existing_node(p, "id", cx)?;
        self.page_host.update(cx, |ph, cx| {
            ph.navigate(PageRoute::Node(id), None, cx);
        });
        self.sync_cached_page_state(cx);
        Ok(format!("Showing {} in Flowie", if id == ROOT { "Home".into() } else { format!("id:{}", self.sid(id, cx)) }))
    }

    fn agent_commit(&mut self, touched: &[NodeId], focus_fallback: Option<NodeId>, cx: &mut Context<Self>) {
        let before = self.page_host.read(cx).node_page.read(cx).caret();
        let zoom_was_gone = self.session.update(cx, |sess, cx| {
            if let Some(id) = sess.editing_node() {
                if !sess.ws.tree.contains(sess.ws.tree.resolve(id)) {
                    sess.set_editing_node(None);
                }
            }
            sess.commit_structure(before, None, None, true, true, cx);
            sess.ws.history.seal();
            let z = self.page_host.read(cx).current_zoom(cx);
            z != ROOT && !sess.ws.tree.contains(z)
        });
        if zoom_was_gone {
            self.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Node(ROOT), None, cx));
        }
        if self.config.read(cx).config().agent_follow_edits {
            let target = touched.first().copied().filter(|&id| self.session.read(cx).ws.tree.contains(id)).or(focus_fallback);
            if let Some(target) = target {
                self.agent_focus_target(target, cx);
            }
        }
        self.page_host.update(cx, |ph, cx| {
            ph.node_page.update(cx, |np, cx| {
                for &id in touched {
                    if self.session.read(cx).ws.tree.contains(id) {
                        np.anims.start(id, Channel::Flash, anim::FLASH);
                    }
                }
                cx.notify();
            });
        });
        self.sync_cached_page_state(cx);
    }

    fn agent_focus_target(&mut self, target: NodeId, cx: &mut Context<Self>) {
        let contains = self.session.read(cx).ws.tree.contains(target);
        if target != ROOT && !contains {
            return;
        }
        if target == ROOT {
            self.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Node(ROOT), None, cx));
            return;
        }
        let parent = self.session.read(cx).ws.tree.parent(target);
        let expanded = self.session.update(cx, |sess, _| {
            let mut expanded = false;
            for a in sess.ws.tree.ancestors(target) {
                if sess.ws.tree.node(a).collapsed {
                    sess.ws.tree.set_collapsed(a, false);
                    expanded = true;
                }
            }
            if expanded {
                sess.ws.tree.take_journal();
                sess.ws.persist();
            }
            expanded
        });
        let cur_zoom = self.page_host.read(cx).current_zoom(cx);
        let in_view = {
            let sess = self.session.read(cx);
            target == cur_zoom || sess.ws.tree.is_ancestor(cur_zoom, target)
        };
        let route_is_node = self.page_host.read(cx).is_node_active(cx);
        if !in_view || !route_is_node {
            self.page_host.update(cx, |ph, cx| {
                ph.focus_restore_and_open(parent, target, None, cx);
            });
        } else {
            self.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| {
                    // The commit already spliced the agent's rows in; read the page again only
                    // for what it didn't see: branches unfolded here, or search results left.
                    if !np.model.query.is_empty() && np.model.display_index(target).is_none() {
                        np.model.query.clear();
                        np.refresh_reset(cx);
                    } else if expanded || np.model.display_index(target).is_none() {
                        np.refresh(false, cx);
                    }
                    np.reveal_followed(target);
                });
            });
        }
    }

    pub(super) fn agent_attach_image(&mut self, p: &Value, file: Option<Vec<u8>>, cx: &mut Context<Self>) -> Result<String, String> {
        let bytes = match (file, s(p, "path")) {
            (Some(bytes), _) => bytes,
            (None, Some(_)) => return Err(NO_IMAGE_FOLDER.into()),
            (None, None) => return Err("missing `path` (an image file inside the folder chosen in Settings → Agent)".into()),
        };
        let name = self.session.update(cx, |sess, _| sess.store_image_bytes(&bytes))?;
        self.agent_write(cx, |this, cx| {
            let (parent, index) = this.agent_place(p, true, cx)?;
            let caption = this.expand_links(s(p, "caption").unwrap_or(""), cx)?;
            let id = this.session.update(cx, |sess, _| {
                let id = sess.ws.tree.create_at(parent, index, &caption.replace('\n', " "));
                let mut node = sess.ws.tree.node(id).clone();
                node.kind = BlockKind::Image;
                node.image = name;
                sess.ws.tree.put(node);
                if parent != ROOT && sess.ws.tree.node(parent).collapsed {
                    sess.ws.tree.set_collapsed(parent, false);
                }
                id
            });
            let (w, h) = {
                let sess = this.session.read(cx);
                let info = sess.ws.blobs.get(&sess.ws.tree.node(id).image);
                (info.map_or(0, |b| b.width), info.map_or(0, |b| b.height))
            };
            let msg = format!("Added image [id:{}] ({w}×{h})", this.sid(id, cx));
            Ok(Applied { msg, touched: vec![id], created: vec![id], ..Applied::default() })
        })
    }

    fn agent_place(&mut self, p: &Value, parent_optional: bool, cx: &mut Context<Self>) -> Result<(NodeId, usize), String> {
        if p.get("after").is_some() {
            let after = self.agent_node(p, "after", cx)?;
            if after == ROOT {
                return Err("can't place bullets after Home; use `parent`".into());
            }
            let sess = self.session.read(cx);
            return Ok((sess.ws.tree.parent(after), sess.ws.tree.index_in_parent(after) + 1));
        }
        let parent = if p.get("parent").is_some() || !parent_optional { self.agent_node(p, "parent", cx)? } else { ROOT };
        let sess = self.session.read(cx);
        let parent = sess.ws.tree.source(parent);
        let len = sess.ws.tree.children(parent).len();
        Ok((parent, n(p, "index").map(|i| (i as usize).min(len)).unwrap_or(len)))
    }

    fn agent_write(
        &mut self,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, &mut Context<Self>) -> Result<Applied, String>,
    ) -> Result<String, String> {
        let mark = self.session.read(cx).ws.tree.journal_mark();
        match apply(self, cx) {
            Err(e) => {
                self.session.update(cx, |sess, _| sess.ws.tree.rollback_to(mark));
                Err(e)
            }
            Ok(done) => {
                if self.session.read(cx).ws.tree.journal_mark() == mark {
                    return Ok(done.msg);
                }
                self.agent_commit(&done.touched, done.fallback, cx);
                let live_completed: Vec<NodeId> = {
                    let sess = self.session.read(cx);
                    done.completed.iter().copied().filter(|id| sess.ws.tree.contains(*id)).collect()
                };
                let reduced = flowie_ui::platform::prefers_reduced_motion(cx);
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, _| {
                        for id in live_completed {
                            np.anims.start_respecting(id, Channel::Complete, anim::FLAG, reduced);
                        }
                    });
                });
                Ok(done.msg)
            }
        }
    }

    pub(super) fn agent_create(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        self.agent_write(cx, |this, cx| this.apply_create(p, cx))
    }

    /// A reference snapshot taken before mutating the tree, so `[…]` tag values (short ids,
    /// `home`, `current`, `today`, a journal date) resolve without borrowing the tree.
    fn ref_scope(&mut self, items: &[io::Item], cx: &mut Context<Self>) -> RefScope {
        let zoom = self.page_host.read(cx).current_zoom(cx);
        let mut special: HashMap<String, NodeId> = HashMap::new();
        let mut days: Vec<String> = Vec::new();
        for reference in outline_refs(items) {
            match reference.as_str() {
                "home" | "root" => drop(special.insert(reference, ROOT)),
                "current" => drop(special.insert(reference, zoom)),
                "today" => days.push(today()),
                _ if journal::is_date(&reference) => days.push(reference),
                _ => {}
            }
        }
        if !days.is_empty() {
            self.session.update(cx, |sess, _| {
                for day in days {
                    let id = journal::ensure_day(&mut sess.ws.tree, &day, false);
                    special.insert(day, id);
                }
            });
            special.insert("today".into(), special[&today()]);
        }
        let sess = self.session.read(cx);
        let short = ShortIds::new(&sess.ws.tree);
        let ids: HashSet<NodeId> = sess.ws.tree.nodes().map(|n| n.id).collect();
        RefScope { short, ids, special }
    }

    fn apply_create(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Applied, String> {
        let doc = self.agent_document(p, cx)?;
        if doc.mode == io::Mode::Patch {
            return self.apply_patch_document(doc, cx);
        }
        let editing = self.page_host.read(cx).node_page.read(cx).editing_node();
        let (parent, index) = self.agent_place(p, true, cx)?;
        let scope = self.ref_scope(&doc.items, cx);
        let mut resolve = |reference: &str| resolve_ref(&scope, reference);
        let out = self.session.update(cx, |sess, _| {
            let kids = sess.ws.tree.children(parent).to_vec();
            let placeholder = (kids.len() == 1 && journal::is_blank_placeholder(&sess.ws.tree, kids[0])).then(|| kids[0]);
            let out = sess.ws.tree.insert_outline(parent, index, &doc.items, &mut resolve)?;
            if let Some(ph) = placeholder {
                if editing != Some(ph) {
                    sess.ws.tree.delete(ph);
                }
            }
            if parent != ROOT && sess.ws.tree.node(parent).collapsed {
                sess.ws.tree.set_collapsed(parent, false);
            }
            Ok::<_, String>(out)
        })?;
        let mut applied = self.created_all(parent, &out.roots, &out.anchored, cx);
        if !out.labels.is_empty() {
            let list: Vec<String> = out.labels.iter().map(|(label, id)| format!("${label} = id:{}", self.sid(*id, cx))).collect();
            applied.msg.push_str(&format!("\nLabels: {}", list.join(", ")));
        }
        Ok(applied)
    }

    pub(super) fn agent_patch(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        self.agent_write(cx, |this, cx| {
            let doc = this.agent_document(p, cx)?;
            if doc.mode != io::Mode::Patch {
                return Err("a patch document starts with front matter:\n---\noutline-md: 1\nmode: patch\n---".into());
            }
            this.apply_patch_document(doc, cx)
        })
    }

    fn apply_patch_document(&mut self, doc: io::Document<NodeId>, cx: &mut Context<Self>) -> Result<Applied, String> {
        if doc.items.is_empty() {
            return Err("the patch document has no bullets".into());
        }
        let scope = self.ref_scope(&doc.items, cx);
        let mut resolve = |reference: &str| resolve_ref(&scope, reference);
        let done = self.session.update(cx, |sess, _| sess.ws.tree.apply_edits(&doc.items, &mut resolve))?;
        let touched: Vec<NodeId> = done.iter().map(|(id, _)| *id).filter(|id| self.session.read(cx).ws.tree.contains(*id)).collect();
        let msg = format!(
            "Applied {} edit{} (one undo step):\n- {}",
            done.len(),
            if done.len() == 1 { "" } else { "s" },
            done.iter().map(|(_, line)| line.as_str()).collect::<Vec<_>>().join("\n- ")
        );
        Ok(Applied { msg, touched, ..Applied::default() })
    }

    fn agent_document(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<io::Document<NodeId>, String> {
        let markdown = self.expand_links(s(p, "markdown").ok_or("missing `markdown`")?, cx)?;
        let doc = io::parse_document(&markdown);
        if doc.items.is_empty() {
            return Err("`markdown` contained no bullets".into());
        }
        Ok(io::Document { mode: doc.mode, items: self.resolve_agent_images(doc.items, cx) })
    }

    /// Turn `[image:…]` and `![caption](…)` bullets into stored images, reading from the folder the
    /// user chose in Settings → Agent.
    fn resolve_agent_images(&mut self, mut items: Vec<io::Item>, cx: &mut Context<Self>) -> Vec<io::Item> {
        let folder = self.config.read(cx).config().agent_image_folder.clone();
        let mut wanted: Vec<String> = Vec::new();
        collect_images(&items, &mut wanted);
        if !wanted.is_empty() {
            if let Some(folder) = folder {
                let root = std::path::PathBuf::from(&folder.path);
                let bookmark = folder.bookmark_bytes();
                let mut stored: HashMap<String, String> = HashMap::new();
                for path in wanted {
                    if self.session.read(cx).has_image(&path) {
                        continue;
                    }
                    let Ok(bytes) = crate::services::folder_access::read_file_in(&root, &bookmark, &path, flowie_core::images::MAX_BYTES)
                    else {
                        continue;
                    };
                    if let Ok(name) = self.session.update(cx, |sess, _| sess.store_image_bytes(&bytes)) {
                        stored.insert(path, name);
                    }
                }
                if !stored.is_empty() {
                    apply_images(&mut items, &stored);
                }
            }
        }
        self.page_host.update(cx, |ph, cx| {
            ph.node_page.update(cx, |np, cx| np.resolve_item_images(&mut items, None, cx));
        });
        items
    }

    fn agent_items(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Vec<io::Item>, String> {
        let markdown = self.expand_links(s(p, "markdown").ok_or("missing `markdown`")?, cx)?;
        let items = self.resolve_agent_images(io::parse_any(&markdown), cx);
        if items.is_empty() {
            return Err("`markdown` contained no bullets".into());
        }
        Ok(items)
    }

    fn created(&self, parent: NodeId, top: Vec<NodeId>, cx: &App) -> Applied {
        self.created_all(parent, &top, &[], cx)
    }

    fn created_all(&self, parent: NodeId, top: &[NodeId], also: &[NodeId], cx: &App) -> Applied {
        let sess = self.session.read(cx);
        let mut all = Vec::new();
        for &t in top.iter().chain(also.iter()) {
            all.push(t);
            all.extend(sess.ws.tree.descendants(t));
        }
        let mut msg = format!(
            "Created {} bullet{} under {}:\n",
            all.len(),
            if all.len() == 1 { "" } else { "s" },
            if parent == ROOT { "Home".to_string() } else { format!("id:{}", self.sid(parent, cx)) }
        );
        for &t in top {
            self.write_tree(t, 0, 20, &mut msg, cx);
        }
        Applied { msg: msg.trim_end().to_string(), touched: all, created: top.to_vec(), ..Applied::default() }
    }

    pub(super) fn agent_update(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        self.agent_write(cx, |this, cx| this.apply_update(p, cx))
    }

    fn apply_update(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Applied, String> {
        let id = self.agent_node(p, "id", cx)?;
        if id == ROOT {
            return Err("Home can't be edited".into());
        }
        let kind = match s(p, "kind") {
            Some(k) => Some(
                BlockKind::from_name(k)
                    .ok_or_else(|| format!("unknown kind {k:?}; use bullet, paragraph, h1, h2, h3, todo, numbered, quote or code"))?,
            ),
            None => None,
        };
        if kind == Some(BlockKind::Image) && self.session.read(cx).ws.tree.node(self.session.read(cx).ws.tree.source(id)).image.is_empty() {
            return Err("only a bullet with an image can be kind image; add images with attach_image".into());
        }
        let text = s(p, "text").map(|t| self.expand_links(&t.replace('\n', " "), cx)).transpose()?;
        let note = s(p, "note").map(|n| self.expand_links(n, cx)).transpose()?;
        let mut edit = self.edit_of(id);
        edit.text = text.unwrap_or_default();
        edit.note = note.unwrap_or_default();
        edit.tags.kind = kind;
        match p.get("completed").and_then(Value::as_bool) {
            Some(true) => edit.tags.done = true,
            Some(false) => edit.tags.open = true,
            None => {}
        }
        if let Some(c) = p.get("collapsed").and_then(Value::as_bool) {
            edit.tags.collapsed = Some(c);
        }
        if edit.tags == Default::default() && edit.text.is_empty() && edit.note.is_empty() {
            return Ok(Applied { msg: format!("Nothing changed: {}", self.line_for(id, cx)), ..Applied::default() });
        }
        let before = self.line_for(id, cx);
        self.run_edits(vec![edit], cx)?;
        let after = self.line_for(id, cx);
        if before == after {
            return Ok(Applied { msg: format!("Nothing changed: {after}"), ..Applied::default() });
        }
        Ok(Applied { msg: format!("Updated: {after}"), touched: vec![id], ..Applied::default() })
    }

    /// A one-bullet patch item targeting `id` (the sugar every single-bullet edit uses).
    fn edit_of(&self, id: NodeId) -> io::Item {
        let mut item = io::Item::default();
        item.tags.at = Some(id.to_string());
        item
    }

    /// Apply a patch list as one atomic write.
    fn run_edits(&mut self, items: Vec<io::Item>, cx: &mut Context<Self>) -> Result<Vec<(NodeId, String)>, String> {
        let scope = self.ref_scope(&items, cx);
        let mut resolve = |reference: &str| resolve_ref(&scope, reference);
        self.session.update(cx, |sess, _| sess.ws.tree.apply_edits(&items, &mut resolve))
    }

    pub(super) fn agent_complete(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        self.agent_write(cx, |this, cx| this.apply_complete(p, cx))
    }

    fn apply_complete(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Applied, String> {
        let id = self.agent_node(p, "id", cx)?;
        if id == ROOT {
            return Err("Home can't be completed".into());
        }
        let done = p.get("completed").and_then(Value::as_bool).unwrap_or(true);
        let mut edit = self.edit_of(id);
        edit.tags.done = done;
        edit.tags.open = !done;
        self.run_edits(vec![edit], cx)?;
        let msg = format!("{}: {}", if done { "Completed" } else { "Reopened" }, self.line_for(id, cx));
        Ok(Applied { msg, touched: vec![id], completed: vec![id], ..Applied::default() })
    }

    fn id_list(p: &Value) -> Result<Vec<Value>, String> {
        match p.get("ids").or_else(|| p.get("id")) {
            Some(Value::Array(a)) if !a.is_empty() => Ok(a.clone()),
            Some(Value::Array(_)) => Err("`ids` is empty".into()),
            Some(v) => Ok(vec![v.clone()]),
            None => Err("missing `ids`".into()),
        }
    }

    pub(super) fn agent_move(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        self.agent_write(cx, |this, cx| this.apply_move(p, cx))
    }

    fn apply_move(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Applied, String> {
        let ids = Self::id_list(p)?.into_iter().map(|v| self.agent_node(&json!({ "id": v }), "id", cx)).collect::<Result<Vec<_>, _>>()?;
        if ids.contains(&ROOT) {
            return Err("Home can't be moved".into());
        }
        let (parent, index) = self.agent_place(p, false, cx)?;
        let mut prev: Option<NodeId> = None;
        for &id in &ids {
            let mut edit = self.edit_of(id);
            match prev {
                None => {
                    edit.tags.parent = Some(parent.to_string());
                    edit.tags.index = Some(index);
                }
                Some(prev) => edit.tags.after = Some(prev.to_string()),
            }
            if self.run_edits(vec![edit], cx).is_err() {
                return Err(format!("can't move id:{} into itself", self.sid(id, cx)));
            }
            prev = Some(id);
        }
        if parent != ROOT {
            self.session.update(cx, |sess, _| sess.ws.tree.set_collapsed(parent, false));
        }
        let msg = match ids.as_slice() {
            [id] => format!("Moved {} to {}", self.line_for(*id, cx), self.path_of(*id, cx)),
            _ => format!("Moved {} bullets to {}", ids.len(), self.path_of(ids[0], cx)),
        };
        Ok(Applied { msg, touched: ids, ..Applied::default() })
    }

    pub(super) fn agent_delete(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        self.agent_write(cx, |this, cx| this.apply_delete(p, cx))
    }

    fn apply_delete(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Applied, String> {
        let ids = Self::id_list(p)?
            .into_iter()
            .map(|v| self.agent_existing_node(&json!({ "id": v }), "id", cx))
            .collect::<Result<Vec<_>, _>>()?;
        let mut fallback_chain = Vec::new();
        let mut done = Vec::new();
        for id in ids {
            let alive = self.session.read(cx).ws.tree.contains(id);
            if id == ROOT || !alive {
                continue;
            }
            if fallback_chain.is_empty() {
                fallback_chain = self.session.read(cx).ws.tree.ancestors(id);
                fallback_chain.reverse();
                fallback_chain.push(ROOT);
            }
            done.push(self.line_for(id, cx));
            self.session.update(cx, |sess, _| sess.ws.tree.trash(id));
        }
        let sess = self.session.read(cx);
        let fallback = fallback_chain.into_iter().find(|&a| a == ROOT || sess.ws.tree.contains(a));
        let msg = format!("Moved {} bullet(s) to Trash (restorable from File → Trash):\n- {}", done.len(), done.join("\n- "));
        Ok(Applied { msg, fallback, ..Applied::default() })
    }

    pub(super) fn agent_journal(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        self.agent_write(cx, |this, cx| this.apply_journal(p, cx))
    }

    fn apply_journal(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<Applied, String> {
        let date = s(p, "date").map(String::from).unwrap_or_else(today);
        if !journal::is_date(&date) {
            return Err("`date` must be YYYY-MM-DD".into());
        }
        let items = self.agent_items(p, cx)?;
        let editing = self.page_host.read(cx).node_page.read(cx).editing_node();
        let top = self.session.update(cx, |sess, _| journal::journal_append(&mut sess.ws.tree, &date, &items, editing));
        Ok(self.created(journal::day_id(&date), top, cx))
    }

    pub(super) fn agent_batch(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        let ops = p.get("ops").and_then(Value::as_array).ok_or("missing `ops` (an array of operations)")?;
        if ops.is_empty() {
            return Err("`ops` is empty".into());
        }
        if ops.len() > MAX_BATCH {
            return Err(format!("too many ops ({}); send at most {MAX_BATCH} per batch", ops.len()));
        }
        self.agent_write(cx, |this, cx| {
            let mut keys: Vec<(String, NodeId)> = Vec::new();
            let mut all = Applied::default();
            let mut lines = Vec::new();
            for (i, op) in ops.iter().enumerate() {
                let name = op.get("op").and_then(Value::as_str).unwrap_or("");
                let fail =
                    |e: String| format!("op {} ({}) failed: {e}. Nothing was changed.", i + 1, if name.is_empty() { "?" } else { name });
                let args = substitute_keys(op, &keys).map_err(fail)?;
                let done = match name {
                    "create" => this.apply_create(&args, cx),
                    "patch" => match this.agent_document(&args, cx) {
                        Ok(doc) if doc.mode == io::Mode::Patch => this.apply_patch_document(doc, cx),
                        Ok(_) => Err("a patch document starts with front matter: ---, outline-md: 1, mode: patch, ---".to_string()),
                        Err(e) => Err(e),
                    },
                    "journal" => this.apply_journal(&args, cx),
                    "update" => this.apply_update(&args, cx),
                    "complete" => this.apply_complete(&args, cx),
                    "move" => this.apply_move(&args, cx),
                    "delete" => this.apply_delete(&args, cx),
                    "" => Err("missing `op`".into()),
                    other => Err(format!("unknown op {other:?}; use create, patch, journal, update, complete, move or delete")),
                }
                .map_err(fail)?;
                if let Some(key) = s(op, "key") {
                    let first = *done.created.first().ok_or_else(|| fail("`key` only applies to create and journal".into()))?;
                    keys.retain(|(k, _)| k != key);
                    keys.push((key.to_string(), first));
                }
                lines.push(format!("{}. {}", i + 1, done.msg));
                all.touched.extend(done.touched);
                all.completed.extend(done.completed);
                all.fallback = all.fallback.or(done.fallback);
            }
            all.touched.retain(|id| this.session.read(cx).ws.tree.contains(*id));
            let mut msg =
                format!("Applied {} op{} (one undo step):\n{}", ops.len(), if ops.len() == 1 { "" } else { "s" }, lines.join("\n"));
            if !keys.is_empty() {
                let sess = this.session.read(cx);
                let list: Vec<String> = keys
                    .iter()
                    .filter(|(_, id)| sess.ws.tree.contains(*id))
                    .map(|(k, id)| format!("${k} = id:{}", this.sid(*id, cx)))
                    .collect();
                msg.push_str(&format!("\nKeys: {}", list.join(", ")));
            }
            all.msg = msg;
            Ok(all)
        })
    }
}

const MAX_BATCH: usize = 500;

#[derive(Default)]
struct Applied {
    msg: String,
    touched: Vec<NodeId>,
    created: Vec<NodeId>,
    completed: Vec<NodeId>,
    fallback: Option<NodeId>,
}

fn substitute_keys(op: &Value, keys: &[(String, NodeId)]) -> Result<Value, String> {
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
