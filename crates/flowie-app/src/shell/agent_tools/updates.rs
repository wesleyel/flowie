//! One agent write is one document transaction. Validate shapes up front;
//! references to newly created bullets are resolved in request order.
use super::selection::{check_revision, revision, Selection, PAGE_BYTES};
use super::*;
use flowie_core::short_id::MIN_LOOKUP;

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

#[derive(Default)]
struct Batch {
    changed: usize,
    keys: Vec<(String, NodeId)>,
    created: Vec<NodeId>,
    updated: Vec<NodeId>,
    sources: HashSet<NodeId>,
}

impl Batch {
    /// Resolve every target and expand links against the same snapshot before
    /// applying the first edit. Mirror content is shared; folds are local.
    fn updates(&mut self, shell: &mut AppShell, ops: &[Value], cx: &mut Context<AppShell>) -> Result<Applied, String> {
        let mut done = Applied::default();
        let mut edits = Vec::new();
        for op in ops {
            let id = shell.agent_existing_node(op, "id", cx)?;
            let tree = &shell.session.read(cx).ws.tree;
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
                let text = shell.expand_links(&text.replace('\n', " "), cx)?;
                if text != src.text {
                    edit.text = text;
                }
            }
            if let Some(note) = s(op, "note") {
                let note = shell.expand_links(note, cx)?;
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
            edits.push(edit);
        }
        if !edits.is_empty() {
            shell.run_edits(edits, cx)?;
        }
        Ok(done)
    }

    fn mixed(&mut self, shell: &mut AppShell, ops: &[Value], cx: &mut Context<AppShell>) -> Result<Applied, String> {
        let mut all = Applied::default();
        for (i, op) in ops.iter().enumerate() {
            let fail = |e: String| format!("op {} failed: {e}", i + 1);
            let args = substitute_keys(op, &self.keys).map_err(fail)?;
            let mark = shell.session.read(cx).ws.tree.journal_mark();
            if let Some(ids) = args["ids"].as_array() {
                let mut seen = HashSet::new();
                for id in ids {
                    if !seen.insert(shell.agent_existing_node(&json!({"id":id}), "id", cx).map_err(fail)?) {
                        return Err(fail("Repeated bullet id.".into()));
                    }
                }
            }
            let done = match s(op, "op") {
                Some("create") => shell.apply_create(&args, cx),
                Some("patch") => match shell.agent_document(&args, cx) {
                    Ok(doc) if doc.mode == io::Mode::Patch => shell.apply_patch_document(doc, cx),
                    Ok(_) => Err("A patch document needs Outline MD mode: patch front matter.".into()),
                    Err(e) => Err(e),
                },
                Some("journal") => shell.apply_journal(&args, cx),
                Some("update") => self.updates(shell, std::slice::from_ref(&args), cx),
                Some("complete") => shell.apply_complete(&args, cx),
                Some("move") => shell.apply_move(&args, cx),
                Some("delete") => shell.apply_delete(&args, cx),
                _ => unreachable!("validated operation"),
            }
            .map_err(fail)?;
            if let Some(key) = s(op, "key") {
                let first = *done.created.first().ok_or_else(|| fail("A key needs a newly created top-level bullet.".into()))?;
                self.keys.push((key.to_string(), first));
            }
            if shell.session.read(cx).ws.tree.journal_mark() != mark {
                self.changed += 1;
                self.created.extend(done.created);
                all.touched.extend(done.touched);
                all.completed.extend(done.completed);
                all.fallback = all.fallback.or(done.fallback);
            }
        }
        Ok(all)
    }

    fn receipt(&self, shell: &AppShell, requested: usize, fields: Option<Selection>, cx: &App) -> String {
        let tree = &shell.session.read(cx).ws.tree;
        let mut out = json!({"revision":revision(tree),"requested":requested,"changed":self.changed});
        // At most 500 unescaped 48-byte keys and 32-digit ids, leaving room for the summary.
        for (key, id) in &self.keys {
            if tree.contains(*id) {
                out["keys"][key.as_str()] = Value::String(shell.compact_id(*id, cx));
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
                Some(fields) => match fields.row(shell, id, cx) {
                    Some(row) => row,
                    None => break,
                },
                None => Value::String(shell.compact_id(id, cx)),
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

impl AppShell {
    pub(super) fn agent_write_request(&mut self, p: &Value, cx: &mut Context<Self>) -> Result<String, String> {
        only(p, &["ops", "if_revision", "fields"])?;
        let ws = &self.session.read(cx).ws;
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
        let mut batch = Batch::default();
        self.agent_write(cx, |shell, cx| {
            let mut done = if updates_only {
                let done = batch.updates(shell, ops, cx)?;
                batch.changed = done.touched.len();
                done
            } else {
                batch.mixed(shell, ops, cx)?
            };
            let tree = &shell.session.read(cx).ws.tree;
            done.touched.retain(|id| tree.contains(*id));
            // Following an edit must not unfold a branch just closed by this write.
            if shell.config.read(cx).config().agent_follow_edits {
                let target = done.touched.first().copied().or(done.fallback).filter(|&id| id != ROOT && tree.contains(id));
                if let Some(target) = target {
                    if let Some(ancestor) = tree.ancestors(target).into_iter().find(|&a| tree.node(a).collapsed) {
                        done.touched.insert(0, ancestor);
                    }
                }
            }
            Ok(done)
        })?;
        Ok(batch.receipt(self, ops.len(), fields, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::commands::{builtin::register_builtins, install_commands, CommandRegistry};
    use flowie_core::Tree;
    use flowie_doc::Workspace;
    use gpui::{AppContext as _, TestAppContext};

    fn shell(cx: &mut TestAppContext, tree: Tree, agent: AgentMode) -> (Entity<AppShell>, tempfile::TempDir) {
        shell_with_follow(cx, tree, agent, false)
    }

    fn shell_with_follow(cx: &mut TestAppContext, mut tree: Tree, agent: AgentMode, follow: bool) -> (Entity<AppShell>, tempfile::TempDir) {
        cx.update(|cx| {
            flowie_ui::platform::install_platform(flowie_ui::platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });
        tree.take_journal();
        let mut config = crate::config::AppConfig::default();
        config.agent = agent;
        config.agent_follow_edits = follow;
        config.auto_check_updates = false;
        config.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let shell = cx.new(|cx| AppShell::new(Workspace::new(tree), None, Vec::new(), path, config, None, Some(tx), rx, false, cx));
        (shell, dir)
    }

    #[gpui::test]
    fn dated_anchor_does_not_require_a_today_reference(cx: &mut TestAppContext) {
        let (shell, _dir) = shell(cx, Tree::new(), AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            let day = if today() == "2001-02-03" { "2001-02-04" } else { "2001-02-03" };
            let args = json!({"markdown": format!("- [at:{day}]\n  - 复习")});
            s.handle_agent("create", &args, None, cx).unwrap();
            let tree = &s.session.read(cx).ws.tree;
            let page = journal::find_day(tree, day).unwrap();
            assert_eq!(tree.node(tree.children(page)[0]).text, "复习");
            assert!(journal::find_day(tree, &today()).is_none());
        });
    }

    #[gpui::test]
    fn writes_preserve_external_node_urls_next_to_internal_links(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let dest = tree.create_at(ROOT, 0, "目标");
        let id = tree.create_at(ROOT, 1, "原文");
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            let mixed = |link: &str| format!("外 [打开](flowie://node/{dest}?expand=all) 内 [查看](flowie:{link})");
            let input = mixed(&s.sid(dest, cx));
            s.handle_agent("update", &json!({"id":id,"text":input,"note":input}), None, cx).unwrap();
            let node = s.session.read(cx).ws.tree.node(id);
            assert_eq!(node.text, mixed(&dest.to_string()));
            assert_eq!(node.note, node.text);
            assert_eq!(s.shorten_links(&node.text, cx), input);
        });
    }

    fn write(s: &mut AppShell, args: Value, cx: &mut Context<AppShell>) -> Value {
        let reply = s.handle_agent("write", &args, None, cx).unwrap();
        assert!(reply.len() <= 65536);
        serde_json::from_str(&reply).unwrap()
    }

    #[gpui::test]
    fn write_updates_across_branches_share_one_undo_and_return_only_selected_fields(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let source = tree.create_at(ROOT, 0, "Alpha");
        let parent = tree.create_at(ROOT, 1, "Beta");
        let mirror = tree.create_mirror(source, parent, 0).unwrap();
        let note = tree.create_at(ROOT, 2, "只改备注");
        let back = tree.create_at(ROOT, 3, &format!("[Alpha](flowie:{source})"));
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            let short = s.compact_id(mirror, cx);
            let links = format!("[打开](flowie://node/{parent}?expand=all) [内链](flowie:{})", s.sid(parent, cx));
            let ops = json!([
                {"op":"update","id":short,"text":"Gamma","kind":"h2","completed":true},
                {"op":"update","id":parent,"collapsed":true},
                {"op":"update","id":note,"text":links,"note":links},
                {"op":"update","id":back,"note":"仅备注"}
            ]);
            let result = write(s, json!({"ops":ops,"fields":["text","note","completed","collapsed"]}), cx);
            assert_eq!(result["requested"], 4);
            assert_eq!(result["changed"], 4);
            let rows = &result["rows"];
            assert_eq!(rows[0], json!({"id":short,"text":"Gamma","note":"","completed":true,"collapsed":false}));
            assert_eq!(rows[1]["collapsed"], true);
            assert_eq!(rows[2]["text"], links);
            assert_eq!(rows[2]["note"], links);
            assert_eq!(rows[3]["note"], "仅备注");
            let tree = &s.session.read(cx).ws.tree;
            assert_eq!(tree.node(source).text, "Gamma");
            assert_eq!(tree.kind(source), BlockKind::H2);
            assert_eq!(tree.node(back).text, format!("[Gamma](flowie:{source})"));
            assert_eq!(tree.node(note).note, format!("[打开](flowie://node/{parent}?expand=all) [内链](flowie:{parent})"));
            let repeat = write(s, json!({"ops":ops,"fields":[],"if_revision":result["revision"]}), cx);
            assert_eq!(repeat["revision"], result["revision"]);
            assert_eq!(repeat["changed"], 0);
            assert_eq!(repeat["rows"][0], json!({"id":short}));
            s.session.update(cx, |sess, _| {
                assert!(sess.ws.undo().is_some());
                assert_eq!(sess.ws.tree.node(source).text, "Alpha");
                assert!(!sess.ws.tree.node(parent).collapsed);
                assert!(sess.ws.tree.node(note).note.is_empty());
                assert!(sess.ws.tree.node(back).note.is_empty());
                assert_eq!(sess.ws.tree.node(back).text, format!("[Alpha](flowie:{source})"));
                assert!(sess.ws.undo().is_none());
                assert!(sess.ws.redo().is_some());
                assert_eq!(sess.ws.tree.node(source).text, "Gamma");
                assert!(sess.ws.tree.node(parent).collapsed);
            });
        });
    }

    #[gpui::test]
    fn write_mixed_keys_rollback_and_version_guard(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let base = tree.create_at(ROOT, 0, "原节点");
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            let version = write(s, json!({"ops":[{"op":"update","id":base,"completed":false}]}), cx);
            assert_eq!(version["changed"], 0);
            assert!(version["revision"].is_string());
            let request = json!({"if_revision":version["revision"],"ops":[
                {"op":"create","markdown":"- 周报","key":"p"},
                {"op":"create","parent":"$p","markdown":"- 初稿","key":"c"},
                {"op":"update","id":"$c","text":"定稿"},
                {"op":"move","id":base,"after":"$c"},
                {"op":"complete","id":base}
            ]});
            let result = write(s, request.clone(), cx);
            assert_eq!(result["changed"], 5);
            assert_eq!(result["created"].as_array().unwrap().len(), 2);
            assert!(result.get("rows").is_none());
            assert!(!result.to_string().contains("定稿"));
            assert_ne!(result["revision"], version["revision"]);
            let tree = &s.session.read(cx).ws.tree;
            let page = tree.children(ROOT)[0];
            let child = tree.children(page)[0];
            assert_eq!(tree.children(page), &[child, base]);
            assert_eq!(tree.node(child).text, "定稿");
            assert_eq!(result["keys"], json!({"p":s.compact_id(page,cx),"c":s.compact_id(child,cx)}));
            assert!(s.handle_agent("write", &request, None, cx).unwrap_err().contains("if_revision"));
            let fail = json!({"ops":[
                {"op":"delete","ids":[base]},
                {"op":"update","id":child,"note":"不得保留"},
                {"op":"create","markdown":"- 不得保留"},
                {"op":"move","id":page,"parent":child}
            ]});
            assert!(s.handle_agent("write", &fail, None, cx).unwrap_err().contains("op 4"));
            s.session.update(cx, |sess, _| {
                assert_eq!(sess.ws.tree.children(ROOT), &[page]);
                assert_eq!(sess.ws.tree.children(page), &[child, base]);
                assert!(sess.ws.tree.node(base).completed);
                assert!(sess.ws.tree.node(child).note.is_empty());
                assert!(sess.ws.undo().is_some());
                assert_eq!(sess.ws.tree.children(ROOT), &[base]);
                assert!(!sess.ws.tree.node(base).completed);
                assert!(sess.ws.undo().is_none());
            });
        });
    }

    #[gpui::test]
    fn generated_moves_can_target_home_but_not_move_home_or_anchor_after_it(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "原父级");
        let a = tree.create_at(parent, 0, "甲");
        let b = tree.create_at(parent, 1, "乙");
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            for bad in [json!({"id":ROOT,"parent":parent}), json!({"id":a,"after":ROOT}), json!({"id":parent,"parent":a})] {
                assert!(s.handle_agent("move", &bad, None, cx).is_err());
            }
            s.handle_agent("move", &json!({"ids":[a,b],"parent":"home"}), None, cx).unwrap();
            let tree = &s.session.read(cx).ws.tree;
            assert_eq!(tree.children(ROOT), &[parent, a, b]);
            assert!(tree.children(parent).is_empty());
            s.session.update(cx, |sess, _| {
                assert!(sess.ws.undo().is_some());
                assert_eq!(sess.ws.tree.children(ROOT), &[parent]);
                assert_eq!(sess.ws.tree.children(parent), &[a, b]);
            });
        });
    }

    fn access_denied(cx: &mut TestAppContext, mode: AgentMode, reason: &str) {
        let (shell, _dir) = shell(cx, Tree::new(), mode);
        shell.update(cx, |s, cx| {
            let request = json!({"ops":[{"op":"create","markdown":"- 不应创建"}]});
            let error = s.handle_agent("write", &request, None, cx).unwrap_err();
            assert!(error.contains(reason), "{error}");
            assert!(s.session.read(cx).ws.tree.children(ROOT).is_empty());
        });
    }

    #[gpui::test]
    fn write_obeys_read_only_mode(cx: &mut TestAppContext) {
        access_denied(cx, AgentMode::ReadOnly, "read-only");
    }

    #[gpui::test]
    fn write_obeys_disabled_agent_mode(cx: &mut TestAppContext) {
        access_denied(cx, AgentMode::Off, "turned off");
    }

    #[gpui::test]
    fn write_rejects_invalid_late_fields_targets_and_mirror_conflicts_before_mutation(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "保留");
        let b = tree.create_at(ROOT, 1, "正常");
        let alias = tree.create_mirror(a, ROOT, 2).unwrap();
        let trashed = tree.create_at(ROOT, 3, "已删");
        tree.trash(trashed);
        let row = NodeId(8 << 76);
        tree.add_virtuals([(row, b)]);
        for id in [NodeId(1), NodeId(2)] {
            tree.put(flowie_core::Node::new(id, ROOT, tree.rank_at(ROOT, 0)));
        }
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            let before = s.session.read(cx).ws.tree.revision();
            let first = json!({"op":"update","id":a,"text":"不得生效"});
            for bad in [
                json!({"op":"update","id":b}),
                json!({"op":"update","id":b,"note":""}),
                json!({"op":"update","id":b,"text":null}),
                json!({"op":"update","id":b,"kind":"image"}),
                json!({"op":"update","id":b,"completed":"false"}),
                json!({"op":"update","id":b,"note":"x","collapse":true}),
                json!({"op":"update","id":b,"note":"[x](flowie:0000)"}),
                json!({"op":"update","id":s.sid(a,cx),"note":"冲突"}),
                json!({"op":"update","id":alias,"note":"镜像冲突"}),
                json!({"op":"update","id":row,"collapsed":true}),
                json!({"op":"update","id":trashed,"completed":true}),
                json!({"op":"update","id":ROOT,"note":"根"}),
                json!({"op":"update","id":"0000","completed":true}),
                json!({"op":"update","id":NodeId(3),"text":"不存在"}),
                json!({"op":"delete","ids":[]}),
                json!({"op":"move","id":b,"parent":a,"after":a}),
                json!({"op":"move","ids":[b],"id":b,"parent":a}),
                json!({"op":"complete","id":b,"completed":1}),
                json!({"op":"create","parent":"$later","markdown":"- x"}),
                json!({"op":"journal","date":"2026-02-29","markdown":"- x"}),
            ] {
                let p = json!({"ops":[first,bad]});
                assert!(s.handle_agent("write", &p, None, cx).is_err(), "{p}");
                assert_eq!(s.session.read(cx).ws.tree.revision(), before, "{p}");
            }
            let create = json!({"op":"create","markdown":"- x","key":"p"});
            for bad in [
                json!({"ops":[]}),
                json!({"ops":[first],"if_revision":null}),
                json!({"ops":[first],"unexpected":true}),
                json!({"ops":[first],"fields":["id"]}),
                json!({"ops":[first],"fields":["note","note"]}),
                json!({"ops":[create],"fields":[]}),
                json!({"ops":[create,create]}),
                json!({"ops":[{"op":"create","index":-1,"markdown":"- x"}]}),
            ] {
                assert!(s.handle_agent("write", &bad, None, cx).is_err(), "{bad}");
            }
            assert_eq!(s.session.read(cx).ws.tree.revision(), before);
            assert_eq!(s.session.read(cx).ws.tree.node(a).text, "保留");
        });
    }

    #[gpui::test]
    fn write_keeps_unrelated_caret_and_distinguishes_open_transactions_from_journal_entries(cx: &mut TestAppContext) {
        use crate::outline::node_page::Edit;
        let mut tree = Tree::new();
        let page = tree.create_at(ROOT, 0, "用户页面");
        let caret = tree.create_at(page, 0, "typing");
        let other = tree.create_at(ROOT, 1, "其他页面");
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Node(page), None, cx));
            let np = s.page_host.read(cx).node_page.clone();
            np.update(cx, |np, cx| np.set_edit_only(Some(Edit::new(Target::Text(caret), 2)), cx));
            let args = json!({"ops":[{"op":"update","id":other,"note":"只写备注"}]});
            let tx = s.session.update(cx, |sess, _| sess.ws.begin_manual_transaction());
            assert!(s.handle_agent("write", &args, None, cx).is_err());
            s.session.update(cx, |sess, _| {
                assert!(sess.ws.tree.node(other).note.is_empty());
                assert!(sess.ws.finish_manual_transaction(tx, true, None, None));
                sess.ws.tree.set_collapsed(other, true);
                assert_ne!(sess.ws.tree.journal_mark(), 0);
            });
            let result = write(s, args, cx);
            assert_eq!(result["changed"], 1);
            assert!(result.get("rows").is_none());
        });
        shell.read_with(cx, |s, cx| {
            let host = s.page_host.read(cx);
            assert_eq!(host.current_zoom(cx), page);
            assert_eq!(host.node_page.read(cx).caret(), Some(flowie_core::Caret { node: caret, offset: 2, in_note: false }));
            assert_eq!(s.session.read(cx).ws.tree.node(other).note, "只写备注");
        });
    }

    #[gpui::test]
    fn write_follow_does_not_reopen_an_explicitly_closed_parent(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "父");
        let child = tree.create_at(parent, 0, "子");
        let (shell, _dir) = shell_with_follow(cx, tree, AgentMode::ReadWrite, true);
        shell.update(cx, |s, cx| {
            let result = write(
                s,
                json!({"ops":[
                {"op":"update","id":child,"text":"修改"},
                {"op":"update","id":parent,"collapsed":true}
            ],"fields":["collapsed"]}),
                cx,
            );
            assert_eq!(result["rows"][1]["collapsed"], true);
            assert_eq!(result["revision"], super::revision(&s.session.read(cx).ws.tree));
            assert!(s.session.read(cx).ws.tree.node(parent).collapsed);
        });
    }

    #[gpui::test]
    fn write_handles_500_targets_and_limits_the_encoded_reply_not_the_edit(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let ids: Vec<_> = (0..500).map(|i| tree.create_at(ROOT, i, "中文")).collect();
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            let mut ops: Vec<_> = ids.iter().map(|id| json!({"op":"update","id":id,"note":"全部"})).collect();
            ops.push(ops[0].clone());
            assert!(s.handle_agent("write", &json!({"ops":ops}), None, cx).is_err());
            ops.pop();
            let result = write(s, json!({"ops":ops,"fields":["note"]}), cx);
            assert_eq!(result["changed"], 500);
            assert_eq!(result["rows"].as_array().unwrap().len(), 500);
            assert!(ids.iter().all(|&id| s.session.read(cx).ws.tree.node(id).note == "全部"));
            for large in ["\\".repeat(32768), "长".repeat(22000)] {
                let result = write(
                    s,
                    json!({"ops":[
                    {"op":"update","id":ids[0],"note":"短"},
                    {"op":"update","id":ids[1],"note":large}
                ],"fields":["note"]}),
                    cx,
                );
                assert_eq!(result["omitted"], 1);
                assert_eq!(result["rows"].as_array().unwrap().len(), 1);
                assert_eq!(s.session.read(cx).ws.tree.node(ids[1]).note, large);
            }
        });
    }

    #[gpui::test]
    fn write_patch_journal_and_move_to_home_share_one_commit(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "父");
        let a = tree.create_at(parent, 0, "子");
        let (shell, _dir) = shell(cx, tree, AgentMode::ReadWrite);
        shell.update(cx, |s, cx| {
            let patch = format!("---\noutline-md: 1\nmode: patch\n---\n\n- [at:{a}] 已修改\n");
            assert!(s.handle_agent("write", &json!({"ops":[{"op":"create","markdown":patch}]}), None, cx).is_err());
            let result = write(
                s,
                json!({"ops":[
                    {"op":"journal","date":"2024-02-29","markdown":"- 日志","key":"d"},
                    {"op":"patch","markdown":patch},
                    {"op":"move","ids":[a,"$d"],"parent":"home"}
                ]}),
                cx,
            );
            assert_eq!(result["changed"], 3);
            s.session.update(cx, |sess, _| {
                let tree = &sess.ws.tree;
                assert_eq!(tree.parent(a), ROOT);
                assert_eq!(tree.node(a).text, "已修改");
                assert_eq!(tree.node(*tree.children(ROOT).last().unwrap()).text, "日志");
                assert!(sess.ws.undo().is_some());
                assert_eq!(sess.ws.tree.children(ROOT), &[parent]);
                assert_eq!(sess.ws.tree.node(a).text, "子");
                assert_eq!(sess.ws.tree.parent(a), parent);
            });
        });
    }
}
