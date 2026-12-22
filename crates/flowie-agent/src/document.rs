//! Read-only access to an open document. Keep prefix resolution, link
//! conversion and Outline MD round trips identical in both desktop hosts.
use flowie_core::{journal, search::today, short_id::Lookup, BlockKind, NodeId, Query, ShortIds, ROOT};
use flowie_doc::Workspace;
use std::cell::RefCell;

pub trait Document {
    fn workspace(&self) -> &Workspace;
    fn short_ids(&self) -> &RefCell<ShortIds>;
    fn current(&self) -> NodeId;
    fn node_label(&self, id: NodeId) -> String;
    fn parse_query(&self, query: &str) -> Query;
    fn saved_searches(&self) -> Vec<String>;

    fn compact_id(&self, id: NodeId) -> String {
        let mut ids = self.short_ids().borrow_mut();
        ids.update(&self.workspace().tree);
        ids.compact(id)
    }

    fn existing(&self, raw: &str) -> Result<NodeId, String> {
        let tree = &self.workspace().tree;
        let day = |date: &str| journal::find_day(tree, date).ok_or_else(|| format!("there is no journal page for {date}"));
        let token = raw.trim().trim_start_matches("id:");
        let id = match token {
            "home" | "root" => ROOT,
            "current" => self.current(),
            "today" => day(&today())?,
            s if journal::is_date(s) => day(s)?,
            s => match s.parse::<NodeId>() {
                Ok(id) => id,
                Err(()) => {
                    let mut short = self.short_ids().borrow_mut();
                    short.update(tree);
                    match short.resolve(s) {
                        Ok(id) => id,
                        Err(Lookup::Invalid) => return Err("Invalid bullet id.".into()),
                        Err(Lookup::NotFound) => return Err(format!("no bullet with id {s}")),
                        Err(Lookup::Ambiguous(ids)) => {
                            let list: Vec<String> = ids.iter().map(|id| short.short(*id)).collect();
                            return Err(format!("id {s} is ambiguous; it could be {}", list.join(", ")));
                        }
                    }
                }
            },
        };
        let id = tree.resolve(id);
        if id != ROOT && !tree.contains(id) {
            return Err(format!("no bullet with id {}", self.sid(id)));
        }
        Ok(id)
    }

    /// Agents write links with the short ids they were shown:
    /// `[label](flowie:3f9a1c)` is stored with the full id.
    fn expand_links(&self, text: &str) -> Result<String, String> {
        const MARK: &str = "](flowie:";
        if !text.contains(MARK) {
            return Ok(text.to_string());
        }
        let mut short = self.short_ids().borrow_mut();
        short.update(&self.workspace().tree);
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(i) = rest.find(MARK) {
            let start = i + MARK.len();
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            if rest.starts_with("//") {
                // A desktop URL is an external destination, not an abbreviated internal link.
                continue;
            }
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

    fn shorten_links(&self, text: &str) -> String {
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
                Ok(id) => out.push_str(&self.sid(id)),
                Err(()) => out.push_str(target),
            }
            rest = after;
        }
        out.push_str(rest);
        out
    }

    fn sid(&self, id: NodeId) -> String {
        let mut short = self.short_ids().borrow_mut();
        short.update(&self.workspace().tree);
        short.short(id)
    }
    fn path_of(&self, id: NodeId) -> String {
        let mut parts = vec!["Home".to_string()];
        for a in self.workspace().tree.ancestors(id) {
            parts.push(self.node_label(a).chars().take(40).collect());
        }
        parts.join(" › ")
    }

    fn line_for(&self, id: NodeId) -> String {
        self.line_for_with(id, false)
    }

    /// `outline` appends the canonical Outline MD `[…]` tag block so the line can be fed back to
    /// `create` or `patch` without losing identity, mirror, star or fold state.
    fn line_for_with(&self, id: NodeId, outline: bool) -> String {
        let node = self.workspace().tree.node(id);
        let src = self.workspace().tree.node(self.workspace().tree.source(id));
        let kind = self.workspace().tree.kind(id);
        let text = self.shorten_links(&src.text);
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
        let mut tags = vec![format!("id:{}", self.sid(id))];
        if node.mirror != ROOT {
            tags.push(format!("mirror of id:{}", self.sid(node.mirror)));
        }
        if kind == BlockKind::Image {
            if let Some(info) = self.workspace().blobs.get(&src.image).filter(|b| b.width > 0 && b.height > 0) {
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
            let short = |id: NodeId| self.sid(id);
            let mut block = vec![format!("id:{}", short(id))];
            if node.mirror != ROOT {
                block.push(format!("mirror:{}", short(node.mirror)));
            }
            if node.collapsed && !self.workspace().tree.children(id).is_empty() {
                block.push("collapsed".into());
            }
            if self.workspace().tree.is_starred(id) {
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

    fn write_tree(&self, id: NodeId, depth: usize, max: usize, out: &mut String) {
        self.write_tree_as(id, depth, max, out, false)
    }

    fn write_tree_as(&self, id: NodeId, depth: usize, max: usize, out: &mut String, outline: bool) {
        let pad = "  ".repeat(depth);
        out.push_str(&format!("{pad}- {}\n", self.line_for_with(id, outline)));
        let src = self.workspace().tree.source(id);
        let note = &self.workspace().tree.node(src).note;
        for l in self.shorten_links(note).lines() {
            out.push_str(&format!("{pad}  > {l}\n"));
        }
        let kids = self.workspace().tree.children(src);
        if kids.is_empty() {
            return;
        }
        if depth + 1 >= max {
            out.push_str(&format!(
                "{pad}  - … {} more (read id:{} to expand)\n",
                self.workspace().tree.descendants(src).len(),
                self.sid(id)
            ));
            return;
        }
        for &k in kids {
            self.write_tree_as(k, depth + 1, max, out, outline);
        }
    }
    fn read_outline(&self, id: NodeId, depth: usize) -> String {
        let mut out = String::new();
        if id == ROOT {
            out.push_str("# Home  [id:home]\n");
            for &k in self.workspace().tree.children(ROOT) {
                self.write_tree_as(k, 0, depth, &mut out, true);
            }
        } else {
            out.push_str(&format!("Path: {}\n", self.path_of(id)));
            let src = self.workspace().tree.source(id);
            out.push_str(&format!("# {}\n", self.line_for_with(id, true)));
            for l in self.shorten_links(&self.workspace().tree.node(src).note).lines() {
                out.push_str(&format!("> {l}\n"));
            }
            for &k in self.workspace().tree.children(src) {
                self.write_tree_as(k, 0, depth, &mut out, true);
            }
            let links = self.workspace().tree.backlinks(src);
            if !links.is_empty() {
                out.push_str(&format!(
                    "\nLinked from: {}\n",
                    links.iter().map(|l| format!("id:{}", self.sid(*l))).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        if self.workspace().tree.children(self.workspace().tree.source(id)).is_empty() && id == ROOT {
            out.push_str("(empty)\n");
        }
        out
    }
}
